//! Retain the unadorned window surface, never client text or application content.
use super::{tokens::*, Area, Frame};
use std::borrow::Cow;

const LIMIT: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Canvas {
    Clear,
    Rounded,
    Solid,
}

#[derive(Clone, Copy, PartialEq)]
struct Geometry {
    width: u32,
    height: u32,
    scale: f32,
    radius: f32,
    detail: Option<f32>,
    canvas: Canvas,
    dark: bool,
    contrast: bool,
}

impl Geometry {
    fn covers(self, width: f32, height: f32) -> bool {
        width == self.width as f32 / self.scale && height == self.height as f32 / self.scale
    }

    // At 1× and 2× the standard glass has vertical sides between
    // the two corner bands. Shorten those sides by whole pixels.
    // Fractional transforms can change the antialiasing at the foot
    // of a curve. Keep them and large or unusual shapes on the full path.
    fn strip(self) -> Option<Self> {
        if !matches!(self.scale, 1. | 2.)
            || !matches!(self.radius, 0. | R_LG)
            || self.width > 4096
            || self.height > 4096
        {
            return None;
        }
        let width = self.width as f32 / self.scale;
        if width <= 2. * self.radius {
            return None;
        }
        if let Some(x) = self.detail {
            if x != 0. && (x.fract() != 0. || !(self.radius..=width - self.radius).contains(&x)) {
                return None;
            }
        }
        // Leave three middle rows so capture can check the repetition.
        let height = 2 * (self.radius * self.scale).ceil() as u32 + 5;
        (self.height > height).then_some(Self { height, ..self })
    }
}

// The middle normally consists of a single scanline repeated many
// times. Keep the original corner pixels at both ends, including their
// antialiasing. Never infer missing rows from the radius alone.
pub(super) struct Glass {
    geometry: Geometry,
    rows: Vec<u8>,
    band: usize,
}

impl Glass {
    fn capture<'a>(geometry: Geometry, pixels: impl Into<Cow<'a, [u8]>>) -> Option<Self> {
        let pixels = pixels.into();
        let stride = (geometry.width as usize).checked_mul(4)?;
        let cap = ((geometry.radius * geometry.scale).ceil() as usize).checked_add(1)?;
        let lines = geometry.height as usize;
        let size = cap.checked_mul(2)?.checked_add(1)?.checked_mul(stride)?;
        if size > LIMIT || lines <= 2 * cap + 1 || stride.checked_mul(lines)? != pixels.len() {
            return None;
        }
        let band = stride * cap;
        let (first, rest) = pixels.split_at(band + stride);
        let (middle, end) = rest.split_at(rest.len() - band);
        let row = &first[band..];
        if !middle.chunks_exact(stride).all(|line| line == row) {
            return None;
        }
        // The temporary strip belongs to this renderer. Reuse its allocation
        // and move just the bottom corners up over the extra check rows.
        // A live full-size canvas must stay intact for presentation.
        let rows = match pixels {
            Cow::Owned(mut rows) if rows.capacity() <= LIMIT => {
                let bottom = rows.len() - band;
                rows.copy_within(bottom.., band + stride);
                rows.truncate(size);
                rows
            }
            _ => {
                let mut rows = Vec::with_capacity(size);
                rows.extend_from_slice(first);
                rows.extend_from_slice(end);
                rows
            }
        };
        Some(Self {
            geometry,
            rows,
            band,
        })
    }

    fn restore(&self, pixels: &mut [u8]) {
        let stride = self.geometry.width as usize * 4;
        let (start, rest) = self.rows.split_at(self.band);
        let (row, end) = rest.split_at(stride);
        let (top, rest) = pixels.split_at_mut(self.band);
        let (center, bottom) = rest.split_at_mut(rest.len() - self.band);
        top.copy_from_slice(start);
        for line in center.chunks_exact_mut(stride) {
            line.copy_from_slice(row);
        }
        bottom.copy_from_slice(end);
    }
}

enum Layer {
    Canvas,
    Background,
    Overlay,
}

// A short canvas represents the full one only if the ends and every
// omitted row agree. The strip has an odd height and the same width.
fn matches_canvas(pixels: &[u8], strip: &[u8], stride: usize) -> bool {
    let band = (strip.len() - stride) / 2;
    let (top, tail) = strip.split_at(band);
    let (row, bottom) = tail.split_at(stride);
    pixels.starts_with(top)
        && pixels.ends_with(bottom)
        && pixels[band..pixels.len() - band]
            .chunks_exact(stride)
            .all(|line| line == row)
}

impl Frame<'_> {
    fn geometry(&self, detail: Option<f32>, canvas: Canvas) -> Geometry {
        Geometry {
            width: self.pixels.width(),
            height: self.pixels.height(),
            scale: self.scale,
            radius: self.window_radius,
            detail,
            canvas,
            dark: self.theme.dark,
            contrast: self.theme.high_contrast,
        }
    }

    // Unlike window_background, window_glass is an overlay. The client
    // can also change pixels directly. Never replace earlier artwork.
    pub(super) fn glass_on_canvas(&mut self, width: f32, height: f32, detail: Option<f32>) -> bool {
        let Some(canvas) = self.canvas_kind else {
            return false;
        };
        let geometry = self.geometry(detail, canvas);
        if !geometry.covers(width, height) {
            return false;
        }
        let Some(glass) = self.draw_strip(geometry, Layer::Overlay) else {
            return false;
        };
        glass.restore(self.pixels.data_mut());
        true
    }

    fn draw_strip(&mut self, geometry: Geometry, layer: Layer) -> Option<Glass> {
        let strip = geometry.strip()?;
        let mut frame = self
            .renderer
            .frame(strip.width, strip.height, strip.scale, self.theme)?;
        frame.window_radius = strip.radius;
        frame.paint_canvas(strip.canvas);
        if matches!(layer, Layer::Overlay)
            && !matches_canvas(
                self.pixels.data(),
                frame.pixels.data(),
                strip.width as usize * 4,
            )
        {
            return None;
        }
        if !matches!(layer, Layer::Canvas) {
            frame.paint_glass(
                strip.width as f32 / strip.scale,
                strip.height as f32 / strip.scale,
                strip.detail,
            );
        }
        // Drop the short canvas after use. Only a caller that explicitly
        // starts a fresh window background will keep the finished glass.
        let mut glass = Glass::capture(strip, frame.pixels.take())?;
        glass.geometry = geometry;
        Some(glass)
    }

    pub(super) fn prepare_canvas(&mut self, canvas: Canvas) {
        self.canvas_kind = Some(canvas);
        if canvas == Canvas::Rounded {
            if let Some(plain) = self.draw_strip(self.geometry(None, canvas), Layer::Canvas) {
                plain.restore(self.pixels.data_mut());
                return;
            }
        }
        self.paint_canvas(canvas);
    }

    fn paint_canvas(&mut self, canvas: Canvas) {
        let width = self.pixels.width() as f32 / self.scale;
        let height = self.pixels.height() as f32 / self.scale;
        if canvas == Canvas::Solid {
            self.pixels.fill(self.theme.color(SURFACE_CANVAS));
        } else {
            self.pixels.data_mut().fill(0);
            if canvas == Canvas::Rounded {
                self.rect(
                    Area(0., 0., width, height),
                    self.window_radius,
                    SURFACE_CANVAS,
                    None,
                );
            }
        }
    }

    /// Start an application window with its standard background and glass.
    /// This replaces any existing paint on a live window. Offscreen frames
    /// keep their caller-provided background, like `window_glass`.
    pub fn window_background(&mut self, width: f32, height: f32, detail: Option<f32>) {
        let Some(canvas) = self.canvas_kind else {
            self.paint_glass(width, height, detail);
            return;
        };
        let geometry = self.geometry(detail, canvas);
        let full = geometry.covers(width, height);
        if full {
            if self
                .renderer
                .glass
                .as_ref()
                .is_none_or(|g| g.geometry != geometry)
            {
                self.renderer.glass = self.draw_strip(geometry, Layer::Background);
            }
            if let Some(saved) = &self.renderer.glass {
                saved.restore(self.pixels.data_mut());
                return;
            }
        }
        self.renderer.glass = None;
        // Rebuild from the SDK canvas on a miss. Even accidental drawing
        // before this call must never enter the reusable surface.
        self.prepare_canvas(canvas);
        self.paint_glass(width, height, detail);
        if full {
            self.renderer.glass = Glass::capture(geometry, self.pixels.data());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Renderer, Theme};

    #[test]
    fn shorten_only_standard_surfaces_with_whole_pixel_sides() {
        let g = Geometry {
            width: 800,
            height: 540,
            scale: 1.,
            radius: R_LG,
            detail: Some(250.),
            canvas: Canvas::Rounded,
            dark: false,
            contrast: false,
        };
        let height = g.strip().unwrap().height;
        assert_eq!(height, 2 * R_LG as u32 + 5);
        assert_eq!(
            Geometry { scale: 2., ..g }.strip().unwrap().height,
            4 * R_LG as u32 + 5
        );
        assert_eq!(Geometry { radius: 0., ..g }.strip().unwrap().height, 5);
        for full in [
            Geometry { height, ..g },
            Geometry { width: 4097, ..g },
            Geometry { height: 4097, ..g },
            Geometry {
                width: 24,
                detail: None,
                ..g
            },
            Geometry { scale: 1.5, ..g },
            Geometry { radius: 3., ..g },
            Geometry {
                detail: Some(0.5),
                ..g
            },
            Geometry {
                detail: Some(250.25),
                ..g
            },
            Geometry {
                detail: Some(795.),
                ..g
            },
        ] {
            assert!(full.strip().is_none());
        }
    }

    #[test]
    fn saved_surface_matches_both_glass_layers_after_reconfiguration() {
        let mut renderer = Renderer::new().unwrap();
        for (w, h, scale, radius, canvas, detail, dark, high_contrast) in [
            (197, 123, 1., R_LG, Canvas::Rounded, Some(52.), false, false),
            (197, 123, 1., R_LG, Canvas::Clear, Some(52.), false, false),
            (197, 123, 1., R_LG, Canvas::Clear, Some(52.), true, false),
            (197, 123, 1., R_LG, Canvas::Clear, Some(52.), true, true),
            (197, 123, 1., 0., Canvas::Clear, Some(52.), true, true),
            (197, 123, 1., 0., Canvas::Clear, None, true, true),
            (197, 123, 1., 0., Canvas::Clear, Some(0.), true, true),
            (197, 123, 1.25, 0., Canvas::Clear, Some(35.5), true, false),
            (
                198,
                123,
                1.25,
                R_LG,
                Canvas::Rounded,
                Some(35.5),
                true,
                false,
            ),
            (
                198,
                121,
                1.25,
                R_LG,
                Canvas::Rounded,
                Some(35.5),
                true,
                false,
            ),
            (172, 131, 2., R_LG, Canvas::Solid, Some(0.), false, false),
            (221, 133, 2., R_LG, Canvas::Rounded, Some(52.), false, false),
            (221, 133, 2., R_LG, Canvas::Rounded, None, true, false),
            (221, 133, 2., R_LG, Canvas::Clear, Some(52.), false, false),
            // A shortened fractional path changes the bottom corner here.
            (
                172,
                350,
                1.253,
                R_LG,
                Canvas::Rounded,
                Some(0.),
                false,
                false,
            ),
            (185, 127, 0.75, R_LG, Canvas::Rounded, None, false, false),
        ] {
            let theme = Theme {
                dark,
                high_contrast,
                ..Default::default()
            };
            let width = w as f32 / scale;
            let height = h as f32 / scale;
            let mut f = renderer.frame(w, h, scale, theme).unwrap();
            f.window_radius = radius;
            f.paint_canvas(canvas);
            f.paint_glass(width, height, detail);
            let reference = f.pixels;
            for _ in 0..2 {
                let mut f = renderer.frame(w, h, scale, theme).unwrap();
                f.window_radius = radius;
                f.prepare_canvas(canvas);
                // A previous client paint must not become part of the cache.
                f.pixels.data_mut().fill(0xab);
                f.window_background(width, height, detail);
                assert!(
                    f.pixels == reference,
                    "{w} x {h} at {scale} {canvas:?} {detail:?}"
                );
                let saved = f.renderer.glass.as_ref().unwrap();
                assert!(saved.rows.len() < f.pixels.data().len());
                assert_eq!(saved.geometry.detail, detail);
            }
        }
    }

    #[test]
    fn plain_canvas_and_overlay_match_full_paint_without_retaining_pixels() {
        let mut renderer = Renderer::new().unwrap();
        for (w, h, scale, radius, canvas, detail, shorter) in [
            (25, 30, 1., R_LG, Canvas::Rounded, None, true),
            (49, 54, 2., R_LG, Canvas::Rounded, None, true),
            (133, 87, 1., R_LG, Canvas::Rounded, Some(48.), true),
            (145, 99, 2., R_LG, Canvas::Clear, Some(0.), true),
            (169, 113, 2., 0., Canvas::Solid, None, true),
            (121, 73, 1., R_LG, Canvas::Rounded, Some(42.5), false),
            (152, 126, 1.5, R_LG, Canvas::Rounded, None, false),
            (40, 47, 2., R_LG, Canvas::Rounded, None, false),
        ] {
            let width = w as f32 / scale;
            let height = h as f32 / scale;
            let mut f = renderer.frame(w, h, scale, Theme::default()).unwrap();
            f.window_radius = radius;
            f.paint_canvas(canvas);
            let plain = f.pixels.clone();
            f.paint_glass(width, height, detail);
            let expected = f.pixels.clone();
            f.pixels.data_mut().fill(0xab);
            f.prepare_canvas(canvas);
            assert!(f.pixels == plain, "canvas {w} × {h}");
            assert_eq!(f.glass_on_canvas(width, height, detail), shorter);
            if !shorter {
                assert!(f.pixels == plain);
            }
            f.pixels = plain;
            f.window_glass(width, height, detail);
            assert!(f.pixels == expected, "overlay {w} × {h}");
            assert!(f.renderer.glass.is_none());
        }
    }

    #[test]
    fn direct_pixel_edits_and_partial_overlays_always_composite_in_place() {
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer.frame(121, 79, 1., Theme::default()).unwrap();
        f.window_radius = R_LG;
        f.prepare_canvas(Canvas::Rounded);
        f.window_background(121., 79., None);
        let saved = f.renderer.glass.as_ref().unwrap().rows.clone();
        for y in [0, 12, 13, 14, 39, 64, 65, 66, 78] {
            f.prepare_canvas(Canvas::Rounded);
            let at = (121 * y + 54) * 4;
            f.pixels.data_mut()[at..at + 4].copy_from_slice(&[22, 44, 77, 255]);
            let original = f.pixels.clone();
            assert!(!f.glass_on_canvas(121., 79., None));
            assert!(f.pixels == original);
            f.paint_glass(121., 79., None);
            let expected = f.pixels.clone();
            f.pixels = original;
            f.window_glass(121., 79., None);
            assert!(f.pixels == expected, "row {y}");
            assert_eq!(f.renderer.glass.as_ref().unwrap().rows, saved);
        }
        f.prepare_canvas(Canvas::Rounded);
        let plain = f.pixels.clone();
        assert!(!f.glass_on_canvas(121., 78., None));
        assert!(!f.glass_on_canvas(120., 79., None));
        assert!(f.pixels == plain);
        f.window_glass(121., 79., None);
        let once = f.pixels.clone();
        assert!(!f.glass_on_canvas(121., 79., None));
        f.window_glass(121., 79., None);
        assert!(f.pixels != once);
        assert_eq!(f.renderer.glass.as_ref().unwrap().rows, saved);
    }

    #[test]
    fn shorten_owned_pixels_in_place_but_bound_the_backing_allocation() {
        let geometry = Geometry {
            width: 123,
            height: 2 * R_LG as u32 + 5,
            scale: 1.,
            radius: R_LG,
            detail: None,
            canvas: Canvas::Rounded,
            dark: false,
            contrast: false,
        };
        let stride = geometry.width as usize * 4;
        let band = (R_LG as usize + 1) * stride;
        let size = geometry.height as usize * stride;
        let mut original = vec![25; size];
        original[..band].fill(10);
        original[size - band..].fill(90);
        let reference = Glass::capture(geometry, original.as_slice()).unwrap();
        for capacity in [size, LIMIT + 1] {
            let mut pixels = Vec::with_capacity(capacity);
            pixels.extend_from_slice(&original);
            let start = pixels.as_ptr();
            let saved = Glass::capture(geometry, pixels).unwrap();
            assert!(saved.rows.capacity() <= LIMIT);
            assert_eq!(saved.rows, reference.rows);
            if capacity == size {
                assert_eq!(saved.rows.as_ptr(), start);
            }
            let mut restored = vec![0; size];
            saved.restore(&mut restored);
            assert_eq!(restored, original);
        }
        original[band + stride] ^= 1;
        assert!(Glass::capture(geometry, original).is_none());
    }

    #[test]
    fn retain_only_exact_repetitions_within_the_pixel_budget() {
        let g = Geometry {
            width: 50,
            height: 60,
            scale: 1.,
            radius: 0.,
            detail: None,
            canvas: Canvas::Clear,
            dark: false,
            contrast: false,
        };
        let mut bytes = vec![0; 50 * 60 * 4];
        assert!(Glass::capture(g, &bytes).is_some());
        bytes[50 * 4 * 30] = 255;
        assert!(Glass::capture(g, &bytes).is_none());
        assert!(Glass::capture(Geometry { radius: 30., ..g }, &bytes).is_none());
        assert!(Glass::capture(
            Geometry {
                width: 8192,
                radius: 24.,
                ..g
            },
            vec![0; 8192 * 60 * 4]
        )
        .is_none());
    }

    #[test]
    fn offscreen_glass_retains_existing_art_and_does_not_cache_it() {
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer.frame(150, 110, 1., Theme::default()).unwrap();
        f.rect(Area(6., 6., 50., 18.), 0., DANGER, None);
        let artwork = f.pixels.clone();
        f.window_glass(150., 110., Some(61.));
        let expected = f.pixels;
        let mut other = renderer.frame_with(artwork, 1., Theme::default()).unwrap();
        other.window_background(150., 110., Some(61.));
        assert!(other.pixels == expected);
        assert!(renderer.glass.is_none());
    }
}
