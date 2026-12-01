//! Audio decoding for the preview transport.
//!
//! Uses `symphonia` (pure Rust) so AAC/MP3/Vorbis/FLAC/PCM inside MP4, MOV, MKV
//! and common audio containers can be decoded without shipping `ffmpeg`. Audio is
//! decoded into interleaved `f32` samples on demand; the mixer in the app crate
//! resamples and sums them against the timeline clock.

use std::path::Path;

use anyhow::{anyhow, Result};
use symphonia::core::audio::{SampleBuffer, Signal};
use symphonia::core::codecs::{CodecParameters, Decoder, DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error;
use symphonia::core::formats::{
    FormatOptions, FormatReader, SeekMode, SeekTo, Track,
};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::TimeBase;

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
    decode_audio_window(path, 0.0, max_seconds)
}

/// Decode `max_seconds` of the first audio track starting at `start_seconds`
/// into the source.
///
/// The reader is seeked to the in point with [`SeekMode::Accurate`]; any
/// decoded frames whose timestamp still precedes the in point are dropped. If
/// the container cannot seek, the file is decoded from zero and the
/// interleaved buffer is sliced instead.
pub fn decode_audio_file_range(
    path: &Path,
    start_seconds: f64,
    max_seconds: f64,
) -> Result<DecodedAudio> {
    let start = start_seconds.max(0.0);
    if start <= 0.0 {
        return decode_audio_window(path, 0.0, max_seconds);
    }

    match decode_audio_seeked(path, start, max_seconds) {
        Ok(audio) => Ok(audio),
        Err(err) => {
            eprintln!(
                "audio: could not seek to {start:.2}s in {}: {err}; decoding from the start",
                path.display()
            );
            // Decode from zero and slice the interleaved buffer. The source
            // window stays capped, so an offset past the cap yields silence
            // instead of unbounded memory use.
            let window = (start + max_seconds.clamp(0.1, MAX_DECODE_SECONDS))
                .min(MAX_DECODE_SECONDS);
            let decoded = decode_audio_window(path, 0.0, window)?;
            Ok(slice_decoded(&decoded, start, max_seconds))
        }
    }
}

/// Copy the `start_seconds..` window out of an already decoded buffer.
fn slice_decoded(audio: &DecodedAudio, start_seconds: f64, max_seconds: f64) -> DecodedAudio {
    let channels = audio.channels.max(1);
    let rate = audio.sample_rate.max(1) as f64;
    let first_frame = (start_seconds.max(0.0) * rate).round() as usize;
    let limit = max_seconds.clamp(0.1, MAX_DECODE_SECONDS);
    let take_frames = (limit * rate) as usize;
    let first = (first_frame * channels).min(audio.samples.len());
    let end = (first + take_frames * channels).min(audio.samples.len());
    DecodedAudio {
        sample_rate: audio.sample_rate,
        channels,
        samples: audio.samples[first..end].to_vec(),
    }
}

/// Open `path` and prepare its first audio track for decoding.
fn open_audio_track(
    path: &Path,
) -> Result<(
    Box<dyn FormatReader>,
    u32,
    CodecParameters,
    Box<dyn Decoder>,
)> {
    let format = open_and_probe(path)?;
    let (track_id, params) = {
        let track = pick_audio_track(format.tracks())
            .ok_or_else(|| anyhow!("no audio track in {}", path.display()))?;
        (track.id, track.codec_params.clone())
    };
    let decoder = symphonia::default::get_codecs()
        .make(&params, &DecoderOptions::default())
        .map_err(|err| anyhow!("unsupported audio codec: {err}"))?;
    Ok((format, track_id, params, decoder))
}

fn decode_audio_window(
    path: &Path,
    start_seconds: f64,
    max_seconds: f64,
) -> Result<DecodedAudio> {
    let (mut format, track_id, params, mut decoder) = open_audio_track(path)?;
    let mut out = new_decoded_audio(&params);
    decode_packets(
        &mut *format,
        &mut *decoder,
        track_id,
        params.time_base,
        start_seconds,
        max_seconds,
        &mut out,
    )?;
    Ok(out)
}

fn decode_audio_seeked(
    path: &Path,
    start_seconds: f64,
    max_seconds: f64,
) -> Result<DecodedAudio> {
    let (mut format, track_id, params, mut decoder) = open_audio_track(path)?;
    format.seek(
        SeekMode::Accurate,
        SeekTo::Time {
            time: start_seconds.into(),
            track_id: Some(track_id),
        },
    )
    .map_err(|err| anyhow!("seek failed: {err}"))?;
    let mut out = new_decoded_audio(&params);
    decode_packets(
        &mut *format,
        &mut *decoder,
        track_id,
        params.time_base,
        start_seconds,
        max_seconds,
        &mut out,
    )?;
    Ok(out)
}

fn new_decoded_audio(params: &CodecParameters) -> DecodedAudio {
    DecodedAudio {
        sample_rate: params.sample_rate.unwrap_or(48_000),
        channels: params
            .channels
            .map(|channels| channels.count())
            .unwrap_or(2),
        samples: Vec::new(),
    }
}

/// Decode packets until `max_seconds` of output is collected, dropping frames
/// that precede `skip_until` (the source in point).
#[allow(clippy::too_many_arguments)]
fn decode_packets(
    format: &mut dyn FormatReader,
    decoder: &mut dyn Decoder,
    track_id: u32,
    time_base: Option<TimeBase>,
    skip_until: f64,
    max_seconds: f64,
    out: &mut DecodedAudio,
) -> Result<()> {
    let limit = max_seconds.clamp(0.1, MAX_DECODE_SECONDS);
    let mut max_frames = (limit * out.sample_rate as f64) as u64;
    let mut written_frames = 0u64;

    loop {
        if written_frames >= max_frames {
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

        // After a seek the first packets can still start before the in point.
        let packet_start = time_base.map(|base| {
            let time = base.calc_time(packet.ts());
            time.seconds as f64 + time.frac
        });

        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                let frames = decoded.frames();
                if frames == 0 {
                    continue;
                }
                // The decoder may report a different layout than the container
                // advertised; trust the decoded buffer from the first packet on.
                out.sample_rate = spec.rate;
                out.channels = spec.channels.count().max(1);
                max_frames = (limit * out.sample_rate as f64) as u64;

                let mut buffer = SampleBuffer::<f32>::new(frames as u64, spec);
                buffer.copy_interleaved_ref(decoded);

                let channels = out.channels;
                let total_frames = buffer.samples().len() / channels;
                let mut first_frame = 0usize;
                if let Some(packet_start) = packet_start.filter(|start| *start < skip_until) {
                    let drop = ((skip_until - packet_start) * out.sample_rate as f64)
                        .ceil()
                        .max(0.0) as usize;
                    first_frame = drop.min(total_frames);
                }

                let remaining = max_frames.saturating_sub(written_frames) as usize;
                let take = total_frames.saturating_sub(first_frame).min(remaining);
                if take == 0 {
                    continue;
                }
                let start = first_frame * channels;
                out.samples
                    .extend_from_slice(&buffer.samples()[start..start + take * channels]);
                written_frames += take as u64;
            }
            Err(Error::DecodeError(_)) => continue,
            Err(Error::IoError(ref err)) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
                break;
            }
            Err(Error::ResetRequired) => break,
            Err(err) => return Err(anyhow!("audio decode failed: {err}")),
        }
    }

    Ok(())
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

    #[test]
    fn slice_decoded_takes_requested_window() {
        let audio = DecodedAudio {
            sample_rate: 10,
            channels: 1,
            samples: (0..100).map(|value| value as f32).collect(),
        };
        let sliced = slice_decoded(&audio, 2.0, 3.0);
        assert_eq!(sliced.samples.len(), 30);
        assert_eq!(sliced.samples[0], 20.0);
        assert_eq!(sliced.samples[29], 49.0);
        // A window past the end simply yields no samples.
        assert!(slice_decoded(&audio, 50.0, 3.0).samples.is_empty());
    }
}
