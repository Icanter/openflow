use anyhow::Result;
use std::path::Path;

pub struct MediaInfo {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub fps: f64,
}

pub fn probe(_path: &Path) -> Result<MediaInfo> {
    // Placeholder - will use ffmpeg-next
    Ok(MediaInfo { width: 1920, height: 1080, duration: 10.0, fps: 30.0 })
}