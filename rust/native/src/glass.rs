//! Retain the unadorned window surface, never client text or application content.
use super::{tokens::*, Area, Frame, Pixmap};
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

    fn square(self) -> Option<Self> {
        let strip = self.strip()?;
        (self.detail.is_none() && strip.width >= strip.height).then_some(Self {
            width: strip.height,
            ..strip
        })
    }
}

// The middle normally consists of a single scanline repeated many
// times. Keep the original corner pixels at both ends, including their
// antialiasing. Never infer missing rows from the radius alone.
pub(super) struct Glass {
    geometry: Geometry,
    rows: Vec<u8>,
    band: usize,
    split: Option<Split>,
}

// For a two-pane background the divider and the corner arcs need
// original pixels. Only the solid columns on each side can repeat.
#[derive(Clone, Copy)]
struct Split {
    divider: usize,
    side: usize,
}

impl Split {
    fn shrink(strip: &mut Geometry) -> Option<Self> {
        let divider = (strip.detail? * strip.scale) as u32;
        // The standard radius and the padding are even in physical
        // pixels. This keeps the divider on an integral logical unit.
        let side = (strip.radius * strip.scale) as u32 + 6;
        let width = 2 * side + 1;
        if strip.width <= width || divider < side || divider >= strip.width - side {
            return None;
        }
        strip.width = width;
        strip.detail = Some(side as f32 / strip.scale);
        Some(Self {
            divider: divider as usize,
            side: side as usize,
        })
    }

    fn solid_sides(self, data: &[u8]) -> bool {
        let mid = self.side;
        let (pixels, _) = data.as_chunks::<4>();
        pixels.chunks_exact(2 * mid + 1).all(|row| {
            row[mid - 5..mid].iter().all(|&p| p == row[mid - 1])
                && row[mid + 1..mid + 6].iter().all(|&p| p == row[mid + 1])
        })
    }

    fn restore_row(self, src: &[u8], dst: &mut [u8]) {
        let (src, _) = src.as_chunks::<4>();
        let (dst, _) = dst.as_chunks_mut::<4>();
        let end = dst.len() - self.side;
        dst[..self.side].copy_from_slice(&src[..self.side]);
        dst[self.side..self.divider].fill(src[self.side - 1]);
        dst[self.divider] = src[self.side];
        dst[self.divider + 1..end].fill(src[self.side + 1]);
        dst[end..].copy_from_slice(&src[self.side + 1..]);
    }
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
            split: None,
        })
    }

    fn restore(&self, pixels: &mut [u8]) {
        let stride = self.geometry.width as usize * 4;
        let stored = self.rows.len() - 2 * self.band;
        let height = self.band / stored;
        let (top, rest) = pixels.split_at_mut((height + 1) * stride);
        let (center, bottom) = rest.split_at_mut(rest.len() - height * stride);
        if let Some(split) = self.split {
            let ends = top
                .chunks_exact_mut(stride)
                .chain(bottom.chunks_exact_mut(stride));
            for (from, to) in self.rows.chunks_exact(stored).zip(ends) {
                split.restore_row(from, to);
            }
        } else {
            let (start, end) = self.rows.split_at(self.band + stride);
            top.copy_from_slice(start);
            bottom.copy_from_slice(end);
        }
        let row = &top[height * stride..];
        for line in center.chunks_exact_mut(stride) {
            line.copy_from_slice(row);
        }
    }
}

enum Layer {
    Background,
    Overlay,
}

// A plain rounded rectangle has changing pixels only at the corners.
// Sample all four as one small square with solid rows and columns
// separating them. This temporary image does not grow with window width.
struct Corners(Pixmap);

impl Corners {
    fn rows(&self, stride: usize, height: usize) -> impl Iterator<Item = (usize, usize)> {
        let side = self.0.width() as usize;
        let cap = side / 2 - 1;
        (0..cap).chain(side - cap..side).map(move |y| {
            let out_y = if y < cap { y } else { height - (side - y) };
            (y * side, out_y * stride)
        })
    }

    fn matches(&self, pixels: &Pixmap) -> bool {
        let w = pixels.width() as usize;
        let h = pixels.height() as usize;
        let side = self.0.width() as usize;
        if w < side || h < side {
            return false;
        }
        let cap = side / 2 - 1;
        let data = pixels.data();
        let tile = self.0.data();
        let at = (side * side / 2) * 4;
        let center = &tile[at..at + 4];
        // Checking adjacent pixels also covers direct byte edits anywhere
        // in a wide window. Never infer an unchanged canvas from a few samples.
        let solid = |line: &[u8]| line.starts_with(center) && line[4..] == line[..line.len() - 4];
        if !solid(&data[cap * w * 4..(h - cap) * w * 4]) {
            return false;
        }
        self.rows(w, h).all(|(a, b)| {
            tile[4 * a..4 * (a + cap)] == data[4 * b..4 * (b + cap)]
                && tile[4 * (a + side - cap)..4 * (a + side)]
                    == data[4 * (b + w - cap)..4 * (b + w)]
                && solid(&data[4 * (b + cap)..4 * (b + w - cap)])
        })
    }

    fn restore(&self, pixels: &mut Pixmap) {
        let w = pixels.width() as usize;
        let h = pixels.height() as usize;
        let side = self.0.width() as usize;
        let cap = side / 2 - 1;
        let src = self.0.pixels();
        let dst = pixels.pixels_mut();
        // The center colour repeats across the entire canvas. Copy a
        // complete scanline before restoring the corners on the end rows.
        let (row, rest) = dst.split_at_mut(w);
        row.fill(src[src.len() / 2]);
        for line in rest.chunks_exact_mut(w) {
            line.copy_from_slice(row);
        }
        for (a, b) in self.rows(w, h) {
            dst[b..b + cap].copy_from_slice(&src[a..a + cap]);
            dst[b + w - cap..b + w].copy_from_slice(&src[a + side - cap..a + side]);
        }
    }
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
        if let Some(square) = geometry.square() {
            return self.paint_corners(square, true).is_some();
        }
        let Some(glass) = self.draw_strip(geometry, Layer::Overlay) else {
            return false;
        };
        glass.restore(self.pixels.data_mut());
        true
    }

    fn paint_corners(&mut self, geometry: Geometry, overlay: bool) -> Option<()> {
        let side = geometry.width;
        let mut frame = self
            .renderer
            .frame(side, side, geometry.scale, self.theme)?;
        frame.window_radius = geometry.radius;
        frame.paint_canvas(geometry.canvas);
        if overlay {
            let plain = Corners(frame.pixels);
            if !plain.matches(&plain.0) || !plain.matches(&self.pixels) {
                return None;
            }
            frame.pixels = plain.0;
            let extent = side as f32 / geometry.scale;
            frame.paint_glass(extent, extent, None);
        }
        let tile = Corners(frame.pixels);
        if !tile.matches(&tile.0) {
            return None;
        }
        tile.restore(&mut self.pixels);
        Some(())
    }

    fn draw_strip(&mut self, geometry: Geometry, layer: Layer) -> Option<Glass> {
        let mut strip = geometry.strip()?;
        let split = match layer {
            Layer::Background => Split::shrink(&mut strip),
            Layer::Overlay => None,
        };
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
        frame.paint_glass(
            strip.width as f32 / strip.scale,
            strip.height as f32 / strip.scale,
            strip.detail,
        );
        // Drop the short canvas after use. Only a caller that explicitly
        // starts a fresh window background will keep the finished glass.
        let mut glass = Glass::capture(strip, frame.pixels.take())?;
        if split.is_some_and(|s| !s.solid_sides(&glass.rows)) {
            return None;
        }
        glass.split = split;
        glass.geometry = geometry;
        Some(glass)
    }

    pub(super) fn prepare_canvas(&mut self, canvas: Canvas) {
        self.canvas_kind = Some(canvas);
        if canvas == Canvas::Rounded
            && self
                .geometry(None, canvas)
                .square()
                .and_then(|square| self.paint_corners(square, false))
                .is_some()
        {
            return;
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
    fn corner_images_depend_on_radius_and_scale_instead_of_window_width() {
        let base = Geometry {
            width: 4096,
            height: 203,
            scale: 1.,
            radius: R_LG,
            detail: None,
            canvas: Canvas::Rounded,
            dark: false,
            contrast: false,
        };
        for (scale, radius, side) in [(1., R_LG, 29), (2., R_LG, 53), (2., 0., 5)] {
            let g = Geometry {
                scale,
                radius,
                ..base
            };
            let square = g.square().unwrap();
            assert_eq!((square.width, square.height), (side, side));
            assert!(Geometry { width: side, ..g }.square() == Some(square));
            assert!(Geometry {
                width: side - 1,
                ..g
            }
            .square()
            .is_none());
            assert!(Geometry { height: side, ..g }.square().is_none());
            for detail in [Some(0.), Some(250.)] {
                assert!(Geometry { detail, ..g }.square().is_none());
            }
        }
        assert!(Geometry {
            scale: 1.25,
            ..base
        }
        .square()
        .is_none());
    }

    #[test]
    fn only_an_untouched_canvas_can_be_rebuilt_from_corners() {
        let mut renderer = Renderer::new().unwrap();
        for (scale, side) in [(1., 29usize), (2., 53)] {
            let mut small = renderer
                .frame(side as u32, side as u32, scale, Theme::default())
                .unwrap();
            small.window_radius = R_LG;
            small.paint_canvas(Canvas::Rounded);
            let tile = Corners(small.pixels);
            let (w, h) = (side + 26, side + 17);
            let mut full = renderer
                .frame(w as u32, h as u32, scale, Theme::default())
                .unwrap();
            full.window_radius = R_LG;
            full.paint_canvas(Canvas::Rounded);
            let mut copy = full.pixels.clone();
            copy.data_mut().fill(0);
            tile.restore(&mut copy);
            assert!(copy == full.pixels);
            assert!(tile.matches(&copy));
            let cap = side / 2 - 1;
            let positions = |n: usize| [0, cap - 1, cap, n / 2, n - cap - 1, n - cap, n - 1];
            for y in positions(h) {
                for x in positions(w) {
                    for channel in 0..4 {
                        let at = (w * y + x) * 4 + channel;
                        copy.data_mut()[at] ^= 1;
                        assert!(!tile.matches(&copy), "pixel {x} × {y}, channel {channel}");
                        copy.data_mut()[at] ^= 1;
                    }
                }
            }
            assert!(copy == full.pixels);
        }
    }

    #[test]
    fn split_samples_retain_the_divider_and_both_outer_edges() {
        let mut renderer = Renderer::new().unwrap();
        for (s, radius) in [(1, R_LG), (2, R_LG), (1, 0.), (2, 0.)] {
            let scale = s as f32;
            let side = radius as u32 * s + 6;
            let w = 2 * side + 1;
            let low = side / s;
            for (width, divider, short) in [
                (w, low, false),
                (w + 1, low, true),
                (121 * s, 0, false),
                (121 * s, low - 1, false),
                (121 * s, low, true),
                (121 * s, 121 - low - 1, true),
                (121 * s, 121 - low, false),
                (800 * s, 250, true),
            ] {
                let detail = Some(divider as f32);
                let height = 73 * s;
                let logical = width as f32 / scale;
                let mut f = renderer
                    .frame(width, height, scale, Theme::default())
                    .unwrap();
                f.window_radius = radius;
                f.paint_canvas(Canvas::Rounded);
                f.paint_glass(logical, 73., detail);
                let expected = f.pixels;
                for fill in [0x3c, 0x9a] {
                    let mut f = renderer
                        .frame(width, height, scale, Theme::default())
                        .unwrap();
                    f.window_radius = radius;
                    f.prepare_canvas(Canvas::Rounded);
                    f.pixels.data_mut().fill(fill);
                    f.window_background(logical, 73., detail);
                    assert!(f.pixels == expected, "{scale} {radius} {width} {divider}");
                    let saved = f.renderer.glass.as_ref().unwrap();
                    assert_eq!(saved.split.is_some(), short);
                    assert_eq!(saved.geometry.detail, detail);
                    if short {
                        let rows = 2 * (radius as u32 * s + 1) + 1;
                        assert_eq!(saved.rows.len(), (w * rows * 4) as usize);
                        assert!(saved.rows.capacity() <= LIMIT);
                    }
                }
            }
        }
    }

    #[test]
    fn either_side_of_a_split_must_be_solid_before_repeating_columns() {
        let split = Split {
            side: 6,
            divider: 24,
        };
        let mut rows = vec![0; 13 * 4 * 3];
        for row in rows.as_chunks_mut::<{ 13 * 4 }>().0 {
            row[6 * 4..7 * 4].fill(42);
            row[7 * 4..].fill(10);
        }
        assert!(split.solid_sides(&rows));
        for y in 0..3 {
            for x in (1..6).chain(7..12) {
                for channel in 0..4 {
                    let i = (13 * y + x) * 4 + channel;
                    rows[i] ^= 1;
                    assert!(!split.solid_sides(&rows));
                    rows[i] ^= 1;
                }
            }
        }
        assert!(split.solid_sides(&rows));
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
            (29, 30, 1., R_LG, Canvas::Rounded, None, true),
            (53, 54, 2., R_LG, Canvas::Rounded, None, true),
            (706, 91, 1., R_LG, Canvas::Rounded, None, true),
            (767, 175, 2., R_LG, Canvas::Clear, None, true),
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
