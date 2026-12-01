use anyhow::{anyhow, Result};

/// Audio layout requested for the muxed AAC track.
#[cfg(windows)]
pub use crate::mf_encode::AudioSpec;

/// Audio layout requested for the muxed AAC track (unused off Windows, where
/// there is no Media Foundation encoder).
#[cfg(not(windows))]
#[derive(Debug, Clone, Copy)]
pub struct AudioSpec {
    pub sample_rate: u32,
    pub channels: u16,
}

/// Streaming H.264/MP4 encoder.
///
/// Encoding goes through the Media Foundation sink writer, which uses the
/// H.264 encoder built into Windows. There is no external process: frames are
/// converted to bottom-up BGRA in memory and handed to the sink writer.
///
/// H.264 requires even dimensions, so odd project sizes are cropped by one row
/// or column. The composition is still rendered at its full size; only the
/// encoded frame loses the last pixel.
pub struct VideoEncoder {
    #[cfg(windows)]
    inner: crate::mf_encode::MfVideoEncoder,
    input_width: u32,
    input_height: u32,
    encoded_width: u32,
    encoded_height: u32,
    frame_len: usize,
    /// Reused buffer for the odd-dimension crop.
    scratch: Vec<u8>,
    frames_written: u64,
}

impl VideoEncoder {
    /// Prepare an encoder that receives `width * height * 4` bytes per frame at
    /// `fps`. `crf` is a quality hint (lower is better); `preset` is accepted
    /// for API compatibility but has no effect.
    pub fn create(
        path: &std::path::Path,
        width: u32,
        height: u32,
        fps: f64,
        crf: u8,
        preset: &str,
    ) -> Result<Self> {
        Self::create_with_audio(path, width, height, fps, crf, preset, None)
    }

    /// Same as [`Self::create`], optionally muxing an AAC audio track fed by
    /// [`Self::write_audio`].
    pub fn create_with_audio(
        path: &std::path::Path,
        width: u32,
        height: u32,
        fps: f64,
        crf: u8,
        preset: &str,
        audio: Option<AudioSpec>,
    ) -> Result<Self> {
        let input_width = width.max(2);
        let input_height = height.max(2);
        let fps = fps.max(1.0);
        let frame_len = input_width as usize * input_height as usize * 4;
        let encoded_width = (input_width & !1).max(2);
        let encoded_height = (input_height & !1).max(2);
        let bitrate = target_bitrate(encoded_width, encoded_height, fps, crf);

        #[cfg(windows)]
        {
            let inner = crate::mf_encode::MfVideoEncoder::create_with_audio(
                path,
                encoded_width,
                encoded_height,
                fps,
                bitrate,
                audio,
            )
            .map_err(|error| anyhow!("H.264 encoder unavailable: {error}"))?;

            Ok(Self {
                inner,
                input_width,
                input_height,
                encoded_width,
                encoded_height,
                frame_len,
                scratch: Vec::new(),
                frames_written: 0,
            })
        }

        #[cfg(not(windows))]
        {
            let _ = (path, fps, bitrate, audio);
            Err(anyhow!("H.264 export requires Windows Media Foundation"))
        }
    }

    /// Write one RGBA8 frame. Must match the dimensions passed to `create`.
    pub fn write_frame(&mut self, rgba: &[u8]) -> Result<()> {
        if rgba.len() != self.frame_len {
            return Err(anyhow!(
                "expected {} bytes per frame, got {}",
                self.frame_len,
                rgba.len()
            ));
        }

        #[cfg(windows)]
        {
            if self.encoded_width == self.input_width && self.encoded_height == self.input_height {
                self.inner.write_frame(rgba)?;
            } else {
                let src_stride = self.input_width as usize * 4;
                let dst_stride = self.encoded_width as usize * 4;
                self.scratch.resize(dst_stride * self.encoded_height as usize, 0);
                for row in 0..self.encoded_height as usize {
                    let src = row * src_stride;
                    let dst = row * dst_stride;
                    self.scratch[dst..dst + dst_stride]
                        .copy_from_slice(&rgba[src..src + dst_stride]);
                }
                self.inner.write_frame(&self.scratch)?;
            }
        }

        #[cfg(not(windows))]
        let _ = rgba;

        self.frames_written += 1;
        Ok(())
    }

    /// Write one block of interleaved stereo `f32` audio. Ignored when the
    /// encoder has no audio stream.
    pub fn write_audio(&mut self, interleaved: &[f32]) -> Result<()> {
        #[cfg(windows)]
        {
            self.inner.write_audio(interleaved)?;
        }

        #[cfg(not(windows))]
        let _ = interleaved;

        Ok(())
    }

    /// Close the stream, finish the file, and surface any encoder error.
    /// Returns the number of frames written.
    pub fn finish(mut self) -> Result<u64> {
        #[cfg(windows)]
        self.inner.finish()?;

        Ok(self.frames_written)
    }

    /// Stop immediately (used for cancellation). The caller is responsible for
    /// deleting the partial output file.
    pub fn abort(self) {
        // Dropping the sink writer releases the partial file; the caller
        // removes it.
    }
}

/// Map the old x264 CRF scale onto a target bitrate.
///
/// `crf` 18-28 is the useful range in the UI. Lower values spend more bits;
/// the cap keeps the encoder from being asked for absurd rates on 4K output.
fn target_bitrate(width: u32, height: u32, fps: f64, crf: u8) -> u64 {
    let bits_per_pixel = (0.30 - crf as f64 * 0.008).clamp(0.02, 0.30);
    let bits_per_second = width as f64 * height as f64 * fps * bits_per_pixel;
    bits_per_second.clamp(1_000_000.0, 80_000_000.0) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bitrate_scales_with_resolution_and_quality() {
        let hd = target_bitrate(1920, 1080, 30.0, 20);
        let uhd = target_bitrate(3840, 2160, 30.0, 20);
        assert!(uhd > hd * 3);
        assert!(target_bitrate(1280, 720, 30.0, 18) > target_bitrate(1280, 720, 30.0, 28));
        assert!(target_bitrate(7680, 4320, 120.0, 1) <= 80_000_000);
    }

    #[test]
    fn odd_dimensions_round_down_to_even() {
        assert_eq!(1919 & !1, 1918);
        assert_eq!(1081 & !1, 1080);
        assert_eq!(2 & !1, 2);
    }
}
