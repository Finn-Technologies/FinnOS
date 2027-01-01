//! Bounded preview images. Decode off the event loop and reuse the result.
mod bmp;
use super::{Area, Frame};
use resvg::tiny_skia::{FillRule, FilterQuality, Paint, Pattern, Pixmap, SpreadMode, Transform};

pub struct Thumbnail(Pixmap);

impl Thumbnail {
    /// Accept already decoded, premultiplied images from bounded decoders.
    pub fn from_pixmap(image: Pixmap) -> Self {
        Self(image)
    }

    pub fn png(bytes: &[u8]) -> Option<Self> {
        // Check dimensions before allocating pixels, even for helper output.
        if bytes.len() > 1024 * 1024 || bytes.get(..16)? != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" {
            return None;
        }
        let width = u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?);
        let height = u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?);
        if !(1..=512).contains(&width) || !(1..=512).contains(&height) {
            return None;
        }
        Pixmap::decode_png(bytes).ok().map(Self)
    }
}

impl Frame<'_> {
    /// Show the entire document page or screenshot within the available area.
    pub fn contain(&mut self, image: &Thumbnail, area: Area) {
        let Area(x, y, w, h) = area;
        let (iw, ih) = (image.0.width() as f32, image.0.height() as f32);
        let scale = (w / iw).min(h / ih);
        let (width, height) = (iw * scale, ih * scale);
        self.cover(
            image,
            Area(x + (w - width) / 2., y + (h - height) / 2., width, height),
            0.,
        );
    }

    /// Center crop without distorting the image or changing its source pixels.
    pub fn cover(&mut self, image: &Thumbnail, area: Area, radius: f32) {
        let Area(x, y, width, height) = area;
        if width <= 0. || height <= 0. {
            return;
        }
        let w = image.0.width() as f32;
        let h = image.0.height() as f32;
        let scale = (width / w).max(height / h);
        let position = Transform::from_scale(scale, scale)
            .post_translate(x + (width - w * scale) / 2., y + (height - h * scale) / 2.);
        let paint = Paint {
            shader: Pattern::new(
                image.0.as_ref(),
                SpreadMode::Pad,
                FilterQuality::Bilinear,
                1.,
                position,
            ),
            ..Paint::default()
        };
        self.pixels.fill_path(
            &area.path(radius),
            &paint,
            FillRule::Winding,
            self.transform(),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Renderer, Theme};
    use resvg::tiny_skia::Color;

    #[test]
    fn rejects_oversized_or_malformed_previews() {
        let large = Pixmap::new(513, 1).unwrap().encode_png().unwrap();
        assert!(Thumbnail::png(&large).is_none());
        assert!(Thumbnail::png(&large[..18]).is_none());
        assert!(Thumbnail::png(b"invalid").is_none());
    }

    #[test]
    fn rounded_crop_follows_scale_and_clips_the_source() {
        let mut source = Pixmap::new(100, 20).unwrap();
        source.fill(Color::WHITE);
        for row in source.pixels_mut().chunks_mut(100) {
            row[35..65].fill(Color::BLACK.premultiply().to_color_u8());
        }
        let image = Thumbnail::png(&source.encode_png().unwrap()).unwrap();
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.25, 2.] {
            let mut f = renderer.frame(100, 100, scale, Theme::default()).unwrap();
            f.cover(&image, Area(8., 8., 32., 32.), 8.);
            let at = |x: f32, y: f32| {
                f.pixels
                    .pixel((x * scale) as u32, (y * scale) as u32)
                    .unwrap()
            };
            assert_eq!(at(8., 8.).alpha(), 0);
            assert_eq!(at(4., 22.).alpha(), 0);
            assert_eq!(at(10., 22.).alpha(), 255);
            assert_eq!(at(10., 22.).red(), 0);
            assert_eq!(at(38., 22.).red(), 0);
        }
    }
}
