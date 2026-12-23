//! Minimal Sixel decoder for inline images.
//!
//! libghostty-vt does not expose Sixel image storage through its stable
//! bindings, so DCS sixel sequences are decoded here and handed to the
//! renderer as RGBA images.

use std::collections::HashMap;

pub struct SixelImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct Parser<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(data: &'a [u8]) -> Self { Self { data, pos: 0 } }
    fn peek(&self) -> Option<u8> { self.data.get(self.pos).copied() }
    fn bump(&mut self) -> Option<u8> { let b = self.peek()?; self.pos += 1; Some(b) }
    fn number(&mut self) -> u32 {
        let mut n = 0u32;
        while let Some(b) = self.peek() {
            if b.is_ascii_digit() {
                n = n.saturating_mul(10).saturating_add(u32::from(b - b'0'));
                self.pos += 1;
            } else {
                break;
            }
        }
        n
    }
    fn skip_semis(&mut self) {
        while self.peek() == Some(b';') { self.pos += 1; }
    }
}

pub fn decode(dcs: &[u8]) -> Option<SixelImage> {
    // Locate the final 'q' introducer after optional numeric params.
    let qpos = dcs.iter().position(|&b| b == b'q')?;
    if !dcs[..qpos].iter().all(|&b| b.is_ascii_digit() || b == b';') {
        return None;
    }
    let mut p = Parser::new(dcs);
    p.pos = qpos + 1;

    let mut colors: HashMap<u8, [u8; 4]> = HashMap::new();
    let mut current_color = 0u8;
    let mut pixels: HashMap<(usize, usize), [u8; 4]> = HashMap::new();
    let mut x = 0usize;
    let mut band_y = 0usize;
    let mut repeat = 1usize;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut raster_h: Option<usize> = None;

    while let Some(b) = p.bump() {
        match b {
            b'#' => {
                let pc = p.number() as u8;
                if p.peek() == Some(b';') {
                    p.bump();
                    let pu = p.number();
                    p.skip_semis();
                    let p1 = p.number();
                    p.skip_semis();
                    let p2 = p.number();
                    p.skip_semis();
                    let p3 = p.number();
                    if pu == 2 {
                        colors.insert(pc, [
                            ((p1.min(100) * 255) / 100) as u8,
                            ((p2.min(100) * 255) / 100) as u8,
                            ((p3.min(100) * 255) / 100) as u8,
                            255,
                        ]);
                    } else if pu == 1 {
                        // HLS: convert with hue in degrees, lightness/saturation percent.
                        let h = (p1 as f32) * 360.0 / 360.0;
                        let l = p2.min(100) as f32 / 100.0;
                        let s = p3.min(100) as f32 / 100.0;
                        let (r, g, bb) = hls_to_rgb(h, l, s);
                        colors.insert(pc, [(r * 255.0) as u8, (g * 255.0) as u8, (bb * 255.0) as u8, 255]);
                    }
                }
                current_color = pc;
            }
            b'!' => {
                repeat = p.number().max(1) as usize;
            }
            b'"' => {
                let _pan = p.number();
                p.skip_semis();
                let _pad = p.number();
                p.skip_semis();
                let _ph = p.number();
                p.skip_semis();
                let pv = p.number() as usize;
                if pv > 0 { raster_h = Some(pv); }
            }
            b'$' => {
                x = 0;
            }
            b'-' => {
                band_y += 6;
                x = 0;
            }
            b'?'..=b'~' => {
                let bits = b - 0x3f;
                let color = colors.get(&current_color).copied().unwrap_or([255, 255, 255, 255]);
                for _ in 0..repeat {
                    for bit in 0..6 {
                        if bits & (1 << bit) != 0 {
                            let y = band_y + bit as usize;
                            pixels.insert((x, y), color);
                            if x + 1 > max_x { max_x = x + 1; }
                            if y + 1 > max_y { max_y = y + 1; }
                        }
                    }
                    x += 1;
                    if x > 8192 { break; }
                }
                repeat = 1;
            }
            b'\r' | b'\n' | b'\t' | b' ' => {}
            _ => {}
        }
        if max_y > 8192 || max_x > 8192 { return None; }
    }

    if max_x == 0 || max_y == 0 {
        return None;
    }
    let width = max_x;
    let height = raster_h.unwrap_or(max_y).min(max_y.max(6)).max(max_y);
    let mut rgba = vec![0u8; width * height * 4];
    for ((px, py), color) in pixels {
        if px >= width || py >= height { continue; }
        let idx = (py * width + px) * 4;
        rgba[idx..idx + 4].copy_from_slice(&color);
    }
    Some(SixelImage { width: width as u32, height: height as u32, rgba })
}

fn hls_to_rgb(h: f32, l: f32, s: f32) -> (f32, f32, f32) {
    if s <= 0.0 { return (l, l, l); }
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = ((h % 360.0) + 360.0) % 360.0 / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r1, g1, b1) = match hp as i32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    (r1 + m, g1 + m, b1 + m)
}
