# OPENFLOW Rust — Resume Guide

Continue from here later. Everything is scaffolded; toolchain setup was paused mid-download.

## Current State

### ✅ Done
- OPENFLOW APK extracted to `D:\Opencode\openflow-extracted` (87 MB)
- Revealed: Jetpack Compose UI, TFLite ML models (depth/MiDaS, roto/MagicTouch), no GLSL in assets
- Full Rust workspace scaffolded at `D:\Opencode\openflow-rust`:
  - `crates/openflow-core` (types, timeline, keyframe animation, project I/O)
  - `crates/openflow-gpu` (wgpu renderer + 3 WGSL shaders: color/blur/chromatic)
  - `crates/openflow-ml` (depth + roto inference stubs)
  - `crates/openflow-media` (FFmpeg decode/encode stubs)
  - `src-tauri` (Tauri 2.0 backend with commands)
  - `src/` (React + Vite frontend skeleton, AE-like layout)
  - `scripts/convert_models.py` (TFLite → ONNX converter)
  - `models/` (target dir for converted ONNX models)

### ⏳ Paused (was mid-download)
- **Rust stable toolchain** — winget installed rustup, but the stable toolchain download was interrupted (Exit code 1, "downloading 6 components"). Needs re-run.
- **Python 3.12** — winget upgrade was interrupted likewise.

## Resume Steps (in order)

### 1. Finish Rust toolchain
```cmd
C:\Users\ASUS\.cargo\bin\rustup.exe toolchain install stable
C:\Users\ASUS\.cargo\bin\rustup.exe default stable
C:\Users\ASUS\.cargo\bin\rustc.exe --version
```
Note: PATH may not include `C:\Users\ASUS\.cargo\bin` in existing shells — open a NEW cmd, or use full paths as above.

### 2. Finish Python 3.12 (for model conversion)
```cmd
winget install Python.Python.3.12
python --version
```
Or install manually from https://www.python.org/downloads/

### 3. Convert OPENFLOW ML models (TFLite → ONNX)
```cmd
cd D:\Opencode\openflow-rust
pip install tensorflow onnx tf2onnx
python scripts/convert_models.py
```

### 4. Install frontend deps
```cmd
cd D:\Opencode\openflow-rust
npm install
```

### 5. Build / run
```cmd
npm run tauri dev     # development
npm run tauri build   # release installer
```

## Architecture Decision (confirmed)
- **Replaced Electron with Tauri 2.0** (Rust backend + Web frontend) → ~10-20 MB binary vs ~150 MB
- GPU effects via **wgpu/WGSL compute shaders** (where GLSL shaders would be)
- ML effects via **ONNX models** converted from OPENFLOW's own TFLite files (depth/MiDaS + roto/MagicTouch)
- GUI: AE-style multi-panel layout (Project / Layers / Viewer / Properties / Timeline)
- UI to be visually inspired by OPENFLOW/After Effects but original assets (no copied artwork)

## Note on IP
- Do NOT copy OPENFLOW's exact layout XMLs, drawables, icons, fonts, or shader source verbatim.
- Behavior/feature-level inspiration and original implementation is fine.
- The extracted APK is at `D:\Opencode\openflow-extracted` for reference.
