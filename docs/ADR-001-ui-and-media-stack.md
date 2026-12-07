# ADR-001: Desktop UI Stack, Media Core & Universal Wayland Preview Architecture

> **Status:** Proposed (Phase 1 — Ready for Spike Validation)  
> **Date:** 2026-12-07  
> **Decision Owners:** BladeCut Architecture Team  
> **Target Platforms:** Linux (Wayland/Hyprland + X11), Windows 11, macOS (Apple Silicon & Intel)

---

## 1. Context & Host Telemetry (Verified on Target Machine)

BladeCut replaces the Electron-based LosslessCut workflow (official release `v3.70.2`: **221.4 MB AppImage**, **~350–500 MB RAM**, sluggish MSE proxy preview) with a native Rust studio-grade editor targeting:
- **RAM:** `<70 MB` idle RSS, `<180 MB` active playback (vs ~500 MB Electron).
- **Binary / Installer Size:** `~6–15 MB` native app binary (vs `221 MB` Electron AppImage).
- **UI Craft:** DaVinci Resolve / Linear / Raycast precision — crisp typography (`Inter` + `JetBrains Mono tabular-nums`), accessible keyboard-first NLE workflow, zero "AI slop".
- **Timeline Performance:** 60–120 fps zoomed canvas scrubbing with waveforms, filmstrip thumbnails, and exact keyframe markers.
- **Universal Preview:** Instant playback and frame-accurate stepping for **any** container/codec FFmpeg decodes (MKV, HEVC 10-bit, ProRes, AV1, AC3, DTS, VFR) without browser `<video>` codec failures or multi-GB offline transcode proxies.

### Audited Local Environment (Arch / Omarchy Linux)
- **OS / Display:** Linux `7.3.6-11-omarchy`, Wayland (`WAYLAND_DISPLAY=wayland-1`), Hyprland.
- **CPU / GPU / RAM:** AMD Ryzen 5 5600G (12 threads), **NVIDIA GeForce RTX 3060 12 GB** (driver `620.73.04`), 15 GiB RAM.
- **Rust Toolchain:** `rustc 1.100.1`, `cargo 1.100.1`, `rustup 1.29.3`.
- **System FFmpeg:** **FFmpeg `n9.1`** (`libavformat 63.16.100`, `libavcodec 63.24.100`, `libavutil 61.19.100`, `libswscale 10.5.100`, `libswresample 7.6.100`) with `cuda`, `vaapi`, `vulkan`, `h264_nvenc`, `hevc_nvenc`, `av1_nvenc`, `libx264`, `libx265`, `libsvtav1`.
- **Native GUI/Audio Libs (All Present):** `webkit2gtk-4.1 2.54.3`, `gtk+-3.0 3.24.52`, `wayland-client 1.26.0`, `vulkan 1.4.363`, `libsoup-3.0 3.8.1`, `librsvg-2.0 2.63.4`, `ayatana-appindicator3-0.1 0.6.1`, `libpipewire-0.3 1.6.12`, `alsa 1.2.16.1`.

---

## 2. Decision 1 — Desktop UI Framework

### Options Evaluated

| Criterion | **Option A: Tauri 2 (React 19 + TS + Canvas 2D + WebGL2 + Rust)** | **Option B: GPUI (`zed-industries/gpui`)** | **Option C: Iced (`0.14`/`0.15`)** | **Option D: egui (`0.31`/`0.32` + `eframe`/`wgpu`)** |
| :--- | :--- | :--- | :--- | :--- |
| **Visual & Typographic Craft** | **Best-in-class** (CSS Grid/Subgrid, OpenType `tabular-nums`, fractional DPI, hairline borders, micro-motion polish) | Excellent GPU flex layout (`gpui-component`), 120fps native | Good (`cosmic-text`), requires heavy custom widget styling for studio polish | Dev-tool aesthetic; achieving Linear/Resolve finish is slow & fragile |
| **Ecosystem Stability (2026)** | **Production-stable v2** | Pre-1.0 crate churn & community fork fragmentation | Production-stable (COSMIC) | Mature immediate-mode |
| **Accessibility & Primitives** | Native ARIA, Radix/shadcn dialogs, drawers, `Cmd+K` palette, focus traps | Partial a11y; custom widgets need manual accessibility tree | AccessKit; custom timeline/drawers require manual wiring | AccessKit; immediate-mode keyboard nav less ergonomic |
| **Design Craft & QA Tooling** | **100% compatible** (`DESIGN.md`, `dembrandt`, `shadcn`, Chrome DevTools, `a11y-debugging`, visual drift checks) | Incompatible (no DOM/CSS/DevTools) | Incompatible | Incompatible |
| **Idle / Active RAM** | **~35–70 MB idle** / ~110–170 MB active (uses OS WebView; ~7–10× less than Electron) | ~20–40 MB idle / ~85–130 MB active | ~15–30 MB idle / ~70–120 MB active | ~12–25 MB idle / ~65–110 MB active |
| **Cold Start** | **~200–450 ms** (vs 1.5–4.0 s Electron) | ~60–150 ms | ~80–200 ms | ~60–180 ms |
| **Timeline 60–120fps** | **Skia-accelerated Canvas 2D** in WebKitGTK 2.54 + GPU WebGL2 viewport; heavy work offloaded to Rust | Native Metal/Vulkan/DX12 GPU | `wgpu` canvas | `wgpu` painter |
| **Cross-Platform Packaging** | **Turnkey `tauri-bundler`**: `.AppImage`, `.deb`, `.msi`, `.dmg`, signing, icons | Manual per-OS bundling | Manual (`cargo-packager`) | Manual |

### Decision: **Tauri 2 (React 19 + TypeScript + Skia Canvas 2D Timeline + WebGL2 Video Viewport) backed by a 100% Native Rust Core**

**Justification:**
1. **Meets every quantitative target** (`<70 MB` idle RAM, `<500 ms` startup, `~8–15 MB` native app bundle, 60–120 fps canvas timeline) while delivering an order-of-magnitude leap in visual finish, typography, and keyboard/ARIA accessibility over immediate-mode or pre-1.0 Rust UI toolkits.
2. **Unlocks the entire Studio Design Craft pipeline** (`DESIGN.md` tokens, `shadcn`/Radix accessible drawers/dialogs/command palette, `emil-design-eng` motion craft, `dembrandt` WCAG AA contrast + drift checks, Chrome DevTools performance/a11y inspection, plus native Hyprland visual verification).
3. **Zero media lock-in to the WebView**: WebView is strictly a thin presentation shell. All demuxing, keyframe indexing, decoding, audio playback, waveform pyramids, thumbnails, cutting, merging, and Smart Cut live inside standalone Rust crates (`bladecut-core`, `bladecut-media`, `bladecut-cli`). If a future `GPUI` frontend is ever desired, it attaches to the exact same Rust core with zero media rewrite.

### Critical Linux / Wayland / NVIDIA / WebKitGTK `2.54.3` Safeguards
- **Do NOT set `WEBKIT_DISABLE_DMABUF_RENDERER=1`:** WebKitGTK 2.52–2.54 has a known null-pointer `SIGSEGV` regression when DMA-BUF is disabled via that legacy variable.
- **Startup Guard in `apps/desktop/src-tauri/src/main.rs` (prior to GTK/WebKit init, overridable by user env):**
  - When `WAYLAND_DISPLAY` is set and an NVIDIA GPU is detected (`/proc/driver/nvidia/version`), default `__NV_DISABLE_EXPLICIT_SYNC=1` if unset (prevents Wayland Protocol `Error 71` disconnects on NVIDIA while retaining hardware Skia/WebGL2 acceleration).
  - Support `--safe-gpu` / safe fallback using `WEBKIT_DMABUF_RENDERER_FORCE_SHM=1` (safe in WebKitGTK 2.54).
- **No WebGPU dependency:** WebKitGTK on Linux supports **WebGL2** (`GraphicsContextGL`) and Skia-accelerated **Canvas 2D**, but does **not** expose WebGPU. Our video viewport uses **WebGL2** with an automatic Canvas 2D RGBA fallback.

---

## 3. Decision 2 — Media Core & FFmpeg 9.1 Integration Strategy

### FFmpeg 9.1 ABI Reality
Arch/Omarchy ships **FFmpeg `n9.1`** (`libavformat 63`, `libavcodec 63`, `libavutil 61`, `libswscale 10`, `libswresample 7`).
- `rsmpeg` and `rusty_ffmpeg` currently top out at FFmpeg 8 and fail to compile on `libavcodec 63`.
- **`ffmpeg-next 9.1.0` + `ffmpeg-sys-next 9.1.1`** natively target FFmpeg 9.1 (as well as 4–8 across CI/macOS/Windows) and expose `libavformat`, `libavcodec`, `libswscale`, and `libswresample` directly to Rust. (`ffmpeg-the-third 6.0+ffmpeg-9.0` serves as verified fallback if needed.)

### Decision: **Hybrid Media Architecture (Native Rust FFI Core + Deterministic FFmpeg Export Engine)**

1. **In-Process Native FFI (`ffmpeg-next 9.1` + minimal isolated `unsafe` `hwaccel` FFI via `ffmpeg-sys-next 9.1`)** handles all latency-sensitive interactive paths:
   - Instant packet-level probe & full-file keyframe indexing (including Open-GOP IDR vs CRA NAL inspection) with zero process spawn.
   - Universal hardware-first preview decoding (`CUDA/NVDEC` → `VAAPI` → `VideoToolbox` → `D3D11VA` → multi-threaded SW fallback) + viewport scaling via `libswscale 10`.
   - Streaming PCM audio decode + `libswresample` resampling for native playback and progressive multi-resolution waveform pyramids.
   - LRU filmstrip thumbnail decoding.
   - Direct Rust silence/scene analysis.
2. **Deterministic FFmpeg Export Orchestrator (`bladecut-media::export`)** handles export writes (Lossless Cut, Smart Cut, Merge/Concat, Track Extraction, Chapter Injection):
   - Uses FFmpeg's battle-tested muxers (`movenc`, `matroskaenc`, `mpegts`, `flac`, `concat`), bitstream filters (`h264_mp4toannexb`, `hevc_metadata`), and subtitle transcoders without re-implementing 15 years of container edge cases in raw C FFI.
   - Supports **transparent command preview** (users can inspect the exact reproducible command in the Export Dialog), real-time stderr progress parsing, atomic sibling temp-file commits, cancellation via process kill, and automatic post-export `ffprobe` invariant validation.
   - Designed behind an `ExportBackend` trait so fast in-process `libavformat` packet-copy can be added cleanly for simple cuts without altering any caller.

### MIT / Apache-2.0 License Compliance vs. FFmpeg LGPL/GPL
- BladeCut's own source code is strictly `MIT OR Apache-2.0`.
- **Linux distro builds** dynamically link the user's system `libav*` and invoke system `ffmpeg`.
- **Portable releases (`.AppImage`, `.msi`, `.dmg`)** bundle strictly **LGPL v2.1** FFmpeg shared libraries (`.so`/`.dll`/`.dylib`, compiled *without* `--enable-gpl` / `--enable-nonfree`, using hardware encoders NVENC/VAAPI/VideoToolbox/D3D11 + permissive software codecs `openh264`, `libsvtav1`, `libvpx`, `libopus`, `aac`, `prores`) as swappable dynamic dependencies, accompanied by LGPL attribution and build flags. Users with a GPL system `ffmpeg` (`libx264`/`libx265`) can optionally point BladeCut to it for Smart Cut software encoding.

---

## 4. Decision 3 — Universal Preview & Scrubbing on Wayland (MKV / HEVC 10-bit / ProRes / AC3 / DTS)

### Why Browser `<video>` / MSE Fails
HTML5 `<video>` inside WebKitGTK relies on host GStreamer plugins, fails silently or errors on ProRes, AC3, DTS, MKV multi-audio, and 10-bit HEVC, and cannot do zero-latency backward/forward frame stepping without re-encoding all-intra H.264 proxies (the core CPU/UX flaw of LosslessCut's `compatPlayer`).

### Chosen Architecture: **Native Rust Decoder + `cpal 0.18` Audio Master Clock + WebGL2 YUV Viewport**

```text
┌─────────────────────────────────────────────────────────────────────────┐
│ Tauri 2 WebView (React 19 + TS)                                         │
│  • Timeline Canvas 2D (60-120fps): filmstrip, waveform mipmap, KFs      │
│  • Viewport WebGL2 <canvas>: R8 (Y) + RG8 (UV) NV12 / 3x R8 YUV420P     │
│    Fragment shader: BT.601/709/2020 -> sRGB + HDR tone-map + rotation   │
│  • requestAnimationFrame() pulls next ready frame via binary IPC        │
└─────────────────────────────▲─────────────────────────────┬─────────────┘
                              │ Raw ArrayBuffer (32B hdr    │ Play/Pause/
                              │ + Y/UV planes; 204 if same) │ Seek/Step
┌─────────────────────────────┴─────────────────────────────▼─────────────┐
│ Rust Native Playback Engine (bladecut-media::player)                    │
│  • Demux + HW-first Video Decoder (NVDEC/VAAPI/VT/D3D11 -> SW)          │
│    -> libswscale 10 viewport clamp (NV12/YUV420P) -> 16-frame ring buf  │
│  • Audio Decoder + libswresample (f32 48kHz) -> lock-free ringbuf       │
│  • cpal 0.18 (PipeWire > PulseAudio > ALSA / CoreAudio / WASAPI)        │
│    -> Atomic sample counter = Audio Master Clock driving video PTS      │
└─────────────────────────────────────────────────────────────────────────┘
```

### Performance & Memory Budget
- **Bandwidth (Viewport-Clamped NV12 / YUV420P):**
  - 720p (`1280×720`): **1.38 MB/frame** → **82.9 MB/s @ 60fps** (2.67× smaller than RGBA8888's 3.69 MB/frame).
  - 1080p (`1920×1080`): **3.11 MB/frame** → **186.6 MB/s @ 60fps**.
- **Ring Buffer Memory:** 16 decoded preview frames at 720p NV12 = **~22 MB RAM** (evicted immediately on file close).
- **Backpressure & Zero Queue Buildup:** `requestAnimationFrame` pulls the latest frame matching `audio_clock_pts` via a single-hop binary command (`tauri::ipc::Response` / async custom URI scheme returning raw `ArrayBuffer` with a 32-byte header `[seq, pts_us, w, h, y_stride, uv_stride, pix_fmt, color_matrix, rotation_deg]`). If `seq == last_rendered_seq`, Rust returns a 0-byte sentinel immediately.
- **Instant Frame-Stepping (`←` / `→`):**
  - Forward step (`→`): O(1) pop from decoded GOP ring buffer (`<1 ms`).
  - Backward step (`←`) / Scrub seek: O(1) hit inside cached GOP buffer; on cache miss, seek to preceding keyframe + fast HW/SW preroll to exact target PTS (`~5–30 ms`), cancelling superseded scrub requests immediately so fast mouse dragging stays silky smooth.
- **Rotation & HDR Tone-Mapping:** Handled in the WebGL2 fragment shader at ~0.1 ms GPU cost (zero CPU matrix conversion, zero double-rotation bugs).

---

## 5. Mandatory Proof-of-Concept Spike (Gate Before Full App Build)

Before scaffolding all panels and features in Phase 2/3, Milestone **M0 (Spike)** must empirically prove on this exact machine (Wayland + Hyprland + RTX 3060 + WebKitGTK `2.54.3` + FFmpeg `n9.1`):
1. `ffmpeg-next 9.1` compiles cleanly against system `libavformat 63` / `libavcodec 63` and probes + indexes keyframes of a synthetic **HEVC + B-frames + multi-audio + SRT + chapters MKV** (`bframes_hevc_multi.mkv`).
2. Hardware-first decode (NVDEC/SW fallback) + `libswscale 10` NV12/YUV420P frame fetch + `cpal` PipeWire audio playback runs inside a minimal Tauri 2 window on Wayland/Hyprland with `__NV_DISABLE_EXPLICIT_SYNC=1` (no `Error 71`, no WebKitGTK crash, smooth WebGL2 `<canvas>` rendering and frame-stepping).
3. Executing a lossless cut on `bframes_hevc_multi.mkv` produces a valid MKV verified by `ffprobe` (matching codec, `DTS >= 0`, preserved audio/subtitles, Matroska B-frame compensation active).

**Exit Criteria for M0 Spike:** All 3 checks pass with measured idle RSS `<80 MB` and 60fps preview frame upload `<3 ms/frame`. If WebKitGTK binary IPC shows unexpected overhead at 1080p60, swap `FrameTransport` to localhost binary WebSocket (interface designed to be swappable from day one).
