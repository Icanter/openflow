//! Audio decoding for the preview transport.
//!
//! Uses `symphonia` (pure Rust) so AAC/MP3/Vorbis/FLAC/PCM inside MP4, MOV, MKV
//! and common audio containers can be decoded without shipping `ffmpeg`. Audio is
//! decoded into interleaved `f32` samples on demand; the mixer in the app crate
//! resamples and sums them against the timeline clock.

use std::path::Path;

use anyhow::{anyhow, Result};
use symphonia::core::audio::{SampleBuffer, Signal};
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, Track};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Never decode more than this many seconds of one file into memory.
const MAX_DECODE_SECONDS: f64 = 300.0;

/// Interleaved PCM decoded from one media file.
#[derive(Debug, Clone)]
pub struct DecodedAudio {
    pub sample_rate: u32,
    pub channels: usize,
    /// Interleaved samples in `[-1.0, 1.0]`, `channels` values per frame.
    pub samples: Vec<f32>,
}

impl DecodedAudio {
    pub fn duration_seconds(&self) -> f64 {
        if self.sample_rate == 0 || self.channels == 0 {
            return 0.0;
        }
        self.samples.len() as f64 / (self.sample_rate as f64 * self.channels as f64)
    }
}

/// Containers we can pull audio from with symphonia.
pub fn is_audio_path(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|ext| ext.to_str())
            .map(|ext| ext.to_ascii_lowercase())
            .as_deref(),
        Some("mp3" | "wav" | "m4a" | "aac" | "flac" | "ogg" | "oga" | "mka")
    )
}

fn open_and_probe(path: &Path) -> Result<Box<dyn symphonia::core::formats::FormatReader>> {
    let file = std::fs::File::open(path)?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|ext| ext.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe().format(
        &hint,
        stream,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    )?;
    Ok(probed.format)
}

fn pick_audio_track(tracks: &[Track]) -> Option<&Track> {
    tracks.iter().find(|track| {
        let params = &track.codec_params;
        params.codec != CODEC_TYPE_NULL && params.sample_rate.is_some()
    })
}

/// Best-effort duration from container metadata, without decoding samples.
pub fn probe_audio_duration(path: &Path) -> Option<f64> {
    let format = open_and_probe(path).ok()?;
    for track in format.tracks() {
        let params = &track.codec_params;
        if params.codec == CODEC_TYPE_NULL {
            continue;
        }
        let Some(rate) = params.sample_rate else {
            continue;
        };
        if let Some(frames) = params.n_frames {
            if rate > 0 {
                return Some(frames as f64 / rate as f64);
            }
        }
    }
    None
}

/// Decode the first audio track of `path` into interleaved `f32` samples.
///
/// Decoding stops after `max_seconds` (clamped to [`MAX_DECODE_SECONDS`]) so a
/// long movie used for a short composition does not balloon memory.
pub fn decode_audio_file(path: &Path, max_seconds: f64) -> Result<DecodedAudio> {
    let mut format = open_and_probe(path)?;

    let (track_id, params) = {
        let track = pick_audio_track(format.tracks())
            .ok_or_else(|| anyhow!("no audio track in {}", path.display()))?;
        (track.id, track.codec_params.clone())
    };

    let mut decoder = symphonia::default::get_codecs()
        .make(&params, &DecoderOptions::default())
        .map_err(|err| anyhow!("unsupported audio codec: {err}"))?;

    let mut out = DecodedAudio {
        sample_rate: params.sample_rate.unwrap_or(48_000),
        channels: params.channels.map(|channels| channels.count()).unwrap_or(2),
        samples: Vec::new(),
    };

    let limit = max_seconds.clamp(0.1, MAX_DECODE_SECONDS);
    let max_frames = (limit * out.sample_rate as f64) as u64;
    let mut decoded_frames = 0u64;

    loop {
        if decoded_frames >= max_frames {
            break;
        }

        let packet = match format.next_packet() {
            Ok(packet) => packet,
            Err(Error::IoError(ref err)) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(Error::ResetRequired) => break,
            Err(Error::IoError(_)) => break,
            Err(err) => return Err(anyhow!("audio read failed: {err}")),
        };

        if packet.track_id() != track_id {
            continue;
        }

        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                let frames = decoded.frames();
                if frames == 0 {
                    continue;
                }
                // The decoder may report a different layout than the container
                // advertised; trust the decoded buffer from the first packet on.
                if out.samples.is_empty() {
                    out.sample_rate = spec.rate;
                    out.channels = spec.channels.count();
                }
                let mut buffer = SampleBuffer::<f32>::new(frames as u64, spec);
                buffer.copy_interleaved_ref(decoded);
                out.samples.extend_from_slice(buffer.samples());
                decoded_frames += frames as u64;
            }
            Err(Error::DecodeError(_)) => continue,
            Err(Error::IoError(ref err)) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(Error::ResetRequired) => break,
            Err(err) => return Err(anyhow!("audio decode failed: {err}")),
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_audio_extensions() {
        assert!(is_audio_path(Path::new("track.mp3")));
        assert!(is_audio_path(Path::new("track.M4A")));
        assert!(!is_audio_path(Path::new("clip.mp4")));
        assert!(!is_audio_path(Path::new("image.png")));
    }
}
