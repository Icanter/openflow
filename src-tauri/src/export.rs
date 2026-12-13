use crate::AppState;
use openflow_core::{Layer, LayerType, Project};
use openflow_gpu::compositor::{render_frame_png, render_frame_rgba};
use openflow_media::audio::decode_audio_file_range;
use openflow_media::encoder::{
    bitrate_bps_from_mbps, AudioSpec, EncodeOptions, VideoCodec, VideoEncoder,
};
use openflow_media::mix::{render_block, MixClip};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{Emitter, State};
use tauri_plugin_dialog::DialogExt;

/// Error returned when the user cancels a render. The frontend matches on the
/// word "cancel" to tell cancellation apart from a real failure.
const CANCELLED: &str = "Export cancelled";

/// Audio is always muxed as 48 kHz stereo AAC.
const EXPORT_AUDIO_RATE: u32 = 48_000;
const EXPORT_AUDIO_CHANNELS: usize = 2;

/// Frames per audio write. The AAC encoder works on 1024-frame blocks, and the
/// sink writer buffers any remainder until finalization.
const AUDIO_CHUNK_FRAMES: usize = 1024;

const X264_PRESETS: &[&str] = &[
    "ultrafast",
    "superfast",
    "veryfast",
    "faster",
    "fast",
    "medium",
    "slow",
    "slower",
    "veryslow",
];

/// Shared between the app and any running export job.
#[derive(Default)]
pub struct ExportState {
    cancel: Arc<AtomicBool>,
    active: Arc<AtomicBool>,
}

/// Progress event emitted on the `export-progress` channel.
#[derive(Clone, Serialize)]
struct ExportProgress {
    frame: u64,
    total: u64,
    phase: String,
    width: u32,
    height: u32,
    output: String,
}

/// Result of a finished export.
///
/// `codec` is the encoder that actually ran, which differs from the request
/// when HEVC was unavailable and the encoder fell back to H.264. `fallback`
/// carries the user-facing explanation in that case.
#[derive(Clone, Serialize)]
pub struct ExportResult {
    pub output: String,
    pub codec: String,
    pub fallback: Option<String>,
}

/// Keeps the "export active" flag true for as long as the command runs,
/// including early returns and errors.
struct ActiveGuard(Arc<AtomicBool>);

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn clone_project(state: &State<'_, AppState>) -> Result<openflow_core::Project, String> {
    let guard = state.project.lock().map_err(|e| e.to_string())?;
    Ok(guard.as_ref().ok_or("No project loaded")?.clone())
}

fn normalize_output(raw: &str, extension: &str) -> Result<PathBuf, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Choose an output file first".into());
    }
    let mut path = PathBuf::from(trimmed);
    if path.extension().is_none() {
        path.set_extension(extension);
    }
    Ok(path)
}

fn ensure_output_folder(path: &Path) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
        }
    }
    Ok(())
}

/// Decode the audio of every audible Video/Audio layer into timeline clips.
///
/// This mirrors the preview mixer's rules: hidden or disabled layers are
/// skipped, and a layer whose media has no decodable audio is logged and
/// dropped instead of failing the export.
fn build_mix_clips(project: &Project) -> Vec<MixClip> {
    // Flatten pre-comp references into timeline-positioned media layers, so a
    // nested composition contributes its audio exactly like a top-level one.
    let mut flat = Vec::new();
    flatten_audio_layers(
        project,
        &project.layers,
        0.0,
        1.0,
        1.0,
        0,
        f64::INFINITY,
        &mut flat,
    );

    // Solo is contextual: as soon as one audible layer is soloed, every
    // non-soloed layer is left out of the mix.
    let any_solo = flat.iter().any(|entry| {
        entry.layer.solo
            && entry.layer.media_path.is_some()
            && matches!(&entry.layer.layer_type, LayerType::Video | LayerType::Audio)
    });
    let master = project.composition.master_volume.clamp(0.0, 4.0);
    let mut clips = Vec::new();
    for entry in flat {
        let layer = entry.layer;
        if any_solo && !layer.solo {
            continue;
        }
        // Muted or zero-volume layers contribute nothing; skip the decode.
        let gain = entry.gain;
        if gain <= 0.0 {
            continue;
        }
        let Some(raw) = layer.media_path.as_deref() else {
            continue;
        };
        let path = PathBuf::from(raw);
        let start = entry.start.max(0.0);
        if entry.end <= start {
            continue;
        }
        // Only the trimmed source window is needed; the decoded buffer starts
        // at the layer's source in point, matching the preview mixer. Speed
        // stretches the consumed window: `duration` timeline seconds play
        // `duration * speed` source seconds.
        let offset = layer.media_offset.max(0.0);
        let layer_speed = layer.effective_speed();
        // `source_span` already clamps the out point to `media_duration`, so
        // the decode window never runs past the end of the source.
        let (_, source_end) = layer.source_span();
        let max_seconds = (source_end - offset).max(0.0);
        if max_seconds <= 0.0 {
            continue;
        }
        match decode_audio_file_range(&path, offset, max_seconds) {
            Ok(audio) if !audio.samples.is_empty() => clips.push(MixClip {
                samples: audio.samples,
                channels: audio.channels.max(1),
                sample_rate: audio.sample_rate.max(1) as f64,
                start,
                end: entry.end,
                gain: gain * master as f32,
                // `entry.speed` folds in the pre-comp playback speeds; the
                // decode window itself stays in the layer's own source time.
                speed: entry.speed * layer_speed,
                // Fades resolve against the flattened clip window, which is
                // what the mixer knows about; the export mixer clamps them.
                fade_in: layer.fade_in,
                fade_out: layer.fade_out,
                pan: layer.pan,
            }),
            Ok(_) => {}
            Err(err) => eprintln!(
                "export: could not decode audio for layer '{}': {err}",
                layer.name
            ),
        }
    }
    clips
}

/// One media layer flattened onto the main timeline.
struct FlatAudio<'a> {
    layer: &'a Layer,
    /// Clip start/end in main-timeline seconds.
    start: f64,
    end: f64,
    /// Cumulative playback speed of the containing pre-comps.
    speed: f64,
    /// Layer gain multiplied by every containing pre-comp layer's gain.
    gain: f32,
}

/// Walk `layers` recursively, mapping nested layers onto the main timeline.
///
/// `offset` is the main-timeline time of the container's local zero, and
/// `time_scale` converts container-local seconds to main-timeline seconds
/// (each nested pre-comp layer's speed multiplies it). `limit` clamps clips to
/// the enclosing pre-comp clip's out point.
fn flatten_audio_layers<'a>(
    project: &'a Project,
    layers: &'a [openflow_core::Layer],
    offset: f64,
    time_scale: f64,
    gain_scale: f32,
    depth: usize,
    limit: f64,
    out: &mut Vec<FlatAudio<'a>>,
) {
    if depth > openflow_core::MAX_PRECOMP_DEPTH {
        return;
    }
    for layer in layers {
        if !layer.visible || !layer.enabled || layer.duration <= 0.0 {
            continue;
        }
        let start = offset + layer.start_time.max(0.0) / time_scale;
        let end = (start + layer.duration / time_scale).min(limit);
        if end <= start {
            continue;
        }
        match layer.layer_type {
            LayerType::Precomp => {
                let Some(precomp) = layer.precomp_id.and_then(|id| project.precomp(id)) else {
                    continue;
                };
                let speed = layer.effective_speed();
                // `source_time_from_local` maps local elapsed seconds to the
                // nested comp's time; invert it to place the nested zero.
                let source_in = layer.media_offset;
                let inner_offset = offset + (layer.start_time - source_in / speed) / time_scale;
                flatten_audio_layers(
                    project,
                    &precomp.layers,
                    inner_offset,
                    time_scale * speed,
                    gain_scale * layer.effective_gain() as f32,
                    depth + 1,
                    end,
                    out,
                );
            }
            LayerType::Video | LayerType::Audio => out.push(FlatAudio {
                layer,
                start,
                end,
                speed: time_scale,
                gain: gain_scale * layer.effective_gain() as f32,
            }),
            _ => {}
        }
    }
}

/// Open a native save dialog for a video or frame export and return the chosen
/// path. Returns `None` when the user cancels the dialog.
#[tauri::command]
pub async fn choose_export_path(
    app: tauri::AppHandle,
    kind: Option<String>,
    default_name: Option<String>,
) -> Result<Option<String>, String> {
    let frame_export = kind.as_deref() == Some("png");
    let fallback = if frame_export {
        "openflow-frame.png"
    } else {
        "openflow-export.mp4"
    };
    let name = default_name.unwrap_or_else(|| fallback.to_string());
    let title = if frame_export {
        "Export Frame"
    } else {
        "Export Video"
    };

    let (tx, rx) = tokio::sync::oneshot::channel();
    let mut builder = app.dialog().file().set_title(title).set_file_name(name);
    builder = if frame_export {
        builder.add_filter("PNG image", &["png"])
    } else {
        builder.add_filter("MP4 video", &["mp4"])
    };
    builder.save_file(move |picked| {
        let _ = tx.send(picked);
    });

    let picked = rx.await.map_err(|e| e.to_string())?;
    match picked {
        Some(path) => Ok(Some(
            path.into_path()
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .to_string(),
        )),
        None => Ok(None),
    }
}

/// Render the whole composition to an H.264/HEVC MP4 with the in-process
/// Media Foundation encoder.
///
/// `codec` is optional so older callers keep exporting H.264; unknown values
/// also fall back to H.264. `bitrate_mbps` is optional and clamped to
/// 1–100 Mbps; leaving it empty keeps the CRF-derived bitrate. HEVC requests
/// silently fall back to H.264 when the Windows HEVC encoder is missing, and
/// the result reports the codec that actually ran.
///
/// Rendering and encoding both happen off the UI thread. Progress is emitted
/// as `export-progress` events and the render can be stopped with
/// `cancel_export`.
#[tauri::command]
pub async fn export_video(
    path: String,
    scale: Option<f64>,
    crf: Option<u8>,
    preset: Option<String>,
    include_audio: Option<bool>,
    codec: Option<String>,
    bitrate_mbps: Option<f64>,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    export_state: State<'_, ExportState>,
) -> Result<ExportResult, String> {
    if export_state
        .active
        .swap(true, Ordering::SeqCst)
    {
        return Err("An export is already running".into());
    }
    let _active_guard = ActiveGuard(export_state.active.clone());
    export_state.cancel.store(false, Ordering::SeqCst);

    let project = clone_project(&state)?;
    let output = normalize_output(&path, "mp4")?;
    ensure_output_folder(&output)?;

    let scale = scale.unwrap_or(1.0).clamp(0.1, 2.0);
    let crf = crf.unwrap_or(20).min(51);
    let preset = preset.unwrap_or_else(|| "medium".into());
    let preset = if X264_PRESETS.contains(&preset.as_str()) {
        preset
    } else {
        "medium".into()
    };
    // Unknown codec strings keep the historical H.264 behaviour. The bitrate
    // helper clamps to 1–100 Mbps and treats malformed input as "automatic".
    let encode_options = EncodeOptions {
        codec: VideoCodec::parse(codec.as_deref()),
        bitrate_bps: bitrate_mbps.and_then(bitrate_bps_from_mbps),
    };

    let fps = project.composition.fps.clamp(1.0, 240.0);
    let total = ((project.composition.duration.max(0.0) * fps).round() as u64).max(1);
    let target_width = ((project.composition.width.max(2) as f64 * scale).round() as u32).max(2);

    let app_handle = app.clone();
    let cancel = export_state.cancel.clone();
    let output_label = output.to_string_lossy().to_string();

    let result = tokio::task::spawn_blocking(move || -> Result<ExportResult, String> {
        let emit_every = (total / 500).max(1);
        let mut encoder: Option<VideoEncoder> = None;
        let mut last_width = target_width;
        let mut last_height = 0u32;
        let mut codec_used = encode_options.codec;
        let mut fallback_note: Option<String> = None;

        // Decode the timeline audio once before rendering. An empty list means
        // there is nothing to mux and the file stays video-only.
        let mix_clips = if include_audio.unwrap_or(true) {
            build_mix_clips(&project)
        } else {
            Vec::new()
        };
        let audio_spec = if mix_clips.is_empty() {
            None
        } else {
            Some(AudioSpec {
                sample_rate: EXPORT_AUDIO_RATE,
                channels: EXPORT_AUDIO_CHANNELS as u16,
            })
        };
        let mut audio_active = audio_spec.is_some();
        let mut audio_pending: Vec<f32> = Vec::new();
        let chunk_samples = AUDIO_CHUNK_FRAMES * EXPORT_AUDIO_CHANNELS;

        let mut run = || -> Result<ExportResult, String> {
            for frame in 0..total {
                if cancel.load(Ordering::SeqCst) {
                    return Err(CANCELLED.to_string());
                }

                let time = frame as f64 / fps;
                let rendered = render_frame_rgba(&project, time, Some(target_width), target_width)
                    .map_err(|e| e.to_string())?;
                last_width = rendered.width;
                last_height = rendered.height;

                if encoder.is_none() {
                    let width = rendered.width;
                    let height = rendered.height;
                    let created = if audio_active {
                        match VideoEncoder::create_with_audio_and_options(
                            &output,
                            width,
                            height,
                            fps,
                            crf,
                            &preset,
                            audio_spec,
                            encode_options,
                        ) {
                            Ok(encoder) => encoder,
                            Err(err) => {
                                // Audio setup must never lose the render: retry
                                // as a plain video-only sink writer.
                                eprintln!(
                                    "export: audio muxing unavailable, writing video only: {err}"
                                );
                                audio_active = false;
                                audio_pending.clear();
                                VideoEncoder::create_with_options(
                                    &output,
                                    width,
                                    height,
                                    fps,
                                    crf,
                                    &preset,
                                    encode_options,
                                )
                                .map_err(|e| e.to_string())?
                            }
                        }
                    } else {
                        VideoEncoder::create_with_options(
                            &output,
                            width,
                            height,
                            fps,
                            crf,
                            &preset,
                            encode_options,
                        )
                        .map_err(|e| e.to_string())?
                    };
                    // Report the codec that really ran (HEVC may have fallen
                    // back to H.264) instead of echoing the request.
                    codec_used = created.codec_used();
                    fallback_note = created.fallback_note().map(str::to_string);
                    encoder = Some(created);
                }
                if let Some(encoder) = encoder.as_mut() {
                    encoder
                        .write_frame(&rendered.rgba)
                        .map_err(|e| e.to_string())?;

                    if audio_active {
                        // Cover exactly this frame's slice of the timeline.
                        let start_sample =
                            (time * EXPORT_AUDIO_RATE as f64).round() as u64;
                        let end_sample =
                            (((frame + 1) as f64 / fps) * EXPORT_AUDIO_RATE as f64).round() as u64;
                        let wanted = end_sample.saturating_sub(start_sample) as usize;
                        if wanted > 0 {
                            let block = render_block(
                                &mix_clips,
                                start_sample as f64 / EXPORT_AUDIO_RATE as f64,
                                wanted,
                                EXPORT_AUDIO_RATE,
                            );
                            audio_pending.extend_from_slice(&block);
                            while audio_pending.len() >= chunk_samples {
                                let chunk: Vec<f32> =
                                    audio_pending.drain(..chunk_samples).collect();
                                if let Err(err) = encoder.write_audio(&chunk) {
                                    eprintln!(
                                        "export: audio write failed, continuing without audio: {err}"
                                    );
                                    audio_active = false;
                                    audio_pending.clear();
                                    break;
                                }
                            }
                        }
                    }
                }

                if frame % emit_every == 0 || frame + 1 == total {
                    let _ = app_handle.emit(
                        "export-progress",
                        ExportProgress {
                            frame: frame + 1,
                            total,
                            phase: "rendering".into(),
                            width: rendered.width,
                            height: rendered.height,
                            output: output_label.clone(),
                        },
                    );
                }
            }

            let mut encoder = encoder
                .take()
                .ok_or_else(|| "No frames were rendered".to_string())?;

            // Flush the final partial AAC block before finalizing.
            if audio_active && !audio_pending.is_empty() {
                let chunk: Vec<f32> = std::mem::take(&mut audio_pending);
                if let Err(err) = encoder.write_audio(&chunk) {
                    eprintln!("export: final audio block failed: {err}");
                }
            }

            encoder.finish().map_err(|e| e.to_string())?;

            let _ = app_handle.emit(
                "export-progress",
                ExportProgress {
                    frame: total,
                    total,
                    phase: "done".into(),
                    width: last_width,
                    height: last_height,
                    output: output_label.clone(),
                },
            );
            Ok(ExportResult {
                output: output_label.clone(),
                codec: codec_used.label().to_string(),
                fallback: fallback_note,
            })
        };

        let outcome = run();
        if outcome.is_err() {
            if let Some(encoder) = encoder.take() {
                encoder.abort();
            }
            let _ = std::fs::remove_file(&output);
        }
        outcome
    })
    .await
    .map_err(|e| e.to_string())?;

    result
}

/// Export a single fully-composited frame as PNG.
#[tauri::command]
pub async fn export_frame(
    path: String,
    time_seconds: f64,
    state: State<'_, AppState>,
) -> Result<String, String> {
    let project = clone_project(&state)?;
    let output = normalize_output(&path, "png")?;
    ensure_output_folder(&output)?;

    tokio::task::spawn_blocking(move || -> Result<String, String> {
        let png =
            render_frame_png(&project, time_seconds.max(0.0), None).map_err(|e| e.to_string())?;
        std::fs::write(&output, png)
            .map_err(|e| format!("Could not write {}: {e}", output.display()))?;
        Ok(output.to_string_lossy().to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Ask the running export to stop. Safe to call when nothing is rendering.
#[tauri::command]
pub fn cancel_export(export_state: State<'_, ExportState>) {
    export_state.cancel.store(true, Ordering::SeqCst);
}
