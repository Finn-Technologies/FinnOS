//! Reuse rounded controls only over a uniform backdrop. Skip clipped controls
//! and nonuniform backgrounds, including labels, photos and gradients.
//! The vector draw supplies both the antialiased corners and the stroke.
use super::{Area, Color, Pixmap};
use std::collections::HashMap;

type Pixel = [u8; 4];
const LIMIT: usize = 128 * 1024;
const MAX_SHAPES: usize = 128;
const MAX_RUNS: usize = 2048;

// The same area and tokens can describe a centered stroke, an
// interior card outline or a card with a gradient behind it.
#[derive(Clone, Copy, Hash, Eq, PartialEq)]
pub(super) enum Style {
    Rect,
    Card,
    Hero,
}

#[derive(Hash, Eq, PartialEq)]
struct Key {
    style: Style,
    // Absolute position and scale affect corner coverage, even for
    // shapes with equal nominal dimensions. Resolve colors first.
    geometry: [u32; 6],
    fill: Pixel,
    edge: Option<Pixel>,
    contrast: bool,
    background: Pixel,
}

pub(super) struct Shape {
    key: Key,
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

// End offsets are exclusive. A run ends at a pixel column and a row
// ends at a run index. The plane and run limits both fit in u16.
struct Run {
    color: Pixel,
    end: u16,
}

struct Row {
    repeats: u16,
    end: u16,
}

struct Tile {
    rows: Box<[Row]>,
    runs: Box<[Run]>,
    used: bool,
}

#[derive(Default)]
pub(super) struct Cache {
    tiles: HashMap<Key, Tile>,
    bytes: usize,
}

fn pixel(color: Color) -> Pixel {
    let c = color.to_color_u8();
    [c.red(), c.green(), c.blue(), c.alpha()]
}

fn solid(line: &[Pixel]) -> bool {
    line[1..] == line[..line.len() - 1]
}

impl Shape {
    pub(super) fn styled(mut self, style: Style) -> Self {
        self.key.style = style;
        self
    }

    pub(super) fn new(
        pixels: &Pixmap,
        area: Area,
        radius: f32,
        scale: f32,
        fill: Color,
        edge: Option<Color>,
        contrast: bool,
    ) -> Option<Self> {
        let Area(x, y, w, h) = area;
        if !matches!(scale, 1. | 2.)
            || ![x, y, w, h, radius].into_iter().all(f32::is_finite)
            || w < 2.
            || h < 2.
            || radius < 2.
            || pixels.width() > 4096
            || pixels.height() > 4096
        {
            return None;
        }
        // Retain the two pixels around the curve for the widest supported
        // stroke (2 physical pixels) and its antialiasing. No clipping.
        let left = (x * scale).floor() - 2.;
        let top = (y * scale).floor() - 2.;
        let right = ((x + w) * scale).ceil() + 2.;
        let bottom = ((y + h) * scale).ceil() + 2.;
        if left < 0. || top < 0. || right > pixels.width() as f32 || bottom > pixels.height() as f32
        {
            return None;
        }
        let width = (right - left) as usize;
        let height = (bottom - top) as usize;
        if width * height > 512 * 1024 || width.min(height) > 512 {
            return None;
        }
        let stride = pixels.width() as usize;
        let start = top as usize * stride;
        let first = left as usize;
        let rows = &pixels.data().as_chunks::<4>().0[start..start + height * stride];
        let background = rows[first];
        if !rows
            .chunks_exact(stride)
            .all(|row| row[first] == background && solid(&row[first..first + width]))
        {
            return None;
        }
        Some(Self {
            key: Key {
                style: Style::Rect,
                geometry: [x, y, w, h, radius, scale].map(f32::to_bits),
                fill: pixel(fill),
                edge: edge.map(pixel),
                contrast,
                background,
            },
            x: first,
            y: top as usize,
            width,
            height,
        })
    }
}

impl Tile {
    fn bytes(&self) -> usize {
        std::mem::size_of_val(&*self.rows) + std::mem::size_of_val(&*self.runs)
    }
}

impl Cache {
    pub(super) fn restore(&mut self, shape: &Shape, pixels: &mut Pixmap) -> bool {
        let Some(tile) = self.tiles.get_mut(&shape.key) else {
            return false;
        };
        let stride = pixels.width() as usize;
        let mut rows =
            pixels.data_mut().as_chunks_mut::<4>().0[shape.y * stride..].chunks_exact_mut(stride);
        // The same geometry produced these rows. Shape::new checked
        // the entire destination, including the outline, on this frame.
        let mut first = 0;
        let range = shape.x..shape.x + shape.width;
        for info in &tile.rows {
            let line = &mut rows.next().unwrap()[range.clone()];
            let mut col = 0;
            for run in &tile.runs[first..usize::from(info.end)] {
                let end = usize::from(run.end);
                if run.color != shape.key.background {
                    line[col..end].fill(run.color);
                }
                col = end;
            }
            first = usize::from(info.end);
            for _ in 0..info.repeats {
                rows.next().unwrap()[range.clone()].copy_from_slice(line);
            }
        }
        tile.used = true;
        true
    }

    pub(super) fn capture(&mut self, shape: Shape, pixels: &Pixmap) {
        if self.tiles.len() >= MAX_SHAPES || self.bytes >= LIMIT {
            return;
        }
        let stride = pixels.width() as usize;
        let source = pixels.data().as_chunks::<4>().0[shape.y * stride..].chunks_exact(stride);
        let mut rows: Vec<Row> = Vec::new();
        let mut runs = Vec::new();
        let mut previous = None;
        for row in source.take(shape.height) {
            let line = &row[shape.x..shape.x + shape.width];
            // Compress only byte-identical spans and rows. Keep all
            // fractional corners and outline colors from the original.
            if previous == Some(line) {
                rows.last_mut().unwrap().repeats += 1;
                continue;
            }
            previous = Some(line);
            let mut end = 0;
            for span in line.chunk_by(|a, b| a == b) {
                if runs.len() >= MAX_RUNS {
                    return;
                }
                end += span.len() as u16;
                runs.push(Run {
                    end,
                    color: span[0],
                });
            }
            rows.push(Row {
                repeats: 0,
                end: runs.len() as u16,
            });
        }
        let tile = Tile {
            rows: rows.into_boxed_slice(),
            runs: runs.into_boxed_slice(),
            used: true,
        };
        if self.bytes + tile.bytes() <= LIMIT {
            self.bytes += tile.bytes();
            let previous = self.tiles.insert(shape.key, tile);
            debug_assert!(previous.is_none());
        }
    }

    // Discard controls that disappeared, or changed color or position.
    pub(super) fn finish(&mut self) {
        self.tiles.retain(|_, tile| {
            if !std::mem::take(&mut tile.used) {
                self.bytes -= tile.bytes();
                return false;
            }
            true
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tokens::Pair, Renderer, Theme};

    fn draw(
        r: &mut Renderer,
        repaint: bool,
        scale: f32,
        theme: Theme,
        backdrop: Color,
        dx: f32,
    ) -> Pixmap {
        let mut f = r.frame(370, 154, scale, theme).unwrap();
        assert!(!f.repaint);
        f.repaint = repaint;
        f.pixels.fill(backdrop);
        let fill = Pair(0xb3ffffff, 0xa215192f);
        let edge = Some(Pair(0x1a000000, 0x40ffffff));
        f.rect(Area(4.5 + dx, 4., 171.2, 32.3), 6., fill, edge);
        f.rect(Area(7. + dx, 43.25, 26., 26.), 999., theme.focus(), None);
        f.rect(Area(39., 41., 3., 28.), 999., fill, None);
        f.rect(Area(53., 41., 88., 29.5), 11., Pair(0, 0), edge);
        f.pixels
    }

    #[test]
    fn flat_controls_and_both_card_styles_repaint_independently() {
        use crate::tokens::{HAIR_SOFT, R_SM, TILE};
        let mut renderer = Renderer::new().unwrap();
        let area = Area(8., 8., 52., 32.);
        for (scale, dark, high_contrast) in [
            (1., false, false),
            (2., true, false),
            (1., false, true),
            (2., true, true),
        ] {
            let theme = Theme {
                dark,
                high_contrast,
                ..Theme::default()
            };
            let mut images = Vec::new();
            for repaint in [false, true, true] {
                for (n, style) in [Style::Rect, Style::Card, Style::Hero]
                    .into_iter()
                    .enumerate()
                {
                    let mut frame = renderer.frame(144, 96, scale, theme).unwrap();
                    frame.repaint = repaint;
                    match style {
                        Style::Rect => frame.rect(area, R_SM, TILE, Some(HAIR_SOFT)),
                        Style::Card => frame.card(area, false),
                        Style::Hero => frame.card(area, true),
                    }
                    if repaint {
                        assert!(frame.pixels.data() == images[n]);
                    } else {
                        images.push(frame.pixels.take());
                    }
                }
                renderer.panels.finish();
            }
            assert_eq!(images[0] == images[1], high_contrast);
            assert_eq!(images[1] == images[2], high_contrast);
            assert_eq!(
                renderer.panels.tiles.len(),
                if high_contrast { 1 } else { 3 }
            );
        }
    }

    #[test]
    fn repaints_match_curves_strokes_and_changes_in_the_surface() {
        let mut r = Renderer::new().unwrap();
        for (scale, dark, high_contrast, alpha, dx) in [
            (1., false, false, 255, 0.),
            (1., false, false, 120, 0.),
            (2., false, true, 120, 0.),
            (2., true, true, 120, 0.),
            (2., true, false, 120, 0.3),
            (1., true, false, 0, 0.3),
        ] {
            let theme = Theme {
                dark,
                high_contrast,
                ..Theme::default()
            };
            let bg = Color::from_rgba8(142, 65, 9, alpha);
            let expected = draw(&mut r, false, scale, theme, bg, dx);
            for _ in 0..2 {
                let actual = draw(&mut r, true, scale, theme, bg, dx);
                assert!(
                    actual.data() == expected.data(),
                    "{scale} {dark} {high_contrast} {alpha} {dx}"
                );
                r.panels.finish();
                assert_eq!(r.panels.tiles.len(), 4);
                assert!(r.panels.bytes > 0);
            }
        }
        r.panels.finish();
        assert_eq!(r.panels.bytes, 0);
        assert!(r.panels.tiles.is_empty());
    }

    #[test]
    fn skip_even_one_different_pixel_inside_the_stroke_padding() {
        let mut dst = Pixmap::new(64, 48).unwrap();
        let area = Area(3., 5., 54., 31.);
        let shape =
            |p: &Pixmap, a, s| Shape::new(p, a, 6., s, Color::WHITE, Some(Color::BLACK), true);
        assert!(shape(&dst, area, 1.).is_some());
        assert!(shape(&dst, Area(1., 5., 54., 31.), 1.).is_none());
        assert!(shape(&dst, Area(3., 5., 60., 31.), 1.).is_none());
        assert!(shape(&dst, area, 1.1).is_none());
        for (x, y) in [(1, 3), (58, 37), (13, 14)] {
            let byte = (y * 64 + x) * 4 + 3;
            dst.data_mut()[byte] = 1;
            assert!(shape(&dst, area, 1.).is_none());
            dst.data_mut()[byte] = 0;
        }
    }

    #[test]
    fn replay_checks_the_background_and_keeps_a_bounded_history() {
        let mut cache = Cache::default();
        let mut dst = Pixmap::new(96, 80).unwrap();
        let make = |p: &Pixmap, x: f32| {
            Shape::new(p, Area(x, 3., 56., 54.), 6., 1., Color::WHITE, None, false).unwrap()
        };
        let control = make(&dst, 3.);
        dst.fill(Color::WHITE);
        cache.capture(control, &dst);
        cache.finish();
        let mut larger = Pixmap::new(103, 93).unwrap();
        larger.fill(Color::BLACK);
        assert!(!cache.restore(&make(&larger, 3.), &mut larger));
        larger.fill(Color::TRANSPARENT);
        assert!(cache.restore(&make(&larger, 3.), &mut larger));
        assert_eq!(larger.pixel(4, 6).unwrap().alpha(), 255);
        assert_eq!(larger.pixel(70, 6).unwrap().alpha(), 0);
        cache.finish();
        for n in 1..=MAX_SHAPES {
            cache.capture(make(&dst, 3. + n as f32 / 10.), &dst);
        }
        assert_eq!(cache.tiles.len(), MAX_SHAPES);
        assert!(cache.bytes <= LIMIT);
        cache.finish();
        cache.finish();
        assert_eq!(cache.bytes, 0);
    }

    #[test]
    fn stop_capturing_before_the_byte_limit_even_with_room_for_more_shapes() {
        let mut cache = Cache::default();
        let mut pixels = Pixmap::new(80, 80).unwrap();
        for n in 0..MAX_SHAPES {
            pixels.fill(Color::BLACK);
            let area = Area(3. + n as f32 / 20., 3., 48., 38.);
            let shape = Shape::new(&pixels, area, 4., 1., Color::WHITE, None, false).unwrap();
            // Many short runs on successive rows consume the byte budget
            // sooner than the normal long rows in a rounded button.
            for (y, row) in pixels
                .data_mut()
                .as_chunks_mut::<320>()
                .0
                .iter_mut()
                .enumerate()
            {
                for (x, p) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                    p[0] = (x / 2 + y) as u8;
                }
            }
            let count = cache.tiles.len();
            cache.capture(shape, &pixels);
            if cache.tiles.len() == count {
                break;
            }
        }
        assert!(cache.tiles.len() < MAX_SHAPES);
        assert!(cache.bytes > LIMIT - 12 * 1024 && cache.bytes <= LIMIT);
        cache.finish();
        cache.finish();
        assert_eq!(cache.bytes, 0);
    }
}
