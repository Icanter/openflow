//! Offline timeline mixing for export.
//!
//! The preview transport mixes decoded clips against the device clock in
//! `src-tauri/src/audio.rs`. Export needs the same math without a device, so
//! this module mirrors that mixer: linear interpolation for resampling, mono
//! sources duplicated to both channels, and the same per-clip gain and master
//! clamp. Keeping the two independent means the preview path stays untouched.

/// One decoded clip positioned on the timeline.
///
/// `samples` are interleaved at `sample_rate` with `channels` values per frame.
pub struct MixClip {
    pub samples: Vec<f32>,
    pub channels: usize,
    pub sample_rate: f64,
    pub start: f64,
    pub end: f64,
    pub gain: f32,
    /// Source seconds consumed per timeline second. `1.0` is normal speed.
    pub speed: f64,
}

/// Mix every clip covering `time` into a stereo pair.
///
/// Mirrors the preview mixer: a clip is silent outside `[start, end)`, linear
/// interpolation resamples the source to the timeline (advancing `speed` source
/// seconds per timeline second), mono sources feed both channels, and the
/// summed result is clamped to `[-1.0, 1.0]`.
pub fn mix_at(clips: &[MixClip], time: f64) -> (f32, f32) {
    let mut left = 0.0f32;
    let mut right = 0.0f32;
    for clip in clips {
        if time < clip.start || time >= clip.end {
            continue;
        }
        let channels = clip.channels.max(1);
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
        let next = if index + 1 < total_frames {
            index + 1
        } else {
            index
        };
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

/// Render `frames` stereo frames starting at `start_time`, returning interleaved
/// `left, right` pairs. Rendering in blocks keeps peak memory bounded during a
/// long export.
pub fn render_block(
    clips: &[MixClip],
    start_time: f64,
    frames: usize,
    sample_rate: u32,
) -> Vec<f32> {
    let rate = sample_rate.max(1) as f64;
    let mut output = Vec::with_capacity(frames * 2);
    for index in 0..frames {
        let (left, right) = mix_at(clips, start_time + index as f64 / rate);
        output.push(left);
        output.push(right);
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone_clip(start: f64, end: f64) -> MixClip {
        // 1 kHz-ish constant tone at 48 kHz, loud enough to survive the clamp.
        let sample_rate = 48_000.0;
        let frames = ((end - start) * sample_rate) as usize;
        let samples = (0..frames)
            .flat_map(|index| {
                let value = if index % 2 == 0 { 0.5 } else { -0.5 };
                [value, value]
            })
            .collect();
        MixClip {
            samples,
            channels: 2,
            sample_rate,
            start,
            end,
            gain: 1.0,
            speed: 1.0,
        }
    }

    #[test]
    fn clip_is_silent_before_its_start_and_audible_inside() {
        let clips = [tone_clip(1.0, 2.0)];
        assert_eq!(mix_at(&clips, 0.5), (0.0, 0.0));
        let (left, right) = mix_at(&clips, 1.5);
        assert!(left.abs() > 0.1);
        assert_eq!(left, right);
    }

    #[test]
    fn render_block_is_interleaved_stereo() {
        let clips = [tone_clip(0.0, 1.0)];
        let block = render_block(&clips, 0.5, 32, 48_000);
        assert_eq!(block.len(), 64);
        assert_eq!(block[0], block[1]);
        assert!(block[0].abs() > 0.1);
    }

    #[test]
    fn overlapping_clips_sum() {
        let clips = [tone_clip(0.0, 1.0), tone_clip(0.0, 1.0)];
        let (left, _) = mix_at(&clips, 0.25);
        assert!(left.abs() > 0.4);
        assert!(left <= 1.0);
    }

    #[test]
    fn speed_advances_the_source_faster() {
        // Mono ramp at 10 Hz; sample `i` has value `i * 0.01`.
        let sample_rate = 10.0;
        let samples: Vec<f32> = (0..40).map(|i| i as f32 * 0.01).collect();
        let clip = MixClip {
            samples,
            channels: 1,
            sample_rate,
            start: 0.0,
            end: 2.0,
            gain: 1.0,
            speed: 2.0,
        };
        // Half a timeline second consumes one source second (frame 10).
        let (left, _) = mix_at(&[clip], 0.5);
        assert!((left - 0.1).abs() < 1e-4);
    }
}
