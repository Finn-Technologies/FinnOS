//! Glyph coverage in buffer coordinates. Only live window repaints opt in.
//! Each entry holds one uncolored glyph. The background and ink can change.
use resvg::tiny_skia::{Color, FillRule, Mask, Path, Pixmap, Transform};
use std::collections::HashMap;

// Limit retained data independently of the number of fonts, characters,
// display resolution and scale. Larger windows still use vector paths.
const MAX_MASK_BYTES: usize = 256 * 1024;
const MAX_ENTRIES: usize = 640;
const MAX_PLANE: u32 = 4 * 1024 * 1024;

#[derive(Hash, PartialEq, Eq)]
struct Key {
    glyph: (&'static str, u16),
    scale: u32,
    x: u32,
    y: u32,
}

#[derive(Default)]
pub(super) struct Cache {
    entries: HashMap<Key, Stamp>,
    bytes: usize,
    plane: Option<Mask>,
}

struct Stamp {
    x: usize,
    y: usize,
    width: usize,
    coverage: Box<[u8]>,
    used: bool,
}

impl Cache {
    pub(super) fn paint(
        &mut self,
        target: &mut Pixmap,
        glyph: (&'static str, u16),
        path: &Path,
        t: Transform,
        color: Color,
    ) -> bool {
        let (width, height) = (target.width(), target.height());
        if width > 8191
            || height > 8191
            || width * height > MAX_PLANE
            || !t.is_finite()
            || t.kx != 0.
            || t.ky != 0.
            || t.sx <= 0.
            || t.sx != -t.sy
        {
            return false;
        }
        // The absolute origin matters. Translating a cubic curve before
        // splitting it at its extrema can change antialiasing by a pixel.
        let key = Key {
            glyph,
            scale: t.sx.to_bits(),
            x: t.tx.to_bits(),
            y: t.ty.to_bits(),
        };
        if let Some(saved) = self.entries.get_mut(&key) {
            return saved.paint(target, color);
        }
        if self.entries.len() >= MAX_ENTRIES || self.bytes >= MAX_MASK_BYTES {
            return false;
        }
        let Some(mut saved) = self.rasterize(width, height, path, t) else {
            return false;
        };
        if !saved.paint(target, color) {
            return false;
        }
        self.bytes += saved.coverage.len();
        self.entries.insert(key, saved);
        true
    }

    fn rasterize(&mut self, width: u32, height: u32, path: &Path, t: Transform) -> Option<Stamp> {
        let bounds = path.bounds().transform(t)?;
        let x = bounds.left().floor() - 1.;
        let y = bounds.top().floor() - 1.;
        let right = bounds.right().ceil() + 1.;
        let bottom = bounds.bottom().ceil() + 1.;
        if x < 0. || y < 0. || right > width as f32 || bottom > height as f32 {
            return None;
        }
        let (x, y, w, h) = (
            x as usize,
            y as usize,
            (right - x) as usize,
            (bottom - y) as usize,
        );
        if w == 0 || h == 0 || w > 96 || h > 96 || self.bytes + w * h > MAX_MASK_BYTES {
            return None;
        }
        // Preserve original coordinates during rasterization. Only the
        // used rectangle is copied out. A plane lasts at most one frame.
        let plane = match &mut self.plane {
            Some(p) if (p.width(), p.height()) != (width, height) => return None,
            Some(p) => p,
            None => self.plane.insert(Mask::new(width, height)?),
        };
        plane.fill_path(path, FillRule::Winding, true, t);
        let mut coverage = Vec::with_capacity(w * h);
        for row in y..y + h {
            let start = row * width as usize + x;
            let line = &mut plane.data_mut()[start..start + w];
            coverage.extend_from_slice(line);
            line.fill(0);
        }
        Some(Stamp {
            x,
            y,
            width: w,
            coverage: coverage.into_boxed_slice(),
            used: false,
        })
    }

    pub(super) fn finish(&mut self) {
        self.plane = None;
        self.entries.retain(|_, stamp| {
            if !std::mem::take(&mut stamp.used) {
                self.bytes -= stamp.coverage.len();
                return false;
            }
            true
        });
    }
}

impl Stamp {
    fn paint(&mut self, target: &mut Pixmap, color: Color) -> bool {
        let stride = target.width() as usize;
        if self.x + self.width > stride
            || self.y + self.coverage.len() / self.width > target.height() as usize
        {
            return false;
        }
        let c = color.premultiply().to_color_u8();
        let fg = [c.red(), c.green(), c.blue(), c.alpha()].map(u16::from);
        let rows =
            target.data_mut().as_chunks_mut::<4>().0[self.y * stride..].chunks_exact_mut(stride);
        for (row, alpha) in rows.zip(self.coverage.chunks_exact(self.width)) {
            for (dst, &cov) in row[self.x..self.x + self.width].iter_mut().zip(alpha) {
                if cov == 0 {
                    continue;
                }
                // Match tiny-skia's low-precision solid source-over pipeline.
                // Opaque colors interpolate in one operation. Translucent
                // colors pre-scale the premultiplied source before blending.
                // Keep the same byte rounding for both passes.
                let q = u16::from(cov);
                let scale_byte = |x: u16| (x + 255) >> 8;
                if fg[3] == 255 {
                    for k in 0..4 {
                        dst[k] = scale_byte(u16::from(dst[k]) * (255 - q) + fg[k] * q) as u8;
                    }
                } else {
                    let keep = 255 - scale_byte(fg[3] * q);
                    for k in 0..4 {
                        dst[k] =
                            (scale_byte(fg[k] * q) + scale_byte(u16::from(dst[k]) * keep)) as u8;
                    }
                }
            }
        }
        self.used = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Outline, Pair, Renderer, Theme};
    use resvg::tiny_skia::{Paint, PathBuilder, Rect};
    use rustybuzz::ttf_parser::GlyphId;

    #[test]
    fn cubic_coverage_is_exact_at_the_original_buffer_position() {
        // Translating this Fixel curve into a small local tile before
        // rasterizing it changes the coverage near (1103,1092).
        let renderer = Renderer::new().unwrap();
        let mut outline = Outline::default();
        renderer
            .primary
            .face
            .outline_glyph(GlyphId(1156), &mut outline)
            .unwrap();
        let path = outline.0.finish().unwrap();
        let t = Transform::from_scale(0.023993999, -0.023993999).post_translate(1080.051, 1103.238);
        let mut original = Pixmap::new(1120, 1120).unwrap();
        let mut cached = original.clone();
        let mut cache = Cache::default();
        for (i, ink) in [
            Color::from_rgba8(78, 250, 92, 224),
            Color::WHITE,
            Color::from_rgba8(34, 55, 89, 65),
        ]
        .into_iter()
        .enumerate()
        {
            let mut paint = Paint::default();
            paint.set_color(ink);
            original.fill_path(&path, &paint, FillRule::Winding, t, None);
            assert!(cache.paint(&mut cached, ("Fixel", 1156), &path, t, ink));
            assert_eq!(cache.plane.is_some(), i == 0);
            cache.finish();
            assert!(cache.plane.is_none());
            assert_eq!(cache.entries.len(), 1);
            assert!(original.data() == cached.data());
        }
        cache.finish();
        assert_eq!(cache.bytes, 0);
        assert!(cache.entries.is_empty());
    }

    #[test]
    fn repaints_follow_the_current_background_theme_scale_and_baseline() {
        fn draw(r: &mut Renderer, reuse: bool, scale: f32, dark: bool, offset: f32) -> Pixmap {
            let mut f = r
                .frame(
                    420,
                    135,
                    scale,
                    Theme {
                        dark,
                        ..Theme::default()
                    },
                )
                .unwrap();
            assert!(!f.reuse_glyphs);
            f.reuse_glyphs = reuse;
            f.pixels
                .fill(Color::from_rgba8(230, 112, 64, if dark { 80 } else { 255 }));
            let ink = Pair(0xff204060, 0x7fd6e4ff);
            f.label("Ölçü • Größe 0,5×", 3.125 + offset, 13.25, 13., 116., ink);
            f.label("Åg • 123", -3., 34.5 + offset, 16., 128., ink);
            f.pixels
        }
        let mut r = Renderer::new().unwrap();
        for scale in [0.75, 1., 1.25, 1.5, 2., 3.] {
            for (dark, delta) in [(false, 0.), (true, 0.), (false, 0.25), (true, 1.)] {
                let expected = draw(&mut r, false, scale, dark, delta);
                let actual = draw(&mut r, true, scale, dark, delta);
                assert!(expected.data() == actual.data(), "{scale} {dark} {delta}");
                r.coverage.finish();
                assert!(r.coverage.bytes > 0);
            }
        }
    }

    #[test]
    fn limits_clipping_and_other_transforms_fall_back_without_painting() {
        let mut cache = Cache::default();
        let mut dst = Pixmap::new(128, 128).unwrap();
        let glyph = ("A", 1);
        let shape = PathBuilder::from_rect(Rect::from_xywh(0., 0., 8., 8.).unwrap());
        let t = Transform::from_scale(1., -1.).post_translate(4., 16.);
        for unsupported in [
            Transform::identity(),
            t.post_translate(-5., 0.),
            t.post_translate(0., 118.),
            Transform::from_scale(13., -13.).post_translate(4., 112.),
        ] {
            assert!(!cache.paint(&mut dst, glyph, &shape, unsupported, Color::BLACK));
        }
        assert!(dst.data().iter().all(|&v| v == 0));
        for i in 0..MAX_ENTRIES {
            let pos = t.post_translate((i % 100) as f32, (i / 100) as f32);
            assert!(cache.paint(&mut dst, glyph, &shape, pos, Color::WHITE));
        }
        cache.finish();
        assert!(!cache.paint(&mut dst, ("B", 1), &shape, t, Color::BLACK));
        assert!(cache.paint(&mut dst, glyph, &shape, t, Color::BLACK));
        cache.finish();
        assert_eq!(cache.entries.len(), 1);
        let retained = cache.bytes;
        assert!(retained > 0);
        assert!(cache.paint(&mut dst, ("B", 1), &shape, t, Color::WHITE));
        assert_eq!(cache.bytes, 2 * retained);
        cache.finish();
        cache.finish();
        let large = Transform::from_scale(11., -11.).post_translate(8., 100.);
        let mut accepted = 0;
        while accepted < MAX_ENTRIES
            && cache.paint(
                &mut dst,
                glyph,
                &shape,
                large.post_translate(accepted as f32 / 10., 0.),
                Color::WHITE,
            )
        {
            accepted += 1;
        }
        assert!(accepted > 0 && accepted < MAX_ENTRIES);
        assert!(cache.bytes <= MAX_MASK_BYTES && cache.bytes + 90 * 90 > MAX_MASK_BYTES);
        cache.finish();
        cache.finish();
        assert_eq!(cache.bytes, 0);
    }
}
