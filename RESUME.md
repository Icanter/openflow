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

### ⏳ Not yet real
- Viewer canvas shows an animated stand-in composite (not actual layer rendering)
- `openflow-gpu` wgpu renderer is still a scaffold
- `openflow-media` FFmpeg decode/encode is stubbed
- `openflow-ml` ONNX inference is stubbed
- Media import dialog is not implemented

## Build & Run

```cmd
cd D:\Opencode\openflow
npm install
npm run tauri dev      # development
npm run tauri build    # release installers (target/release/bundle/...)
```

Rust stable toolchain is required (`rustup default stable`).

## Next Steps (suggested order)

1. **GPU preview rendering** — wire `openflow-gpu` (wgpu surface) into the viewer;
   render seeded layers (background/text/shape) instead of the canvas simulation
2. **Media import** — add Tauri dialog plugin + `openflow-media` ffmpeg decode to
   load real video/image footage into layers
3. **Keyframe editing UX** — clickable playhead drag, editable values, easing selection
4. **ML effects** — convert TFLite models from the APK to ONNX (`scripts/convert_models.py`),
   run depth/roto inference and feed results into wgpu effect pipeline
5. **Export/render queue** — compose frames on the GPU and encode via ffmpeg

## Architecture Decisions

- **Tauri 2.0** instead of Electron (smaller binary, lower RAM)
- GPU effects via **wgpu/WGSL** compute shaders
- ML effects via **ONNX** models converted from the APK's TFLite files
- UI inspired by After Effects/KeyFlow but with original assets

## IP Note

Do NOT copy KeyFlow's exact layout XMLs, drawables, icons, fonts, or shader source
verbatim. Feature-level inspiration with original implementation is fine.
