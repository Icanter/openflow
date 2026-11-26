# OPENFLOW — Resume Guide

## Repository

**GitHub:** https://github.com/Icanter/openflow (private)
Local clone: `D:\Opencode\openflow`

The repo is the source of truth. Every push to `main` triggers a Windows build
(GitHub Actions) producing MSI + NSIS installers.

## Current State

### ✅ Working
- Rust workspace: `openflow-core`, `openflow-gpu`, `openflow-ml`, `openflow-media`, `src-tauri`
- Tauri 2.0 app builds and produces installers (MSI ~3.6 MB, NSIS ~2.4 MB)
- After Effects–style UI: project panel, viewer canvas, transport bar, timeline,
  effect controls, effects & presets panel
- **Timeline wired to the Rust backend** via Tauri commands:
  - Project: `new_project` (seeds 3 starter layers), `get_project`, `save_project`, `load_project`
  - Layers: `add_layer`, `update_layer`, `delete_layer`
  - Animation: `add_keyframe`, `remove_keyframe`, `evaluate_layer`
  - Effects: `apply_effect`, `toggle_effect`, `remove_effect`
  - Playback: `seek`, `toggle_play`, `set_playing`, `get_timeline`
- UI behavior:
  - Add Layer menu (Video / Image / Text / Shape / Null / Audio)
  - Layer select, hide/show, lock, delete
  - Keyframe diamonds in the properties panel (add at playhead)
  - Editable keyframe rows per property: time, X/Y (or scalar value), easing
    dropdown, and per-property remove
  - Keyframe markers in the timeline (double-click to remove)
  - Drag the timeline ruler (or playhead) to scrub; frame stepping; Space to
    play/pause
  - All 19 easing curves implemented in `openflow-core` (quad, cubic, expo,
    back, elastic, bounce)
  - Effect presets apply/toggle/remove real project effects; each applied
    effect now exposes radius/intensity/amount sliders that persist params
    into the project and drive the software compositor passes
  - Save writes `openflow-project.ofproj` in the working directory

### ✅ Software preview compositor (current)
- `crates/openflow-gpu/src/compositor.rs` renders project state to a real PNG
  frame at any timecode: gradient background, shapes, text placeholders, media
  placeholders (video play glyph / image frame glyph), dashed null/audio bounds
- Layers respect position/scale/rotation/opacity keyframes (via
  `openflow_core::animation::evaluate_keyframe`) and are alpha-composited
- Effect passes: Gaussian blur, chromatic aberration, brightness/contrast,
  color balance, levels, noise, sharpen, pixelate, glow, bloom, distort,
  lens flare (others are safe no-ops)
- Pure-Rust PNG encoder (IHDR/IDAT/IEND + CRC32, flate2 zlib)
- Tauri command `render_frame_command(time_seconds, max_width)` returns a
  `data:image/png` URL; the viewer requests 960 px-wide previews with a
  40 ms trailing throttle and stale-response dropping, cached per frame
- Type-checked locally via a linker-free scratch harness (no MSVC on the dev
  machine); real build validated by CI

### ✅ Media import & video decode
- Tauri dialog plugin opens a native picker from the project panel `+` button
  or the Add Layer menu (`Import Media…`)
- `openflow-media::probe` reports real dimensions for images and real
  duration/resolution/fps for videos by parsing `ffmpeg -i` output
- `decode_image` decodes PNG/JPEG/WebP/BMP/GIF/TIFF to RGBA8 with a 2048 px
  downscale cap and an mtime-aware 32-entry in-memory cache
- `decode_video_frame` extracts a single frame at any timecode through the
  bundled ffmpeg (accurate seek, RGBA pipe), downscales to 640 px, and caches
  40 frames so scrubbing does not re-spawn ffmpeg for the same frame
- Imported media becomes Image/Video layers fitted to the composition; the
  software compositor samples frames bilinearly with rotation support
- ffmpeg is bundled as a Tauri resource (`src-tauri/resources/ffmpeg.exe`);
  CI downloads the LGPL static build. Local dev can set `OPENFLOW_FFMPEG` or
  place the exe at `src-tauri/resources/ffmpeg.exe` (also falls back to `PATH`)

### ⏳ Not yet real
- Video playback is per-frame ffmpeg extraction — fine for scrubbing, slow for
  full-motion playback until the streaming/GPU decoder lands
- MP4 export/encoding is not wired yet (ffmpeg sidecar is ready for it)
- `openflow-ml` ONNX inference is stubbed
- GPU/wgpu renderer is still a scaffold (software path is used for preview)
- Alpha-channel effects are approximations; real footage will need the wgpu path

## Build & Run

```cmd
cd D:\Opencode\openflow
npm install
npm run tauri dev      # development
npm run tauri build    # release installers (target/release/bundle/...)
```

Rust stable toolchain is required (`rustup default stable`).

**ffmpeg:** release builds bundle `src-tauri/resources/ffmpeg.exe`. CI downloads
it automatically; for local builds put a static `ffmpeg.exe` there (or set
`OPENFLOW_FFMPEG`). Without it, videos still import but render placeholders.

## Next Steps (suggested order)

1. **Export/render queue** — compose frames and encode to MP4 via the bundled
   ffmpeg; the sidecar plumbing already exists
2. **GPU preview rendering** — port the proven software passes to wgpu/WGSL for
   real-time playback once footage decode exists
3. **ML effects** — convert TFLite models from the APK to ONNX (`scripts/convert_models.py`),
   run depth/roto inference and feed results into the effect pipeline
4. **Streaming video decoder** — persistent ffmpeg process / ring buffer instead
   of per-frame extraction for smooth playback

## Architecture Decisions

- **Tauri 2.0** instead of Electron (smaller binary, lower RAM)
- GPU effects via **wgpu/WGSL** compute shaders
- ML effects via **ONNX** models converted from the APK's TFLite files
- UI inspired by After Effects/KeyFlow but with original assets

## IP Note

Do NOT copy KeyFlow's exact layout XMLs, drawables, icons, fonts, or shader source
verbatim. Feature-level inspiration with original implementation is fine.
