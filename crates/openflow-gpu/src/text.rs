//! Real text rasterization for `Text` layers.
//!
//! The compositor historically drew three placeholder bars for every text
//! layer. This module gives it real glyphs: it discovers a system font,
//! lays out multi-line centred text, and rasterizes a coverage mask that
//! the compositor tints and blends like any other RGBA block.
//!
//! Font discovery order:
//!   1. `OPENFLOW_FONT` environment variable (path to a .ttf/.otf)
//!   2. `<exe dir>/resources/Inter.ttf` (if a future bundle ships one)
//!   3. Common Windows system fonts (Segoe UI, Arial, Tahoma, Verdana)
//!   4. DejaVu Sans (Linux dev machines)
//!
//! When no font can be loaded the compositor falls back to the old
//! placeholder rendering, so text layers never break the preview.

use ab_glyph::{Font, FontRef, PxScale, ScaleFont, point};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

/// A rasterized block of text as 8-bit coverage.
pub struct TextMask {
    pub width: u32,
    pub height: u32,
    /// Row-major coverage values, `width * height` bytes.
    pub coverage: Vec<u8>,
}

/// Loaded font bytes, leaked once for the lifetime of the process.
fn font_bytes() -> Option<&'static [u8]> {
    static BYTES: OnceLock<Option<&'static [u8]>> = OnceLock::new();
    *BYTES.get_or_init(|| {
        let path = font_path()?;
        let bytes = std::fs::read(&path).ok()?;
        Some(Box::leak(bytes.into_boxed_slice()))
    })
}

fn font_path() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("OPENFLOW_FONT") {
        let path = PathBuf::from(custom);
        if path.exists() {
            return Some(path);
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("resources").join("Inter.ttf"));
            candidates.push(dir.join("Inter.ttf"));
        }
    }
    // Windows system fonts.
    for name in ["segoeui.ttf", "arial.ttf", "tahoma.ttf", "verdana.ttf"] {
        candidates.push(PathBuf::from(r"C:\Windows\Fonts").join(name));
    }
    // Linux fallbacks (dev machines).
    candidates.push(PathBuf::from(
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ));
    candidates.push(PathBuf::from("/usr/share/fonts/TTF/DejaVuSans.ttf"));

    candidates.into_iter().find(|p| p.exists())
}

/// Rasterize `text` at roughly `px` pixels tall, centred per line.
/// Results are cached by `(text, rounded px)`; returns `None` when no
/// usable font is available or the text is empty.
pub fn layout_mask(text: &str, px: f32) -> Option<Arc<TextMask>> {
    let px = px.clamp(4.0, 512.0);
    if text.trim().is_empty() {
        return None;
    }
    let key = (text.to_string(), px.round().max(1.0) as u32);
    let cache = cache();
    if let Ok(map) = cache.lock() {
        if let Some(hit) = map.get(&key) {
            return Some(hit.clone());
        }
    }

    let mask = Arc::new(rasterize(text, px)?);
    if let Ok(mut map) = cache.lock() {
        if map.len() >= 32 {
            map.clear();
        }
        map.insert(key, mask.clone());
    }
    Some(mask)
}

fn cache() -> &'static Mutex<HashMap<(String, u32), Arc<TextMask>>> {
    static CACHE: OnceLock<Mutex<HashMap<(String, u32), Arc<TextMask>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Tint a coverage mask into straight-alpha RGBA.
pub fn tint(mask: &TextMask, r: u8, g: u8, b: u8) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(mask.coverage.len() * 4);
    for &c in &mask.coverage {
        rgba.push(r);
        rgba.push(g);
        rgba.push(b);
        rgba.push(c);
    }
    rgba
}

fn rasterize(text: &str, px: f32) -> Option<TextMask> {
    let bytes = font_bytes()?;
    let font = FontRef::try_from_slice(bytes).ok()?;
    let px_scale = PxScale::from(px);
    let scaled = font.as_scaled(px_scale);

    let ascent = scaled.ascent();
    let descent = scaled.descent();
    let line_gap = scaled.line_gap();
    let line_height = (ascent - descent + line_gap).max(px * 1.15);

    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| line.trim_end_matches('\r'))
        .collect();

    let measure = |line: &str| -> f32 {
        let mut width = 0.0_f32;
        let mut prev: Option<ab_glyph::GlyphId> = None;
        for ch in line.chars() {
            let id = font.glyph_id(ch);
            if let Some(p) = prev {
                width += scaled.kern(p, id);
            }
            width += scaled.h_advance(id);
            prev = Some(id);
        }
        width
    };
    let widths: Vec<f32> = lines.iter().map(|line| measure(*line)).collect();
    let max_width = widths.iter().cloned().fold(0.0_f32, f32::max);
    if max_width <= 0.0 {
        return None;
    }

    let pad = (px * 0.15).ceil().max(2.0);
    let width = ((max_width + pad * 2.0).ceil() as u32).max(1);
    let height = ((line_height * lines.len() as f32 + pad * 2.0).ceil() as u32).max(1);
    // Guard against absurd allocations (e.g. a huge single line at 512 px).
    if width as u64 * height as u64 > 12_000_000 {
        return None;
    }
    let mut coverage = vec![0u8; width as usize * height as usize];

    for (i, line) in lines.iter().enumerate() {
        let baseline = pad + ascent + i as f32 * line_height;
        let mut pen_x = pad + (max_width - widths[i]) * 0.5;
        let mut prev: Option<ab_glyph::GlyphId> = None;
        for ch in line.chars() {
            let id = font.glyph_id(ch);
            if let Some(p) = prev {
                pen_x += scaled.kern(p, id);
            }
            prev = Some(id);

            if ch != ' ' {
                let glyph = id.with_scale_and_position(px_scale, point(pen_x, baseline));
                if let Some(outlined) = font.outline_glyph(glyph) {
                    let bounds = outlined.px_bounds();
                    let (bx, by) = (bounds.min.x, bounds.min.y);
                    outlined.draw(|gx, gy, cov| {
                        let x = bx as i64 + gx as i64;
                        let y = by as i64 + gy as i64;
                        if x >= 0 && y >= 0 && (x as u32) < width && (y as u32) < height {
                            let idx = y as usize * width as usize + x as usize;
                            let v = (cov * 255.0).round().clamp(0.0, 255.0) as u8;
                            if v > coverage[idx] {
                                coverage[idx] = v;
                            }
                        }
                    });
                }
            }
            pen_x += scaled.h_advance(id);
        }
    }

    Some(TextMask {
        width,
        height,
        coverage,
    })
}
