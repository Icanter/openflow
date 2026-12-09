//! Preview audio playback.
//!
//! `cpal` streams decoded `f32` clips to the default output device on a
//! dedicated thread (a `cpal::Stream` is not `Send`, so it never leaves that
//! thread). The mixer reads a shared timeline position that the transport keeps
//! in sync with play/pause/seek.

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

/// One decoded clip positioned on the timeline.
struct Clip {
    samples: Vec<f32>,
    channels: usize,
    sample_rate: f64,
    start: f64,
    end: f64,
    gain: f32,
    /// Source seconds consumed per timeline second. `1.0` is normal speed.
    speed: f64,
}

struct MixState {
    playing: bool,
    position: f64,
    duration: f64,
    clips: Vec<Clip>,
    /// End of the short burst started by a scrub. When set, playback stops by
    /// itself once `position` reaches this time instead of continuing.
    scrub_end: Option<f64>,
}

impl Default for MixState {
    fn default() -> Self {
        Self {
            playing: false,
            position: 0.0,
            duration: 0.0,
            clips: Vec::new(),
            scrub_end: None,
        }
    }
}

enum Command {
    Sync(Vec<Clip>),
    /// Update the gain of each clip in order, without re-decoding.
    Gains(Vec<f32>),
    Play { from: f64, duration: f64 },
    Pause,
    Seek(f64),
    /// Play a short local burst starting at the given timeline time.
    Scrub(f64),
    Position(Sender<f64>),
}

/// Handle to the audio thread. Safe to store in Tauri managed state.
pub struct AudioEngine {
    tx: Sender<Command>,
}

impl AudioEngine {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        let _ = std::thread::Builder::new()
            .name("openflow-audio".into())
            .spawn(move || audio_thread(rx));
        Self { tx }
    }

    fn sync(&self, clips: Vec<Clip>) {
        let _ = self.tx.send(Command::Sync(clips));
    }

    fn gains(&self, gains: Vec<f32>) {
        let _ = self.tx.send(Command::Gains(gains));
    }

    fn play(&self, from: f64, duration: f64) {
        let _ = self.tx.send(Command::Play { from, duration });
    }

    fn pause(&self) {
        let _ = self.tx.send(Command::Pause);
    }

    fn seek(&self, time: f64) {
        let _ = self.tx.send(Command::Seek(time));
    }

    fn scrub(&self, time: f64) {
        let _ = self.tx.send(Command::Scrub(time));
    }

    fn position(&self) -> f64 {
        let (tx, rx) = channel();
        if self.tx.send(Command::Position(tx)).is_ok() {
            rx.recv_timeout(Duration::from_millis(100)).unwrap_or(0.0)
        } else {
            0.0
        }
    }
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

pub struct AudioState(pub Mutex<AudioEngine>);

impl Default for AudioState {
    fn default() -> Self {
        Self(Mutex::new(AudioEngine::new()))
    }
}

fn audio_thread(rx: Receiver<Command>) {
    let shared = Arc::new(Mutex::new(MixState::default()));
    // Keep the stream alive for the lifetime of the thread.
    let _stream = match build_stream(shared.clone()) {
        Ok(stream) => Some(stream),
        Err(err) => {
            eprintln!("audio output unavailable: {err}");
            None
        }
    };

    while let Ok(command) = rx.recv() {
        let mut state = match shared.lock() {
            Ok(state) => state,
            Err(_) => continue,
        };
        match command {
            Command::Sync(clips) => state.clips = clips,
            Command::Gains(gains) => {
                // The frontend sends one gain per clip in sync order; ignore a
                // stale list rather than misaligning gains with clips.
                if gains.len() == state.clips.len() {
                    for (clip, gain) in state.clips.iter_mut().zip(gains) {
                        clip.gain = gain.clamp(0.0, 4.0);
                    }
                }
            }
            Command::Play { from, duration } => {
                state.position = from.max(0.0);
                state.duration = duration.max(0.0);
                state.playing = true;
                // Real playback must not be cut short by a leftover burst end.
                state.scrub_end = None;
            }
            Command::Pause => {
                state.playing = false;
                state.scrub_end = None;
            }
            Command::Seek(time) => state.position = time.max(0.0),
            Command::Scrub(time) => {
                let time = time.max(0.0);
                state.position = time;
                state.playing = true;
                // ~120 ms of local audio is enough to hear what is under the
                // playhead while dragging, then it stops on its own.
                state.scrub_end = Some(time + 0.12);
            }
            Command::Position(reply) => {
                let _ = reply.send(state.position);
            }
        }
    }
}

fn build_stream(shared: Arc<Mutex<MixState>>) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "no default output device".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|err| err.to_string())?;
    let sample_format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let out_channels = config.channels as usize;
    let out_rate = config.sample_rate.0 as f64;

    let stream = match sample_format {
        cpal::SampleFormat::F32 => device.build_output_stream(
            &config,
            move |data: &mut [f32], _| fill(data, &shared, out_channels, out_rate),
            |err| eprintln!("audio stream error: {err}"),
            None,
        ),
        cpal::SampleFormat::I16 => device.build_output_stream(
            &config,
            move |data: &mut [i16], _| fill(data, &shared, out_channels, out_rate),
            |err| eprintln!("audio stream error: {err}"),
            None,
        ),
        cpal::SampleFormat::U16 => device.build_output_stream(
            &config,
            move |data: &mut [u16], _| fill(data, &shared, out_channels, out_rate),
            |err| eprintln!("audio stream error: {err}"),
            None,
        ),
        other => return Err(format!("unsupported sample format {other:?}")),
    }
    .map_err(|err| err.to_string())?;

    stream.play().map_err(|err| err.to_string())?;
    Ok(stream)
}

fn fill<T: cpal::SizedSample + cpal::Sample + cpal::FromSample<f32>>(
    data: &mut [T],
    shared: &Arc<Mutex<MixState>>,
    out_channels: usize,
    out_rate: f64,
) {
    let out_channels = out_channels.max(1);
    let Ok(mut state) = shared.try_lock() else {
        for sample in data.iter_mut() {
            *sample = <T as cpal::Sample>::from_sample(0.0f32);
        }
        return;
    };

    let playing = state.playing;
    let position = state.position;
    let scrub_end = state.scrub_end;

    // Wrap at the composition end so a looping transport keeps audio aligned.
    // Scrubs bypass the wrap so a burst near the very end still plays locally
    // instead of jumping back to the start.
    let position = if playing
        && scrub_end.is_none()
        && state.duration > 0.0
        && position >= state.duration
    {
        state.position = 0.0;
        0.0
    } else {
        position
    };

    let frames = data.len() / out_channels;
    {
        let clips = &state.clips;
        for (frame_index, frame) in data.chunks_mut(out_channels).enumerate() {
            let time = position + frame_index as f64 / out_rate;
            let (left, right) = if playing {
                mix(clips, time)
            } else {
                (0.0, 0.0)
            };
            for (channel, sample) in frame.iter_mut().enumerate() {
                let value = match channel {
                    0 => left,
                    1 => right,
                    _ => (left + right) * 0.5,
                };
                *sample = <T as cpal::Sample>::from_sample(value);
            }
        }
    }

    if playing {
        let next = position + frames as f64 / out_rate;
        state.position = next;
        // A scrub burst stops by itself once the playhead reaches its end, so
        // dragging does not leave normal playback running. Regular playback has
        // `scrub_end == None` and is untouched.
        if let Some(end) = scrub_end {
            if next >= end {
                state.playing = false;
                state.scrub_end = None;
            }
        }
    }
}

fn mix(clips: &[Clip], time: f64) -> (f32, f32) {
    let mut left = 0.0f32;
    let mut right = 0.0f32;
    for clip in clips {
        if time < clip.start || time >= clip.end {
            continue;
        }
        let channels = clip.channels.max(1);
        // The decoded buffer already begins at the source in point, so the
        // local timeline position maps straight into it. Speed advances the
        // read head faster or slower; linear interpolation resamples, which
        // also shifts pitch (expected for this editor).
        let speed = if clip.speed.is_finite() {
            clip.speed.clamp(0.1, 8.0)
        } else {
            1.0
        };
        let source = (time - clip.start) * speed * clip.sample_rate;
        let index = source.floor() as usize;
        let frac = (source - index as f64) as f32;
        let total_frames = clip.samples.len() / channels;
        if index >= total_frames {
            continue;
        }
        let next = if index + 1 < total_frames { index + 1 } else { index };
        let (a_l, a_r) = read_frame(&clip.samples, index, channels);
        let (b_l, b_r) = read_frame(&clip.samples, next, channels);
        left += (a_l + (b_l - a_l) * frac) * clip.gain;
        right += (a_r + (b_r - a_r) * frac) * clip.gain;
    }
    (left.clamp(-1.0, 1.0), right.clamp(-1.0, 1.0))
}

fn read_frame(samples: &[f32], frame: usize, channels: usize) -> (f32, f32) {
    let base = frame * channels;
    let left = samples.get(base).copied().unwrap_or(0.0);
    let right = if channels >= 2 {
        samples.get(base + 1).copied().unwrap_or(left)
    } else {
        left
    };
    (left, right)
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioClipSpec {
    pub path: String,
    pub start: f64,
    pub duration: f64,
    /// Seconds into the source where playback should begin.
    #[serde(default)]
    pub offset: f64,
    #[serde(default = "default_gain")]
    pub gain: f64,
    /// Playback speed: `duration` timeline seconds consume `duration * speed`
    /// seconds of source. Older callers omit this and get normal speed.
    #[serde(default = "default_speed")]
    pub speed: f64,
    /// Full source length when known, used to clamp the decode window so the
    /// mixer never asks for samples past the end of the file.
    #[serde(default)]
    pub source_duration: Option<f64>,
}

fn default_gain() -> f64 {
    1.0
}

fn default_speed() -> f64 {
    1.0
}

fn decode_clips(specs: Vec<AudioClipSpec>) -> Vec<Clip> {
    let mut clips = Vec::new();
    for spec in specs {
        if spec.duration <= 0.0 {
            continue;
        }
        let path = std::path::PathBuf::from(&spec.path);
        // Only the trimmed window is needed, starting at the source in point.
        let offset = spec.offset.max(0.0);
        let speed = if spec.speed.is_finite() {
            spec.speed.clamp(0.1, 8.0)
        } else {
            1.0
        };
        // Speed stretches the consumed source window. Clamp it to the known
        // source length so we never request beyond `media_duration`.
        let wanted = spec.duration.max(0.0) * speed;
        let available = match spec.source_duration.filter(|seconds| *seconds > 0.0) {
            Some(length) => (length - offset).max(0.0),
            None => wanted,
        };
        let max_seconds = wanted.min(available);
        if max_seconds <= 0.0 {
            continue;
        }
        match openflow_media::audio::decode_audio_file_range(&path, offset, max_seconds) {
            Ok(audio) if !audio.samples.is_empty() => clips.push(Clip {
                samples: audio.samples,
                channels: audio.channels.max(1),
                sample_rate: audio.sample_rate.max(1) as f64,
                start: spec.start.max(0.0),
                end: spec.start.max(0.0) + spec.duration,
                gain: spec.gain.clamp(0.0, 4.0) as f32,
                speed,
            }),
            Ok(_) => {}
            Err(err) => eprintln!("audio: could not decode {}: {err}", spec.path),
        }
    }
    clips
}

#[tauri::command]
pub async fn audio_sync(
    clips: Vec<AudioClipSpec>,
    state: tauri::State<'_, AudioState>,
) -> Result<usize, String> {
    let decoded = tokio::task::spawn_blocking(move || decode_clips(clips))
        .await
        .map_err(|err| err.to_string())?;
    let count = decoded.len();
    state
        .0
        .lock()
        .map_err(|err| err.to_string())?
        .sync(decoded);
    Ok(count)
}

#[tauri::command]
pub fn audio_play(
    from: f64,
    duration: f64,
    state: tauri::State<'_, AudioState>,
) -> Result<(), String> {
    state
        .0
        .lock()
        .map_err(|err| err.to_string())?
        .play(from, duration);
    Ok(())
}

#[tauri::command]
pub fn audio_pause(state: tauri::State<'_, AudioState>) -> Result<(), String> {
    state.0.lock().map_err(|err| err.to_string())?.pause();
    Ok(())
}

/// Update per-clip gains without re-decoding, so volume/mute changes apply
/// immediately during playback. `gains` follows the order of the last
/// `audio_sync` call.
#[tauri::command]
pub fn audio_gains(gains: Vec<f32>, state: tauri::State<'_, AudioState>) -> Result<(), String> {
    state
        .0
        .lock()
        .map_err(|err| err.to_string())?
        .gains(gains);
    Ok(())
}

#[tauri::command]
pub fn audio_seek(time: f64, state: tauri::State<'_, AudioState>) -> Result<(), String> {
    state
        .0
        .lock()
        .map_err(|err| err.to_string())?
        .seek(time);
    Ok(())
}

/// Play a short audio burst at `time` so dragging the playhead is audible.
#[tauri::command]
pub fn audio_scrub(time: f64, state: tauri::State<'_, AudioState>) -> Result<(), String> {
    state
        .0
        .lock()
        .map_err(|err| err.to_string())?
        .scrub(time);
    Ok(())
}

#[tauri::command]
pub fn audio_position(state: tauri::State<'_, AudioState>) -> Result<f64, String> {
    Ok(state.0.lock().map_err(|err| err.to_string())?.position())
}
