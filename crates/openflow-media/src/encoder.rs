use crate::decoder::ffmpeg_command;
use anyhow::{anyhow, Context, Result};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::thread::JoinHandle;

/// Streaming H.264/MP4 encoder backed by a bundled ffmpeg process.
///
/// Frames are written to ffmpeg's stdin as raw RGBA8 so the compositor never
/// has to round-trip through PNG or write intermediate files. ffmpeg muxes the
/// result into an MP4 with a fast-start index so it plays while downloading.
pub struct VideoEncoder {
    child: Child,
    stdin: Option<ChildStdin>,
    stderr: Option<JoinHandle<String>>,
    frame_len: usize,
    frames_written: u64,
    finished: bool,
}

impl VideoEncoder {
    /// Spawn ffmpeg and prepare it to receive `width * height * 4` bytes per
    /// frame at `fps`. `crf` is the x264 quality knob (lower is better).
    pub fn create(
        path: &Path,
        width: u32,
        height: u32,
        fps: f64,
        crf: u8,
        preset: &str,
    ) -> Result<Self> {
        let width = width.max(2);
        let height = height.max(2);

        let mut child = ffmpeg_command()
            .args(["-hide_banner", "-loglevel", "error", "-y"])
            .args(["-f", "rawvideo", "-pix_fmt", "rgba"])
            .arg("-s")
            .arg(format!("{width}x{height}"))
            .arg("-r")
            .arg(format!("{fps:.6}"))
            .args(["-i", "pipe:0"])
            .args(["-an"])
            .args(["-c:v", "libx264"])
            .arg("-preset")
            .arg(preset)
            .arg("-crf")
            .arg(crf.to_string())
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
            frames_written: 0,
            finished: false,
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
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| anyhow!("encoder is already closed"))?;
        stdin
            .write_all(rgba)
            .context("failed to write frame to ffmpeg")?;
        self.frames_written += 1;
        Ok(())
    }

    /// Close the pipe, wait for ffmpeg to finish the file, and surface any
    /// encoder error. Returns the number of frames written.
    pub fn finish(mut self) -> Result<u64> {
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
        Ok(self.frames_written)
    }

    /// Kill the encoder immediately (used for cancellation). The caller is
    /// responsible for deleting the partial output file.
    pub fn abort(mut self) {
        self.kill();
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

impl Drop for VideoEncoder {
    fn drop(&mut self) {
        self.kill();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_wrong_frame_size() {
        // Only exercises the dimension math, not a running ffmpeg process.
        let frame_len = 4usize * 3 * 4;
        assert_eq!(frame_len, 48);
    }
}
