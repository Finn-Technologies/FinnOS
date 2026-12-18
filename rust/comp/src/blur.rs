//! Pure `#![no_std]`, zero-allocation fixed-point backdrop blur and frosted
//! glass compositing engine for `finn-comp-rs`.
//!
//! Operates on packed premultiplied ARGB8888 (`0xAARRGGBB`) pixels so it runs
//! identically on software rendering (`virtio-gpu gl=off`) and hardware
//! targets with zero external `.so` dependencies.
//!
//! Three quarter-resolution box passes of radius 4 approximate a Gaussian with
//! sigma = sqrt(20) ~= 4.47 sampled px (~17.9 screen px, matching Figma
//! `blur_glass = 35`).

/// Quarter-resolution scale factor shared with `src/comp/core/backdrop_crop.hpp`.
pub const BACKDROP_SCALE_DIV: usize = 4;
/// Edge context kept on each side so 3 passes of radius 4 never clamp borders.
pub const BACKDROP_MARGIN_PX: usize = 12;
/// Fixed-point saturation boost (~1.22x; 256 = 1.0x) matching `src/comp`.
pub const GLASS_SATURATION_FP: i32 = 312;

#[inline]
pub const fn pack_argb(a: u8, r: u8, g: u8, b: u8) -> u32 {
    ((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32)
}

#[inline]
const fn ch_a(c: u32) -> i32 {
    ((c >> 24) & 0xff) as i32
}
#[inline]
const fn ch_r(c: u32) -> i32 {
    ((c >> 16) & 0xff) as i32
}
#[inline]
const fn ch_g(c: u32) -> i32 {
    ((c >> 8) & 0xff) as i32
}
#[inline]
const fn ch_b(c: u32) -> i32 {
    (c & 0xff) as i32
}

#[inline]
fn clamp_idx(i: isize, len: usize) -> usize {
    if i <= 0 {
        0
    } else if i as usize >= len {
        len - 1
    } else {
        i as usize
    }
}

/// Downsamples an ARGB8888 source buffer by 4x4 box averaging into `dst`.
/// `dst` must have length `>= dst_w * dst_h`.
pub fn downsample_quarter(
    src: &[u32],
    src_w: usize,
    src_h: usize,
    dst: &mut [u32],
    dst_w: usize,
    dst_h: usize,
) {
    if src_w == 0 || src_h == 0 || dst_w == 0 || dst_h == 0 {
        return;
    }
    if src.len() < src_w * src_h || dst.len() < dst_w * dst_h {
        return;
    }
    for dy in 0..dst_h {
        let sy0 = (dy * BACKDROP_SCALE_DIV).min(src_h - 1);
        for dx in 0..dst_w {
            let sx0 = (dx * BACKDROP_SCALE_DIV).min(src_w - 1);
            let mut sa = 0u32;
            let mut sr = 0u32;
            let mut sg = 0u32;
            let mut sb = 0u32;
            let mut count = 0u32;
            for oy in 0..BACKDROP_SCALE_DIV {
                let sy = (sy0 + oy).min(src_h - 1);
                let row = sy * src_w;
                for ox in 0..BACKDROP_SCALE_DIV {
                    let sx = (sx0 + ox).min(src_w - 1);
                    let c = src[row + sx];
                    sa += (c >> 24) & 0xff;
                    sr += (c >> 16) & 0xff;
                    sg += (c >> 8) & 0xff;
                    sb += c & 0xff;
                    count += 1;
                }
            }
            dst[dy * dst_w + dx] = pack_argb(
                (sa / count) as u8,
                (sr / count) as u8,
                (sg / count) as u8,
                (sb / count) as u8,
            );
        }
    }
}

/// One separable O(W*H) sliding-window box blur pass with caller-owned scratch
/// buffers (`scratch.len() >= w * h`, each `col_*.len() >= w`).
pub fn box_blur_pass(
    img: &mut [u32],
    scratch: &mut [u32],
    col_a: &mut [i32],
    col_r: &mut [i32],
    col_g: &mut [i32],
    col_b: &mut [i32],
    w: usize,
    h: usize,
    rad: usize,
) {
    if w == 0 || h == 0 || rad == 0 {
        return;
    }
    let pixels = w * h;
    if img.len() < pixels
        || scratch.len() < pixels
        || col_a.len() < w
        || col_r.len() < w
        || col_g.len() < w
        || col_b.len() < w
    {
        return;
    }

    let r = rad as isize;
    let span = (2 * rad + 1) as u32;
    let inv_span = (65_536u32 + span / 2) / span;

    // Horizontal pass: img -> scratch
    for y in 0..h {
        let row = y * w;
        let mut sa = 0i32;
        let mut sr = 0i32;
        let mut sg = 0i32;
        let mut sb = 0i32;
        for i in -r..=r {
            let c = img[row + clamp_idx(i, w)];
            sa += ch_a(c);
            sr += ch_r(c);
            sg += ch_g(c);
            sb += ch_b(c);
        }
        for x in 0..w {
            scratch[row + x] = pack_argb(
                ((sa as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                ((sr as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                ((sg as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                ((sb as u32 * inv_span + 32_768) >> 16).min(255) as u8,
            );
            let out_c = img[row + clamp_idx(x as isize - r, w)];
            let in_c = img[row + clamp_idx(x as isize + r + 1, w)];
            sa += ch_a(in_c) - ch_a(out_c);
            sr += ch_r(in_c) - ch_r(out_c);
            sg += ch_g(in_c) - ch_g(out_c);
            sb += ch_b(in_c) - ch_b(out_c);
        }
    }

    // Row-major vertical pass: scratch -> img
    col_a[..w].fill(0);
    col_r[..w].fill(0);
    col_g[..w].fill(0);
    col_b[..w].fill(0);
    for i in -r..=r {
        let row = clamp_idx(i, h) * w;
        for x in 0..w {
            let c = scratch[row + x];
            col_a[x] += ch_a(c);
            col_r[x] += ch_r(c);
            col_g[x] += ch_g(c);
            col_b[x] += ch_b(c);
        }
    }
    for y in 0..h {
        let dst_row = y * w;
        let out_row = clamp_idx(y as isize - r, h) * w;
        let in_row = clamp_idx(y as isize + r + 1, h) * w;
        for x in 0..w {
            img[dst_row + x] = pack_argb(
                ((col_a[x] as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                ((col_r[x] as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                ((col_g[x] as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                ((col_b[x] as u32 * inv_span + 32_768) >> 16).min(255) as u8,
            );
            let oc = scratch[out_row + x];
            let ic = scratch[in_row + x];
            col_a[x] += ch_a(ic) - ch_a(oc);
            col_r[x] += ch_r(ic) - ch_r(oc);
            col_g[x] += ch_g(ic) - ch_g(oc);
            col_b[x] += ch_b(ic) - ch_b(oc);
        }
    }
}

/// Three-pass quarter-res frosted blur matching `blur_glass = 35`.
pub fn blur_frosted_quarter(
    img: &mut [u32],
    scratch: &mut [u32],
    col_a: &mut [i32],
    col_r: &mut [i32],
    col_g: &mut [i32],
    col_b: &mut [i32],
    w: usize,
    h: usize,
) {
    for _ in 0..3 {
        box_blur_pass(img, scratch, col_a, col_r, col_g, col_b, w, h, 4);
    }
}

/// Fixed-point saturation boost (`256 = 1.0x`) preserving premultiplied alpha.
pub fn boost_saturation_premul(img: &mut [u32], factor_fp: i32) {
    if factor_fp == 256 {
        return;
    }
    for px in img.iter_mut() {
        let a = ch_a(*px);
        let r = ch_r(*px);
        let g = ch_g(*px);
        let b = ch_b(*px);
        let luma = (77 * r + 150 * g + 29 * b) >> 8;
        let nr = (luma + (((r - luma) * factor_fp) >> 8)).clamp(0, a);
        let ng = (luma + (((g - luma) * factor_fp) >> 8)).clamp(0, a);
        let nb = (luma + (((b - luma) * factor_fp) >> 8)).clamp(0, a);
        *px = pack_argb(a as u8, nr as u8, ng as u8, nb as u8);
    }
}

/// Fast `#![no_std]` square root using bit-level seed + 3 Newton iterations.
#[inline]
fn sqrt_f32(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut g = f32::from_bits(0x1fbd_1df5 + (x.to_bits() >> 1));
    for _ in 0..3 {
        g = 0.5 * (g + x / g);
    }
    g
}

/// Signed distance to a rounded rectangle centered at `(cx, cy)` with half-size
/// `(hx, hy)` and corner radius `r`. Negative values are inside.
#[inline]
pub fn rounded_rect_sdf(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    let ox = if qx > 0.0 { qx } else { 0.0 };
    let oy = if qy > 0.0 { qy } else { 0.0 };
    let inside = if qx > qy { qx } else { qy };
    let outside = sqrt_f32(ox * ox + oy * oy);
    outside + if inside < 0.0 { inside } else { 0.0 } - r
}

/// Composites a bilinearly upsampled blurred backdrop inside an antialiased
/// rounded rectangle, tinted for frosted glass with optional overall opacity.
pub fn composite_rounded_glass(
    dst: &mut [u32],
    dst_w: usize,
    dst_h: usize,
    blur: &[u32],
    blur_w: usize,
    blur_h: usize,
    radius: f32,
    tint_argb: u32,
    opacity: f32,
) {
    if dst_w == 0 || dst_h == 0 || blur_w == 0 || blur_h == 0 {
        return;
    }
    if dst.len() < dst_w * dst_h || blur.len() < blur_w * blur_h || opacity <= 0.0 {
        return;
    }
    let op = opacity.clamp(0.0, 1.0);
    let hx = dst_w as f32 * 0.5;
    let hy = dst_h as f32 * 0.5;
    let max_r = if hx < hy { hx } else { hy };
    let r = radius.clamp(0.0, max_r);

    let ta = ch_a(tint_argb);
    let tr = ch_r(tint_argb);
    let tg = ch_g(tint_argb);
    let tb = ch_b(tint_argb);
    let inv_ta = 255 - ta;

    let sx_step = (blur_w as f32) / (dst_w as f32);
    let sy_step = (blur_h as f32) / (dst_h as f32);
    let max_bx = blur_w - 1;
    let max_by = blur_h - 1;

    for y in 0..dst_h {
        let py = y as f32 + 0.5;
        let by = ((py * sy_step) - 0.5).clamp(0.0, max_by as f32);
        let y0 = by as usize;
        let y1 = (y0 + 1).min(max_by);
        let ty = ((by - y0 as f32) * 256.0) as u32;
        let ity = 256 - ty;
        let row = y * dst_w;

        for x in 0..dst_w {
            let px = x as f32 + 0.5;
            let sdf = rounded_rect_sdf(px, py, hx, hy, hx, hy, r);
            if sdf >= 0.75 {
                continue;
            }
            let cov = (0.75 - sdf).clamp(0.0, 1.0) * op;
            let cov_fp = (cov * 256.0) as u32;
            if cov_fp == 0 {
                continue;
            }

            let bx = ((px * sx_step) - 0.5).clamp(0.0, max_bx as f32);
            let x0 = bx as usize;
            let x1 = (x0 + 1).min(max_bx);
            let tx = ((bx - x0 as f32) * 256.0) as u32;
            let itx = 256 - tx;

            let c00 = blur[y0 * blur_w + x0];
            let c10 = blur[y0 * blur_w + x1];
            let c01 = blur[y1 * blur_w + x0];
            let c11 = blur[y1 * blur_w + x1];
            let w00 = itx * ity;
            let w10 = tx * ity;
            let w01 = itx * ty;
            let w11 = tx * ty;

            let br = ((ch_r(c00) as u32 * w00
                + ch_r(c10) as u32 * w10
                + ch_r(c01) as u32 * w01
                + ch_r(c11) as u32 * w11
                + 32_768)
                >> 16) as i32;
            let bg = ((ch_g(c00) as u32 * w00
                + ch_g(c10) as u32 * w10
                + ch_g(c01) as u32 * w01
                + ch_g(c11) as u32 * w11
                + 32_768)
                >> 16) as i32;
            let bb = ((ch_b(c00) as u32 * w00
                + ch_b(c10) as u32 * w10
                + ch_b(c01) as u32 * w01
                + ch_b(c11) as u32 * w11
                + 32_768)
                >> 16) as i32;

            // Source-over glass tint onto opaque blurred backdrop.
            let sr = (tr + ((br * inv_ta) / 255)).clamp(0, 255) as u32;
            let sg = (tg + ((bg * inv_ta) / 255)).clamp(0, 255) as u32;
            let sb = (tb + ((bb * inv_ta) / 255)).clamp(0, 255) as u32;

            if cov_fp >= 256 {
                dst[row + x] = pack_argb(255, sr as u8, sg as u8, sb as u8);
            } else {
                let d = dst[row + x];
                let inv = 256 - cov_fp;
                let oa = ((255 * cov_fp + ch_a(d) as u32 * inv + 128) >> 8).min(255) as u8;
                let or = ((sr * cov_fp + ch_r(d) as u32 * inv + 128) >> 8).min(255) as u8;
                let og = ((sg * cov_fp + ch_g(d) as u32 * inv + 128) >> 8).min(255) as u8;
                let ob = ((sb * cov_fp + ch_b(d) as u32 * inv + 128) >> 8).min(255) as u8;
                dst[row + x] = pack_argb(oa, or, og, ob);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_blur_preserves_solid_color_and_spreads_impulse() {
        const W: usize = 32;
        const H: usize = 32;
        let solid = pack_argb(255, 80, 140, 220);
        let mut img = [solid; W * H];
        let mut scratch = [0u32; W * H];
        let (mut ca, mut cr, mut cg, mut cb) = ([0i32; W], [0i32; W], [0i32; W], [0i32; W]);
        blur_frosted_quarter(&mut img, &mut scratch, &mut ca, &mut cr, &mut cg, &mut cb, W, H);
        // Solid regions remain uniform within integer rounding.
        for px in img {
            assert!((ch_r(px) - 80).abs() <= 2);
            assert!((ch_g(px) - 140).abs() <= 2);
            assert!((ch_b(px) - 220).abs() <= 2);
        }

        // Bright 4x4 patch at center spreads outward monotonically over multiple pixels.
        let mut imp = [pack_argb(255, 0, 0, 0); W * H];
        for y in 14..18 {
            for x in 14..18 {
                imp[y * W + x] = pack_argb(255, 255, 255, 255);
            }
        }
        blur_frosted_quarter(&mut imp, &mut scratch, &mut ca, &mut cr, &mut cg, &mut cb, W, H);
        assert!(ch_r(imp[16 * W + 16]) > 0 && ch_r(imp[16 * W + 16]) < 255);
        assert!(ch_r(imp[16 * W + 21]) > 0);
        assert!(ch_r(imp[16 * W + 16]) > ch_r(imp[16 * W + 21]));
    }

    #[test]
    fn saturation_boost_preserves_premultiplied_alpha() {
        let mut px = [pack_argb(128, 120, 60, 40), pack_argb(255, 100, 100, 100)];
        boost_saturation_premul(&mut px, GLASS_SATURATION_FP);
        assert_eq!(ch_a(px[0]), 128);
        assert!(ch_r(px[0]) <= 128 && ch_g(px[0]) <= 128 && ch_b(px[0]) <= 128);
        // Neutral grey is unchanged by saturation boost.
        assert_eq!(px[1], pack_argb(255, 100, 100, 100));
    }

    #[test]
    fn rounded_glass_clips_corners_and_fills_interior() {
        const W: usize = 40;
        const H: usize = 40;
        let bg = pack_argb(255, 10, 20, 30);
        let mut dst = [bg; W * H];
        let blur = [pack_argb(255, 200, 120, 80); 10 * 10];
        composite_rounded_glass(
            &mut dst,
            W,
            H,
            &blur,
            10,
            10,
            14.0,
            pack_argb(64, 64, 64, 64),
            1.0,
        );
        // Extreme corner stays untouched background.
        assert_eq!(dst[0], bg);
        assert_eq!(dst[W - 1], bg);
        // Center picks up the tinted blurred glass.
        assert_ne!(dst[20 * W + 20], bg);
        assert!(ch_r(dst[20 * W + 20]) > 180);
    }

    #[test]
    fn downsample_averages_blocks() {
        let mut src = [pack_argb(255, 100, 200, 50); 8 * 8];
        for y in 0..4 {
            for x in 0..4 {
                src[y * 8 + x] = pack_argb(255, 40, 80, 120);
            }
        }
        let mut dst = [0u32; 4];
        downsample_quarter(&src, 8, 8, &mut dst, 2, 2);
        assert_eq!(dst[0], pack_argb(255, 40, 80, 120));
        assert_eq!(dst[1], pack_argb(255, 100, 200, 50));
    }
}
