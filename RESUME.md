# OPENFLOW — Resume Guide

## Repository

**GitHub:** https://github.com/Icanter/openflow (private)
Local clone: `D:\Opencode\openflow`

The repo is the source of truth. Every push to `main` triggers a Windows build
(GitHub Actions) producing MSI + NSIS installers.

## Current State

### ✅ Working
- Rust workspace: `openflow-core`, `openflow-gpu`, `openflow-ml`, `openflow-media`, `src-tauri`
- Tauri 2.0 app builds and produces installers. ffmpeg is gone: the only bundled
  codec is `libde265.dll` (0.5 MB), which takes the installers well under the
  25 MB target (final numbers in the CI artifact)
- After Effects–style UI: project panel, viewer canvas, transport bar, timeline,
  effect controls, effects & presets panel
- **Project creation modal**: on splash screen, click "New Project" to pick a preset
  (1080p / 4K UHD / Vertical 9:16 / Square 1:1) or custom resolution, select fps
  (24 / 30 / 60 / 120 / 240), set duration — live preview shows dimensions and
  megapixel count; defaults remain 1920×1080 @ 30 fps / 10 s for quick entry via
  keyboard shortcut (coming soon). Backend clamps width ≤ 7680 px, height ≤ 4320,
  fps ≤ 240 (commit `04dbd5a`)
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
  frame at any timecode: gradient background, shapes, real text glyphs,
  decoded image/video footage, dashed null/audio bounds
- Layers respect position/scale/rotation/opacity keyframes (via
  `openflow_core::animation::evaluate_keyframe`) and are alpha-composited
- Imported media is sampled bilinearly (rotation included) from the decoder's
  RGBA buffers; video frames come from the cached 640 px preview path or the
  HQ path for export
- Effect passes: Gaussian blur, chromatic aberration, brightness/contrast,
  color balance, levels, noise, sharpen, pixelate, glow, bloom, distort,
  lens flare (others are safe no-ops)
- Pure-Rust PNG encoder (IHDR/IDAT/IEND + CRC32, flate2 zlib)
- Tauri command `render_frame_command(time_seconds, max_width)` returns a
  `data:image/png` URL; the viewer requests 960 px-wide previews with a
  40 ms trailing throttle, stale-response dropping, and RAF back-pressure
- Type-checked locally via a linker-free scratch harness (no MSVC on the dev
  machine); real build validated by CI (run #37 green, commit `1975929`)

### ✅ Media import & video decode
- Tauri dialog plugin opens a native picker from the project panel `+` button
  or the Add Layer menu (`Import Media…`)
- `openflow-media::probe` reports real dimensions for images and real
  duration/resolution/fps for videos through the native MP4/MOV/MKV demuxers
- `decode_image` decodes PNG/JPEG/WebP/BMP/GIF/TIFF to RGBA8 with a 2048 px
  downscale cap and an mtime-aware 32-entry in-memory cache
- `decode_video_frame` decodes through the Media Foundation SourceReader first
  (one MTA worker, 6-session cache, forward read/seek) and falls back to the
  bundled software HEVC decoder; preview frames are downscaled to 640 px and
  40 frames are cached so scrubbing does not re-decode
- Imported media becomes Image/Video layers fitted to the composition; the
  software compositor samples frames bilinearly with rotation support
- Supported containers are MP4/MOV/MKV with H.264 or HEVC; the picker only
  offers those, and everything is decoded in-process (no external executables)

### ✅ Native media pipeline
- `mf.rs`: Media Foundation SourceReader decodes H.264/HEVC MP4/MOV/MKV on a
  dedicated MTA worker with a 6-session cache, forward read/seek and a 30 s
  timeout; RGB32 output is pinned bottom-up (negative stride)
- `mf_encode.rs` + `encoder.rs`: in-process H.264 export through the MF sink
  writer (High profile, bottom-up BGRA); odd dimensions are cropped to even
  instead of falling back to an external encoder; validated by CI run #35
  (commit `0250565`)
- `isobmff.rs`: focused ISO-BMFF demuxer for MP4/MOV covering H.264
  (`avc1`/`avc3`) and HEVC (`hvc1`/`hev1`) with
  stts/ctts/stss/stsc/stsz/stz2/stco/co64 sample tables, raw avcC/hvcC
  parsing, decode-order sample access and keyframe seeking
- `mkv.rs`: Matroska demuxer (EBML, SimpleBlock/BlockGroup, Xiph/EBML/fixed
  lacing, Cues with a cluster-index fallback) exposing codec private data and
  decode-order frames
- `yuv.rs`: planar YUV→RGBA8 conversion with BT.601/BT.709/BT.2020,
  limited/full range, 8/10/12-bit samples and a box-filter downscale that
  converts directly at preview size
- `de265.rs`: libde265 loaded at runtime from `OPENFLOW_LIBDE265`, the exe
  folder or `resources/libde265.dll`; feeds NAL units with presentation
  timestamps so reordered HEVC frames match the requested time; 4 worker
  threads per decoder
- `native.rs`: software HEVC sessions over `isobmff`/`mkv` with keyframe
  seeking, forward decode, a 3-session cache and a 60 s timeout. Decode order
  is Media Foundation → bundled libde265; metadata probing uses the native
  demuxers directly
- CI builds libde265 v1.1.3 with a static MSVC runtime and bundles
  `resources/libde265.dll` plus the LGPL license text as Tauri resources
- No external media executable is bundled or downloaded any more: the
  installer carries only `libde265.dll` (0.5 MB)

### ✅ Audio playback
- `crates/openflow-media/src/audio.rs`: symphonia decoder (`decode_audio_file`,
  `probe_audio_duration`, `is_audio_path`); returns interleaved `f32` and caps
  each file at 300 s
- `src-tauri/src/audio.rs`: cpal output thread + timeline mixer; commands
  `audio_sync`, `audio_play`, `audio_pause`, `audio_seek`, `audio_position`

### ✅ Video export / render queue
- `crates/openflow-media/src/encoder.rs`: `VideoEncoder` streams raw RGBA8 into
  the Media Foundation sink writer (H.264 + MP4). Constructor takes
  `(path, width, height, fps, crf, preset)`; `write_frame()` writes one frame;
  `finish()` finalizes and returns the frame count; `abort()` releases the
  writer so the caller can delete the partial file. Drop impl is cancel-safe.
- `decode_video_frame_hq()` in decoder: uncached HQ path up to 2048 px wide,
  reused by the exporter so output resolution is independent of the preview
  cache width
- `render_frame_rgba()` in compositor: new entry returning `RenderedFrame`
  (width, height, rgba Vec<u8>); accepts a `media_width` param so video
  layers decode at full export resolution instead of 640 px preview size
- `render_frame_png()` for single-frame PNG export (existing pipeline,
  wraps `encode_png` on the raw buffer)
- `src-tauri/src/export.rs`: four Tauri commands — `choose_export_path` (save
  dialog for MP4 or PNG), `export_video` (progress events + cancellation),
  `export_frame`, `cancel_export`; progress emitted as `export-progress`
  events with `{frame, total, phase, width, height, output}` payload
- Frontend: Export button (⬇) in Project panel header; modal with output path
  input, quality presets (High quality · Balanced · Smaller file), resolution
  scale slider (0.1–2.0×), animated progress bar, recent-jobs history list,
  Cancel button during render

### ✅ Real text rendering
- `crates/openflow-gpu/src/text.rs` rasterizes real glyphs with the pure-Rust
  `ab_glyph` crate — no system APIs, no bundled font assets
- Font discovery: `OPENFLOW_FONT` env var → bundled `resources/Inter.ttf` →
  Segoe UI / Arial / Tahoma / Verdana → DejaVu Sans; graceful fallback to the
  old placeholder bars when no font is found
- Multi-line centred layout with manual advance + kerning; coverage masks are
  cached (32 entries, keyed by text + pixel size) and tinted per layer color
- Text respects position/scale/rotation/opacity keyframes, composition
  resolution scaling, and export resolution (rasterized at effective size)
- New Text layers seed `Text` / 96 px / white so Add Layer immediately renders
  real text
- Properties panel gains a Text section (content textarea, font size, color)
  with optimistic updates and debounced saves

### ✅ Audio playback
- `crates/openflow-media/src/audio.rs` decodes the first audio track of a
  media file with the pure-Rust `symphonia` crate (AAC, MP3, Vorbis, FLAC, ALAC,
  ADPCM, PCM inside MP4/MOV/MKV plus MP3/WAV/M4A/AAC/FLAC/OGG/MKA files)
- `src-tauri/src/audio.rs` mixes decoded clips on a dedicated `cpal` thread
  (WASAPI on Windows); a `cpal::Stream` is not `Send`, so it never leaves that
  thread and the handle stored in Tauri state is just an `mpsc::Sender`
- Audio layers and the audio track of Video layers are mixed; the mixer wraps
  at composition duration and follows play/pause/seek from the transport
- Import now accepts audio files and creates an Audio layer sized from the
  container's `n_frames`/sample rate
- Decoding is capped at 300 s per file and runs on `spawn_blocking` so the UI
  stays responsive; only the first audio track is used

### ⏳ Not yet real
- Full-motion playback still decodes per requested frame (now through MF or the
  bundled software HEVC decoder) rather than a streaming ring buffer; RAF
  back-pressure (commit `945e42b`) prevents frame-queue buildup during video
  playback: the compositor advances only when idle
- Audio uses its own device clock, so heavy video decode can drift the preview
  picture from the sound; a future pass can drive the playhead from
  `audio_position`
- `openflow-ml` ONNX inference is stubbed
- GPU/wgpu renderer is still a scaffold (software path is used for preview
  and export)
- Alpha-channel effects are approximations; real footage will need the wgpu path

## Build & Run

```cmd
cd D:\Opencode\openflow
npm install
npm run tauri dev      # development
npm run tauri build    # release installers (target/release/bundle/...)
```

Rust stable toolchain is required (`rustup default stable`).

**libde265:** the guaranteed HEVC decoder is `src-tauri/resources/libde265.dll`.
CI builds it automatically. For local dev set `OPENFLOW_LIBDE265` to the DLL
path or place it at `src-tauri/resources/libde265.dll`; without it, HEVC falls
back to Media Foundation (and then reports a decode error).

## Next Steps (suggested order)

1. **Audio/video clock sync** — drive the preview playhead from
   `audio_position` so long comps stay in sync under heavy decode
2. **GPU preview rendering** — port the proven software passes to wgpu/WGSL
3. **ML effects** — convert TFLite models from the APK to ONNX

## Architecture Decisions

- **Tauri 2.0** instead of Electron (smaller binary, lower RAM)
- GPU effects via **wgpu/WGSL** compute shaders
- ML effects via **ONNX** models converted from the APK's TFLite files
- UI inspired by After Effects/KeyFlow but with original assets

## IP Note

Do NOT copy KeyFlow's exact layout XMLs, drawables, icons, fonts, or shader source
verbatim. Feature-level inspiration with original implementation is fine.
