//! Pure-Rust SVG pointer rasterizer and binary Xcursor serializer matching `tools/finn_cursors.cpp`.

use resvg::tiny_skia::{self, Pixmap, Transform};
use resvg::usvg::{Options, Tree};
use std::fs;
use std::path::Path;

pub const XCURSOR_MAGIC: u32 = 0x7275_6358; // "Xcur"
pub const XCURSOR_VERSION: u32 = 0x0001_0000;
pub const XCURSOR_IMAGE_TYPE: u32 = 0xfffd_0002;
pub const SIZES: [u32; 4] = [24, 28, 32, 48];
pub const LOADING_FRAMES: usize = 16;
pub const LOADING_FRAME_DELAY_MS: u32 = 50;

#[derive(Debug, Clone)]
pub struct ThemePalette {
    pub id: &'static str,
    pub display_name: &'static str,
    pub comment: &'static str,
    pub body_hex: &'static str,
    pub outline_hex: &'static str,
    pub accent_rgb: (u8, u8, u8),
    pub is_dark: bool,
}

#[derive(Debug, Clone)]
pub struct CursorFrame {
    pub width: u32,
    pub height: u32,
    pub hot_x: u32,
    pub hot_y: u32,
    pub delay_ms: u32,
    /// Premultiplied `0xAARRGGBB` pixels in little-endian Xcursor order.
    pub pixels_argb: Vec<u32>,
}

pub fn serialize_xcursor(frames: &[CursorFrame]) -> Vec<u8> {
    let ntoc = frames.len() as u32;
    let total_pixels: usize = frames.iter().map(|f| f.pixels_argb.len() * 4).sum();
    let mut out = Vec::with_capacity(16 + (ntoc as usize) * 12 + (ntoc as usize) * 36 + total_pixels);

    // 16-byte Xcursor file header
    out.extend_from_slice(&XCURSOR_MAGIC.to_le_bytes());
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&XCURSOR_VERSION.to_le_bytes());
    out.extend_from_slice(&ntoc.to_le_bytes());

    let mut offset = 16u32 + ntoc * 12;
    for f in frames {
        out.extend_from_slice(&XCURSOR_IMAGE_TYPE.to_le_bytes());
        out.extend_from_slice(&f.width.to_le_bytes()); // subtype = nominal size
        out.extend_from_slice(&offset.to_le_bytes());
        offset += 36 + f.width * f.height * 4;
    }

    for f in frames {
        let xhot = f.hot_x.min(f.width.saturating_sub(1));
        let yhot = f.hot_y.min(f.height.saturating_sub(1));
        // 36-byte image chunk header
        out.extend_from_slice(&36u32.to_le_bytes());
        out.extend_from_slice(&XCURSOR_IMAGE_TYPE.to_le_bytes());
        out.extend_from_slice(&f.width.to_le_bytes()); // subtype
        out.extend_from_slice(&1u32.to_le_bytes()); // version
        out.extend_from_slice(&f.width.to_le_bytes());
        out.extend_from_slice(&f.height.to_le_bytes());
        out.extend_from_slice(&xhot.to_le_bytes());
        out.extend_from_slice(&yhot.to_le_bytes());
        out.extend_from_slice(&f.delay_ms.to_le_bytes());
        for &px in &f.pixels_argb {
            out.extend_from_slice(&px.to_le_bytes());
        }
    }
    out
}

pub fn pixmap_to_frame(pixmap: &Pixmap, hot_x_28: f32, hot_y_28: f32, delay_ms: u32) -> CursorFrame {
    let w = pixmap.width();
    let h = pixmap.height();
    let mut pixels_argb = Vec::with_capacity((w * h) as usize);
    for px in pixmap.data().chunks_exact(4) {
        // tiny-skia stores premultiplied RGBA; Xcursor expects premultiplied ARGB (0xAARRGGBB LE).
        let (r, g, b, a) = (px[0] as u32, px[1] as u32, px[2] as u32, px[3] as u32);
        pixels_argb.push((a << 24) | (r << 16) | (g << 8) | b);
    }
    let hot_x = ((hot_x_28 * w as f32 / 28.0).round().max(0.0) as u32).min(w.saturating_sub(1));
    let hot_y = ((hot_y_28 * h as f32 / 28.0).round().max(0.0) as u32).min(h.saturating_sub(1));
    CursorFrame {
        width: w,
        height: h,
        hot_x,
        hot_y,
        delay_ms,
        pixels_argb,
    }
}

pub fn render_svg_onto(pixmap: &mut Pixmap, svg: &str, rotation_deg: f32, dy: f32) -> Result<(), String> {
    let opt = Options::default();
    let tree = Tree::from_str(svg, &opt).map_err(|e| format!("SVG parse error: {e}"))?;
    let size = tree.size();
    let w = pixmap.width() as f32;
    let h = pixmap.height() as f32;
    let sx = w / size.width().max(1.0);
    let sy = h / size.height().max(1.0);

    let mut xf = Transform::from_scale(sx, sy);
    if rotation_deg.abs() > 0.01 {
        let half = w * 0.5;
        xf = xf
            .post_translate(-half, -half)
            .post_concat(Transform::from_rotate(rotation_deg))
            .post_translate(half, half);
    }
    if dy.abs() > 0.001 {
        xf = xf.post_translate(0.0, dy);
    }
    resvg::render(&tree, xf, &mut pixmap.as_mut());
    Ok(())
}

pub fn make_halo_svg(raw_svg: &str, halo_hex: &str, extra_width: f32) -> String {
    let mut out = String::with_capacity(raw_svg.len() + 64);
    let mut rest = raw_svg;
    while let Some(pos) = rest.find("stroke-width=\"") {
        out.push_str(&rest[..pos + 14]);
        let after = &rest[pos + 14..];
        if let Some(end) = after.find('"') {
            let val_str = &after[..end];
            if let Ok(w) = val_str.parse::<f32>() {
                out.push_str(&format!("{:.2}", w + extra_width));
            } else {
                out.push_str(val_str);
            }
            out.push('"');
            rest = &after[end + 1..];
        } else {
            out.push_str(after);
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out.replace("stroke=\"black\"", &format!("stroke=\"{halo_hex}\""))
}

pub fn make_fg_stroke_svg(raw_svg: &str, body_hex: &str) -> String {
    raw_svg.replace("stroke=\"black\"", &format!("stroke=\"{body_hex}\""))
}

pub fn render_default_arrow(svg: &str, size: u32, pal: &ThemePalette, with_badge: bool) -> Result<Pixmap, String> {
    let mut pix = Pixmap::new(size, size).ok_or("failed to allocate pixmap")?;
    let scale = size as f32 / 28.0;

    let shadow = svg.replace(
        "fill=\"black\" fill-opacity=\"0.5\"",
        "fill=\"#000000\" fill-opacity=\"0.14\" stroke=\"#000000\" stroke-opacity=\"0.12\" stroke-width=\"1.4\" stroke-linejoin=\"round\"",
    );
    render_svg_onto(&mut pix, &shadow, 0.0, 0.55 * scale)?;

    let body_opacity = if pal.is_dark { "0.62" } else { "0.56" };
    let body = svg.replace(
        "fill=\"black\" fill-opacity=\"0.5\"",
        &format!(
            "fill=\"{}\" fill-opacity=\"{}\" stroke=\"{}\" stroke-opacity=\"0.72\" stroke-width=\"0.9\" stroke-linejoin=\"round\" stroke-linecap=\"round\"",
            pal.body_hex, body_opacity, pal.outline_hex
        ),
    );
    render_svg_onto(&mut pix, &body, 0.0, 0.0)?;

    if with_badge {
        let mut pb = tiny_skia::PathBuilder::new();
        pb.push_circle(19.6 * scale, 19.6 * scale, 2.7 * scale);
        if let Some(path) = pb.finish() {
            let mut paint = tiny_skia::Paint::default();
            paint.set_color_rgba8(pal.accent_rgb.0, pal.accent_rgb.1, pal.accent_rgb.2, 255);
            paint.anti_alias = true;
            pix.fill_path(&path, &paint, tiny_skia::FillRule::Winding, Transform::identity(), None);

            let mut stroke_paint = tiny_skia::Paint::default();
            if pal.is_dark {
                stroke_paint.set_color_rgba8(0x14, 0x16, 0x1b, 255);
            } else {
                stroke_paint.set_color_rgba8(0xff, 0xff, 0xff, 255);
            }
            stroke_paint.anti_alias = true;
            let stroke = tiny_skia::Stroke {
                width: (1.0 * scale).max(0.9),
                ..Default::default()
            };
            pix.stroke_path(&path, &stroke_paint, &stroke, Transform::identity(), None);
        }
    }
    Ok(pix)
}

pub fn render_forbidden(size: u32, pal: &ThemePalette) -> Result<Pixmap, String> {
    let mut pix = Pixmap::new(size, size).ok_or("failed to allocate pixmap")?;
    let scale = size as f32 / 28.0;
    let mut pb = tiny_skia::PathBuilder::new();
    pb.push_circle(14.0 * scale, 14.0 * scale, 7.4 * scale);
    pb.move_to(8.8 * scale, 8.8 * scale);
    pb.line_to(19.2 * scale, 19.2 * scale);
    let path = pb.finish().ok_or("failed to build forbidden path")?;

    let mut halo = tiny_skia::Paint::default();
    if pal.is_dark {
        halo.set_color_rgba8(0x14, 0x16, 0x1b, 255);
    } else {
        halo.set_color_rgba8(0xff, 0xff, 0xff, 255);
    }
    halo.anti_alias = true;
    pix.stroke_path(
        &path,
        &halo,
        &tiny_skia::Stroke {
            width: 3.8 * scale,
            line_cap: tiny_skia::LineCap::Round,
            ..Default::default()
        },
        Transform::identity(),
        None,
    );

    let mut fg = tiny_skia::Paint::default();
    if pal.is_dark {
        fg.set_color_rgba8(0xf4, 0xf6, 0xfa, 255);
    } else {
        fg.set_color_rgba8(0x14, 0x16, 0x1b, 255);
    }
    fg.anti_alias = true;
    pix.stroke_path(
        &path,
        &fg,
        &tiny_skia::Stroke {
            width: 1.55 * scale,
            line_cap: tiny_skia::LineCap::Round,
            ..Default::default()
        },
        Transform::identity(),
        None,
    );
    Ok(pix)
}

pub fn render_stroke_cursor(svg: &str, size: u32, pal: &ThemePalette, rot_deg: f32) -> Result<Pixmap, String> {
    let mut pix = Pixmap::new(size, size).ok_or("failed to allocate pixmap")?;
    let halo = make_halo_svg(svg, pal.outline_hex, 1.6);
    let fg = make_fg_stroke_svg(svg, pal.body_hex);
    render_svg_onto(&mut pix, &halo, rot_deg, 0.0)?;
    render_svg_onto(&mut pix, &fg, rot_deg, 0.0)?;
    Ok(pix)
}

pub fn write_cursor_with_aliases(cursors_dir: &Path, primary: &str, aliases: &[&str], data: &[u8]) -> Result<(), String> {
    let primary_path = cursors_dir.join(primary);
    fs::write(&primary_path, data)
        .map_err(|e| format!("cannot write {}: {e}", primary_path.display()))?;
    for &alias in aliases {
        if alias == primary {
            continue;
        }
        let link_path = cursors_dir.join(alias);
        let _ = fs::remove_file(&link_path);
        #[cfg(unix)]
        if std::os::unix::fs::symlink(primary, &link_path).is_err() {
            fs::write(&link_path, data)
                .map_err(|e| format!("cannot write alias {}: {e}", link_path.display()))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_valid_xcursor_header_toc_and_pixels() {
        let svg = r#"<svg width="28" height="28" viewBox="0 0 28 28" xmlns="http://www.w3.org/2000/svg"><path d="M5 5 L20 12 L12 15 L10 22 Z" fill="black" fill-opacity="0.5"/></svg>"#;
        let pal = ThemePalette {
            id: "finn-light",
            display_name: "Finn Light",
            comment: "test",
            body_hex: "#14161b",
            outline_hex: "#ffffff",
            accent_rgb: (0, 123, 255),
            is_dark: false,
        };
        let pix24 = render_default_arrow(svg, 24, &pal, false).unwrap();
        let pix48 = render_default_arrow(svg, 48, &pal, true).unwrap();
        let frames = vec![
            pixmap_to_frame(&pix24, 5.0, 5.0, 50),
            pixmap_to_frame(&pix48, 5.0, 5.0, 50),
        ];
        // Ensure rasterization actually drew visible pixels.
        assert!(frames[0].pixels_argb.iter().any(|&p| (p >> 24) > 0));

        let bytes = serialize_xcursor(&frames);
        assert_eq!(&bytes[0..4], b"Xcur");
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 16);
        assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()), XCURSOR_VERSION);
        assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 2);

        // Check TOC entry 0
        assert_eq!(u32::from_le_bytes(bytes[16..20].try_into().unwrap()), XCURSOR_IMAGE_TYPE);
        assert_eq!(u32::from_le_bytes(bytes[20..24].try_into().unwrap()), 24);
        let off0 = u32::from_le_bytes(bytes[24..28].try_into().unwrap()) as usize;
        assert_eq!(off0, 16 + 2 * 12);
        assert_eq!(u32::from_le_bytes(bytes[off0 + 16..off0 + 20].try_into().unwrap()), 24); // width
        assert_eq!(u32::from_le_bytes(bytes[off0 + 20..off0 + 24].try_into().unwrap()), 24); // height
        assert_eq!(u32::from_le_bytes(bytes[off0 + 24..off0 + 28].try_into().unwrap()), 4); // round(5*24/28)=4
        assert_eq!(u32::from_le_bytes(bytes[off0 + 28..off0 + 32].try_into().unwrap()), 4); // yhot
        assert_eq!(bytes.len(), off0 + (36 + 24 * 24 * 4) + (36 + 48 * 48 * 4));
    }
}
