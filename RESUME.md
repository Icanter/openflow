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
  - Keyframe markers in the timeline (double-click to remove)
  - Playhead scrubbing on the ruler, frame stepping, Space to play/pause
  - Effect presets apply/toggle/remove real project effects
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
- Tauri command `render_frame_command(time_seconds)` returns a `data:image/png`
  URL; frontend shows it in an `<img>` with a 150-frame LRU cache
- Type-checked locally via a linker-free scratch harness (no MSVC on the dev
  machine); real build validated by CI

### ⏳ Not yet real
- Actual video/image pixel decode (media placeholders only)
- `openflow-media` FFmpeg decode/encode is stubbed
- `openflow-ml` ONNX inference is stubbed
- Media import dialog is not implemented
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

## Next Steps (suggested order)

1. **Media import** — add Tauri dialog plugin + `openflow-media` ffmpeg decode to
   load real video/image footage into layers (replace placeholder blocks)
2. **Keyframe editing UX** — clickable playhead drag, editable values, easing selection
3. **Effect parameter UI** — surface radius/intensity/amount controls for the
   software effect passes; persist params through `apply_effect`
4. **GPU preview rendering** — port the proven software passes to wgpu/WGSL for
   real-time playback once footage decode exists
5. **ML effects** — convert TFLite models from the APK to ONNX (`scripts/convert_models.py`),
   run depth/roto inference and feed results into the effect pipeline
6. **Export/render queue** — compose frames and encode via ffmpeg

## Architecture Decisions

- **Tauri 2.0** instead of Electron (smaller binary, lower RAM)
- GPU effects via **wgpu/WGSL** compute shaders
- ML effects via **ONNX** models converted from the APK's TFLite files
- UI inspired by After Effects/KeyFlow but with original assets

## IP Note

Do NOT copy KeyFlow's exact layout XMLs, drawables, icons, fonts, or shader source
verbatim. Feature-level inspiration with original implementation is fine.
