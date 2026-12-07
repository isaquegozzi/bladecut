<div align="center">
  <img src="apps/desktop/src-tauri/icons/128x128@2x.png" alt="BladeCut icon" width="84" height="84" />
  <h1>BladeCut</h1>
  <p>
    <strong>Native, studio-grade lossless video/audio cutter, merger, track extractor, and Smart Cut workstation built in Rust.</strong>
  </p>
  <p>
    <a href="https://github.com/isaquegozzi/bladecut/actions/workflows/ci.yml">
      <img src="https://github.com/isaquegozzi/bladecut/actions/workflows/ci.yml/badge.svg" alt="CI" />
    </a>
    <img src="https://img.shields.io/badge/Rust-2024-F59E0B?style=flat&logo=rust&logoColor=white" alt="Rust" />
    <img src="https://img.shields.io/badge/Tauri-2.x-24C8DB?style=flat&logo=tauri&logoColor=white" alt="Tauri 2" />
    <img src="https://img.shields.io/badge/FFmpeg-libav%20in--process-007808?style=flat&logo=ffmpeg&logoColor=white" alt="FFmpeg" />
    <img src="https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-8B929E?style=flat" alt="MIT / Apache-2.0" />
  </p>
  <p>
    <em>Zero Electron · 13.96 MB native binary · 370 ms cold start · WebGL2 YUV420P preview · Surgical Smart Cut</em>
  </p>
</div>

<p align="center">
  <img src="docs/assets/bladecut-demo.gif" alt="BladeCut live 60fps capture: HEVC B-frames playback, magnetic keyframe split, multi-track inspector, and 564 ms verified lossless export" width="100%" />
</p>

<p align="center">
  <sub>
    Real native Linux capture (1440×900): HEVC B-frames playback via WebGL2 YUV420P → magnetic keyframe split (<code>Shift+→</code> / <code>S</code>) → multi-track inspector → 3 lossless MKV segments exported &amp; DTS-verified in <strong>564 ms</strong>.<br />
    Prefer MP4? <a href="media/launch-video/out/bladecut-readme-preview.mp4">Download the 14 s H.264 preview (360 KB)</a> or render the full 60 fps launch films from <a href="media/launch-video/"><code>media/launch-video/</code></a>.
  </sub>
</p>

> [!NOTE]
> **Clean-Room Open Source (`MIT OR Apache-2.0`)**: Written from scratch in Rust with zero GPL code copied from any existing editor. Dynamically links to system FFmpeg libraries (LGPL-compatible runtime boundary).

---

## Real Hardware Benchmarks (`BladeCut v0.1.0` vs `LosslessCut Electron v3.70.2`)

<p align="center">
  <img src="docs/assets/benchmark-comparison.png" alt="BladeCut Rust vs LosslessCut Electron v3.70.2 real benchmark comparison" width="100%" />
</p>

Measured on real Linux hardware (`AMD Ryzen 5 5600G`, `NVIDIA GeForce RTX 3060`, `Arch/Omarchy Linux`, `Wayland / Hyprland`) via the reproducible harness in [`benchmarks/run.sh`](benchmarks/run.sh) (3-trial medians per GUI scenario with isolated `XDG_CONFIG_HOME`, 5-run medians on `tmpfs` for engine operations). Raw telemetry lives in [`benchmarks/results.json`](benchmarks/results.json).

| Metric | LosslessCut `v3.70.2` (Electron) | BladeCut `v0.1.0` (Rust + Tauri 2) | Delta |
| :--- | ---: | ---: | :--- |
| **Distribution / Binary Size** | `211.1 MB` AppImage (`597.9 MB` unpacked) | **`13.96 MB`** desktop (`2.21 MB` CLI) | **`-93.4%`** vs AppImage (**`-97.7%`** / `42.8×` smaller vs unpacked) |
| **Cold Start to Mapped Window** | `2,241.0 ms` | **`369.7 ms`** | **`6.06×` faster** |
| **Active CPU (HEVC B-frames MKV)** | `68.13%` *(Chromium HTML5 transcode)* | **`1.61%`** *(native `libavcodec` + WebGL2)* | **`42.3×` less CPU** |
| **Idle CPU** | `0.52%` | **`0.0%`** | Zero idle polling |
| **Idle Memory (Full Process Tree)** | `826.6 MB` RSS / `434.4 MB` PSS | **`632.9 MB`** RSS / **`348.3 MB`** PSS | **`-23.4%`** RSS / **`-19.8%`** PSS |
| **Active Memory (HEVC MKV Open)** | `850.2 MB` RSS / `460.4 MB` PSS | **`721.5 MB`** RSS / **`432.8 MB`** PSS | **`-15.1%`** RSS / **`-6.0%`** PSS |
| **OS Processes Spawned** | `7` | **`3`** | **`-57%`** processes |
| **Probe + Full Keyframe Index** | `52.8 ms` *(ffprobe stream probe only)* | **`58.0 ms`** *(probe + IDR/Open-GOP index)* | In-process `libavformat` |
| **Smart Cut (Non-KF GOP + Verify)** | Experimental / external | **`471.3 ms`** *(surgical GOP splice + verify)* | Frame-exact + zero audio pop |

*(Note: On proprietary NVIDIA Linux drivers, WebKitGTK 2.54 maps shared EGL/GLX driver pages into process RSS; both RSS and Linux `smaps_rollup` PSS are reported transparently above.)*

---

## Studio Interface

<table>
  <tr>
    <td width="50%" valign="top">
      <img src="docs/assets/hero-studio.png" alt="BladeCut main studio viewport, filmstrip thumbnails, waveform, and amber keyframe rail" width="100%" />
      <p align="center"><sub><strong>Universal Preview &amp; Keyframe Rail</strong> — In-process HEVC B-frames decoding via WebGL2 YUV420P, 12-tile LRU filmstrip, normalized PCM peak/RMS waveform, and Closed IDR / Open-GOP CRA keyframe markers.</sub></p>
    </td>
    <td width="50%" valign="top">
      <img src="docs/assets/inspector-drawer.png" alt="BladeCut multi-segment timeline and retractable inspector drawer" width="100%" />
      <p align="center"><sub><strong>Segments, Auto-Detect &amp; Track Matrix</strong> — Retractable right-hand inspector with cut list, one-click silence &amp; scene-change detection, and per-stream toggle/metadata controls (HEVC, AAC, Opus, SRT).</sub></p>
    </td>
  </tr>
  <tr>
    <td colspan="2" align="center">
      <img src="docs/assets/export-verified.png" alt="BladeCut export modal showing Lossless Stream Copy, Smart Cut Hybrid, and 564 ms DTS-verified export" width="76%" />
      <p align="center"><sub><strong>Transparent Verified Export</strong> — Choose Lossless Stream Copy or Hybrid Smart Cut, preview exact destination filenames &amp; FFmpeg command, and automatically verify monotonic DTS &amp; stream counts post-export.</sub></p>
    </td>
  </tr>
</table>

---

## Capabilities

- **Zero-Reencode Lossless Cut**: Instant packet-level stream copy with `avoid_negative_ts make_zero`, Matroska B-frame DTS compensation, Display Matrix rotation preservation, chapter/attachment retention, and atomic sibling temp-file replacement (`rename` with exponential retry).
- **Surgical Smart Cut**: Cuts cleanly on any arbitrary non-keyframe by re-encoding **only** the short video head GOP up to the next closed IDR keyframe (preserving codec, profile, pixel format, color primaries/transfer/matrix, and `-noautorotate` Display Matrix) while stream-copying the remaining video body and **keeping audio/subtitles completely continuous** to prevent AAC/Opus priming pops.
- **Universal Native Preview**: Decodes MKV, HEVC 10-bit, ProRes, AC3, FLAC, Opus, VFR screen captures, and rotated MOV files directly in Rust via `libavcodec` + PipeWire/ALSA/CoreAudio/WASAPI (`cpal`) and uploads tightly packed YUV420P planes straight to a WebGL2 shader with hardware-accurate BT.601/BT.709/BT.2020 color conversion and instant GPU rotation.
- **Keyframe Rail & Magnetic Snapping**: Dedicated amber `KF` timeline rail distinguishing Closed-GOP IDR keyframes from Open-GOP CRA/BLA random-access points, with 9 px magnetic snapping and automatic density gating on all-intra ProRes/MJPEG footage.
- **Lossless Merge & Track Extraction**: Pre-flight codec/resolution/timebase compatibility checker before concat, per-stream enable/disable/rename matrix, automatic chapter markers at file boundaries, and single-click lossless track extraction.
- **Automated Silence & Scene Detection**: Native Rust PCM RMS silence detection (`Bounding` or `MidpointSplit` modes for one-click podcast/lecture pause removal) and scene-cut detection.
- **Unlimited Undo/Redo & Project Persistence**: Command-pattern edit history with continuous drag gesture coalescing and `.bladecut.json` session files.
- **Headless CLI (`bladecut`)**: Scriptable 2.2 MB binary exposing `probe`, `cut`, `smart-cut`, `merge`, `tracks`, and `detect` with machine-readable `--json` output and post-export invariant verification.

---

## Architecture

```text
bladecut/
├── crates/
│   ├── bladecut-core/     # Pure domain model, rational NTSC math, keyframe snapping,
│   │                      # invert-mode solver, Undo/Redo session, filename templates
│   ├── bladecut-media/    # In-process FFmpeg 9.1 (libavformat/codec/swscale/swresample),
│   │                      # Lossless/Smart Cut/Merge/Extract engine, waveform pyramid,
│   │                      # filmstrip LRU cache, silence/scene detectors, NativePlayer
│   └── bladecut-cli/      # Standalone 2.2 MB headless CLI (`bladecut`)
├── apps/
│   └── desktop/           # Tauri 2 native shell + React 19 / TypeScript Studio UI
│                          # (WebGL2 YUV420P monitor + Canvas 2D Skia timeline)
├── tests/fixtures/        # Deterministic synthetic media suite (HEVC B-frames, VFR,
│                          # Display Matrix rotation, silence pauses, truncated MOV)
├── benchmarks/            # Reproducible benchmark harness (`run.sh` -> `results.json`)
├── docs/                  # Clean-room `SPEC.md`, `ADR-001`, and README visual assets
├── DESIGN.md              # Locked studio design tokens & WCAG AA contrast specification
└── media/launch-video/    # Remotion data-driven launch video consuming `results.json`
```

All production Rust crates enforce `#![deny(clippy::unwrap_used, clippy::expect_used)]` and compile cleanly with `cargo clippy --all-targets -- -D warnings`.

---

## NLE Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Space` | Play / Pause |
| `J` / `K` / `L` | Shuttle Reverse (`-1×..-4×`) / Stop / Forward (`1×..4×`) |
| `←` / `→` | Step `-1` / `+1` exact decoded frame |
| `Shift+←` / `Shift+→` | Jump to Previous / Next Keyframe |
| `I` / `O` | Mark In / Mark Out on active segment |
| `S` | Split segment at playhead |
| `Delete` / `Backspace` | Remove active segment |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / Redo |
| `Ctrl+O` | Open media file |
| `Ctrl+K` | Command Palette (instant 0 ms open) |
| `Ctrl+E` | Open Export Dialog |
| `Wheel` / `Ctrl+Wheel` | Scroll / Cursor-anchored Timeline Zoom (`1×`–`64×`) |

---

## Headless CLI Usage

```bash
# Inspect streams, Display Matrix rotation, chapters, and keyframe table as JSON
bladecut probe clip.mkv --keyframes --json

# Instant lossless stream-copy cut with post-export verification
bladecut cut clip.mkv --from 4.0 --to 8.0 -o segment.mkv

# Frame-exact Smart Cut on a non-keyframe boundary (re-encodes only the head GOP)
bladecut smart-cut clip.mp4 --from 1.25 --to 5.75 -o exact_cut.mp4

# Lossless concatenation with pre-flight codec/timebase validation & auto chapters
bladecut merge part1.mp4 part2.mp4 -o combined.mp4 --auto-chapters

# Extract all or selected tracks without re-encoding
bladecut tracks clip.mkv --out-dir ./tracks

# Auto-detect silence intervals for podcast/lecture pause removal
bladecut detect silence podcast.mp4 --threshold -48 --min-duration 1.5 --json
```

---

## Building from Source

### Prerequisites
- **Rust** (`>= 1.85`, 2024 edition)
- **FFmpeg development libraries** (`libavformat`, `libavcodec`, `libavutil`, `libswscale`, `libswresample`, `pkg-config`, `clang`) and `ffmpeg` CLI in `PATH`
- **Node.js** (`>= 20`) for building the desktop frontend
- **Linux desktop extras**: `webkit2gtk-4.1`, `gtk3`, `libpipewire` / `alsa-lib`

### Test & Build

```bash
# 1. Generate deterministic synthetic media fixtures
bash tests/fixtures/generate.sh

# 2. Run strict lints and full unit + media invariant test suite
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 3. Build stripped release CLI (`target/release/bladecut`)
cargo build --release --bin bladecut

# 4. Build embedded release desktop app (`target/release/bladecut-desktop`)
cd apps/desktop
npm install
npm run build
cd src-tauri
cargo build --release --features custom-protocol --bin bladecut-desktop
```

### Runtime Flags & Environment Variables (Linux Wayland / GPU)
- `--safe-gpu`: Forces WebKitGTK shared-memory compositor fallback (`WEBKIT_DMABUF_RENDERER_FORCE_SHM=1`) without triggering the WebKitGTK 2.52–2.54 `WEBKIT_DISABLE_DMABUF_RENDERER` crash bug.
- `BLADECUT_HWACCEL=auto|sw|cuda|vaapi`: Controls preview decoder acceleration (`auto` uses bounded multi-threaded CPU decoding for `<=1080p` to keep memory lean and engages NVDEC/CUDA automatically on 4K/UHD streams).

---

## Documentation

- [`docs/SPEC.md`](docs/SPEC.md) — Clean-room behavioral specification covering keyframe snapping, B-frame DTS/PTS compensation, AAC/Opus priming, Smart Cut splicing, and container edge cases.
- [`docs/ADR-001-ui-and-media-stack.md`](docs/ADR-001-ui-and-media-stack.md) — Architectural decision record for Tauri 2 + WebGL2 + Rust/FFmpeg 9.1.
- [`DESIGN.md`](DESIGN.md) — Studio color tokens, typography scale, motion physics, and WCAG AA contrast audit.

## License

Dual-licensed under **MIT** ([`LICENSE-MIT`](LICENSE-MIT)) or **Apache-2.0** at your option.
