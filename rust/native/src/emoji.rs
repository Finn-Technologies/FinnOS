//! Bounded colour glyphs from the installed Noto emoji bitmap strikes.
use resvg::tiny_skia::{Pixmap, PixmapPaint, Transform};
use rustybuzz::ttf_parser::{GlyphId, RasterGlyphImage, RasterImageFormat};
use std::collections::HashMap;

const LIMIT: u32 = 256;
const CACHE_ENTRIES: usize = 64;

pub(super) fn supported(image: &RasterGlyphImage<'_>) -> bool {
    // A font's strike metadata and embedded PNG can disagree. Check both
    // before asking the decoder to allocate a pixel buffer.
    let data = image.data;
    image.format == RasterImageFormat::PNG
        && image.pixels_per_em != 0
        && (1..=LIMIT).contains(&u32::from(image.width))
        && (1..=LIMIT).contains(&u32::from(image.height))
        && (24..=256 * 1024).contains(&data.len())
        && data[..16] == *b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"
        && data[16..20] == u32::from(image.width).to_be_bytes()
        && data[20..24] == u32::from(image.height).to_be_bytes()
}

// Each destination pixel averages a nonempty rectangle of premultiplied
// samples. At label sizes a single bilinear sample loses entire features.
fn downsample(source: &Pixmap, w: u32, h: u32) -> Option<Pixmap> {
    let mut result = Pixmap::new(w, h)?;
    let (sw, sh) = (source.width(), source.height());
    for y in 0..h {
        let top = y * sh / h;
        let bottom = (y + 1) * sh / h;
        for x in 0..w {
            let left = x * sw / w;
            let right = (x + 1) * sw / w;
            let mut sum = [0u32; 4];
            for row in top..bottom {
                let start = ((row * sw + left) * 4) as usize;
                let end = ((row * sw + right) * 4) as usize;
                for pixel in source.data()[start..end].as_chunks::<4>().0 {
                    for (channel, value) in sum.iter_mut().zip(pixel) {
                        *channel += u32::from(*value);
                    }
                }
            }
            let count = (right - left) * (bottom - top);
            let at = ((y * w + x) * 4) as usize;
            result.data_mut()[at..at + 4]
                .copy_from_slice(&sum.map(|v| ((v + count / 2) / count) as u8));
        }
    }
    Some(result)
}

#[derive(Default)]
pub(super) struct Cache(HashMap<(u16, u16, u16), Option<Pixmap>>);

impl Cache {
    pub(super) fn paint(
        &mut self,
        target: &mut Pixmap,
        face: &rustybuzz::Face<'_>,
        id: u16,
        em: f32,
        position: (f32, f32),
        opacity: f32,
    ) -> bool {
        let Some(image) = face
            .glyph_raster_image(GlyphId(id), u16::MAX)
            .filter(supported)
        else {
            return false;
        };
        let factor = em / f32::from(image.pixels_per_em);
        let width = (f32::from(image.width) * factor).round().max(1.);
        let height = (f32::from(image.height) * factor).round().max(1.);
        let cached_width = (width as u16).min(image.width);
        let cached_height = (height as u16).min(image.height);
        let key = (id, cached_width, cached_height);
        if self.0.len() >= CACHE_ENTRIES && !self.0.contains_key(&key) {
            self.0.clear();
        }
        let entry = self.0.entry(key).or_insert_with(|| {
            let source = Pixmap::decode_png(image.data).ok()?;
            if source.width() != u32::from(image.width)
                || source.height() != u32::from(image.height)
            {
                return None;
            }
            downsample(&source, u32::from(cached_width), u32::from(cached_height))
        });
        let Some(glyph) = entry else {
            return false;
        };
        let left = position.0 + f32::from(image.x) * factor;
        let top = position.1 - (f32::from(image.y) + f32::from(image.height)) * factor;
        let transform =
            Transform::from_scale(width / glyph.width() as f32, height / glyph.height() as f32)
                .post_translate(left.round(), top.round());
        target.draw_pixmap(
            0,
            0,
            glyph.as_ref(),
            &PixmapPaint {
                opacity,
                ..Default::default()
            },
            transform,
            None,
        );
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{font, tokens::WINDOW_INK, Renderer, Theme};

    #[test]
    fn malformed_or_inconsistent_strikes_are_rejected_before_decode() {
        let mut image = RasterGlyphImage {
            data: b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x88\0\0\0\x80",
            x: 0,
            y: 0,
            width: 136,
            height: 128,
            pixels_per_em: 109,
            format: RasterImageFormat::PNG,
        };
        assert!(supported(&image));
        image.height = 127;
        assert!(!supported(&image));
        image.height = 128;
        image.pixels_per_em = 0;
        assert!(!supported(&image));
        image.pixels_per_em = 109;
        image.data = b"not a png";
        assert!(!supported(&image));
        image.width = 257;
        assert!(!supported(&image));
    }

    #[test]
    fn tiny_glyphs_keep_transparent_edges_and_distant_samples() {
        let mut glyph = Pixmap::new(3, 3).unwrap();
        glyph.data_mut()[..4].copy_from_slice(&[255, 0, 0, 255]);
        glyph.data_mut()[32..].copy_from_slice(&[0, 128, 0, 128]);
        assert_eq!(downsample(&glyph, 1, 1).unwrap().data(), &[28, 14, 0, 43]);
        assert_eq!(downsample(&glyph, 3, 3).unwrap().data(), glyph.data());
    }

    #[test]
    fn text_and_emoji_presentation_are_distinct() {
        use crate::grapheme::emoji_presentation;
        for text in ["🇹🇷", "👩🏽‍💻", "❤️", "1️⃣", "🙂", "✌🏾"] {
            assert!(emoji_presentation(text), "{text}");
        }
        for text in ["", "A", "1", "©", "♥", "🙂\u{fe0e}", "×", "✕"] {
            assert!(!emoji_presentation(text), "{text}");
        }
    }

    #[test]
    #[ignore = "requires Unicode emoji-test.txt 15.1 and Noto Color Emoji 15.1 or newer"]
    fn qualified_emoji_shape_as_single_color_glyphs() {
        let root = std::env::var_os("FINN_UCD_DIR").unwrap_or_else(|| "/usr/share/unicode".into());
        let data =
            std::fs::read_to_string(std::path::Path::new(&root).join("emoji/emoji-test.txt"))
                .unwrap();
        assert!(data.contains("# Version: 15.1\n"));
        let renderer = Renderer::new().unwrap();
        let mut tested = 0;
        let mut failures = Vec::new();
        for raw in data.lines() {
            let Some((input, status)) = raw.split('#').next().unwrap().split_once(';') else {
                continue;
            };
            if status.trim() != "fully-qualified" {
                continue;
            }
            tested += 1;
            let text: String = input
                .split_whitespace()
                .map(|hex| char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap())
                .collect();
            let line = font::shape(&renderer.primary, &text);
            if line.runs.len() != 1
                || line.runs[0].font.name != font::EMOJI
                || line.runs[0].glyphs.len() != 1
                || line.runs[0].glyphs.glyph_infos()[0].glyph_id == 0
            {
                failures.push(input.trim());
            }
        }
        assert_eq!(tested, 3773);
        assert!(
            failures.is_empty(),
            "{} failed, first {:?}",
            failures.len(),
            &failures[..failures.len().min(10)]
        );
    }

    #[test]
    #[ignore = "requires the installed Noto Color Emoji bitmap font"]
    fn surrounding_text_caret_width_opacity_and_cache_limit() {
        use crate::tokens::Pair;
        let mut renderer = Renderer::new().unwrap();
        let text = "Hi 🇹🇷👩🏽‍💻 Café";
        {
            let line = font::shape(&renderer.primary, text);
            let names: Vec<_> = line.runs.iter().map(|run| run.font.name).collect();
            assert_eq!(names, ["Fixel", font::EMOJI, "Fixel"]);
            assert_eq!(line.runs[1].glyphs.len(), 2);
            let offsets: Vec<_> = line.advances(14.).map(|(i, _)| i).collect();
            assert_eq!(
                offsets,
                crate::grapheme::boundaries(text)
                    .filter(|&n| n < text.len())
                    .collect::<Vec<_>>()
            );
        }
        let mut f = renderer.frame(400, 100, 1.25, Theme::default()).unwrap();
        let width = f.measure(text, 14.);
        assert!((f.label(text, 1., 16., 14., width, Pair(0, 0)) - width).abs() < 0.001);
        assert!(f.pixels.data().iter().all(|&channel| channel == 0));
        for size in 8..=78 {
            f.label("🙂", 2., 38., size as f32, 128., WINDOW_INK);
            assert!(f.renderer.emoji.0.len() <= CACHE_ENTRIES);
        }
    }

    #[test]
    #[ignore = "requires the installed Noto Color Emoji bitmap font"]
    fn bitmap_emoji_have_color_correct_advances_and_visible_bounds() {
        let mut renderer = Renderer::new().unwrap();
        for text in ["🇹🇷", "👩🏽‍💻", "❤️", "1️⃣", "🙂"] {
            let line = font::shape(&renderer.primary, text);
            assert_eq!(line.runs.len(), 1, "{text}");
            assert_eq!(line.runs[0].font.name, font::EMOJI, "{text}");
            assert_eq!(line.runs[0].glyphs.len(), 1, "{text}");
            let width = line.width(18.);
            assert!((15.0..25.0).contains(&width), "{text} width {width}");
            for scale in [1., 1.25, 2.] {
                let mut f = renderer.frame(160, 120, scale, Theme::default()).unwrap();
                assert!((f.label(text, 12., 24., 18., width, WINDOW_INK) - width).abs() < 0.001);
                let mut colored = 0;
                for (n, p) in f.pixels.pixels().iter().enumerate() {
                    if p.alpha() != 0 {
                        let x = (n % 160) as f32 / scale;
                        let y = (n / 160) as f32 / scale;
                        assert!((11.0..=12.5 + width).contains(&x), "{text} x={x}");
                        assert!((11.0..=37.).contains(&y), "{text} y={y}");
                        colored += usize::from(
                            p.red().abs_diff(p.green()) > 32 || p.green().abs_diff(p.blue()) > 32,
                        );
                    }
                }
                assert!(colored > 12, "{text} {colored}");
            }
        }
        assert!(renderer.emoji.0.len() >= 10);
        for text in ["©\u{fe0e}", "♌\u{fe0e}", "a12#*", "Einstellungen"] {
            assert!(font::shape(&renderer.primary, text)
                .runs
                .iter()
                .all(|r| r.font.name != font::EMOJI));
        }
    }
}
