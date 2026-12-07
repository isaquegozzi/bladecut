# BladeCut Design System (`DESIGN.md`)

> **Version:** 1.0 (Locked — Phase 3 Studio Craft Baseline)  
> **Aesthetic Anchor:** Color-neutral Mastering Suite (DaVinci Resolve Precision + Linear Density + Raycast Speed)  
> **Primary Craft Skills:** `interface-design`, `emil-design-eng`, `modern-web-guidance`  
> **Contrast Verification:** Every active text/surface pair mathematically verified WCAG 2.1 AA (`>= 4.5:1`) via `design-craft_dembrandt::check_contrast`.

---

## 1. Domain Exploration & Product Intent

- **Human & Context:** An editor, creator, streamer, or developer who just finished recording a 20 GB MKV/MOV/MP4 and needs to trim dead air, extract clean audio/subtitles, splice segments, or perform a frame-exact Smart Cut in seconds without waiting for a render farm or an Electron runtime.
- **Core Verb:** **Scrub → Mark (`I`/`O`/`S`) → Cut (`Ctrl+E`).**
- **Feel:** Color-neutral mastering bench — calibrated, quiet, surgical, instantaneous. Never warm-beige editorial, never glowing gamer neon, never generic SaaS dashboard.
- **Product Domain Vocabulary:** Playhead, In/Out Razor, GOP Keyframe Tick, Timecode Counter, Filmstrip, Peak Waveform, Stream Matrix, Mastering Monitor, Lossless Copy vs. Smart Cut Head GOP.
- **Color World (Physical Mastering Room):** Calibrated OLED matte obsidian (`#0B0C0E`), anodized aluminum control console (`#121417`), knurled encoder dial (`#1B1E23`), phosphor-amber razor marker (`#F59E0B`), cool reference-selection indicator (`#3B82F6` / `#2563EB`), neutral D65 gray text (`#ECEEF2` / `#8B929E`) that never biases human color perception of the video viewport.
- **Signature Element:** **The Keyframe-Anchored Precision Razor Timeline** — a 60–120fps Skia Canvas 2D track where hairline amber keyframe ticks sit directly below the filmstrip and peak waveform, magnetizing the razor playhead with instant visual lock feedback (`Snap: KF`) and zero-jitter `tabular-nums` timecode readout.
- **Rejected Defaults:**
  1. *Generic SaaS Sidebar + Card Grid* → Rejected. Video monitor dominates ~65–70% of viewport; inspector drawer stays collapsed/retractable on the right (`300px`) only when needed.
  2. *Rainbow/Neon Gradient Buttons & Glows* → Rejected. Strict 60/30/10 monochrome obsidian structure with amber (`#F59E0B`) reserved strictly for cut/keyframe markers and primary export action, and neutral blue (`#3B82F6`/`#2563EB`) strictly for active selection/focus.
  3. *Overcrowded 30-Button Toolbar* → Rejected. Top bar holds only file identity, codec/FPS/hardware pill, Undo/Redo, Inspector toggle, and Export CTA. Advanced parameters live inside clean popovers and the Export Dialog.

---

## 2. Calibrated Semantic Color Tokens (`:root`)

All UI surfaces use a single neutral cool-charcoal hue (`~220°`, minimal chroma) stepping gently in lightness so video color grading is never distorted. **Zero raw hex values in components — bind exclusively to these CSS custom properties.**

```css
:root {
  color-scheme: dark;

  /* ── Mastering Surfaces (whisper-quiet elevation steps) ─────────────── */
  --studio-canvas: #0B0C0E;          /* Deepest monitor backdrop & app shell */
  --studio-panel: #121417;           /* Transport bar, timeline deck, drawer */
  --studio-control: #1B1E23;         /* Elevated buttons, popovers, cards    */
  --studio-control-hover: #23272F;   /* Hover lift on controls               */
  --studio-inset: #08090B;           /* Inputs, search bars, command wells   */

  /* ── Hairline Borders (invisible until needed) ──────────────────────── */
  --studio-border: rgba(255, 255, 255, 0.07);
  --studio-border-strong: rgba(255, 255, 255, 0.13);
  --studio-border-subtle: rgba(255, 255, 255, 0.045);

  /* ── Four-Tier D65 Neutral Typography (WCAG AA/AAA verified) ────────── */
  --ink-primary: #ECEEF2;            /* 16.85:1 on canvas · 15.88:1 on panel */
  --ink-secondary: #8B929E;          /*  6.25:1 on canvas ·  5.89:1 on panel */
  --ink-meta: #7C8492;               /*  4.90:1 on panel (readable metadata) */
  --ink-disabled: #525866;           /* Disabled states & subtle ticks ONLY  */

  /* ── Functional Accents (Strict Restraint) ──────────────────────────── */
  --razor-amber: #F59E0B;            /* Keyframe ticks, cut handles, Export  */
  --razor-amber-hover: #FBBF24;      /* Primary CTA hover                    */
  --razor-amber-soft: rgba(245, 158, 11, 0.14);
  --ink-on-amber: #0B0C0E;           /* 9.11:1 AAA on #F59E0B                */

  --select-blue: #3B82F6;            /* Focus ring, active segment outline   */
  --select-blue-solid: #2563EB;      /* 5.17:1 AA with #FFFFFF for solid UI  */
  --select-blue-soft: rgba(59, 130, 246, 0.16);
  --select-blue-ink: #60A5FA;        /* 7.26:1 AAA text on panel             */

  /* ── Semantic Status (Desaturated for dark studio comfort) ──────────── */
  --status-success: #34D399;         /* 9.60:1 AAA — Verified lossless pass  */
  --status-warning: #F59E0B;         /* 8.59:1 AAA — Sparse KF / Smart Cut   */
  --status-danger: #F87171;          /* 6.67:1 AA  — Destructive / Errors    */
  --status-danger-bg: rgba(239, 68, 68, 0.14);

  /* ── Scrollbar Tokens (Modern Web Guidance compliant) ───────────────── */
  --scrollbar-thumb: rgba(255, 255, 255, 0.18);
  --scrollbar-track: transparent;

  /* ── Typography & Optical Rhythm ────────────────────────────────────── */
  --font-ui: "Inter", -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
  --font-mono: "JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, monospace;

  /* ── Spacing Grid (4px base, workbench-tight density) ───────────────── */
  --space-1: 4px;
  --space-2: 8px;
  --space-3: 12px;
  --space-4: 16px;
  --space-5: 20px;
  --space-6: 24px;

  /* ── Concentric Radii ───────────────────────────────────────────────── */
  --radius-sm: 4px;                  /* Keycaps, inline badges, small ticks  */
  --radius-md: 6px;                  /* Buttons, inputs, segment rows        */
  --radius-lg: 10px;                 /* Popovers, cards, empty dropzone      */
  --radius-xl: 12px;                 /* Native modals / Export Dialog        */

  /* ── Motion Curves (emil-design-eng: ease-out, never ease-in) ───────── */
  --ease-out: cubic-bezier(0.23, 1, 0.32, 1);
  --ease-in-out: cubic-bezier(0.77, 0, 0.175, 1);
  --ease-drawer: cubic-bezier(0.32, 0.72, 0, 1);
  --dur-press: 120ms;
  --dur-popover: 160ms;
  --dur-drawer: 220ms;
}
```

---

## 3. Typography & Tabular Precision

- **UI Sans (`Inter`):** `-webkit-font-smoothing: antialiased; text-rendering: optimizeLegibility;`.
  - Window/File Title: `13px` / `500` / `--ink-primary` / `-0.01em` tracking.
  - Section / Panel Heading: `11px` / `600` / `--ink-meta` / `+0.04em` tracking (calm, never shouting).
  - Body & Controls: `13px` / `500` / `--ink-primary`.
  - Supporting Meta / Codec Specs: `12px` / `400` / `--ink-secondary`.
- **Precision Mono (`JetBrains Mono`):** **Mandatory `font-variant-numeric: tabular-nums;`** on every live timecode (`00:04:12.480`), segment duration, frame number, FPS, bitrate, estimated size, and keyframe counter so digits never jitter horizontally during 60fps playback.
  - Primary Transport Timecode: `18px` / `600` / `--ink-primary` / `tabular-nums` / `-0.02em`.
  - Secondary Duration & Delta: `12px` / `500` / `--ink-secondary` / `tabular-nums`.

---

## 4. Spatial Architecture & Proportions

1. **Top Studio Header (`44px` height, `--studio-panel`, bottom hairline `--studio-border`):**
   - Left: Minimalist BladeCut razor mark (`18px` SVG, 1.5px stroke) + active filename + inline technical spec pills (`HEVC · 1280×720 · 30fps · CUDA`).
   - Right: Undo / Redo (`Ctrl+Z` / `Ctrl+Shift+Z`), Command Palette trigger (`Ctrl+K`), Inspector Drawer toggle (`Segments & Tracks`), and the single high-contrast primary action **Export** (`--razor-amber` + `--ink-on-amber`).
2. **Primary Monitor Stage (flex-1, ~65–70% vertical space, `--studio-canvas`):**
   - Centered WebGL2 `<canvas>` with subtle `1px solid rgba(255,255,255,0.08)` frame outline (`0` ambient glow) so dark letterboxed frames remain cleanly delimited from the canvas.
   - Empty State (when no file loaded): serene matte dropzone (`max-w: 520px`, hairline dashed border on drag-over), clear "Open Media File" primary button, recent files list, and compact 4-shortcut reference strip (`Space`, `I / O`, `S`, `Ctrl+E`).
3. **Transport & Cut Bar (`48px` height, `--studio-panel`, top/bottom hairline borders):**
   - Left: Primary live `JetBrains Mono` timecode (`00:00:00.000 / 00:12:00.000`) + current frame indicator.
   - Center: Optical-centered transport buttons (`Prev KF`, `Step -1f`, `Play/Pause`, `Step +1f`, `Next KF`) + Mark In (`I`), Mark Out (`O`), Split (`S`), Toggle Mode pill (`Lossless` vs `Smart Cut`).
   - Right: `Snap to Keyframe` magnetic toggle (lights amber hairline when locked), Volume/Mute + Audio Track selector, Timeline Zoom slider + `Fit`.
4. **Precision Timeline Deck (`196px` height, `--studio-panel`):**
   - High-DPI (`devicePixelRatio`) Skia-accelerated `<canvas>` running at 60–120fps:
     - Top ruler (`24px`): adaptive tick marks with `JetBrains Mono` timestamps + chapter markers.
     - Filmstrip + Segment lane (`64px`): cached thumbnails dimmed outside kept regions, crisp segment ranges with subtle neutral tint + amber active border + draggable In/Out handles.
     - Audio Peak Waveform lane (`52px`): centered mirrored min/max + brighter inner RMS envelope (`rgba(236, 238, 242, 0.24)` / `rgba(236, 238, 242, 0.48)`).
     - **Keyframe Rail (`18px`)**: signature crisp `1.5px` amber vertical ticks at every exact keyframe (hollow tick for Open-GOP CRA, solid amber tick for closed IDR) + magnet snap indicator when playhead locks onto a keyframe.
     - Vertical razor playhead line (`1.5px` `#F59E0B` with crisp top diamond handle, pointer-captured drag).
5. **Retractable Right Inspector Drawer (`300px` width when open, `--studio-panel`, left hairline border):**
   - Two clean tabs (`Segments` | `Tracks & Tools`) — no bloated multi-level sidebars.
   - `Segments`: list of segments with inline rename, `tabular-nums` In/Out/Duration, keep/discard checkbox, invert-mode toggle, and quick silence/scene auto-detect actions.
   - `Tracks & Tools`: stream matrix (`H.264`, `AAC 48kHz`, `OPUS`, `SRT`), 1-click enable/disable per track, language/disposition badges, lossless rotation (`0° / 90° / 180° / 270°`), and 1-click Extract Tracks.

---

## 5. Interaction, Motion & Accessibility Rules

- **Keyboard-Triggered Actions = `0ms` Animation (`emil-design-eng`):** `Space`, `J/K/L`, `I/O`, `←/→`, `Shift+←/→`, `S`, `Delete`, `Ctrl+K`, `Ctrl+Z` respond instantaneously on the very next frame with zero sluggish fade/slide.
- **Explicit Property Transitions Only:** NEVER write `transition: all`. Only transition `background-color`, `border-color`, `color`, `opacity`, and `transform` (`<= 220ms` with `var(--ease-out)`).
- **Press Feedback:** Pressable buttons scale subtly `transform: scale(0.97)` on `:active` (`120ms var(--ease-out)`), gated on `@media (prefers-reduced-motion: reduce)`.
- **Origin-Aware Popovers & Native `<dialog>` (`modern-web-guidance`):**
  - Modals (Export Dialog, Merge Dialog, Command Palette) use native top-layer `<dialog>` / Radix Dialog with `overscroll-behavior: contain`, `Esc` dismissal, focus return, and `scale(0.97) + opacity: 0` entrance (never `scale(0)`).
  - Tooltips delay on initial hover (`350ms`), then open with `0ms` instant switch across sibling toolbar buttons.
- **Keyboard Focus:** Visible `2px solid var(--select-blue)` with `outline-offset: 2px` strictly on `:focus-visible`. All icon buttons carry explicit `aria-label` + accessible names matching visible labels. Target sizes `>= 28px × 28px` (and `>= 32px` on primary transport controls).
- **Iconography:** Strictly `lucide-react` vector icons at `strokeWidth={1.5}` (`14px`–`16px`). **Zero emojis anywhere in the interface.**

---

## 6. Hard Ban List (Automatic Visual Critic Rejection)

- ❌ Purple/cyan/pink gradients, ambient neon blobs, or colored glow shadows (`box-shadow: 0 0 20px ...`).
- ❌ Glassmorphism / heavy `backdrop-filter: blur(...)` over video content.
- ❌ Emojis used as UI icons or status indicators.
- ❌ Hardcoded Tailwind hex/palette classes (`bg-zinc-900`, `text-gray-400`, `#...`) bypassing `DESIGN.md` semantic tokens.
- ❌ `transition: all` or `ease-in` curves on UI controls.
- ❌ Non-tabular numbers on any live counter or timecode.
- ❌ Dumping 30 settings controls onto the primary canvas.
