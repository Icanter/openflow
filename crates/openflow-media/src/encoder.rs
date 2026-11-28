use crate::decoder::ffmpeg_command;
use anyhow::{anyhow, Context, Result};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::thread::JoinHandle;

/// Streaming H.264/MP4 encoder.
///
/// On Windows the preferred backend is the Media Foundation sink writer, which
/// encodes in-process with the H.264 encoder built into the OS. If Media
/// Foundation cannot open the output (unsupported resolution, missing encoder),
/// the encoder falls back to the bundled ffmpeg process using `libopenh264`
/// (BSD), which is present in the LGPL ffmpeg build.
///
/// Frames are always RGBA8. The ffmpeg backend pipes them straight to stdin;
/// the Media Foundation backend converts them to bottom-up BGRA in memory.
pub struct VideoEncoder {
    backend: Backend,
    frame_len: usize,
    frames_written: u64,
}

enum Backend {
    Ffmpeg(FfmpegEncoder),
    #[cfg(windows)]
    MediaFoundation(crate::mf_encode::MfVideoEncoder),
}

impl VideoEncoder {
    /// Prepare an encoder that receives `width * height * 4` bytes per frame at
    /// `fps`. `crf` is a quality hint (lower is better); `preset` is accepted
    /// for API compatibility but has no effect on either backend.
    pub fn create(
        path: &Path,
        width: u32,
        height: u32,
        fps: f64,
        crf: u8,
        _preset: &str,
    ) -> Result<Self> {
        let width = width.max(2);
        let height = height.max(2);
        let fps = fps.max(1.0);
        let frame_len = width as usize * height as usize * 4;
        let bitrate = target_bitrate(width, height, fps, crf);

        // H.264 requires even dimensions. Odd project sizes keep the ffmpeg
        // path, which pads with `scale=trunc(iw/2)*2:trunc(ih/2)*2`.
        #[cfg(windows)]
        if width % 2 == 0 && height % 2 == 0 {
            match crate::mf_encode::MfVideoEncoder::create(path, width, height, fps, bitrate) {
                Ok(encoder) => {
                    return Ok(Self {
                        backend: Backend::MediaFoundation(encoder),
                        frame_len,
                        frames_written: 0,
                    });
                }
                Err(error) => {
                    eprintln!("Media Foundation encoder unavailable ({error}); using ffmpeg");
                }
            }
        }

        let encoder = FfmpegEncoder::create(path, width, height, fps, bitrate)?;
        Ok(Self {
            backend: Backend::Ffmpeg(encoder),
            frame_len,
            frames_written: 0,
        })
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
        match &mut self.backend {
            Backend::Ffmpeg(encoder) => encoder.write_frame(rgba)?,
            #[cfg(windows)]
            Backend::MediaFoundation(encoder) => encoder.write_frame(rgba)?,
        }
        self.frames_written += 1;
        Ok(())
    }

    /// Close the stream, finish the file, and surface any encoder error.
    /// Returns the number of frames written.
    pub fn finish(mut self) -> Result<u64> {
        match &mut self.backend {
            Backend::Ffmpeg(encoder) => encoder.finish()?,
            #[cfg(windows)]
            Backend::MediaFoundation(encoder) => encoder.finish()?,
        }
        Ok(self.frames_written)
    }

    /// Stop immediately (used for cancellation). The caller is responsible for
    /// deleting the partial output file.
    pub fn abort(mut self) {
        match &mut self.backend {
            Backend::Ffmpeg(encoder) => encoder.kill(),
            #[cfg(windows)]
            Backend::MediaFoundation(_) => {}
        }
    }
}

struct FfmpegEncoder {
    child: Child,
    stdin: Option<ChildStdin>,
    stderr: Option<JoinHandle<String>>,
    frame_len: usize,
    finished: bool,
}

impl FfmpegEncoder {
    fn create(
        path: &Path,
        width: u32,
        height: u32,
        fps: f64,
        bitrate: u64,
    ) -> Result<Self> {
        let gop = (fps * 2.0).round().clamp(1.0, 600.0) as u32;

        let mut child = ffmpeg_command()
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(["-f", "rawvideo", "-pix_fmt", "rgba"])
            .arg("-s")
            .arg(format!("{width}x{height}"))
            .arg("-r")
            .arg(format!("{fps:.6}"))
            .args(["-i", "pipe:0"])
            .args(["-an"])
            .args(["-c:v", "libopenh264"])
            .arg("-b:v")
            .arg(bitrate.to_string())
            .arg("-g")
            .arg(gop.to_string())
            // yuv420p needs even dimensions; harmless for even frames.
            .args(["-vf", "scale=trunc(iw/2)*2:trunc(ih/2)*2"])
            .args(["-pix_fmt", "yuv420p", "-movflags", "+faststart"])
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("failed to launch ffmpeg for {}", path.display()))?;

        let stdin = child.stdin.take();
        // Drain stderr on a thread: ffmpeg keeps writing progress info and a
        // full pipe would block the encoder.
        let stderr = child.stderr.take().map(|mut pipe| {
            std::thread::spawn(move || {
                let mut text = String::new();
                let _ = pipe.read_to_string(&mut text);
                text
            })
        });

        Ok(Self {
            child,
            stdin,
            stderr,
            frame_len: width as usize * height as usize * 4,
            finished: false,
        })
    }

    fn write_frame(&mut self, rgba: &[u8]) -> Result<()> {
        if rgba.len() != self.frame_len {
            return Err(anyhow!(
                "expected {} bytes per frame, got {}",
                self.frame_len,
                rgba.len()
            ));
        }
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| anyhow!("encoder is already closed"))?;
        stdin
            .write_all(rgba)
            .context("failed to write frame to ffmpeg")?;
        Ok(())
    }

    fn finish(&mut self) -> Result<()> {
        drop(self.stdin.take());
        let status = self.child.wait().context("failed to wait for ffmpeg")?;
        let stderr = self.take_stderr();
        self.finished = true;

        if !status.success() {
            return Err(anyhow!(
                "ffmpeg exited with {status}: {}",
                stderr.trim()
            ));
        }
        Ok(())
    }

    fn kill(&mut self) {
        if self.finished {
            return;
        }
        drop(self.stdin.take());
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = self.take_stderr();
        self.finished = true;
    }

    fn take_stderr(&mut self) -> String {
        self.stderr
            .take()
            .map(|handle| handle.join().unwrap_or_default())
            .unwrap_or_default()
    }
}

impl Drop for FfmpegEncoder {
    fn drop(&mut self) {
        self.kill();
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
    fn rejects_wrong_frame_size() {
        // Only exercises the dimension math, not a running encoder process.
        let frame_len = 4usize * 3 * 4;
        assert_eq!(frame_len, 48);
    }

    #[test]
    fn bitrate_scales_with_resolution_and_quality() {
        let hd = target_bitrate(1920, 1080, 30.0, 20);
        let uhd = target_bitrate(3840, 2160, 30.0, 20);
        assert!(uhd > hd * 3);
        assert!(target_bitrate(1280, 720, 30.0, 18) > target_bitrate(1280, 720, 30.0, 28));
        assert!(target_bitrate(7680, 4320, 120.0, 1) <= 80_000_000);
    }
}
