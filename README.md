# OPENFLOW Rust

Layer-based video editor rebuilt in Rust with Tauri 2.0 (replacing Electron).

## Architecture

```
openflow-rust/
├── crates/
│   ├── openflow-core/     # Timeline, layers, keyframes, project types
│   ├── openflow-gpu/      # wgpu renderer + WGSL compute shaders
│   ├── openflow-ml/       # ONNX inference (depth, roto) via ort/candle
│   └── openflow-media/    # FFmpeg decode/encode
├── src-tauri/            # Tauri backend (Rust)
├── src/                  # Frontend (React + TypeScript + Vite)
├── models/               # Converted ONNX models from OPENFLOW APK
└── scripts/              # Model conversion utilities
```

## Build

```bash
# Install Rust
winget install Rustlang.Rustup

# Install Python (for model conversion)
winget install Python.Python.3.12

# Convert TFLite models to ONNX
pip install tensorflow onnx tf2onnx
python scripts/convert_models.py

# Install frontend deps
npm install

# Run in dev mode
npm run tauri dev

# Build release
npm run tauri build
```

## Key Differences from Electron Version

| Aspect | Electron (old) | Tauri + Rust (new) |
|--------|---------------|-------------------|
| Binary size | ~150 MB | ~10-20 MB |
| RAM usage | ~300-500 MB | ~100-200 MB |
| GPU effects | Canvas 2D | wgpu compute (WGSL) |
| ML effects | None | ONNX (depth, roto) |
| Startup | ~2-3s | ~0.5-1s |