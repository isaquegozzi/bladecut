# BladeCut — Clean-Room Technical Specification (`docs/SPEC.md`)

> **Status:** Draft v1.0 (Phase 1 — Clean-Room Specification)  
> **License:** Dual-licensed `MIT OR Apache-2.0`  
> **Clean-Room Policy:** This specification captures behavioral contracts, FFmpeg demuxer/muxer/codec invariants, and real-world media edge cases independently derived for an original Rust implementation. No GPL source code is copied or derived.

---

## 1. Product Scope & Non-Negotiable Engineering Invariants

**BladeCut** is a native desktop + CLI lossless video/audio editor built in Rust for instant cutting, merging, track extraction, and surgical Smart Cutting without re-encoding intact media.

### Core Invariants
1. **Zero Silent Data Loss:** Never overwrite an input file in place (`out_path == in_path` is a hard error). All exports write to a sibling temporary file in the destination directory (same filesystem mount) and commit via atomic `rename()`, cleaning up on failure or cancellation.
2. **Zero Panics in Production Crates:** `bladecut-core` and `bladecut-media` enforce `#![deny(clippy::unwrap_used, clippy::expect_used)]`. Corrupted, truncated, durationless, or malformed files must return structured, actionable `BladeCutError` variants.
3. **1:1 Frame/PTS Truth Between Preview and Export:** The preview engine decodes the actual source file via `libavformat`/`libavcodec` (never a lossy proxy with drifted timestamps), so displayed frame PTS matches cutpoint math directly.
4. **Post-Export Verification:** Every cut, smart cut, and merge can run a fast `ffprobe`/demuxer sanity pass checking valid headers, non-negative DTS/PTS monotonicity, expected stream counts, preserved rotation metadata, and output size divergence (`>5%` deviation on merge raises a structured warning).

---

## 2. Media Probing & Keyframe Indexing

### 2.1 Probe Contract (`MediaInfo`)
Probing must execute within a bounded timeout (default 30s) and survive broken metadata UTF-8 or missing headers. It extracts:
- **Container**: `format_name`, detected canonical muxer (disambiguating `mov,mp4,m4a,3gp,3g2,mj2` and `matroska,webm` via `ftyp`/EBML magic bytes), `duration` (`Option<f64>`, explicitly handling missing/`NaN`/`<=0`/`Inf`), `start_time`, `bit_rate`, `size_bytes`, global tags, chapters (`id`, `start_sec`, `end_sec`, `title`).
- **Streams (`Vec<StreamInfo>`)**:
  - `index`, `codec_type` (`Video | Audio | Subtitle | Data | Attachment | Unknown`), `codec_name`, `codec_tag_string`, `profile`, `level`, `time_base` (`Rational`), `start_time`, `duration`, `bit_rate`.
  - Video-specific: `width`, `height`, `pix_fmt`, `avg_frame_rate`, `r_frame_rate`, `sample_aspect_ratio`, `display_aspect_ratio`, `has_b_frames`, color VUI (`color_primaries`, `color_transfer`, `color_space`, `color_range`, `chroma_location`), `rotation_cw_deg` (read **Display Matrix side data first**, fall back to legacy `tags.rotate`), `is_vfr` heuristic (`avg_frame_rate` vs `r_frame_rate` / delta-PTS variance).
  - Audio-specific: `sample_fmt`, `sample_rate`, `channels`, `channel_layout` (flagging non-standard `N channels (UNSD+...)` layouts that break `libswresample`).
  - Dispositions: `default`, `forced`, `attached_pic`, `hearing_impaired`, `visual_impaired`, etc.
  - Per-stream tags (`language`, `title`, `handler_name`, `filename`, `mimetype`).

### 2.2 `attached_pic` (Cover Art) Isolation Invariant
Demuxers report embedded album/cover art as `codec_type == Video` with `disposition.attached_pic == true`.
- **Rule:** Every "real video stream" helper MUST filter out `attached_pic == true`. Cover art must never drive FPS calculation, Smart Cut eligibility, audio-only detection, or default video stream selection.
- When multi-input cutting includes an `attached_pic`-only source, NEVER apply `-ss` or `-t` to that input (otherwise the single image packet is dropped).

### 2.3 Keyframe Indexing (`KeyframeIndex`)
Each indexed keyframe records `{ pts_sec: f64, pts: i64, dts: i64, byte_offset: i64, frame_index: Option<u64>, is_closed_gop: Option<bool> }`.
- **Native Rust Fast Path (`libavformat`)**:
  - Iterate packets via `av_read_frame()` checking `AV_PKT_FLAG_KEY` without instantiating a video decoder (orders of magnitude faster than frame decoding).
  - For containers with seek tables (`MP4`/`MOV` `stss`/`ctts`, `MKV` `Cues`), expose instant index entries and refine asynchronously in background workers for huge (20 GB+) files or unindexed `MPEG-TS` streams.
  - Filter packets with `AV_NOPTS_VALUE`, sort by `pts` (since B-frames arrive in decode/DTS order), and deduplicate.
  - **Open-GOP Detection (H.264/HEVC)**: Inspect NAL unit types on keyframe packets to distinguish closed IDR frames (`NAL_IDR_W_RADL` / `NAL_IDR_N_LP` in HEVC, `NAL_IDR_SLICE` in H.264) from Open-GOP CRA/BLA/Recovery-Point random-access frames. This protects Smart Cut from splicing into dependent RASL B-frames.
- **Timeline Rendering Density Gate**: When zoomed out so keyframe spacing `< 4px` (or all-intra codecs like ProRes/MJPEG), suppress individual tick rendering and show a subtle "All-Intra / Dense Keyframes" indicator rather than overdrawing thousands of lines.

---

## 3. Lossless Cut Mechanics & Keyframe Snapping

### 3.1 Cut Modes & Alignment Policies
- **Cut-In Constraint (Pure Lossless)**: Stream-copied video must start on a random-access keyframe.
  - **Snapping Policies**:
    - `Before` (default for lossless cut-in): snap to nearest keyframe `<= t` (preserves all requested footage).
    - `After`: snap to nearest keyframe `>= t` (drops lead-in frames).
    - `Nearest`: closest keyframe by absolute time delta.
    - `Opposing`: snap `start` backward (`Before`) and `end` forward (`After`) for guaranteed enclosure.
  - **Sparse-Keyframe Warning**: If `(cut_end - prev_kf_before_start) > 1.5 * (cut_end - cut_start)`, surface a non-blocking pre-export warning recommending Smart Cut.
- **Cut-Out Constraint**: Can terminate near arbitrary timestamp; optional **Strict Safe Cut-Out** stops on the frame immediately preceding the next keyframe to eliminate trailing B-frame dependency glitches.

### 3.2 Seeking, Timestamps, Negative TS & B-Frames
1. **Input Seeking (Default "Keyframe Cut")**:
   - Place `-ss <cut_from>` **before** `-i`, and `-t <duration>` **after** `-i`.
   - Clamp `-t >= max(frame_duration, 1e-3)` (FFmpeg ≥ 8.1 rejects `<= 0` durations). Format timestamps with fixed 6-decimal precision (`format!("{:.6}", t)`).
   - **No-Op Boundary Optimization**: Omit `-ss` and `-avoid_negative_ts` entirely when `cut_from <= 0.0` (avoids blank-first-frame player bugs on uncut heads). Omit `-t` when `cut_to >= file_duration - frame_duration`.
2. **Output Seeking ("Normal Cut" / Explicit Override)**:
   - Place `-ss` after `-i` when specifically requested; warn that video will drop inter-frames until the next keyframe (creating audio-only lead-in).
3. **Matroska / WebM B-Frame Off-by-One-GOP Compensation (`dts_heuristic`)**:
   - Demuxers lacking `AVFMT_SEEK_TO_PTS` (Matroska, WebM) apply FFmpeg's internal `dts_heuristic` when `has_b_frames > 0`, seeking `3/23 s` (~`0.130435 s`) earlier than requested `-ss`. Cutting right on a keyframe lands on the *previous* GOP!
   - **Invariant**: For single-input Matroska/WebM with `has_b_frames > 0` and `cut_from > 0` under input seeking:
     - `comp = (3.0 / 23.0) + 0.001` (`0.131435 s`)
     - Pass `-ss (cut_from + comp)` and `-itsoffset comp` on the input so zero-point and `-t` duration remain anchored to true `cut_from`.
4. **Audio-Only `stss` Sync-Table Trap (`-copyinkf`)**:
   - Some MP4/M4A audio-only files contain sparse `stss` entries flagging only periodic packets as keyframes, causing multi-second cut shifts.
   - **Invariant**: Pass `-copyinkf` during output-seeking **strictly** when every selected stream is audio (plus optional `attached_pic`). **NEVER** pass `-copyinkf` if any real video stream is selected.
5. **`-avoid_negative_ts` Policy & `attached_pic` Interaction**:
   - Only pass when `cut_from > 0` with input seeking:
     - Standalone cuts: `make_zero` (rebases earliest packet to `0`).
     - Intermediate cuts destined for merge: `make_non_negative` (avoids aggressive rebasing drift across segments).
     - **Critical Override**: If ANY copied stream has `disposition.attached_pic == true`, automatically downgrade `make_zero` / `make_non_negative` to `auto`. Otherwise the cover-art packet (`PTS = -cut_from`) becomes the global minimum and pushes all A/V streams forward by `+cut_from` with an empty MP4 `elst` edit list!
6. **Multi-Input Timing & Speed Guard**:
   - External audio/subtitle tracks receive per-input `-ss` before `-i`, `-t` after `-i`, and optional `-itsoffset`.
   - Lossless playback speed scaling (`-itsscale`) must NOT be combined in the same pass as cutting (breaks cut bounds); run as a distinct pass.
7. **Fractional FPS Stability**:
   - Frame ↔ timestamp math for NTSC fractional rates (`24000/1001`, `30000/1001`, `60000/1001`) uses exact `Rational` arithmetic or epsilon stabilization (`+1e-9` / `-1e-6`) to prevent off-by-one frame drift.

---

## 4. Smart Cut Specification (Frame-Accurate Hybrid Cut)

Smart Cut enables frame-accurate cuts starting at arbitrary non-keyframe timestamps while stream-copying ~95–99% of the file.

### 4.1 Preconditions & Classification
Requires: single source file, exactly 1 real video stream, supported re-encode codec (`h264`, `hevc`, `vp9`, `av1`, `prores`, `mpeg4`), and valid frame timestamps.

Given `[cut_from, cut_to]`:
1. **Exact Closed Keyframe Hit** (`|kf.pts_sec - cut_from| < frame_dur * 0.25` and closed IDR): Skip Smart Cut → execute pure lossless cut directly.
2. **Intra-GOP Segment** (`next_closed_kf >= cut_to` or no subsequent closed keyframe before `cut_to`): Re-encode the entire short segment `[cut_from, cut_to]` directly (no concat needed).
3. **Standard Hybrid Smart Cut** (`cut_from < next_closed_kf < cut_to`):
   - **Open-GOP Guard**: Select `splice_kf` as the first **closed IDR** keyframe `> cut_from` (if an Open-GOP CRA keyframe sits in between with dependent RASL frames, advance `splice_kf` to the next closed IDR or decode past RASL frames so the splice never produces macroblocking).
   - **Exact VFR-Safe Head End**: Read the **actual PTS** of the video frame immediately preceding `splice_kf` from our native demuxer index (`head_end_pts`) instead of approximating `splice_kf - (1 / avg_frame_rate)`. This makes Smart Cut accurate on VFR screen recordings!
   - **Step A — Video Head Re-encode** (`temp_head_video`):
     - Re-encode **video ONLY** (`-an -sn -dn`) over `[cut_from, head_end_pts]`.
     - Pass **both** `-ss <cut_from>` before `-i` AND `-ss 0` after `-i` (prevents FFmpeg's leading black-frame gap on concatenation), plus `-t <head_duration>`.
     - Match source stream parameters strictly (see §4.2).
   - **Step B — Video Body Stream-Copy** (`temp_body_video`):
     - Stream-copy **video ONLY** (`-c:v copy -an -sn -dn`) over `[splice_kf, cut_to]` with `-video_track_timescale <src_timescale>` and NO `-avoid_negative_ts`.
   - **Step C — Single-Pass Audio/Subtitle Stream-Copy + Video Concat** (BladeCut Clean-Room Advantage):
     - **Why:** Splitting audio at the video keyframe boundary and concatenating it breaks AAC (1024-sample MDCT + priming delay) and Opus (20 ms pre-skip) frame continuity, causing audible pops and 20–70 ms A/V drift.
     - **Solution:** Concatenate `[temp_head_video, temp_body_video]` via concat demuxer for video stream `0`, while simultaneously stream-copying continuous audio/subtitle streams directly from the original input over `[cut_from, cut_to]` (with `make_zero` alignment) into the atomic temp output!
     - Re-verify output with probe (no negative DTS, duration delta within tolerance, valid stream count) before atomic `rename()`. Unconditionally remove temp artifacts via RAII `TempFileGuard`.

### 4.2 Mandatory Parameter Matching Matrix for Video Head Re-Encode
To guarantee decoders never stall or glitch across the splice point:
- **Codec & FourCC tag**: Exact codec (`libx264`/`h264_nvenc`/`openh264`, `libx265`/`hevc_nvenc`, `libsvtav1`, `libvpx-vp9`, `prores_ks`) and matching container tag (`avc1`/`avc3`, `hvc1`/`hev1`).
- **Profile, Level & Tier**: Exact match (H.264 `level / 10` with `9 -> 1b`; HEVC `level / 30` + Main/High tier).
- **Dimensions & Aspect**: `width`, `height`, `SAR`, `DAR`.
- **Pixel Format & Color VUI**: `pix_fmt`, `color_primaries`, `color_transfer`, `color_space`, `color_range`, `chroma_location`.
- **Track Timescale & B-Frames**: `-video_track_timescale <src_timescale>`, `-bf <has_b_frames>` when `> 0`.
- **Rate Control**: `floor(source_video_bitrate * 1.2)` (or CRF fallback calibrated by source bits-per-pixel when stream bitrate is missing).
- **Fallback**: If parameter extraction detects an unmatchable bitstream (e.g., exotic proprietary SPS/PPS or multi-video tracks), warn up front and offer clean full-segment re-encode fallback.

---

## 5. Containers, Streams, Metadata, Rotation & Chapters

### 5.1 Container Rules Matrix

| Container / Muxer | Disambiguation & Extension | Critical Invariants & Pitfalls |
| :--- | :--- | :--- |
| **MP4 (`mp4`)** | `ftyp` magic → `.mp4` | Rejects `pcm_*`/`adpcm_*` → **auto-switch to `mov`**. Rejects bitmap subtitles (`hdmv_pgs_subtitle`, `dvb_subtitle`, `dvd_subtitle`) → skip/warn, NEVER try `mov_text`. Text subs → `mov_text`. 10-bit 4:2:2 H.264 requires `-strict experimental`. `-movflags +faststart` opt-in (avoid automatic 3× I/O stall on >4 GB files). `-movflags use_metadata_tags` preserves EXIF/GPS (disable for `ipod`). Preserve `hvc1` vs `hev1` tag explicitly without blind rewrite. |
| **MOV (`mov`)** | `video/quicktime` → force `.mov` | Supports PCM audio & ProRes; QuickTime requires `.mov` extension. Supports `mov_text` + stream `title` tag. |
| **M4A (`ipod`)** | `audio/mp4` / `audio/x-m4a` → `.m4a` | Enable `-movflags +faststart`; do NOT enable `use_metadata_tags` (breaks iTunes/iPod). |
| **Matroska (`matroska`)** | EBML DocType `matroska` → `.mkv` | Most permissive; convert `mov_text` → `srt`; reject/transcode `pcm_bluray` (`pcm_s24le`) and `pcm_dvd` (`pcm_s32le`). **Always pass `-default_mode infer_no_subs`** so non-default subtitle tracks aren't forced default. Strip muxer-owned stats tags (`BPS*`, `DURATION*`, `NUMBER_OF_*`, `_STATISTICS_*`). Warn that MKV display-matrix rotation is ignored by many players. |
| **WebM (`webm`)** | EBML DocType `webm` → `.webm` | VP8/VP9/AV1 + Vorbis/Opus only; convert text subs → `webvtt`. Often missing duration (offer lossless remux repair). |
| **MPEG-TS (`mpegts`)** | `.ts` / `.m2ts` | No seek index, 90 kHz timebase, non-zero start PTS. Only muxer allowing `pcm_bluray` copy; rejects Vorbis. Good intermediate format to normalize mismatched timebases prior to merge. |
| **FLAC (`flac`)** | `.flac` | Raw stream-copy cutting breaks duration/seektable → re-encode bit-exact `flac` with explicit **`-frame_size 4608`** (FFmpeg ≥ 9 inherits 1024 otherwise). |
| **DV (`dv`)** | `.dv` | Requires `pcm_s16le` @ `48000 Hz`. Remap non-standard `'chan'` layouts (`/^\d+ channels \(/`) via `channelmap=0|1|...|N-1` so `libswresample` doesn't abort. |
| **Raw AAC (`adts`)** | Input `aac` → muxer `adts` (`.aac`) | Never use `-f aac` as output muxer. |

### 5.2 Stream Selection, Extraction & Metadata
- **Default Enabled Streams**: All `video` (real), `audio`, `attachment`, and `subtitle` (excluding `dvb_teletext`). Exclude `data` by default **except** GoPro `gpmd` (`bin_data` + tag `gpmd`). Exclude QuickTime `tmcd`/`fdsc` by default (break muxing) with one-click separate track extraction. Always pass `-ignore_unknown`.
- **Track Extraction**:
  - Extract all selected non-attachment tracks in a single multi-output pass with codec-matched muxers (`mp3`, `opus`, `ogg`, `adts`, `ipod`, `eac3`, `srt`, `ass`, `mp4`, fallback `.mkv`/`.mka`/`.mks`/`.bin`).
  - Extract attachments via input-side `-dump_attachment:<idx> <outPath>` (recognizing that FFmpeg writes attachments then exits with status 1 when no normal output is specified).
- **Rotation**: Read Display Matrix side data first, fallback `tags.rotate`. Write via input-side `-display_rotation:v:0 <(360 - cw_deg) % 360>`. Preview applies rotation in GPU shader so displayed orientation matches export without re-encoding.
- **Metadata & Chapters**:
  - Support `Default`, `NonGlobal`, and `StripAll` metadata modes, stripping muxer-owned keys when cloning.
  - When cutting with `preserve_chapters = true`, explicitly clip and rebase source chapters `[max(c.start, cut_from) - cut_from, min(c.end, cut_to) - cut_from]` via generated `ffmetadata` (`TIMEBASE=1/1000`) rather than relying on FFmpeg's inconsistent `-ss` chapter clipping. Bridge chapter gaps in MP4/MOV; allow sparse chapters in MKV.

---

## 6. Lossless Merge / Concatenation & Invert Mode

### 6.1 Pre-Merge Compatibility Verification
Before merging files `1..N`, verify per-stream compatibility against file `1`:
- **Hard mismatch / Warning checks**: stream count, `codec_type` (catches swapped track order), `codec_name`, `width`, `height`, `pix_fmt`, `profile`, `level`, `sample_fmt`, `sample_rate`, `channels`, `channel_layout`, `r_frame_rate`, `time_base`, `sample_aspect_ratio`, `codec_tag_string`, color VUI, and rotation mismatch.
- **Intentionally ignored**: slight `avg_frame_rate` differences across camera clips.
- Surface a clear structured diff table before proceeding, with one-click suggestion to normalize timebases (via `mpegts`/re-mux) if mismatched.

### 6.2 Concat Demuxer Invariants
- Feed manifest over `stdin`: `-f concat -safe 0 -protocol_whitelist file,pipe,fd -i -`.
- Format every entry as `file 'file:/abs/escaped/path'` (escaping `'` as `'\''`; the `file:` prefix prevents modern FFmpeg from misinterpreting colons or relative `pipe:` paths).
- Preserve global metadata by passing file `0` again as input `1` (`-map_metadata 1`) AND **explicitly mapping** every output stream (`-map 0:<idx>`) so FFmpeg never auto-selects streams from input `1`.
- Re-emit `-disposition:<out_idx>` explicitly (concat demuxer clears dispositions).
- Generate merged chapters by probing actual post-cut durations of each segment/file and accumulating exact offsets.
- **Post-Merge Size Guard**: Warn if `|out_size - sum(in_sizes)| / sum(in_sizes) > 0.05`.
- **Invert Mode (Keep vs. Discard)**: Validate non-overlapping segments, treat point markers (`end == None`) as zero-length split points, emit complementary intervals `[0, s0.start], [s0.end, s1.start], ..., [sn.end, duration]`, discard zero-length intervals, and track `created: bool` per intermediate file so cleanup never deletes pre-existing skipped files.

---

## 7. Background Pipelines: Waveforms, Thumbnails, Silence & Scene Detection

All analysis runs asynchronously on bounded worker pools (`rayon` / Tokio blocking pool) with immediate cancellation tokens (`AtomicBool`) on file close or viewport change so the UI remains locked at 60–120 fps even on 20 GB+ files.

1. **Multi-Resolution Waveform Pyramid**:
   - Decode selected audio track via `libavcodec` + `libswresample` into a progressive min/max/RMS peak pyramid (LOD levels: e.g., 256, 2048, 16384 samples/bin).
   - Stream chunks incrementally to the UI as they decode (prioritizing the current visible viewport bucket first, then expanding outward). Zero temporary PNGs, instant zoom from full overview to sub-second detail.
2. **LRU Filmstrip Thumbnails**:
   - Bucket timestamps to zoom-level grid quantization so panning/zooming reuses cached thumbnails instead of discarding and re-decoding all visible tiles.
   - Seek directly to nearest keyframe in `libavformat`, decode single frame (HW-accelerated if available), downscale via `libswscale 10` to ~`160px` height, encode fast WebP/JPEG or raw RGB thumbnail in an LRU cache (bounded memory cap, e.g., 64 MB).
3. **Silence Detection**:
   - Configurable noise threshold (default `-50 dB` / `-60 dB`) and minimum duration (default `1.0 s` / `2.0 s`), running directly over decoded PCM RMS frames in Rust (or `silencedetect` filter fallback).
   - Supports two output segment modes: **Bounding** (mark silent spans for discard/invert) or **Midpoint Split** (split speech/podcast clips cleanly at silence midpoints).
4. **Scene Change Detection**:
   - Configurable threshold (default `0.3`), streaming cut candidates live into the segment list with progress reporting and cancellation.

---

## 8. Project Session Model, Undo/Redo, Filename Templates & CLI

### 8.1 Session & Undo/Redo (`bladecut-core`)
- Immutable-friendly Command Pattern (`EditCommand`: `AddSegment`, `RemoveSegment`, `UpdateSegmentBounds`, `SplitSegment`, `MergeAdjacentSegments`, `RenameSegment`, `ToggleStream`, `SetStreamMetadata`, `SetRotation`, `SetCutMode`, `ReorderSegments`).
- Unlimited undo/redo history stack with coalescing for continuous timeline drags (one undo entry per drag gesture, not 60 per second).
- Human-readable `.bladecut.json` project file (versioned schema `schema_version: 1`, relative/absolute media references, segments, markers, stream overrides, rotation, export preferences).

### 8.2 Filename Templating & Path Safety
- Variables: `{FILENAME}`, `{EXT}`, `{SEG_NUM}`, `{SEG_LABEL}`, `{SEG_SUFFIX}`, `{CUT_FROM}`, `{CUT_TO}`, `{CUT_DURATION}`, `{EXPORT_COUNT}`.
- Filename-safe timecodes use `.` (`HH.MM.SS.mmm`), never `:`.
- Sanitize user labels against OS-forbidden characters (`<>:"|?*`, control chars `0x00..0x1F`, Windows trailing spaces/dots).
- Reject empty names, duplicate output paths within an export batch, and `out_path == in_path`.
- Apply UTF-8/UTF-16 unit-safe middle truncation (`head + "…" + tail + ext`, max 250 units) preserving extension and trailing segment/timecode discriminators.
- Retry `rename`/`unlink` with bounded exponential backoff on transient OS file locks (`EBUSY`/`EPERM`).

### 8.3 Headless CLI Contract (`bladecut-cli`)
Every core media operation is first-class testable without GUI:
- `bladecut probe <file> [--json] [--keyframes]`
- `bladecut cut <file> --from <sec> --to <sec> -o <out> [--snap before|after|nearest|none] [--streams 0,1] [--rotate 90] [--verify]`
- `bladecut smart-cut <file> --from <sec> --to <sec> -o <out> [--verify]`
- `bladecut merge <file1> <file2>... -o <out> [--chapters] [--verify]`
- `bladecut tracks <file> --extract <indices|all> -d <out_dir>`
- `bladecut detect <file> --silence|--scenes [--threshold ...] [--min-duration ...] [--json]`
