//! Small SVG artwork uses three samples per axis. The sidebar scrolls
//! vertically, so keep coverage at every third of a row. A new vertical
//! position can reuse the same raster without resampling the SVG.
use super::Icon;
use resvg::tiny_skia::{ColorU8, Pixmap, Transform};

pub(super) const ARTWORK: &[&str] = &[
    "Wifi2",
    "Bluetooth",
    "Globe",
    "Cog",
    "SwatchBook",
    "SunDim",
    "Volume3",
    "Search2",
    "Expand",
    "Minimise",
    "X",
];

const SAMPLES: u32 = 3;
const MAX_SIDE: u32 = 48;

#[derive(Clone, Copy, PartialEq)]
struct Key {
    scale: f32,
    dx: f32,
    flip: bool,
    ink: Option<ColorU8>,
}

pub(super) struct Raster {
    key: Key,
    rows: Pixmap,
}

impl Icon {
    pub(super) fn small_symbol(
        &mut self,
        dest: &mut Pixmap,
        origin: (f32, f32),
        scale: f32,
        flip: bool,
        ink: Option<ColorU8>,
    ) -> bool {
        if scale > 2. {
            return false;
        }
        let (x, y) = (origin.0 * scale, origin.1 * scale);
        let size = self.tree.size();
        let (w, h) = (size.width() * scale, size.height() * scale);
        if !x.is_finite()
            || !y.is_finite()
            || x >= dest.width() as f32
            || y >= dest.height() as f32
            || x + w <= 0.
            || y + h <= 0.
        {
            return true;
        }
        // A centred odd-size glyph starts half a logical pixel down in
        // an even badge. Align the grid there even if first drawn mid-scroll.
        let phase = ((size.height() % 2.) * 0.5 * scale).fract();
        let key = Key {
            scale,
            dx: x - x.floor(),
            flip,
            ink,
        };
        if let Some(hit) = self.symbol.as_ref().filter(|hit| hit.key == key) {
            hit.paint(dest, x.floor() as i32, y - phase);
            return true;
        }
        let width = (w + key.dx).ceil() as u32;
        let height = (h + phase).ceil() as u32;
        if width > MAX_SIDE || height > MAX_SIDE {
            return false;
        }
        let Some(mut coverage) = Pixmap::new(width * SAMPLES, height * SAMPLES) else {
            return false;
        };
        let tr = Transform::from_scale(scale, if flip { -scale } else { scale })
            .post_translate(key.dx, if flip { phase + h } else { phase })
            .post_scale(SAMPLES as f32, SAMPLES as f32);
        resvg::render(&self.tree, tr, &mut coverage.as_mut());
        let Some(mut rows) = integrate(&coverage) else {
            return false;
        };
        if let Some(color) = ink {
            tint(&mut rows, color);
        }
        let raster = Raster { key, rows };
        raster.paint(dest, x.floor() as i32, y - phase);
        self.symbol = Some(raster);
        true
    }
}

fn integrate(coverage: &Pixmap) -> Option<Pixmap> {
    // Each row averages a device pixel of premultiplied RGBA ending
    // at that sample. Transparent padding lets the edges move too.
    let n = SAMPLES as usize;
    let width = coverage.width() / SAMPLES;
    let mut out = Pixmap::new(width, coverage.height() + SAMPLES + 1)?;
    let source = coverage.data().as_chunks::<4>().0;
    let stride = coverage.width() as usize;
    let count = (SAMPLES * SAMPLES) as u16;
    for (i, line) in out
        .data_mut()
        .as_chunks_mut::<4>()
        .0
        .chunks_exact_mut(width as usize)
        .enumerate()
    {
        let start = i.saturating_sub(n) * stride;
        let end = (i * stride).min(source.len());
        for (x, pixel) in line.iter_mut().enumerate() {
            let mut sum = [0u16; 4];
            for row in source[start..end].chunks_exact(stride) {
                for p in &row[x * n..(x + 1) * n] {
                    for (s, &v) in sum.iter_mut().zip(p) {
                        *s += u16::from(v);
                    }
                }
            }
            *pixel = sum.map(|v| ((v + count / 2) / count) as u8);
        }
    }
    Some(out)
}

impl Raster {
    fn paint(&self, dest: &mut Pixmap, x: i32, y: f32) {
        let stride = dest.width() as usize;
        let w = self.rows.width() as usize;
        let start = (-x).max(0) as usize;
        let left = x.max(0) as usize;
        let len = (w - start).min(stride - left);
        let top = y.floor() as i32;
        let row = (1. - (y - y.floor())) * SAMPLES as f32;
        let mix = ((row - row.floor()) * 256.).round() as u16;
        let source = self.rows.data().as_chunks::<4>().0;
        let dest = dest.data_mut().as_chunks_mut::<4>().0;
        for (j, line) in dest
            .chunks_exact_mut(stride)
            .skip(top.max(0) as usize)
            .enumerate()
        {
            let from = (j + (-top).max(0) as usize) * SAMPLES as usize + row as usize;
            let offset = from * w + start;
            let next = if mix == 0 { offset } else { offset + w };
            // A fractional shift uses one additional source row.
            if next + len > source.len() {
                break;
            }
            for ((dst, a), b) in line[left..left + len]
                .iter_mut()
                .zip(&source[offset..offset + len])
                .zip(&source[next..next + len])
            {
                if a[3] == 0 && b[3] == 0 {
                    continue;
                }
                // Interpolate adjacent coverage rows, then composite once.
                let mut fg = *a;
                if mix != 0 {
                    for k in 0..4 {
                        fg[k] = ((u16::from(a[k]) * (256 - mix) + u16::from(b[k]) * mix + 128) >> 8)
                            as u8;
                    }
                }
                let remain = 255 - u16::from(fg[3]);
                for k in 0..4 {
                    dst[k] = fg[k] + ((u16::from(dst[k]) * remain + 255) >> 8) as u8;
                }
            }
        }
    }
}

pub(super) fn tint(dest: &mut Pixmap, color: ColorU8) {
    for px in dest.pixels_mut() {
        let alpha = ((u16::from(color.alpha()) * u16::from(px.alpha()) + 127) / 255) as u8;
        *px = ColorU8::from_rgba(color.red(), color.green(), color.blue(), alpha).premultiply();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Renderer, Theme};
    use resvg::tiny_skia::Color;

    #[test]
    fn small_symbols_follow_the_coverage_of_the_original_artwork() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.25, 1.5, 2.] {
            for &name in ARTWORK {
                let at = if renderer.icons[name].tree.size().width() == 21. {
                    0.5
                } else {
                    0.
                };
                let draw = |r: &mut Renderer, n: u32| {
                    let mut f = r
                        .frame(46 * n, 46 * n, scale * n as f32, Theme::default())
                        .unwrap();
                    f.icon(name, at, at);
                    f.pixels
                };
                let icon = draw(&mut renderer, 1);
                let large = draw(&mut renderer, 3);
                for y in 0..46 {
                    for x in 0..46 {
                        let mut sum = 0;
                        for yy in y * 3..y * 3 + 3 {
                            for xx in x * 3..x * 3 + 3 {
                                sum += u32::from(large.pixel(xx, yy).unwrap().alpha());
                            }
                        }
                        let expected = ((sum + 4) / 9) as u8;
                        let actual = icon.pixel(x, y).unwrap().alpha();
                        assert!(
                            actual.abs_diff(expected) <= 1,
                            "{name} at {scale}x ({x}, {y}) expected {expected}, got {actual}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn small_symbols_reuse_the_same_raster_through_vertical_scroll() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.25, 1.5, 2.] {
            let mut frames = Vec::new();
            let mut allocation = None;
            for step in 0..=16 {
                let mut f = renderer.frame(60, 64, scale, Theme::default()).unwrap();
                f.icon("Globe", 2.5, 0.5 + step as f32 * 0.25);
                frames.push(f.pixels);
                let ptr = renderer.icons["Globe"]
                    .symbol
                    .as_ref()
                    .unwrap()
                    .rows
                    .data()
                    .as_ptr();
                assert_eq!(
                    ptr,
                    *allocation.get_or_insert(ptr),
                    "frame {step} at {scale}x"
                );
            }
            // Four logical pixels put every tested scale back on a whole
            // physical row, without losing coverage during intermediate steps.
            let offset = (4. * scale) as usize * 60 * 4;
            let first = frames[0].data();
            let last = frames[16].data();
            assert_eq!(&first[..first.len() - offset], &last[offset..]);
            assert!(frames
                .windows(2)
                .all(|pair| pair[0].data() != pair[1].data()));
            let weight = |frame: &Pixmap| {
                frame
                    .pixels()
                    .iter()
                    .map(|px| u32::from(px.alpha()))
                    .sum::<u32>()
            };
            assert!(frames.iter().all(
                |frame| weight(frame).abs_diff(weight(&frames[0])) <= weight(&frames[0]) / 100
            ));
        }
    }

    #[test]
    fn small_symbols_clip_and_composite_each_fractional_row_once() {
        let mut renderer = Renderer::new().unwrap();
        let backdrop = Color::from_rgba8(80, 32, 112, 149);
        for (name, dark) in [("Globe", false), ("X", true), ("SwatchBook", false)] {
            for offset in 0..16 {
                let y = -4. + offset as f32 / 16.;
                let mut full = renderer
                    .frame(
                        56,
                        56,
                        1.,
                        Theme {
                            dark,
                            ..Default::default()
                        },
                    )
                    .unwrap();
                full.icon(name, 14.25, y + 16.);
                let image = full.pixels;
                let mut small = renderer
                    .frame(
                        15,
                        16,
                        1.,
                        Theme {
                            dark,
                            ..Default::default()
                        },
                    )
                    .unwrap();
                small.pixels.fill(backdrop);
                small.icon(name, -1.75, y);
                let mut expected = Pixmap::new(15, 16).unwrap();
                expected.fill(backdrop);
                expected.draw_pixmap(
                    -16,
                    -16,
                    image.as_ref(),
                    &resvg::tiny_skia::PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
                for (&actual, &want) in small.pixels.data().iter().zip(expected.data()) {
                    assert!(
                        actual.abs_diff(want) <= 1,
                        "{name}, offset {offset}: {actual} vs {want}"
                    );
                }
            }
        }
    }

    #[test]
    fn small_symbols_keep_fractional_placement_clipping_and_live_ink() {
        let mut renderer = Renderer::new().unwrap();
        let mut direct = Renderer::new().unwrap();
        let draw = |r: &mut Renderer, name: &str, scale, dark, x, y| {
            let mut f = r
                .frame(
                    46,
                    45,
                    scale,
                    Theme {
                        dark,
                        ..Theme::default()
                    },
                )
                .unwrap();
            f.pixels.fill(Color::from_rgba8(17, 33, 49, 223));
            f.icon(name, x, y);
            f.pixels
        };
        for name in ["X", "Search2", "Globe", "Volume3", "SwatchBook"] {
            for step in 0..12 {
                let scale = [1.25, 1.5, 2., 1.][step / 3];
                for (x, y) in [
                    (3.5, 0.25 * step as f32),
                    (-2.25, -1.5),
                    (31., 25.),
                    (3.5, 0.25 * step as f32),
                ] {
                    let dark = step % 2 == 0;
                    direct.icons.get_mut(name).unwrap().symbol = None;
                    let expected = draw(&mut direct, name, scale, dark, x, y);
                    let actual = draw(&mut renderer, name, scale, dark, x, y);
                    assert_eq!(actual.data(), expected.data(), "{name} at {scale}x");
                    let cached = &renderer.icons[name].symbol.as_ref().unwrap().rows;
                    assert!(
                        cached.width() <= MAX_SIDE
                            && cached.height() <= (MAX_SIDE + 1) * SAMPLES + 1
                    );
                }
            }
        }
        let mut test = Renderer::new().unwrap();
        for x in [f32::NAN, f32::INFINITY, -200., 200.] {
            draw(&mut test, "X", 1., false, x, 4.);
        }
        draw(&mut test, "X", 3., true, 0., 0.);
        assert!(test.icons["X"].symbol.is_none());
        let light = draw(&mut test, "X", 1., false, 4., 4.);
        let dark = draw(&mut test, "X", 1., true, 4., 4.);
        assert_ne!(light.data(), dark.data());
        assert_eq!(light.data(), draw(&mut test, "X", 1., false, 4., 4.).data());
        assert!(test.icons["X"].symbol.as_ref().unwrap().key.ink.is_none());
    }
}
