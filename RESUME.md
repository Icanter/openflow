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

## Handoff for the next agent (updated 2026-11-30)

### Verified state
- `main` is at `9acc8d9`. CI run `46335433161` for that commit is **success**
  (frontend build, libde265 build, MSI + NSIS all green). Older green runs:
  `46333470501` (`22c2fad`, audio preview), `46331767465` (`db0e7fd`),
  `46219281580` (`eafd304`, ffmpeg-free build).
- Exact installer sizes from the ffmpeg-free artifact (`46219281580`, artifact
  id `15292354974`): `OPENFLOW_0.1.0_x64_en-US.msi` **4.93 MB** and
  `OPENFLOW_0.1.0_x64-setup.exe` **3.38 MB** (zip 8.08 MB). Far under 25 MB.
- Audio preview (symphonia decode + cpal/WASAPI playback, `audio_sync` /
  `audio_play` / `audio_pause` / `audio_seek` / `audio_position`) is merged and
  compiles in CI. `tsc --noEmit` and `vite build` also pass locally.
- **No feature work is in progress on the remote.** Two background agents were
  asked to implement audio export and source in/out trimming, but both failed
  immediately with "Free usage limit reached" before changing or pushing any
  code. No branches or pull requests exist for those tasks.
- The local `D:\Opencode\openflow` checkout is not present in the current
  environment. Clone the repo first (or edit files through the GitHub API).
  Do not assume any uncommitted local work exists anywhere.

### Local constraints
- The dev machine has Rust but **no MSVC C++ linker (`link.exe`) and no
  rustfmt**: `cargo check/build/test` cannot run locally for environmental
  reasons. CI is the only Rust validator. Do not spend time trying to fix the
  local toolchain; the user does not want local installs.
- Node tooling works locally: `npm install`, `npx tsc --noEmit`, `npx vite
  build`. Always run these before pushing.
- CI builds libde265 v1.1.3 from source and bundles `libde265.dll` plus its LGPL
  license. Never commit binaries or add an external media executable.

### Task 1 (do first): audio in exported MP4
Exports are currently video-only. `src-tauri/src/export.rs` creates a video
sink writer through `VideoEncoder::create` in
`crates/openflow-media/src/encoder.rs`, wrapping `MfVideoEncoder` in
`crates/openflow-media/src/mf_encode.rs`. Suggested implementation:
1. New `crates/openflow-media/src/mix.rs` with a pure offline mixer mirroring
   `src-tauri/src/audio.rs::mix` / `read_frame` (`MixClip { samples, channels,
   sample_rate, start, end, gain }`, `mix_at`, `render_block`). Do not refactor
   the preview mixer; keep the change surface small.
2. In `export.rs`, build `MixClip`s from `project.layers` (keep `visible &&
   enabled` Video/Audio layers with a `media_path`; decode with
   `decode_audio_file(&path, layer.duration)`; `start = layer.start_time`,
   `end = start + duration`, gain 1.0). Skip layers that fail to decode.
3. Extend `MfVideoEncoder::create` with `create_with_audio(..., Option<AudioSpec>)`
   with `AudioSpec { sample_rate: 48000, channels: 2 }`. Add an AAC stream:
   input PCM (`MFAudioFormat_PCM`, 16-bit, 48 kHz, stereo, block alignment 4,
   `MF_MT_ALL_SAMPLES_INDEPENDENT`), output AAC via
   `MFTranscodeGetAudioOutputAvailableTypes(&MFAudioFormat_AAC, ...)`, falling
   back to hand-built AAC attributes. Write ~1024-frame blocks with 100-ns
   sample times, interleaved with video frames. `finish()` finalizes both
   streams; `abort()` releases both. Verify every constant name against
   docs.rs for `windows` 0.62.2 (e.g. it is `MF_MT_AUDIO_SAMPLES_PER_SECOND`,
   not `MF_MT_AUDIO_SAMPLE_RATE`) before compiling.
4. Add `include_audio: Option<bool>` (default `true`) to `export_video` and an
   "Include audio" checkbox to the export modal in `src/App.tsx`. If audio
   setup fails, log and fall back to a valid video-only MP4; never fail the
   whole export because of audio.

### Task 2: source in/out trimming
Every clip currently plays its source from 0:00. `Layer` has `start_time` and
`duration` but no media offset. Suggested implementation:
1. `crates/openflow-core/src/types.rs`: add `#[serde(default)] pub
   media_offset: f64` and `#[serde(default)] pub media_duration: Option<f64>`
   to `Layer`; init to `0.0` / `None` so old project JSON still loads.
2. `crates/openflow-gpu/src/compositor.rs`: video decode at
   `elapsed + layer.media_offset` (export inherits this automatically).
3. `crates/openflow-media/src/audio.rs`: add `decode_audio_file_range(path,
   start_seconds, max_seconds)` using symphonia `SeekMode::Accurate`, with a
   decode-from-zero-and-slice fallback; keep `decode_audio_file` as the
   `start = 0` wrapper.
4. `src-tauri/src/audio.rs`: `Clip` gains `offset`, `read_frame` reads at
   `(time - clip.start) + offset`; `AudioClipSpec.offset` is `#[serde(default)]`.
5. `src-tauri/src/main.rs`: set `media_duration` on import; add
   `set_layer_trim(layer_id, offset, duration)` (clamp to source length) and
   register it in `generate_handler!`.
6. `src/App.tsx`: add `mediaOffset` / `mediaDuration` to the `Layer` interface,
   pass `offset` from `buildAudioClips`, and add "Source In" / "Source Out"
   numeric fields to the properties panel for Video/Audio layers.

### Task 3: make the "every machine" guarantee true for H.264
HEVC has a bundled libde265 fallback, but H.264 relies entirely on Media
Foundation (including H.264-in-MKV). Consider a small, permissively licensed
software H.264 decoder DLL (for example OpenH264, BSD-2-Clause) loaded the same
way as libde265. Keep the installer under 25 MB and keep decode order
MF first, bundled decoder second.

### Task 4: audio/video sync
`audio_position` reports the mixer's device-clock position, but the RAF
playhead is back-pressured by decode and can drift. Drive the playhead from
`audio_position` while playing, keeping the existing sequence/back-pressure
guard for stale renders.

### Other known gaps
- MKV audio codecs Opus, AC-3, E-AC-3 and DTS are not supported by the enabled
  symphonia features; those files preview silently.
- Preview decode is per requested frame (no ring buffer), capped at 640 px.
- Five effect presets are no-ops: Curves, Depth of Field, Tilt Shift, Fish Eye,
  Warp. `shape_type`, `blend_mode` and `locked` are ignored by the renderer.
- No undo/redo, drag-and-drop import, autosave/recovery, multi-select,
  grouping, pre-comps, masks, transitions, copy/paste, waveforms, per-layer
  volume/mute, or audio scrubbing.
- `openflow-ml` ONNX inference and the wgpu renderer are scaffolds.
- CI builds but never runs `cargo test`; there is no code signing.

### Build, push and CI recipe
Pushing `main` triggers CI automatically. Pushing a feature branch does **not**
(the workflow triggers on push to `main` and PRs to `main`), so dispatch the
workflow for the branch or open a PR. Use a PAT in `$env:GH_TOKEN` with repo and
actions scopes; never commit the token.

```powershell
$h = @{
  'User-Agent' = 'openflow'
  'Authorization' = "Bearer $env:GH_TOKEN"
}
# clone if needed
git clone https://github.com/Icanter/openflow.git D:\Opencode\openflow
cd D:\Opencode\openflow
git checkout -b feat/my-change
# ... edit, then validate the frontend ...
npx tsc --noEmit
git add -A
git -c user.name="openflow" -c user.email="openflow@local" commit -m "feat: my change"
git -c credential.helper= push "https://x-access-token:$env:GH_TOKEN@github.com/Icanter/openflow.git" HEAD:refs/heads/feat/my-change
Invoke-RestMethod -Method Post `
  -Uri 'https://api.github.com/repos/Icanter/openflow/actions/workflows/build.yml/dispatches' `
  -Headers $h -ContentType 'application/json' -Body '{"ref":"feat/my-change"}'
# poll: GET /actions/runs?branch=feat/my-change&per_page=1
# logs: GET /actions/runs/<run_id>/jobs then GET /actions/jobs/<job_id>/logs
```
If dispatch returns 403/404, open a PR instead (`head: feat/my-change`,
`base: main`); subsequent pushes to that branch then trigger CI. Builds take
15-25 minutes. Artifact download from GitHub can be slow in this environment;
allow ~25 minutes or read sizes from the API/`curl.exe` with a long timeout.
