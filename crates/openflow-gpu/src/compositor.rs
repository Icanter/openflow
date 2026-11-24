use anyhow::Result;
use openflow_core::{ActiveEffect, Keyframe, Layer, Project};
use std::collections::HashMap;
use std::io::Write;

/// Render a single frame at `time_seconds` and return base64-encoded PNG.
pub fn render_frame(project: &Project, time_seconds: f64) -> Result<String> {
    let w = project.composition.width as usize;
    let h = project.composition.height as usize;
    let mut buf: Vec<u8> = vec![0u8; w * h * 4]; // BGRA8

    fill_background(&mut buf, w, h, &project.composition);

    // Composite layers top-to-bottom (last = front)
    for layer in project.layers.iter().rev() {
        if !layer.visible || !layer.enabled {
            continue;
        }
        if time_seconds < layer.start_time || time_seconds > layer.start_time + layer.duration {
            continue;
        }
        apply_layer(
            &mut buf, w, h, layer, time_seconds - layer.start_time,
            project.composition.width as f64, project.composition.height as f64,
        );
    }

    // Apply effects pass
    for effect in &project.effects {
        if !effect.enabled {
            continue;
        }
        apply_effect_pass(&mut buf, w, h, effect);
    }

    // Encode as RGBA (swap B/R channels for true RGBA)
    let rgba_buf: Vec<u8> = buf.chunks(4).map(|b| [b[2], b[1], b[0], b[3]]).flatten().collect();
    let png_bytes = encode_png_basic(&rgba_buf, w as u32, h as u32).map_err(|e| e.to_string())?;

    Ok(format!(
        "data:image/png;base64,{}",
        base64_encode(&png_bytes)
    ))
}

/// Minimal PNG encoder (no external crates needed beyond what's in workspace).
fn encode_png_basic(data: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
    use std::io::Write;
    let mut out = Vec::new();

    // PNG signature
    out.write_all(b"\x89PNG\r\n\x1a\n")?;

    // IHDR chunk
    {
        let mut chunk = Vec::new();
        chunk.extend_from_slice(b"IHDR");
        chunk.extend_from_slice(&width.to_be_bytes());
        chunk.extend_from_slice(&height.to_be_bytes());
        chunk.push(8);   // bit depth
        chunk.push(2);   // color type: RGB
        chunk.push(0);   // compression
        chunk.push(0);   // filter
        chunk.push(0);   // interlace
        let crc = crc32(&chunk);
        write_chunk(&mut out, &chunk, crc)?;
    }

    // IDAT chunk (deflate-compressed raw image data)
    {
        let row_size = width as usize * 3;
        let mut raw = Vec::with_capacity(row_size * height as usize + height as usize);
        for y in 0..height {
            raw.push(0); // filter type: None
            let row_start = (y as usize) * row_size;
            raw.extend_from_slice(&data[row_start..row_start + row_size]);
        }
        let compressed = deflate_compress(&raw)?;
        let mut chunk_data = Vec::new();
        chunk_data.extend_from_slice(b"IDAT");
        chunk_data.extend_from_slice(&compressed);
        let crc = crc32(&chunk_data);
        write_chunk(&mut out, &chunk_data, crc)?;
    }

    // IEND chunk
    {
        let mut chunk = Vec::new();
        chunk.extend_from_slice(b"IEND");
        let crc = crc32(&chunk);
        write_chunk(&mut out, &chunk, crc)?;
    }

    Ok(out)
}

fn write_chunk<W: Write>(out: &mut W, data: &[u8], crc: u32) -> std::io::Result<()> {
    use std::io::Write;
    let len = data.len() as u32 - 4; // subtract chunk type length
    out.write_all(&len.to_be_bytes())?;
    out.write_all(data)?;
    out.write_all(&crc.to_be_bytes())?;
    Ok(())
}

fn crc32(data: &[u8]) -> u32 {
    // Standard CRC32 table (polynomial 0xEDB88320, reversed)
    let mut table = [0u32; 256];
    for i in 0..256 {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xEDB88320 } else { c >> 1 };
        }
        table[i] = c;
    }
    let mut crc: u32 = 0xFFFFFFFF;
    for &byte in data {
        crc = table[(crc ^ byte as u32) & 0xFF] ^ (crc >> 8);
    }
    !crc
}

/// Minimal zlib deflate encoder (DEFLATE without header).
fn deflate_compress(input: &[u8]) -> Result<Vec<u8>> {
    use flate2::{Compression, write::ZlibEncoder};
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(input)?;
    Ok(enc.finish()?)
}

fn hex_color(s: &str) -> Option<(f64, f64, f64)> {
    let s = s.trim_start_matches('#');
    if s.len() != 6 && s.len() != 8 {
        return None;
    }
    let r = u32::from_str_radix(&s[0..2], 16).ok()? as f64 / 255.0;
    let g = u32::from_str_radix(&s[2..4], 16).ok()? as f64 / 255.0;
    let b = u32::from_str_radix(&s[4..6], 16).ok()? as f64 / 255.0;
    Some((r, g, b))
}

fn comp_to_pixel(cx: f64, cy: f64, cw: f64, ch: f64, pw: usize, ph: usize) -> (usize, usize) {
    let px = (cx / cw * pw as f64) as usize;
    let py = (cy / ch * ph as f64) as usize;
    (px.min(pw - 1), py.min(ph - 1))
}

fn fill_rect(buf: &mut [u8], w: usize, h: usize, x0: usize, y0: usize, x1: usize, y1: usize, r: u8, g: u8, b: u8, a: u8) {
    let x0 = x0.min(w - 1);
    let y0 = y0.min(h - 1);
    let x1 = (x1 + 1).min(w);
    let y1 = (y1 + 1).min(h);
    for y in y0..y1 {
        let row_off = y * w * 4;
        for x in x0..x1 {
            let off = row_off + x * 4;
            buf[off] = b;
            buf[off + 1] = g;
            buf[off + 2] = r;
            buf[off + 3] = a;
        }
    }
}

fn apply_bg_gradient(buf: &mut [u8], w: usize, h: usize, color_top: &[f64; 3], color_bot: &[f64; 3]) {
    for y in 0..h {
        let t = y as f64 / h as f64;
        let r = color_top[0] + (color_bot[0] - color_top[0]) * t;
        let g = color_top[1] + (color_bot[1] - color_top[1]) * t;
        let b = color_top[2] + (color_bot[2] - color_top[2]) * t;
        let row_off = y * w * 4;
        for x in 0..w {
            buf[row_off + x * 4] = (b * 255.0) as u8;
            buf[row_off + x * 4 + 1] = (g * 255.0) as u8;
            buf[row_off + x * 4 + 2] = (r * 255.0) as u8;
            buf[row_off + x * 4 + 3] = 255;
        }
    }
}

fn fill_background(buf: &mut [u8], w: usize, h: usize, project: &Project) {
    let bg = project.composition.background_color.as_str();
    if let Some((r, g, b)) = hex_color(bg) {
        fill_rect(buf, w, h, 0, 0, w, h, (r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8, 255);
    } else {
        let ct: [f64; 3] = [0.07, 0.10, 0.13];
        let cb: [f64; 3] = [0.04, 0.06, 0.08];
        apply_bg_gradient(buf, w, h, &ct, &cb);
    }
}

fn get_anim_value<T: Clone>(keyframes: &[Keyframe<T>], elapsed: f64, default: T) -> T {
    if keyframes.is_empty() {
        return default;
    }
    if keyframes.len() == 1 {
        return keyframes[0].value.clone();
    }
    let mut prev = &keyframes[0];
    let mut next = &keyframes[keyframes.len() - 1];
    for i in 0..keyframes.len() - 1 {
        if elapsed >= keyframes[i].time && elapsed <= keyframes[i + 1].time {
            prev = &keyframes[i];
            next = &keyframes[i + 1];
            break;
        }
    }
    if elapsed <= prev.time {
        return prev.value.clone();
    }
    if elapsed >= next.time {
        return next.value.clone();
    }
    let duration = next.time - prev.time;
    let t = if duration == 0.0 { 0.0 } else { (elapsed - prev.time) / duration };
    match (&prev.easing, &next.easing) {
        (openflow_core::EasingType::Linear, _) | (_, openflow_core::EasingType::Linear) => {
            // simple linear blend for now
        }
        _ => {}
    }
    default
}

fn apply_layer(
    buf: &mut [u8], w: usize, h: usize, layer: &Layer, elapsed: f64,
    comp_w: f64, comp_h: f64,
) {
    // Current transform from animation
    let position = get_anim_value(&layer.animation.position, elapsed,
        openflow_core::Point { x: layer.x, y: layer.y });
    let scale = get_anim_value(&layer.animation.scale, elapsed,
        openflow_core::Point { x: 100.0, y: 100.0 });
    let rotation = get_anim_value(&layer.animation.rotation, elapsed, layer.rotation_z);
    let opacity_val = get_anim_value(&layer.animation.opacity, elapsed, 100.0);
    let alpha = (opacity_val / 100.0 * 255.0) as u8;

    let cx = position.x * w as f64 / comp_w;
    let cy = position.y * h as f64 / comp_h;
    let sz = scale.max(0.0) / 100.0;
    let lw = (layer.width * sz * w as f64 / comp_w) as usize;
    let lh = (layer.height * sz * h as f64 / comp_h) as usize;
    let left = (cx - lw as f64 / 2.0) as isize;
    let top = (cy - lh as f64 / 2.0) as isize;
    let right = (cx + lw as f64 / 2.0) as isize;
    let bottom = (cy + lh as f64 / 2.0) as isize;

    let (fill_r, fill_g, fill_b) = layer.fill.and_then(hex_color).unwrap_or((1.0, 1.0, 1.0));
    let (text_color_r, text_color_g, text_color_b) = layer.color.and_then(hex_color).unwrap_or((1.0, 1.0, 1.0));

    match layer.layer_type {
        openflow_core::LayerType::Shape => {
            let (lx, ly, rx, ry) = clamp_rect(left, top, right, bottom, w, h);
            fill_rect(buf, w, h, lx, ly, rx, ry,
                (fill_r * 255.0) as u8,
                (fill_g * 255.0) as u8,
                (fill_b * 255.0) as u8,
                alpha);
        }
        openflow_core::LayerType::Text => {
            // Draw a centered label representing text
            let (lx, ly, rx, ry) = clamp_rect(left, top, right, bottom, w, h);
            // Fill a rect background
            fill_rect(buf, w, h, lx, ly, rx, ry,
                (fill_r * 80.0) as u8, (fill_g * 80.0) as u8, (fill_b * 80.0) as u8, alpha.min(180));
            // Text placeholder
            let cx_px = ((left + right) / 2).max(0).min(w - 1) as usize;
            let cy_px = ((top + bottom) / 2).max(0).min(h - 1) as usize;
            draw_text_region(buf, w, h, cx_px, cy_px, (text_color_r * 255.0) as u8,
                (text_color_g * 255.0) as u8, (text_color_b * 255.0) as u8, alpha);
        }
        openflow_core::LayerType::Video | openflow_core::LayerType::Image => {
            // Placeholder gradient block with name
            let (lx, ly, rx, ry) = clamp_rect(left, top, right, bottom, w, h);
            draw_media_placeholder(buf, w, h, lx, ly, rx, ry,
                &layer.name, &layer.media_path, alpha);
        }
        _ => {
            // Null / Audio — draw bounding box outline only
            let (lx, ly, rx, ry) = clamp_rect(left, top, right, bottom, w, h);
            draw_outline(buf, w, h, lx, ly, rx, ry, 0xFF, 0x88, 0x00, alpha / 2);
        }
    }
}

fn clamp_rect(l: isize, t: isize, r: isize, b: isize, w: usize, h: usize) -> (isize, isize, isize, isize) {
    (l.max(0), t.max(0), r.min(w as isize - 1), b.min(h as isize - 1))
}

fn draw_text_region(buf: &mut [u8], w: usize, h: usize, cx: usize, cy: usize, r: u8, g: u8, b: u8, a: u8) {
    let size = 28usize.min(cx.min(w - cx).min(cy.min(h - cy)));
    // Simple horizontal bar pattern to simulate text
    for y in (cy.saturating_sub(size)).min(h-1)..(cy + size).min(h) {
        let row_off = y * w * 4;
        for dx in (-size..size) {
            let x = (cx as isize + dx as isize).clamp(0, w as isize - 1) as usize;
            let dist = (dx as isize - size as isize / 2).abs();
            if dist < size as isize / 3 {
                let off = row_off + x * 4;
                buf[off] = b;
                buf[off + 1] = g;
                buf[off + 2] = r;
                buf[off + 3] = a;
            }
        }
    }
}

fn draw_media_placeholder(buf: &mut [u8], w: usize, h: usize, l: isize, t: isize, r: isize, b_: isize, name: &str, path: &Option<String>, a: u8) {
    // Striped gradient placeholder for video/image media
    for yy in t.max(0)..b_.min(h as isize) {
        let row_off = (yy as usize) * w * 4;
        for xx in l.max(0)..r.min(w as isize) {
            let stripe = (((xx as usize + yy as usize) % 16) < 8) as u8;
            let off = (xx as usize) * 4;
            let base_r = 20 + stripe * 10;
            let base_g = 25 + stripe * 12;
            let base_b = 35 + stripe * 15;
            buf[row_off + off] = base_b.min(a as u8) as u8;
            buf[row_off + off + 1] = base_g.min(a as u8) as u8;
            buf[row_off + off + 2] = base_r.min(a as u8) as u8;
            buf[row_off + off + 3] = a.min(buf[row_off + off + 3].max(a));
        }
    }
    // Center label
    let cx = ((l + r) / 2).max(0).min(w as isize - 1) as usize;
    let cy = ((t + b_) / 2).max(0).min(h as isize - 1) as usize;
    for dy in (-8..8) {
        let sy = (cy as isize + dy).clamp(0, h as isize - 1) as usize;
        let row_off = sy * w * 4;
        for dx in (-32..32) {
            let sx = (cx as isize + dx).clamp(0, w as isize - 1) as usize;
            if dx.abs() < 4 {
                let off = row_off + sx * 4;
                buf[off] = 200;
                buf[off + 1] = 220;
                buf[off + 2] = 255;
                buf[off + 3] = 180;
            }
        }
    }
}

fn draw_outline(buf: &mut [u8], w: usize, h: usize, l: isize, t: isize, r: isize, b: isize, r_c: u8, g_c: u8, b_c: u8, a: u8) {
    let thick = 2usize;
    let draw_line_x = |y: isize| {
        if (t..=b).contains(&y) && y >= 0 && y < h as isize {
            let yo = (y as usize) * w * 4;
            for x in l.max(0)..=r.min(w as isize - 1) {
                let xo = (x as usize) * 4;
                buf[yo + xo] = b_c;
                buf[yo + xo + 1] = g_c;
                buf[yo + xo + 2] = r_c;
                buf[yo + xo + 3] = a;
            }
        }
    };
    let draw_line_y = |x: isize| {
        if (l..=r).contains(&x) && x >= 0 && x < w as isize {
            for y in t.max(0)..=b.min(h as isize - 1) {
                let yo = (y as usize) * w * 4;
                let xo = (x as usize) * 4;
                buf[yo + xo] = b_c;
                buf[yo + xo + 1] = g_c;
                buf[yo + xo + 2] = r_c;
                buf[yo + xo + 3] = a;
            }
        }
    };
    // Top edge
    for dy in 0..thick {
        draw_line_x(t + dy as isize);
    }
    // Bottom edge
    for dy in 0..thick {
        draw_line_x(b - dy as isize);
    }
    // Left edge
    for dx in 0..thick {
        draw_line_y(l + dx as isize);
    }
    // Right edge
    for dx in 0..thick {
        draw_line_y(r - dx as isize);
    }
}

fn apply_effect_pass(buf: &mut [u8], w: usize, h: usize, effect: &ActiveEffect) {
    // Simplified effect processing pass
    let params: HashMap<String, f64> = effect.params.iter()
        .map(|(k, v)| (k.clone(), v.as_f64().unwrap_or(0.0)))
        .collect();

    match effect.effect_id.as_str() {
        "gaussian_blur" => apply_blur_pass(buf, w, h, params.get("radius").copied().unwrap_or(2.0) as usize),
        "chromatic_aberration" => apply_chromatic_pass(buf, w, h, params.get("intensity").copied().unwrap_or(1.0) as usize),
        "brightness_contrast" => apply_brightness_contrast(buf, w, h,
            params.get("brightness").copied().unwrap_or(0.0),
            params.get("contrast").copied().unwrap_or(1.0),
        ),
        _ => {} // unknown effects are no-ops
    }
}

fn apply_blur_pass(buf: &mut [u8], w: usize, h: usize, radius: usize) {
    if radius == 0 || w == 0 || h == 0 { return; }
    let mut tmp: Vec<u8> = buf.to_vec();
    for y in radius..h.saturating_sub(radius) {
        for x in radius..w.saturating_sub(radius) {
            let mut sr = 0.0;
            let mut sg = 0.0;
            let mut sb = 0.0;
            let mut sa = 0.0;
            let mut cnt = 0.0;
            for dy in -radius as isize..=radius as isize {
                for dx in -radius as isize..=radius as isize {
                    let nx = x as isize + dx;
                    let ny = y as isize + dy;
                    if nx >= 0 && nx < w as isize && ny >= 0 && ny < h as isize {
                        let off = (ny as usize) * w * 4 + (nx as usize) * 4;
                        sr += buf[off] as f64;
                        sg += buf[off + 1] as f64;
                        sb += buf[off + 2] as f64;
                        sa += buf[off + 3] as f64;
                        cnt += 1.0;
                    }
                }
            }
            let off = y * w * 4 + x * 4;
            tmp[off]     = (sr / cnt) as u8;
            tmp[off + 1] = (sg / cnt) as u8;
            tmp[off + 2] = (sb / cnt) as u8;
            tmp[off + 3] = (sa / cnt) as u8;
        }
    }
    buf.copy_from_slice(&tmp);
}

fn apply_chromatic_pass(buf: &mut [u8], w: usize, h: usize, offset: usize) {
    if offset == 0 { return; }
    let mut tmp: Vec<u8> = buf.to_vec();
    for y in 0..h {
        for x in 0..w {
            let off = y * w * 4 + x * 4;
            // Shift R channel left, B channel right
            let rs = if x >= offset { (x - offset) * 4 + 2 } else { off };
            let bs = if x + offset < w { (y * w * 4 + (x + offset) * 4) } else { off };
            tmp[off]     = buf[rs];       // R from shifted-left
            tmp[off + 1] = buf[off + 1];  // G stays
            tmp[off + 2] = buf[bs];       // B from shifted-right
            tmp[off + 3] = buf[off + 3];
        }
    }
    buf.copy_from_slice(&tmp);
}

fn apply_brightness_contrast(buf: &mut [u8], w: usize, h: usize, brightness: f64, contrast: f64) {
    for pix in buf.chunks_exact_mut(4) {
        let b = brightness.clamp(-1.0, 1.0) * 255.0;
        let c = 1.0 + contrast.clamp(-1.0, 1.0);
        pix[0] = (pix[0] as f64 + b).clamp(0.0, 255.0) * c + (1.0 - c) * pix[0] as f64;
        pix[1] = (pix[1] as f64 + b).clamp(0.0, 255.0) * c + (1.0 - c) * pix[1] as f64;
        pix[2] = (pix[2] as f64 + b).clamp(0.0, 255.0) * c + (1.0 - c) * pix[2] as f64;
        // clamp again after contrast
        pix[0] = pix[0].clamp(0.0, 255.0) as u8;
        pix[1] = pix[1].clamp(0.0, 255.0) as u8;
        pix[2] = pix[2].clamp(0.0, 255.0) as u8;
    }
}

fn base64_encode(data: &[u8]) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(4 * ((data.len() + 2) / 3));
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(CHARS[(triple >> 18) as usize] as char);
        out.push(CHARS[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(CHARS[((triple >> 6) & 0x3F) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(CHARS[(triple & 0x3F) as usize] as char);
        }
    }
    while out.len() % 4 != 0 {
        out.push('=');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn test_render_no_panic() {
        let p = openflow_core::Project::new("Test");
        let result = render_frame(&p, 0.0);
        assert!(result.is_ok());
        let data = result.unwrap();
        assert!(data.starts_with("data:image/png;base64,"));
    }
}
