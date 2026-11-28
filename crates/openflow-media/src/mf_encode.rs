//! In-process H.264/MP4 encoding through Windows Media Foundation.
//!
//! Media Foundation ships with Windows, so exports no longer need a bundled
//! ffmpeg process. The sink writer accepts RGBA frames (converted to bottom-up
//! BGRA here), inserts the OS colour converter, and encodes with the built-in
//! H.264 encoder MFT.
//!
//! Every call runs on the export worker thread. Media Foundation is started
//! once per process; COM is initialized per thread because apartment state is
//! thread-local.

use anyhow::{anyhow, Result};
use std::path::Path;
use std::sync::OnceLock;

use windows::core::{GUID, HSTRING};
use windows::Win32::Media::MediaFoundation::{
    eAVEncH264VProfile_High, IMFAttributes, IMFByteStream, IMFMediaType, IMFSample, IMFSinkWriter,
    MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample, MFCreateSinkWriterFromURL,
    MFMediaType_Video, MFStartup, MFVideoFormat_H264, MFVideoFormat_RGB32,
    MFVideoInterlace_Progressive, MF_MT_AVG_BITRATE, MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_MPEG2_PROFILE,
    MF_MT_PIXEL_ASPECT_RATIO, MF_MT_SUBTYPE, MFSTARTUP_FULL, MF_VERSION,
};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

/// Streaming H.264/MP4 encoder backed by the Windows Media Foundation sink
/// writer. The public surface mirrors the ffmpeg encoder so the export job can
/// use either backend.
pub struct MfVideoEncoder {
    writer: IMFSinkWriter,
    stream: u32,
    width: u32,
    height: u32,
    fps: f64,
    frame_index: i64,
    finished: bool,
}

impl MfVideoEncoder {
    /// Open an MP4 sink writer and configure an RGB32 input feeding the H.264
    /// encoder. Returns an error when Media Foundation is unavailable or the
    /// requested resolution/codec is unsupported; the caller then falls back to
    /// ffmpeg.
    pub fn create(path: &Path, width: u32, height: u32, fps: f64, bitrate: u64) -> Result<Self> {
        ensure_com();
        ensure_platform()?;

        let width = width.max(2);
        let height = height.max(2);
        let fps = fps.clamp(1.0, 240.0);
        let (rate_num, rate_den) = frame_rate(fps);
        let bitrate = bitrate.clamp(1_000_000, u32::MAX as u64) as u32;

        let output = create_media_type()?;
        set_guid(&output, &MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        set_guid(&output, &MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
        set_u32(&output, &MF_MT_AVG_BITRATE, bitrate)?;
        set_u32(
            &output,
            &MF_MT_INTERLACE_MODE,
            MFVideoInterlace_Progressive.0 as u32,
        )?;
        set_u64(&output, &MF_MT_FRAME_SIZE, pack_size(width, height))?;
        set_u64(&output, &MF_MT_FRAME_RATE, pack_rate(rate_num, rate_den))?;
        set_u64(&output, &MF_MT_PIXEL_ASPECT_RATIO, pack_rate(1, 1))?;
        set_u32(&output, &MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_High.0 as u32)?;

        let url = HSTRING::from(path);
        let writer = win("MFCreateSinkWriterFromURL", unsafe {
            MFCreateSinkWriterFromURL(
                &url,
                None::<&IMFByteStream>,
                None::<&IMFAttributes>,
            )
        })?;
        let stream = win("AddStream", unsafe { writer.AddStream(&output) })?;

        let input = create_media_type()?;
        set_guid(&input, &MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        set_guid(&input, &MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        set_u32(
            &input,
            &MF_MT_INTERLACE_MODE,
            MFVideoInterlace_Progressive.0 as u32,
        )?;
        set_u64(&input, &MF_MT_FRAME_SIZE, pack_size(width, height))?;
        set_u64(&input, &MF_MT_FRAME_RATE, pack_rate(rate_num, rate_den))?;
        set_u64(&input, &MF_MT_PIXEL_ASPECT_RATIO, pack_rate(1, 1))?;
        // Media Foundation stores stride as a signed value: positive means the
        // image is top-down, negative bottom-up. RGB32's historical default is
        // bottom-up, so declare a negative stride and fill rows in reverse.
        // Pinning the sign keeps the colour converter from guessing.
        set_u32(
            &input,
            &MF_MT_DEFAULT_STRIDE,
            width.saturating_mul(4).wrapping_neg(),
        )?;

        win("SetInputMediaType", unsafe {
            writer.SetInputMediaType(stream, &input, None::<&IMFAttributes>)
        })?;
        win("BeginWriting", unsafe { writer.BeginWriting() })?;

        Ok(Self {
            writer,
            stream,
            width,
            height,
            fps,
            frame_index: 0,
            finished: false,
        })
    }

    /// Write one top-down RGBA8 frame.
    pub fn write_frame(&mut self, rgba: &[u8]) -> Result<()> {
        let frame_len = self.width as usize * self.height as usize * 4;
        if rgba.len() != frame_len {
            return Err(anyhow!(
                "expected {} bytes per frame, got {}",
                frame_len,
                rgba.len()
            ));
        }

        let buffer = win("MFCreateMemoryBuffer", unsafe {
            MFCreateMemoryBuffer(frame_len as u32)
        })?;
        let mut data: *mut u8 = std::ptr::null_mut();
        let mut capacity = 0u32;
        win("lock frame buffer", unsafe {
            buffer.Lock(&mut data, Some(&mut capacity), None)
        })?;
        let converted = self.fill_buffer(data, capacity as usize, rgba);
        let _ = unsafe { buffer.Unlock() };
        converted?;

        win("SetCurrentLength", unsafe {
            buffer.SetCurrentLength(frame_len as u32)
        })?;

        let sample = win("MFCreateSample", unsafe { MFCreateSample() })?;
        win("AddBuffer", unsafe { sample.AddBuffer(&buffer) })?;

        let duration = (10_000_000.0 / self.fps).round().max(1.0) as i64;
        let time = (self.frame_index as f64 * 10_000_000.0 / self.fps).round() as i64;
        win("SetSampleTime", unsafe { sample.SetSampleTime(time) })?;
        win("SetSampleDuration", unsafe {
            sample.SetSampleDuration(duration)
        })?;
        win("WriteSample", unsafe {
            self.writer.WriteSample(self.stream, &sample)
        })?;

        self.frame_index += 1;
        Ok(())
    }

    /// Finalize the MP4 (writes the index) and release the sink writer.
    pub fn finish(&mut self) -> Result<()> {
        if self.finished {
            return Ok(());
        }
        win("Finalize", unsafe { self.writer.Finalize() })?;
        self.finished = true;
        Ok(())
    }

    /// Convert top-down RGBA rows into the bottom-up BGRA layout RGB32 expects.
    fn fill_buffer(&self, destination: *mut u8, capacity: usize, rgba: &[u8]) -> Result<()> {
        let row_bytes = self.width as usize * 4;
        let frame_len = row_bytes * self.height as usize;
        if destination.is_null() {
            return Err(anyhow!("Media Foundation returned a null frame buffer"));
        }
        if capacity < frame_len {
            return Err(anyhow!(
                "Media Foundation frame buffer is too small: {capacity} < {frame_len}"
            ));
        }

        let output = unsafe { std::slice::from_raw_parts_mut(destination, frame_len) };
        convert_rgba_to_bgra(output, rgba, row_bytes);
        Ok(())
    }
}

/// Convert top-down RGBA8 into bottom-up BGRA8 (the memory layout of
/// `MFVideoFormat_RGB32` with a negative stride). Rows are reversed and the
/// channels swap.
fn convert_rgba_to_bgra(output: &mut [u8], rgba: &[u8], row_bytes: usize) {
    let rows = rgba.len() / row_bytes;
    for y in 0..rows {
        let source = &rgba[y * row_bytes..(y + 1) * row_bytes];
        let target_row = rows - 1 - y;
        let target = &mut output[target_row * row_bytes..(target_row + 1) * row_bytes];
        for (out, pixel) in target.chunks_exact_mut(4).zip(source.chunks_exact(4)) {
            out[0] = pixel[2];
            out[1] = pixel[1];
            out[2] = pixel[0];
            out[3] = 255;
        }
    }
}

impl Drop for MfVideoEncoder {
    fn drop(&mut self) {
        // Dropping without `finish` (cancellation) leaves a partial file; the
        // export job deletes it. Releasing the sink writer closes the handles.
    }
}

fn create_media_type() -> Result<IMFMediaType> {
    win("MFCreateMediaType", unsafe { MFCreateMediaType() })
}

fn set_guid(media_type: &IMFMediaType, key: &GUID, value: &GUID) -> Result<()> {
    win("SetGUID", unsafe { media_type.SetGUID(key, value) })
}

fn set_u32(media_type: &IMFMediaType, key: &GUID, value: u32) -> Result<()> {
    win("SetUINT32", unsafe { media_type.SetUINT32(key, value) })
}

fn set_u64(media_type: &IMFMediaType, key: &GUID, value: u64) -> Result<()> {
    win("SetUINT64", unsafe { media_type.SetUINT64(key, value) })
}

fn pack_size(width: u32, height: u32) -> u64 {
    ((width as u64) << 32) | height as u64
}

fn pack_rate(numerator: u32, denominator: u32) -> u64 {
    ((numerator as u64) << 32) | denominator as u64
}

/// Express `fps` as a reduced integer ratio. Media Foundation stores frame
/// rates as a 32.32 fixed-point pair.
fn frame_rate(fps: f64) -> (u32, u32) {
    let scaled = (fps.clamp(1.0, 240.0) * 1000.0).round().max(1.0) as u32;
    let divisor = gcd(scaled, 1000);
    (scaled / divisor, 1000 / divisor)
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let remainder = a % b;
        a = b;
        b = remainder;
    }
    a.max(1)
}

/// Media Foundation startup is process-wide and reference counted; call it
/// once and leave it running for the lifetime of the app.
fn ensure_platform() -> Result<()> {
    static PLATFORM: OnceLock<Result<(), String>> = OnceLock::new();
    let result = PLATFORM.get_or_init(|| unsafe {
        MFStartup(MF_VERSION, MFSTARTUP_FULL).map_err(|error| error.to_string())
    });
    match result {
        Ok(()) => Ok(()),
        Err(message) => Err(anyhow!(message.clone())),
    }
}

/// COM apartment state is thread-local. Tokio's blocking pool does not
/// initialize COM, so do it here and tolerate a thread that is already set up.
fn ensure_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn win<T>(context: &str, result: windows::core::Result<T>) -> Result<T> {
    result.map_err(|error| anyhow!("{context}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_rates_reduce_to_integer_ratios() {
        assert_eq!(frame_rate(30.0), (30, 1));
        assert_eq!(frame_rate(60.0), (60, 1));
        assert_eq!(frame_rate(29.97), (2997, 100));
    }

    #[test]
    fn size_packing_matches_media_foundation_layout() {
        assert_eq!(pack_size(1920, 1080), (1920u64 << 32) | 1080);
        assert_eq!(pack_rate(30, 1), (30u64 << 32) | 1);
    }

    #[test]
    fn rgba_converts_to_bottom_up_bgra() {
        let rgba = [
            1, 2, 3, 4, 5, 6, 7, 8, // row 0
            9, 10, 11, 12, 13, 14, 15, 16, // row 1
        ];
        let mut output = [0u8; 16];
        convert_rgba_to_bgra(&mut output, &rgba, 8);
        assert_eq!(
            output,
            [
                11, 10, 9, 255, 15, 14, 13, 255, // row 1 comes first
                3, 2, 1, 255, 7, 6, 5, 255, // row 0 comes last
            ]
        );
    }
}
