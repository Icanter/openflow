use anyhow::{Context, Result};
use image::imageops::FilterType;
use image::GenericImageView;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

/// Images larger than this on either axis are downscaled on decode so the
/// preview compositor never works with multi-megapixel sources.
const MAX_DECODE_DIM: u32 = 2048;
const CACHE_LIMIT: usize = 32;

#[derive(Debug, Clone)]
pub struct MediaInfo {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub fps: f64,
}

#[derive(Debug)]
pub struct DecodedImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct CacheEntry {
    modified: Option<SystemTime>,
    image: Arc<DecodedImage>,
}

static IMAGE_CACHE: OnceLock<Mutex<HashMap<PathBuf, CacheEntry>>> = OnceLock::new();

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

/// Probe basic media metadata. Real video probing arrives with the ffmpeg
/// integration; images get their true dimensions immediately.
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

    // Placeholder video metadata until ffmpeg decoding lands.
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
}
