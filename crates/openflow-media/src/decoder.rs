use anyhow::{anyhow, Context, Result};
use image::imageops::FilterType;
use image::GenericImageView;
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

/// Images larger than this on either axis are downscaled on decode so the
/// preview compositor never works with multi-megapixel sources.
const MAX_DECODE_DIM: u32 = 2048;
const CACHE_LIMIT: usize = 32;

/// Video frames are decoded at most this wide for the software preview. Full
/// resolution frames would cost far too much memory in the per-frame cache.
const VIDEO_PREVIEW_WIDTH: u32 = 640;
const VIDEO_HQ_MAX_DIM: u32 = 2048;
const VIDEO_CACHE_LIMIT: usize = 40;

#[derive(Debug, Clone)]
pub struct MediaInfo {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub fps: f64,
}

#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct CacheEntry {
    modified: Option<SystemTime>,
    image: Arc<DecodedImage>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct VideoCacheKey {
    path: PathBuf,
    time_ms: i64,
    width: u32,
}

static IMAGE_CACHE: OnceLock<Mutex<HashMap<PathBuf, CacheEntry>>> = OnceLock::new();
static VIDEO_CACHE: OnceLock<Mutex<HashMap<VideoCacheKey, Arc<DecodedImage>>>> = OnceLock::new();
static PROBE_CACHE: OnceLock<Mutex<HashMap<PathBuf, MediaInfo>>> = OnceLock::new();
static FFMPEG_PATH: OnceLock<PathBuf> = OnceLock::new();
static FFMPEG_LOCK: Mutex<()> = Mutex::new(());

/// Point the decoder at a bundled ffmpeg executable. When unset, the decoder
/// falls back to `ffmpeg` on `PATH`.
pub fn set_ffmpeg_path(path: PathBuf) {
    let _ = FFMPEG_PATH.set(path);
}

pub fn ffmpeg_path() -> Option<&'static Path> {
    FFMPEG_PATH.get().map(|path| path.as_path())
}

pub fn is_ffmpeg_configured() -> bool {
    FFMPEG_PATH.get().is_some()
}

fn ffmpeg_program() -> OsString {
    match FFMPEG_PATH.get() {
        Some(path) => path.clone().into_os_string(),
        None => OsString::from("ffmpeg"),
    }
}

pub(crate) fn ffmpeg_command() -> Command {
    let mut command = Command::new(ffmpeg_program());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Keep console windows from flashing when the app spawns ffmpeg.
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn extension_lower(path: &Path) -> Option<String> {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
}

pub fn is_image_path(path: &Path) -> bool {
    matches!(
        extension_lower(path).as_deref(),
        Some("png")
            | Some("jpg")
            | Some("jpeg")
            | Some("webp")
            | Some("bmp")
            | Some("gif")
            | Some("tif")
            | Some("tiff")
    )
}

pub fn is_video_path(path: &Path) -> bool {
    matches!(
        extension_lower(path).as_deref(),
        Some("mp4")
            | Some("mov")
            | Some("mkv")
            | Some("webm")
            | Some("avi")
            | Some("m4v")
            | Some("wmv")
    )
}

/// Probe basic media metadata. Images report their true dimensions; videos are
/// inspected through ffmpeg when it is available, otherwise a 1080p/10s
/// placeholder is returned so importing still works.
pub fn probe(path: &Path) -> Result<MediaInfo> {
    if is_image_path(path) {
        let (width, height) = image::image_dimensions(path)
            .with_context(|| format!("failed to read image dimensions: {}", path.display()))?;
        return Ok(MediaInfo {
            width,
            height,
            duration: 5.0,
            fps: 0.0,
        });
    }

    if is_video_path(path) {
        if let Ok(info) = probe_video(path) {
            return Ok(info);
        }
    }

    Ok(MediaInfo {
        width: 1920,
        height: 1080,
        duration: 10.0,
        fps: 30.0,
    })
}

/// Decode an image file to RGBA8, with an mtime-aware in-memory cache so the
/// compositor does not re-decode on every frame.
pub fn decode_image(path: &Path) -> Result<Arc<DecodedImage>> {
    let modified = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok();

    let cache = IMAGE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(entry) = guard.get(path) {
            if entry.modified == modified {
                return Ok(entry.image.clone());
            }
        }
    }

    let mut img = image::open(path)
        .with_context(|| format!("failed to decode image: {}", path.display()))?;

    let (width, height) = img.dimensions();
    if width > MAX_DECODE_DIM || height > MAX_DECODE_DIM {
        img = img.resize(MAX_DECODE_DIM, MAX_DECODE_DIM, FilterType::Triangle);
    }

    let rgba = img.to_rgba8();
    let decoded = Arc::new(DecodedImage {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    });

    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= CACHE_LIMIT {
            // Evict an arbitrary entry that is not the one being refreshed.
            if let Some(key) = guard.keys().find(|k| k.as_path() != path).cloned() {
                guard.remove(&key);
            }
        }
        guard.insert(
            path.to_path_buf(),
            CacheEntry {
                modified,
                image: decoded.clone(),
            },
        );
    }

    Ok(decoded)
}

/// Extract a single video frame at `time` seconds and return it as RGBA8.
/// Frames are downscaled to `VIDEO_PREVIEW_WIDTH` (or `max_width` if smaller)
/// and cached, so scrubbing does not re-run decode work for a frame we already
/// have. Media Foundation is tried first; ffmpeg remains the fallback for
/// containers or codecs the OS cannot handle.
pub fn decode_video_frame(
    path: &Path,
    time: f64,
    max_width: u32,
) -> Result<Arc<DecodedImage>> {
    let target_width = max_width.min(VIDEO_PREVIEW_WIDTH).max(1);
    let key = VideoCacheKey {
        path: path.to_path_buf(),
        time_ms: (time * 1000.0).round() as i64,
        width: target_width,
    };

    if let Some(frame) = video_cache_get(&key) {
        return Ok(frame);
    }

    #[cfg(windows)]
    if let Ok(image) = crate::mf::decode_frame(path, time, target_width) {
        let frame = Arc::new(image);
        video_cache_insert(key, frame.clone());
        return Ok(frame);
    }

    #[cfg(windows)]
    if let Ok(image) = crate::native::decode_frame(path, time, target_width) {
        let frame = Arc::new(image);
        video_cache_insert(key, frame.clone());
        return Ok(frame);
    }

    let plan = plan_frame(path, time, target_width)?;
    let key = VideoCacheKey {
        path: path.to_path_buf(),
        time_ms: (plan.time * 1000.0).round() as i64,
        width: plan.width,
    };

    if let Some(frame) = video_cache_get(&key) {
        return Ok(frame);
    }

    let frame = extract_video_frame(path, &plan)?;
    video_cache_insert(key, frame.clone());
    Ok(frame)
}

/// Extract a single video frame at up to `VIDEO_HQ_MAX_DIM` wide without
/// caching. Used by the exporter, where output resolution matters more than
/// repeated scrubbing and frames are never revisited.
pub fn decode_video_frame_hq(
    path: &Path,
    time: f64,
    max_width: u32,
) -> Result<Arc<DecodedImage>> {
    let target_width = max_width.min(VIDEO_HQ_MAX_DIM).max(1);

    #[cfg(windows)]
    if let Ok(image) = crate::mf::decode_frame(path, time, target_width) {
        return Ok(Arc::new(image));
    }

    #[cfg(windows)]
    if let Ok(image) = crate::native::decode_frame(path, time, target_width) {
        return Ok(Arc::new(image));
    }

    let plan = plan_frame(path, time, target_width)?;
    extract_video_frame(path, &plan)
}

fn video_cache_insert(key: VideoCacheKey, frame: Arc<DecodedImage>) {
    if let Ok(mut cache) = VIDEO_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
    {
        if cache.len() >= VIDEO_CACHE_LIMIT {
            if let Some(oldest) = cache.keys().next().cloned() {
                cache.remove(&oldest);
            }
        }
        cache.insert(key, frame);
    }
}

struct FramePlan {
    time: f64,
    width: u32,
    height: u32,
}

fn plan_frame(path: &Path, time: f64, target_width: u32) -> Result<FramePlan> {
    let info = probe_video(path)?;
    let src_w = info.width.max(1);
    let src_h = info.height.max(1);
    let width = src_w.min(target_width.max(1));
    let height = ((src_h as f64) * (width as f64 / src_w as f64))
        .round()
        .max(1.0) as u32;

    let fps = if info.fps > 0.0 { info.fps } else { 30.0 };
    let max_time = if info.duration > 0.0 {
        (info.duration - 1.0 / fps).max(0.0)
    } else {
        f64::MAX
    };

    Ok(FramePlan {
        time: time.clamp(0.0, max_time),
        width,
        height,
    })
}

fn extract_video_frame(path: &Path, plan: &FramePlan) -> Result<Arc<DecodedImage>> {
    // Serialize ffmpeg invocations: a burst of preview requests must not spawn
    // a dozen processes at once.
    let _guard = FFMPEG_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());

    let output = ffmpeg_command()
        .args(["-v", "error", "-nostdin", "-noautorotate"])
        .arg("-ss")
        .arg(format!("{:.3}", plan.time))
        .arg("-i")
        .arg(path)
        .args(["-frames:v", "1", "-an", "-sn", "-dn"])
        .arg("-vf")
        .arg(format!("scale={}:{}", plan.width, plan.height))
        .args(["-f", "rawvideo", "-pix_fmt", "rgba", "pipe:1"])
        .output()
        .context("failed to launch ffmpeg for video decode")?;

    if !output.status.success() {
        return Err(anyhow!(
            "ffmpeg could not decode {}: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }

    let expected = plan.width as usize * plan.height as usize * 4;
    if output.stdout.len() < expected {
        return Err(anyhow!(
            "ffmpeg returned {} bytes for {} (expected {expected})",
            output.stdout.len(),
            path.display()
        ));
    }

    Ok(Arc::new(DecodedImage {
        width: plan.width,
        height: plan.height,
        rgba: output.stdout[..expected].to_vec(),
    }))
}

fn video_cache_get(key: &VideoCacheKey) -> Option<Arc<DecodedImage>> {
    VIDEO_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .ok()
        .and_then(|cache| cache.get(key).cloned())
}

fn probe_video(path: &Path) -> Result<MediaInfo> {
    if let Ok(cache) = PROBE_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
    {
        if let Some(info) = cache.get(path) {
            return Ok(info.clone());
        }
    }

    #[cfg(windows)]
    if let Some(info) = crate::native::probe(path) {
        if let Ok(mut cache) = PROBE_CACHE
            .get_or_init(|| Mutex::new(HashMap::new()))
            .lock()
        {
            cache.insert(path.to_path_buf(), info.clone());
        }
        return Ok(info);
    }

    let output = ffmpeg_command()
        .args(["-hide_banner", "-nostdin", "-i"])
        .arg(path)
        .output()
        .context("failed to launch ffmpeg (bundle resources/ffmpeg.exe or set OPENFLOW_FFMPEG)")?;

    let stderr = String::from_utf8_lossy(&output.stderr);
    let info = parse_ffmpeg_probe(&stderr)
        .ok_or_else(|| anyhow!("could not parse ffmpeg metadata for {}", path.display()))?;

    if let Ok(mut cache) = PROBE_CACHE
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
    {
        cache.insert(path.to_path_buf(), info.clone());
    }

    Ok(info)
}

fn parse_ffmpeg_probe(stderr: &str) -> Option<MediaInfo> {
    let (width, height, fps) = parse_video_line(stderr)?;
    Some(MediaInfo {
        width,
        height,
        duration: parse_duration(stderr).unwrap_or(10.0),
        fps,
    })
}

fn parse_video_line(stderr: &str) -> Option<(u32, u32, f64)> {
    for line in stderr.lines() {
        if !line.contains("Video:") {
            continue;
        }
        if let Some((width, height)) = find_resolution(line) {
            return Some((width, height, find_fps(line).unwrap_or(30.0)));
        }
    }
    None
}

fn parse_duration(stderr: &str) -> Option<f64> {
    const MARKER: &str = "Duration: ";
    let start = stderr.find(MARKER)? + MARKER.len();
    let rest = &stderr[start..];
    let end = rest.find(',')?;
    parse_timestamp(rest[..end].trim())
}

fn parse_timestamp(stamp: &str) -> Option<f64> {
    let mut parts = stamp.split(':');
    let hours: f64 = parts.next()?.trim().parse().ok()?;
    let minutes: f64 = parts.next()?.trim().parse().ok()?;
    let seconds: f64 = parts.next()?.trim().parse().ok()?;
    Some(hours * 3600.0 + minutes * 60.0 + seconds)
}

/// Find a `WIDTHxHEIGHT` token, ignoring small stream-id matches like `0x1`.
fn find_resolution(text: &str) -> Option<(u32, u32)> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let width_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i < bytes.len() && (bytes[i] == b'x' || bytes[i] == b'X') {
            let height_start = i + 1;
            let mut j = height_start;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            let width = text[width_start..i].parse::<u32>().ok();
            let height = text[height_start..j].parse::<u32>().ok();
            if let (Some(width), Some(height)) = (width, height) {
                if width >= 16 && height >= 16 {
                    return Some((width, height));
                }
            }
            i = j;
        }
    }
    None
}

fn find_fps(text: &str) -> Option<f64> {
    for marker in [" fps", " tbr"] {
        if let Some(index) = text.find(marker) {
            let prefix = &text[..index];
            let token = prefix
                .rsplit(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
                .next()
                .unwrap_or("");
            let cleaned = token.replace(',', ".");
            if let Ok(value) = cleaned.parse::<f64>() {
                if value > 0.0 {
                    return Some(value);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_png_roundtrip() {
        let dir = std::env::temp_dir().join("openflow_media_test");
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("roundtrip.png");

        let img = image::RgbaImage::from_pixel(4, 3, image::Rgba([255, 0, 0, 255]));
        img.save(&path).expect("write test png");

        let decoded = decode_image(&path).expect("decode");
        assert_eq!(decoded.width, 4);
        assert_eq!(decoded.height, 3);
        assert_eq!(&decoded.rgba[0..4], &[255, 0, 0, 255]);
    }

    #[test]
    fn classifies_extensions() {
        assert!(is_image_path(Path::new("shot.PNG")));
        assert!(is_image_path(Path::new("photo.jpeg")));
        assert!(is_video_path(Path::new("clip.MP4")));
        assert!(!is_video_path(Path::new("clip.png")));
    }

    #[test]
    fn parses_ffmpeg_probe_metadata() {
        let stderr = r#"Input #0, mov,mp4,m4a,3gp,3g2,mj2, from 'clip.mp4':
  Duration: 00:00:10.03, start: 0.000000, bitrate: 1234 kb/s
  Stream #0:0[0x1](und): Video: h264 (High), yuv420p(progressive), 1920x1080 [SAR 1:1 DAR 16:9], 30 fps, 30 tbr, 15360 tbn
"#;
        let info = parse_ffmpeg_probe(stderr).expect("parse metadata");
        assert_eq!(info.width, 1920);
        assert_eq!(info.height, 1080);
        assert!((info.duration - 10.03).abs() < 0.01);
        assert!((info.fps - 30.0).abs() < 0.01);
    }

    #[test]
    fn ignores_hex_stream_ids_in_resolution_scan() {
        let line = "Stream #0:0[0x1](und): Video: h264, 1280x720, 29.97 fps, 29.97 tbr";
        assert_eq!(find_resolution(line), Some((1280, 720)));
        assert!((find_fps(line).unwrap() - 29.97).abs() < 0.01);
    }

    #[test]
    fn parses_timestamps() {
        assert!((parse_timestamp("00:00:05.50").unwrap() - 5.5).abs() < 1e-6);
        assert!((parse_timestamp("01:02:03.25").unwrap() - 3723.25).abs() < 1e-6);
        assert!(parse_timestamp("N/A").is_none());
    }
}
