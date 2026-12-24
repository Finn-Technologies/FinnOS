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
    let Some(src_len) = src_w.checked_mul(src_h) else {
        return;
    };
    let Some(dst_len) = dst_w.checked_mul(dst_h) else {
        return;
    };
    if src.len() < src_len || dst.len() < dst_len {
        return;
    }
    let src = &src[..src_len];
    let dst = &mut dst[..dst_len];

    let full_rows = (src_h / BACKDROP_SCALE_DIV).min(dst_h);
    let full_cols = (src_w / BACKDROP_SCALE_DIV).min(dst_w);
    let full_src_w = full_cols * BACKDROP_SCALE_DIV;

    #[inline]
    fn avg_clamped_block(src: &[u32], src_w: usize, src_h: usize, sy0: usize, sx0: usize) -> u32 {
        let mut ag = 0u32;
        let mut rb = 0u32;
        for oy in 0..BACKDROP_SCALE_DIV {
            let sy = (sy0 + oy).min(src_h - 1);
            let row = &src[sy * src_w..(sy + 1) * src_w];
            for ox in 0..BACKDROP_SCALE_DIV {
                let c = row[(sx0 + ox).min(src_w - 1)];
                ag += (c >> 8) & 0x00ff_00ff;
                rb += c & 0x00ff_00ff;
            }
        }
        ((ag << 4) & 0xff00_ff00) | ((rb >> 4) & 0x00ff_00ff)
    }

    const M: u32 = 0x00ff_00ff;
    for (dy, drow) in dst.chunks_exact_mut(dst_w).enumerate() {
        if dy < full_rows {
            let sy0 = dy * BACKDROP_SCALE_DIV;
            let r0 = &src[sy0 * src_w..sy0 * src_w + full_src_w];
            let r1 = &src[(sy0 + 1) * src_w..(sy0 + 1) * src_w + full_src_w];
            let r2 = &src[(sy0 + 2) * src_w..(sy0 + 2) * src_w + full_src_w];
            let r3 = &src[(sy0 + 3) * src_w..(sy0 + 3) * src_w + full_src_w];

            // Process 4 output pixels (16 input pixels per row) so LLVM vectorizes the 4-row SWAR sums.
            let mut d_chunks = drow[..full_cols].chunks_exact_mut(4);
            let mut c0_it = r0.chunks_exact(16);
            let mut c1_it = r1.chunks_exact(16);
            let mut c2_it = r2.chunks_exact(16);
            let mut c3_it = r3.chunks_exact(16);
            for (dout, (((s0, s1), s2), s3)) in
                (&mut d_chunks).zip((&mut c0_it).zip(&mut c1_it).zip(&mut c2_it).zip(&mut c3_it))
            {
                let mut vag = [0u32; 16];
                let mut vrb = [0u32; 16];
                for i in 0..16 {
                    let p0 = s0[i];
                    let p1 = s1[i];
                    let p2 = s2[i];
                    let p3 = s3[i];
                    vag[i] = ((p0 >> 8) & M) + ((p1 >> 8) & M) + ((p2 >> 8) & M) + ((p3 >> 8) & M);
                    vrb[i] = (p0 & M) + (p1 & M) + (p2 & M) + (p3 & M);
                }
                for k in 0..4 {
                    let b = k * 4;
                    let ag = (vag[b] + vag[b + 1]) + (vag[b + 2] + vag[b + 3]);
                    let rb = (vrb[b] + vrb[b + 1]) + (vrb[b + 2] + vrb[b + 3]);
                    dout[k] = ((ag << 4) & 0xff00_ff00) | ((rb >> 4) & M);
                }
            }
            for (out, (((c0, c1), c2), c3)) in d_chunks.into_remainder().iter_mut().zip(
                c0_it
                    .remainder()
                    .chunks_exact(4)
                    .zip(c1_it.remainder().chunks_exact(4))
                    .zip(c2_it.remainder().chunks_exact(4))
                    .zip(c3_it.remainder().chunks_exact(4)),
            ) {
                let mut ag = 0u32;
                let mut rb = 0u32;
                for i in 0..4 {
                    let p0 = c0[i];
                    let p1 = c1[i];
                    let p2 = c2[i];
                    let p3 = c3[i];
                    ag += ((p0 >> 8) & M) + ((p1 >> 8) & M) + ((p2 >> 8) & M) + ((p3 >> 8) & M);
                    rb += (p0 & M) + (p1 & M) + (p2 & M) + (p3 & M);
                }
                *out = ((ag << 4) & 0xff00_ff00) | ((rb >> 4) & M);
            }
            for dx in full_cols..dst_w {
                let sx0 = (dx * BACKDROP_SCALE_DIV).min(src_w - 1);
                drow[dx] = avg_clamped_block(src, src_w, src_h, sy0, sx0);
            }
        } else {
            let sy0 = (dy * BACKDROP_SCALE_DIV).min(src_h - 1);
            for (dx, out) in drow.iter_mut().enumerate() {
                let sx0 = (dx * BACKDROP_SCALE_DIV).min(src_w - 1);
                *out = avg_clamped_block(src, src_w, src_h, sy0, sx0);
            }
        }
    }
}

/// Data-parallel 9-tap horizontal blur for `rad == 4`, `w > 9` using flat `u16` byte lanes
/// (`9 = 3 + 3 + 3` removes the sliding-window loop-carried dependency for auto-vectorization).
fn box_blur_h_rad4_u16(img: &[u32], scratch: &mut [u32], w: usize) {
    const INV: u32 = 7282;
    const TILE: usize = 64;
    let mid_end = w - 4;
    let mut px = [0u16; (TILE + 8) * 4];
    let mut t3 = [0u16; (TILE + 6) * 4];
    let mut out_bytes = [0u8; TILE * 4];

    for (src_row, dst_row) in img.chunks_exact(w).zip(scratch.chunks_exact_mut(w)) {
        let fb = src_row[0].to_ne_bytes();
        let mut s = [
            fb[0] as u32 * 5,
            fb[1] as u32 * 5,
            fb[2] as u32 * 5,
            fb[3] as u32 * 5,
        ];
        for &c in &src_row[1..=4] {
            let b = c.to_ne_bytes();
            for k in 0..4 {
                s[k] += b[k] as u32;
            }
        }
        for x in 0..4 {
            dst_row[x] = u32::from_ne_bytes([
                ((s[0] * INV + 32_768) >> 16) as u8,
                ((s[1] * INV + 32_768) >> 16) as u8,
                ((s[2] * INV + 32_768) >> 16) as u8,
                ((s[3] * INV + 32_768) >> 16) as u8,
            ]);
            let ib = src_row[x + 5].to_ne_bytes();
            for k in 0..4 {
                s[k] = s[k] + ib[k] as u32 - fb[k] as u32;
            }
        }

        let mut x = 4;
        while x + TILE <= mid_end {
            let src = &src_row[x - 4..x + TILE + 4];
            for i in 0..TILE + 8 {
                let b = src[i].to_ne_bytes();
                let o = i * 4;
                px[o] = b[0] as u16;
                px[o + 1] = b[1] as u16;
                px[o + 2] = b[2] as u16;
                px[o + 3] = b[3] as u16;
            }
            for i in 0..(TILE + 6) * 4 {
                t3[i] = px[i] + px[i + 4] + px[i + 8];
            }
            for i in 0..TILE * 4 {
                let sum = (t3[i] + t3[i + 12] + t3[i + 24]) as u32;
                out_bytes[i] = ((sum * INV + 32_768) >> 16) as u8;
            }
            let dst = &mut dst_row[x..x + TILE];
            for i in 0..TILE {
                let o = i * 4;
                dst[i] = u32::from_ne_bytes([
                    out_bytes[o],
                    out_bytes[o + 1],
                    out_bytes[o + 2],
                    out_bytes[o + 3],
                ]);
            }
            x += TILE;
        }
        let rem = mid_end - x;
        if rem > 0 {
            let src = &src_row[x - 4..mid_end + 4];
            for i in 0..rem + 8 {
                let b = src[i].to_ne_bytes();
                let o = i * 4;
                px[o] = b[0] as u16;
                px[o + 1] = b[1] as u16;
                px[o + 2] = b[2] as u16;
                px[o + 3] = b[3] as u16;
            }
            for i in 0..(rem + 6) * 4 {
                t3[i] = px[i] + px[i + 4] + px[i + 8];
            }
            for i in 0..rem * 4 {
                let sum = (t3[i] + t3[i + 12] + t3[i + 24]) as u32;
                out_bytes[i] = ((sum * INV + 32_768) >> 16) as u8;
            }
            let dst = &mut dst_row[x..mid_end];
            for i in 0..rem {
                let o = i * 4;
                dst[i] = u32::from_ne_bytes([
                    out_bytes[o],
                    out_bytes[o + 1],
                    out_bytes[o + 2],
                    out_bytes[o + 3],
                ]);
            }
        }

        let lb = src_row[w - 1].to_ne_bytes();
        let mut s = [lb[0] as u32, lb[1] as u32, lb[2] as u32, lb[3] as u32];
        for &c in &src_row[w - 8..w] {
            let b = c.to_ne_bytes();
            for k in 0..4 {
                s[k] += b[k] as u32;
            }
        }
        for x in mid_end..w {
            dst_row[x] = u32::from_ne_bytes([
                ((s[0] * INV + 32_768) >> 16) as u8,
                ((s[1] * INV + 32_768) >> 16) as u8,
                ((s[2] * INV + 32_768) >> 16) as u8,
                ((s[3] * INV + 32_768) >> 16) as u8,
            ]);
            let ob = src_row[x - 4].to_ne_bytes();
            for k in 0..4 {
                s[k] = s[k] + lb[k] as u32 - ob[k] as u32;
            }
        }
    }
}

/// Striped 16-pixel `u16` byte-lane vertical pass for `1 <= rad <= 127`.
/// Keeping the 64-lane `sum` array in SIMD registers enables `umull`/`raddhn`/`uzp1` codegen.
fn box_blur_v_striped_u16(
    img: &mut [u32],
    scratch: &[u32],
    w: usize,
    h: usize,
    rad: usize,
    inv_span: u16,
) {
    const STRIP: usize = 16;
    const BLEN: usize = STRIP * 4;
    let r = rad as isize;
    let mul0 = (rad + 1) as u16;
    let mut sum = [0u16; BLEN];
    let mut obuf = [0u8; BLEN];
    let mut ibuf = [0u8; BLEN];
    let mut dbuf = [0u8; BLEN];

    let mut x0 = 0;
    while x0 + STRIP <= w {
        let r0 = &scratch[x0..x0 + STRIP];
        for i in 0..STRIP {
            let b = r0[i].to_ne_bytes();
            let o = i * 4;
            sum[o] = b[0] as u16 * mul0;
            sum[o + 1] = b[1] as u16 * mul0;
            sum[o + 2] = b[2] as u16 * mul0;
            sum[o + 3] = b[3] as u16 * mul0;
        }
        for row_idx in 1..=rad {
            let ry = row_idx.min(h - 1);
            let row = &scratch[ry * w + x0..ry * w + x0 + STRIP];
            for i in 0..STRIP {
                let b = row[i].to_ne_bytes();
                let o = i * 4;
                sum[o] += b[0] as u16;
                sum[o + 1] += b[1] as u16;
                sum[o + 2] += b[2] as u16;
                sum[o + 3] += b[3] as u16;
            }
        }
        for y in 0..h {
            for k in 0..BLEN {
                dbuf[k] = ((sum[k] as u32 * inv_span as u32 + 32_768) >> 16) as u8;
            }
            let dst = &mut img[y * w + x0..y * w + x0 + STRIP];
            for i in 0..STRIP {
                let o = i * 4;
                dst[i] = u32::from_ne_bytes([dbuf[o], dbuf[o + 1], dbuf[o + 2], dbuf[o + 3]]);
            }
            if y + 1 < h {
                let out_y = clamp_idx(y as isize - r, h);
                let in_y = clamp_idx(y as isize + r + 1, h);
                let out_s = &scratch[out_y * w + x0..out_y * w + x0 + STRIP];
                let in_s = &scratch[in_y * w + x0..in_y * w + x0 + STRIP];
                for i in 0..STRIP {
                    let ob = out_s[i].to_ne_bytes();
                    let ib = in_s[i].to_ne_bytes();
                    let o = i * 4;
                    obuf[o] = ob[0];
                    obuf[o + 1] = ob[1];
                    obuf[o + 2] = ob[2];
                    obuf[o + 3] = ob[3];
                    ibuf[o] = ib[0];
                    ibuf[o + 1] = ib[1];
                    ibuf[o + 2] = ib[2];
                    ibuf[o + 3] = ib[3];
                }
                for k in 0..BLEN {
                    sum[k] = sum[k]
                        .wrapping_add(ibuf[k] as u16)
                        .wrapping_sub(obuf[k] as u16);
                }
            }
        }
        x0 += STRIP;
    }

    if x0 < w {
        let len = w - x0;
        let blen = len * 4;
        let r0 = &scratch[x0..x0 + len];
        for i in 0..len {
            let b = r0[i].to_ne_bytes();
            let o = i * 4;
            sum[o] = b[0] as u16 * mul0;
            sum[o + 1] = b[1] as u16 * mul0;
            sum[o + 2] = b[2] as u16 * mul0;
            sum[o + 3] = b[3] as u16 * mul0;
        }
        for row_idx in 1..=rad {
            let ry = row_idx.min(h - 1);
            let row = &scratch[ry * w + x0..ry * w + x0 + len];
            for i in 0..len {
                let b = row[i].to_ne_bytes();
                let o = i * 4;
                sum[o] += b[0] as u16;
                sum[o + 1] += b[1] as u16;
                sum[o + 2] += b[2] as u16;
                sum[o + 3] += b[3] as u16;
            }
        }
        for y in 0..h {
            for k in 0..blen {
                dbuf[k] = ((sum[k] as u32 * inv_span as u32 + 32_768) >> 16) as u8;
            }
            let dst = &mut img[y * w + x0..y * w + x0 + len];
            for i in 0..len {
                let o = i * 4;
                dst[i] = u32::from_ne_bytes([dbuf[o], dbuf[o + 1], dbuf[o + 2], dbuf[o + 3]]);
            }
            if y + 1 < h {
                let out_y = clamp_idx(y as isize - r, h);
                let in_y = clamp_idx(y as isize + r + 1, h);
                let out_s = &scratch[out_y * w + x0..out_y * w + x0 + len];
                let in_s = &scratch[in_y * w + x0..in_y * w + x0 + len];
                for i in 0..len {
                    let ob = out_s[i].to_ne_bytes();
                    let ib = in_s[i].to_ne_bytes();
                    let o = i * 4;
                    obuf[o] = ob[0];
                    obuf[o + 1] = ob[1];
                    obuf[o + 2] = ob[2];
                    obuf[o + 3] = ob[3];
                    ibuf[o] = ib[0];
                    ibuf[o + 1] = ib[1];
                    ibuf[o + 2] = ib[2];
                    ibuf[o + 3] = ib[3];
                }
                for k in 0..blen {
                    sum[k] = sum[k]
                        .wrapping_add(ibuf[k] as u16)
                        .wrapping_sub(obuf[k] as u16);
                }
            }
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
    // A wider kernel rounds the 16.16 reciprocal to zero. Reject it before computing the span.
    if w == 0 || h == 0 || rad == 0 || rad > 65_535 {
        return;
    }
    let Some(pixels) = w.checked_mul(h) else {
        return;
    };
    if img.len() < pixels
        || scratch.len() < pixels
        || col_a.len() < w
        || col_r.len() < w
        || col_g.len() < w
        || col_b.len() < w
    {
        return;
    }
    let img = &mut img[..pixels];
    let scratch = &mut scratch[..pixels];

    let r = rad as isize;
    let span = (2 * rad + 1) as u32;
    let inv_span = (65_536u32 + span / 2) / span;

    // Horizontal pass: img -> scratch
    if rad == 4 && w > 9 {
        box_blur_h_rad4_u16(img, scratch, w);
    } else if w > 2 * rad + 1 {
        let mid_end = w - rad - 1;
        let span_u = 2 * rad + 1;
        let mul0 = (rad + 1) as i32;
        for (src_row, dst_row) in img.chunks_exact(w).zip(scratch.chunks_exact_mut(w)) {
            let first = src_row[0];
            let last = src_row[w - 1];
            let mut sa = ch_a(first) * mul0;
            let mut sr = ch_r(first) * mul0;
            let mut sg = ch_g(first) * mul0;
            let mut sb = ch_b(first) * mul0;
            for &c in &src_row[1..=rad] {
                sa += ch_a(c);
                sr += ch_r(c);
                sg += ch_g(c);
                sb += ch_b(c);
            }
            for (dst, &in_c) in dst_row[..rad].iter_mut().zip(&src_row[rad + 1..span_u]) {
                *dst = pack_argb(
                    ((sa as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sr as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sg as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sb as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                );
                sa += ch_a(in_c) - ch_a(first);
                sr += ch_r(in_c) - ch_r(first);
                sg += ch_g(in_c) - ch_g(first);
                sb += ch_b(in_c) - ch_b(first);
            }
            for (dst, (&out_c, &in_c)) in dst_row[rad..mid_end]
                .iter_mut()
                .zip(src_row[..mid_end - rad].iter().zip(&src_row[span_u..w]))
            {
                *dst = pack_argb(
                    ((sa as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sr as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sg as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sb as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                );
                sa += ch_a(in_c) - ch_a(out_c);
                sr += ch_r(in_c) - ch_r(out_c);
                sg += ch_g(in_c) - ch_g(out_c);
                sb += ch_b(in_c) - ch_b(out_c);
            }
            for (dst, &out_c) in dst_row[mid_end..]
                .iter_mut()
                .zip(&src_row[mid_end - rad..w - rad])
            {
                *dst = pack_argb(
                    ((sa as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sr as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sg as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sb as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                );
                sa += ch_a(last) - ch_a(out_c);
                sr += ch_r(last) - ch_r(out_c);
                sg += ch_g(last) - ch_g(out_c);
                sb += ch_b(last) - ch_b(out_c);
            }
        }
    } else {
        for (src_row, dst_row) in img.chunks_exact(w).zip(scratch.chunks_exact_mut(w)) {
            let mut sa = 0i32;
            let mut sr = 0i32;
            let mut sg = 0i32;
            let mut sb = 0i32;
            for i in -r..=r {
                let c = src_row[clamp_idx(i, w)];
                sa += ch_a(c);
                sr += ch_r(c);
                sg += ch_g(c);
                sb += ch_b(c);
            }
            for x in 0..w {
                dst_row[x] = pack_argb(
                    ((sa as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sr as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sg as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sb as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                );
                let out_c = src_row[clamp_idx(x as isize - r, w)];
                let in_c = src_row[clamp_idx(x as isize + r + 1, w)];
                sa += ch_a(in_c) - ch_a(out_c);
                sr += ch_r(in_c) - ch_r(out_c);
                sg += ch_g(in_c) - ch_g(out_c);
                sb += ch_b(in_c) - ch_b(out_c);
            }
        }
    }

    // Vertical pass: scratch -> img
    if rad <= 127 {
        box_blur_v_striped_u16(img, scratch, w, h, rad, inv_span as u16);
        return;
    }

    let ca = &mut col_a[..w];
    let cr = &mut col_r[..w];
    let cg = &mut col_g[..w];
    let cb = &mut col_b[..w];
    let mul0 = (rad + 1) as i32;
    let r0 = &scratch[..w];
    for x in 0..w {
        let c = r0[x];
        ca[x] = ch_a(c) * mul0;
        cr[x] = ch_r(c) * mul0;
        cg[x] = ch_g(c) * mul0;
        cb[x] = ch_b(c) * mul0;
    }
    for i in 1..=rad {
        let row_i = i.min(h - 1);
        let row = &scratch[row_i * w..(row_i + 1) * w];
        for x in 0..w {
            let c = row[x];
            ca[x] += ch_a(c);
            cr[x] += ch_r(c);
            cg[x] += ch_g(c);
            cb[x] += ch_b(c);
        }
    }
    for y in 0..h {
        let dst = &mut img[y * w..(y + 1) * w];
        if y + 1 < h {
            let out_y = clamp_idx(y as isize - r, h);
            let in_y = clamp_idx(y as isize + r + 1, h);
            let out_s = &scratch[out_y * w..(out_y + 1) * w];
            let in_s = &scratch[in_y * w..(in_y + 1) * w];
            for x in 0..w {
                dst[x] = pack_argb(
                    ((ca[x] as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((cr[x] as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((cg[x] as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((cb[x] as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                );
                let oc = out_s[x];
                let ic = in_s[x];
                ca[x] += ch_a(ic) - ch_a(oc);
                cr[x] += ch_r(ic) - ch_r(oc);
                cg[x] += ch_g(ic) - ch_g(oc);
                cb[x] += ch_b(ic) - ch_b(oc);
            }
        } else {
            for x in 0..w {
                dst[x] = pack_argb(
                    ((ca[x] as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((cr[x] as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((cg[x] as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((cb[x] as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                );
            }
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
    let Some(dst_len) = dst_w.checked_mul(dst_h) else {
        return;
    };
    let Some(blur_len) = blur_w.checked_mul(blur_h) else {
        return;
    };
    if dst.len() < dst_len || blur.len() < blur_len || opacity <= 0.0 {
        return;
    }
    let op = opacity.clamp(0.0, 1.0);
    let hx = dst_w as f32 * 0.5;
    let hy = dst_h as f32 * 0.5;
    let max_r = if hx < hy { hx } else { hy };
    let r = radius.clamp(0.0, max_r);
    if op.is_nan() || r.is_nan() {
        return;
    }
    let interior_cov_fp = (op * 256.0) as u32;
    if interior_cov_fp == 0 {
        return;
    }

    let ta = ch_a(tint_argb) as u32;
    let tr = ch_r(tint_argb) as u32;
    let tg = ch_g(tint_argb) as u32;
    let tb = ch_b(tint_argb) as u32;
    let inv_ta = 255 - ta;

    let sx_step = (blur_w as f32) / (dst_w as f32);
    let sy_step = (blur_h as f32) / (dst_h as f32);
    let max_bx = blur_w - 1;
    let max_by = blur_h - 1;

    let dst = &mut dst[..dst_len];
    let blur = &blur[..blur_len];

    let safe_geom = dst_w <= 65_536 && dst_h <= 65_536;
    let edge = (r + 1.0) as usize;
    let left_end = edge.min(dst_w);
    let right_start = dst_w.saturating_sub(edge).max(left_end);

    // Fast path for exact quarter-res upsampling (dst_w == 4 * blur_w):
    // horizontal bilinear weights repeat as exact (7,1),(5,3),(3,5),(1,7)/8.
    if safe_geom && dst_w == blur_w * 4 && blur_w >= 2 {
        for (y, drow) in dst.chunks_exact_mut(dst_w).enumerate() {
            let py = y as f32 + 0.5;
            let by = ((py * sy_step) - 0.5).clamp(0.0, max_by as f32);
            let y0 = by as usize;
            let y1 = (y0 + 1).min(max_by);
            let ty = ((by - y0 as f32) * 256.0) as u32;
            let ity = 256 - ty;
            let row0 = &blur[y0 * blur_w..(y0 + 1) * blur_w];
            let row1 = &blur[y1 * blur_w..(y1 + 1) * blur_w];

            let qy = (py - hy).abs() - (hy - r);
            if qy <= 0.0 {
                composite_row_4x_exact(
                    drow,
                    0,
                    dst_w,
                    row0,
                    row1,
                    ity,
                    ty,
                    tr,
                    tg,
                    tb,
                    inv_ta,
                    interior_cov_fp,
                    blur_w,
                );
            } else {
                for (x, dst_px) in drow[..left_end].iter_mut().enumerate() {
                    composite_corner_pixel(
                        dst_px,
                        x as f32 + 0.5,
                        py,
                        hx,
                        hy,
                        r,
                        op,
                        sx_step,
                        max_bx,
                        row0,
                        row1,
                        ity,
                        ty,
                        tr,
                        tg,
                        tb,
                        inv_ta,
                    );
                }
                if left_end < right_start {
                    composite_row_4x_exact(
                        drow,
                        left_end,
                        right_start,
                        row0,
                        row1,
                        ity,
                        ty,
                        tr,
                        tg,
                        tb,
                        inv_ta,
                        interior_cov_fp,
                        blur_w,
                    );
                }
                for (offset, dst_px) in drow[right_start..].iter_mut().enumerate() {
                    let x = right_start + offset;
                    composite_corner_pixel(
                        dst_px,
                        x as f32 + 0.5,
                        py,
                        hx,
                        hy,
                        r,
                        op,
                        sx_step,
                        max_bx,
                        row0,
                        row1,
                        ity,
                        ty,
                        tr,
                        tg,
                        tb,
                        inv_ta,
                    );
                }
            }
        }
        return;
    }

    // General path: tile X in 128-column strips so horizontal coordinates are computed once across
    // all rows and vertically blended blur samples stay in L1 for SIMD horizontal interpolation.
    const TILE: usize = 128;
    let mut x0_arr = [0u16; TILE];
    let mut x1_arr = [0u16; TILE];
    let mut tx_arr = [0u32; TILE];
    let mut itx_arr = [0u32; TILE];
    let opaque = interior_cov_fp >= 256;
    let inv = 256u32.saturating_sub(interior_cov_fp);
    let oa_base = 255 * interior_cov_fp + 128;

    let mut vr = [0u16; TILE + 2];
    let mut vg = [0u16; TILE + 2];
    let mut vb = [0u16; TILE + 2];
    let mut g0r = [0u32; TILE];
    let mut g1r = [0u32; TILE];
    let mut g0g = [0u32; TILE];
    let mut g1g = [0u32; TILE];
    let mut g0b = [0u32; TILE];
    let mut g1b = [0u32; TILE];

    let mut x_tile = 0;
    while x_tile < dst_w {
        let tlen = (dst_w - x_tile).min(TILE);
        let mut bx_min = usize::MAX;
        let mut bx_max = 0usize;
        for i in 0..tlen {
            let px = (x_tile + i) as f32 + 0.5;
            let bx = ((px * sx_step) - 0.5).clamp(0.0, max_bx as f32);
            let x0 = bx as usize;
            let x1 = (x0 + 1).min(max_bx);
            let tx = ((bx - x0 as f32) * 256.0) as u32;
            if x0 < bx_min {
                bx_min = x0;
            }
            if x1 > bx_max {
                bx_max = x1;
            }
            tx_arr[i] = tx;
            itx_arr[i] = 256 - tx;
        }
        let bspan = bx_max - bx_min + 1;
        let use_vcache = bspan <= TILE + 2;
        if use_vcache {
            for i in 0..tlen {
                let px = (x_tile + i) as f32 + 0.5;
                let bx = ((px * sx_step) - 0.5).clamp(0.0, max_bx as f32);
                let x0 = bx as usize;
                let x1 = (x0 + 1).min(max_bx);
                x0_arr[i] = (x0 - bx_min) as u16;
                x1_arr[i] = (x1 - bx_min) as u16;
            }
        }

        for y in 0..dst_h {
            let py = y as f32 + 0.5;
            let by = ((py * sy_step) - 0.5).clamp(0.0, max_by as f32);
            let y0 = by as usize;
            let y1 = (y0 + 1).min(max_by);
            let ty = ((by - y0 as f32) * 256.0) as u32;
            let ity = 256 - ty;
            let row0 = &blur[y0 * blur_w..(y0 + 1) * blur_w];
            let row1 = &blur[y1 * blur_w..(y1 + 1) * blur_w];
            let dslice = &mut dst[y * dst_w + x_tile..y * dst_w + x_tile + tlen];

            let qy = (py - hy).abs() - (hy - r);
            let full_interior =
                safe_geom && (qy <= 0.0 || (x_tile >= left_end && x_tile + tlen <= right_start));

            if full_interior && use_vcache {
                let r0s = &row0[bx_min..bx_min + bspan];
                let r1s = &row1[bx_min..bx_min + bspan];
                for j in 0..bspan {
                    let c0 = r0s[j];
                    let c1 = r1s[j];
                    vr[j] = (((c0 >> 16) & 0xff) * ity + ((c1 >> 16) & 0xff) * ty) as u16;
                    vg[j] = (((c0 >> 8) & 0xff) * ity + ((c1 >> 8) & 0xff) * ty) as u16;
                    vb[j] = ((c0 & 0xff) * ity + (c1 & 0xff) * ty) as u16;
                }
                for i in 0..tlen {
                    let i0 = x0_arr[i] as usize;
                    let i1 = x1_arr[i] as usize;
                    g0r[i] = vr[i0] as u32;
                    g1r[i] = vr[i1] as u32;
                    g0g[i] = vg[i0] as u32;
                    g1g[i] = vg[i1] as u32;
                    g0b[i] = vb[i0] as u32;
                    g1b[i] = vb[i1] as u32;
                }
                if opaque {
                    for i in 0..tlen {
                        let itx = itx_arr[i];
                        let tx = tx_arr[i];
                        let br = (g0r[i] * itx + g1r[i] * tx + 32_768) >> 16;
                        let bg = (g0g[i] * itx + g1g[i] * tx + 32_768) >> 16;
                        let bb = (g0b[i] * itx + g1b[i] * tx + 32_768) >> 16;
                        let sr = (tr + div255_u32(br * inv_ta)).min(255);
                        let sg = (tg + div255_u32(bg * inv_ta)).min(255);
                        let sb = (tb + div255_u32(bb * inv_ta)).min(255);
                        dslice[i] = 0xff00_0000 | (sr << 16) | (sg << 8) | sb;
                    }
                } else {
                    for i in 0..tlen {
                        let itx = itx_arr[i];
                        let tx = tx_arr[i];
                        let br = (g0r[i] * itx + g1r[i] * tx + 32_768) >> 16;
                        let bg = (g0g[i] * itx + g1g[i] * tx + 32_768) >> 16;
                        let bb = (g0b[i] * itx + g1b[i] * tx + 32_768) >> 16;
                        let sr = (tr + div255_u32(br * inv_ta)).min(255);
                        let sg = (tg + div255_u32(bg * inv_ta)).min(255);
                        let sb = (tb + div255_u32(bb * inv_ta)).min(255);
                        let d = dslice[i];
                        let oa = (oa_base + ((d >> 24) & 0xff) * inv) >> 8;
                        let or = (sr * interior_cov_fp + ((d >> 16) & 0xff) * inv + 128) >> 8;
                        let og = (sg * interior_cov_fp + ((d >> 8) & 0xff) * inv + 128) >> 8;
                        let ob = (sb * interior_cov_fp + (d & 0xff) * inv + 128) >> 8;
                        dslice[i] = (oa << 24) | (or << 16) | (og << 8) | ob;
                    }
                }
            } else {
                for (i, dst_px) in dslice.iter_mut().enumerate() {
                    let x = x_tile + i;
                    composite_corner_pixel(
                        dst_px,
                        x as f32 + 0.5,
                        py,
                        hx,
                        hy,
                        r,
                        op,
                        sx_step,
                        max_bx,
                        row0,
                        row1,
                        ity,
                        ty,
                        tr,
                        tg,
                        tb,
                        inv_ta,
                    );
                }
            }
        }
        x_tile += TILE;
    }
}

/// Exact `x / 255` for all `0 <= x <= 65_534` (covers `0..=255 * 255`).
#[inline]
const fn div255_u32(x: u32) -> u32 {
    (x + 1 + (x >> 8)) >> 8
}

#[inline]
const fn tint_rgb(
    br: u32,
    bg: u32,
    bb: u32,
    tr: u32,
    tg: u32,
    tb: u32,
    inv_ta: u32,
) -> (u32, u32, u32) {
    let sr = tr + div255_u32(br * inv_ta);
    let sg = tg + div255_u32(bg * inv_ta);
    let sb = tb + div255_u32(bb * inv_ta);
    (
        if sr > 255 { 255 } else { sr },
        if sg > 255 { 255 } else { sg },
        if sb > 255 { 255 } else { sb },
    )
}

#[inline]
const fn blend_over(dst_px: u32, sr: u32, sg: u32, sb: u32, cov_fp: u32, inv: u32) -> u32 {
    let da = (dst_px >> 24) & 0xff;
    let dr = (dst_px >> 16) & 0xff;
    let dg = (dst_px >> 8) & 0xff;
    let db = dst_px & 0xff;
    let oa = (255 * cov_fp + da * inv + 128) >> 8;
    let or = (sr * cov_fp + dr * inv + 128) >> 8;
    let og = (sg * cov_fp + dg * inv + 128) >> 8;
    let ob = (sb * cov_fp + db * inv + 128) >> 8;
    (oa << 24) | (or << 16) | (og << 8) | ob
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn composite_corner_pixel(
    dst_px: &mut u32,
    px: f32,
    py: f32,
    hx: f32,
    hy: f32,
    r: f32,
    op: f32,
    sx_step: f32,
    max_bx: usize,
    row0: &[u32],
    row1: &[u32],
    ity: u32,
    ty: u32,
    tr: u32,
    tg: u32,
    tb: u32,
    inv_ta: u32,
) {
    let sdf = rounded_rect_sdf(px, py, hx, hy, hx, hy, r);
    if sdf >= 0.75 {
        return;
    }
    let cov = (0.75 - sdf).clamp(0.0, 1.0) * op;
    let cov_fp = (cov * 256.0) as u32;
    if cov_fp == 0 {
        return;
    }
    let bx = ((px * sx_step) - 0.5).clamp(0.0, max_bx as f32);
    let x0 = bx as usize;
    let x1 = (x0 + 1).min(max_bx);
    let tx = ((bx - x0 as f32) * 256.0) as u32;
    let itx = 256 - tx;

    let c00 = row0[x0];
    let c10 = row0[x1];
    let c01 = row1[x0];
    let c11 = row1[x1];
    let v0r = ((c00 >> 16) & 0xff) * ity + ((c01 >> 16) & 0xff) * ty;
    let v1r = ((c10 >> 16) & 0xff) * ity + ((c11 >> 16) & 0xff) * ty;
    let v0g = ((c00 >> 8) & 0xff) * ity + ((c01 >> 8) & 0xff) * ty;
    let v1g = ((c10 >> 8) & 0xff) * ity + ((c11 >> 8) & 0xff) * ty;
    let v0b = (c00 & 0xff) * ity + (c01 & 0xff) * ty;
    let v1b = (c10 & 0xff) * ity + (c11 & 0xff) * ty;

    let br = (v0r * itx + v1r * tx + 32_768) >> 16;
    let bg = (v0g * itx + v1g * tx + 32_768) >> 16;
    let bb = (v0b * itx + v1b * tx + 32_768) >> 16;
    let (sr, sg, sb) = tint_rgb(br, bg, bb, tr, tg, tb, inv_ta);

    if cov_fp >= 256 {
        *dst_px = 0xff00_0000 | (sr << 16) | (sg << 8) | sb;
    } else {
        *dst_px = blend_over(*dst_px, sr, sg, sb, cov_fp, 256 - cov_fp);
    }
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn composite_row_4x_exact(
    drow: &mut [u32],
    x_start: usize,
    x_end: usize,
    row0: &[u32],
    row1: &[u32],
    ity: u32,
    ty: u32,
    tr: u32,
    tg: u32,
    tb: u32,
    inv_ta: u32,
    cov_fp: u32,
    blur_w: usize,
) {
    const W0: [u32; 4] = [7, 5, 3, 1];
    const W1: [u32; 4] = [1, 3, 5, 7];
    let dst_w = blur_w * 4;
    let opaque = cov_fp >= 256;
    let inv = 256u32.saturating_sub(cov_fp);

    #[inline(always)]
    fn v_rgb(c0: u32, c1: u32, ity: u32, ty: u32) -> (u32, u32, u32) {
        (
            ((c0 >> 16) & 0xff) * ity + ((c1 >> 16) & 0xff) * ty,
            ((c0 >> 8) & 0xff) * ity + ((c1 >> 8) & 0xff) * ty,
            (c0 & 0xff) * ity + (c1 & 0xff) * ty,
        )
    }

    let mut x = x_start;
    if x < 2 && x < x_end {
        let (vr, vg, vb) = v_rgb(row0[0], row1[0], ity, ty);
        let (sr, sg, sb) = tint_rgb(
            (vr + 128) >> 8,
            (vg + 128) >> 8,
            (vb + 128) >> 8,
            tr,
            tg,
            tb,
            inv_ta,
        );
        let solid = 0xff00_0000 | (sr << 16) | (sg << 8) | sb;
        let lim = x_end.min(2);
        while x < lim {
            drow[x] = if opaque {
                solid
            } else {
                blend_over(drow[x], sr, sg, sb, cov_fp, inv)
            };
            x += 1;
        }
    }

    let main_end = x_end.min(dst_w - 2);
    while x < main_end && (x - 2) % 4 != 0 {
        let k = (x - 2) / 4;
        let phase = (x - 2) % 4;
        let (v0r, v0g, v0b) = v_rgb(row0[k], row1[k], ity, ty);
        let (v1r, v1g, v1b) = v_rgb(row0[k + 1], row1[k + 1], ity, ty);
        let w0 = W0[phase];
        let w1 = W1[phase];
        let (sr, sg, sb) = tint_rgb(
            (v0r * w0 + v1r * w1 + 1024) >> 11,
            (v0g * w0 + v1g * w1 + 1024) >> 11,
            (v0b * w0 + v1b * w1 + 1024) >> 11,
            tr,
            tg,
            tb,
            inv_ta,
        );
        drow[x] = if opaque {
            0xff00_0000 | (sr << 16) | (sg << 8) | sb
        } else {
            blend_over(drow[x], sr, sg, sb, cov_fp, inv)
        };
        x += 1;
    }

    const BLK: usize = 32;
    if x + 4 <= main_end {
        let k_start = (x - 2) / 4;
        let k_end = (main_end - 2) / 4;
        let mut vr = [0u32; BLK + 1];
        let mut vg = [0u32; BLK + 1];
        let mut vb = [0u32; BLK + 1];
        let oa_base = 255 * cov_fp + 128;

        let mut k = k_start;
        while k < k_end {
            let n = (k_end - k).min(BLK);
            let r0s = &row0[k..k + n + 1];
            let r1s = &row1[k..k + n + 1];
            for i in 0..=n {
                let c0 = r0s[i];
                let c1 = r1s[i];
                vr[i] = ((c0 >> 16) & 0xff) * ity + ((c1 >> 16) & 0xff) * ty;
                vg[i] = ((c0 >> 8) & 0xff) * ity + ((c1 >> 8) & 0xff) * ty;
                vb[i] = (c0 & 0xff) * ity + (c1 & 0xff) * ty;
            }
            let d_base = 4 * k + 2;
            let d_slice = &mut drow[d_base..d_base + n * 4];
            if opaque {
                for (i, dout) in d_slice.chunks_exact_mut(4).enumerate() {
                    let r0 = vr[i];
                    let r1 = vr[i + 1];
                    let g0 = vg[i];
                    let g1 = vg[i + 1];
                    let b0 = vb[i];
                    let b1 = vb[i + 1];
                    for p in 0..4 {
                        let w0 = W0[p];
                        let w1 = W1[p];
                        let br = (r0 * w0 + r1 * w1 + 1024) >> 11;
                        let bg = (g0 * w0 + g1 * w1 + 1024) >> 11;
                        let bb = (b0 * w0 + b1 * w1 + 1024) >> 11;
                        let sr = (tr + div255_u32(br * inv_ta)).min(255);
                        let sg = (tg + div255_u32(bg * inv_ta)).min(255);
                        let sb = (tb + div255_u32(bb * inv_ta)).min(255);
                        dout[p] = 0xff00_0000 | (sr << 16) | (sg << 8) | sb;
                    }
                }
            } else {
                for (i, dout) in d_slice.chunks_exact_mut(4).enumerate() {
                    let r0 = vr[i];
                    let r1 = vr[i + 1];
                    let g0 = vg[i];
                    let g1 = vg[i + 1];
                    let b0 = vb[i];
                    let b1 = vb[i + 1];
                    for p in 0..4 {
                        let w0 = W0[p];
                        let w1 = W1[p];
                        let br = (r0 * w0 + r1 * w1 + 1024) >> 11;
                        let bg = (g0 * w0 + g1 * w1 + 1024) >> 11;
                        let bb = (b0 * w0 + b1 * w1 + 1024) >> 11;
                        let sr = (tr + div255_u32(br * inv_ta)).min(255);
                        let sg = (tg + div255_u32(bg * inv_ta)).min(255);
                        let sb = (tb + div255_u32(bb * inv_ta)).min(255);
                        let d = dout[p];
                        let oa = (oa_base + ((d >> 24) & 0xff) * inv) >> 8;
                        let or = (sr * cov_fp + ((d >> 16) & 0xff) * inv + 128) >> 8;
                        let og = (sg * cov_fp + ((d >> 8) & 0xff) * inv + 128) >> 8;
                        let ob = (sb * cov_fp + (d & 0xff) * inv + 128) >> 8;
                        dout[p] = (oa << 24) | (or << 16) | (og << 8) | ob;
                    }
                }
            }
            k += n;
        }
        x = 4 * k_end + 2;
    }

    while x < main_end {
        let k = (x - 2) / 4;
        let phase = (x - 2) % 4;
        let (v0r, v0g, v0b) = v_rgb(row0[k], row1[k], ity, ty);
        let (v1r, v1g, v1b) = v_rgb(row0[k + 1], row1[k + 1], ity, ty);
        let w0 = W0[phase];
        let w1 = W1[phase];
        let (sr, sg, sb) = tint_rgb(
            (v0r * w0 + v1r * w1 + 1024) >> 11,
            (v0g * w0 + v1g * w1 + 1024) >> 11,
            (v0b * w0 + v1b * w1 + 1024) >> 11,
            tr,
            tg,
            tb,
            inv_ta,
        );
        drow[x] = if opaque {
            0xff00_0000 | (sr << 16) | (sg << 8) | sb
        } else {
            blend_over(drow[x], sr, sg, sb, cov_fp, inv)
        };
        x += 1;
    }

    if x < x_end {
        let last = blur_w - 1;
        let (vr, vg, vb) = v_rgb(row0[last], row1[last], ity, ty);
        let (sr, sg, sb) = tint_rgb(
            (vr + 128) >> 8,
            (vg + 128) >> 8,
            (vb + 128) >> 8,
            tr,
            tg,
            tb,
            inv_ta,
        );
        let solid = 0xff00_0000 | (sr << 16) | (sg << 8) | sb;
        while x < x_end {
            drow[x] = if opaque {
                solid
            } else {
                blend_over(drow[x], sr, sg, sb, cov_fp, inv)
            };
            x += 1;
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
        blur_frosted_quarter(
            &mut img,
            &mut scratch,
            &mut ca,
            &mut cr,
            &mut cg,
            &mut cb,
            W,
            H,
        );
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
        blur_frosted_quarter(
            &mut imp,
            &mut scratch,
            &mut ca,
            &mut cr,
            &mut cg,
            &mut cb,
            W,
            H,
        );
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

    fn next_px(seed: &mut u64) -> u32 {
        let mut x = *seed;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *seed = x;
        (x >> 16) as u32
    }

    fn ref_downsample_quarter(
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
                let (mut sa, mut sr, mut sg, mut sb, mut cnt) = (0u32, 0u32, 0u32, 0u32, 0u32);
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
                        cnt += 1;
                    }
                }
                dst[dy * dst_w + dx] = pack_argb(
                    (sa / cnt) as u8,
                    (sr / cnt) as u8,
                    (sg / cnt) as u8,
                    (sb / cnt) as u8,
                );
            }
        }
    }

    fn ref_box_blur_pass(img: &mut [u32], scratch: &mut [u32], w: usize, h: usize, rad: usize) {
        if w == 0 || h == 0 || rad == 0 || img.len() < w * h || scratch.len() < w * h {
            return;
        }
        let r = rad as isize;
        let span = (2 * rad + 1) as u32;
        let inv_span = (65_536u32 + span / 2) / span;
        for y in 0..h {
            for x in 0..w {
                let (mut sa, mut sr, mut sg, mut sb) = (0i32, 0i32, 0i32, 0i32);
                for i in -r..=r {
                    let c = img[y * w + clamp_idx(x as isize + i, w)];
                    sa += ch_a(c);
                    sr += ch_r(c);
                    sg += ch_g(c);
                    sb += ch_b(c);
                }
                scratch[y * w + x] = pack_argb(
                    ((sa as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sr as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sg as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sb as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                );
            }
        }
        for y in 0..h {
            for x in 0..w {
                let (mut sa, mut sr, mut sg, mut sb) = (0i32, 0i32, 0i32, 0i32);
                for i in -r..=r {
                    let c = scratch[clamp_idx(y as isize + i, h) * w + x];
                    sa += ch_a(c);
                    sr += ch_r(c);
                    sg += ch_g(c);
                    sb += ch_b(c);
                }
                img[y * w + x] = pack_argb(
                    ((sa as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sr as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sg as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                    ((sb as u32 * inv_span + 32_768) >> 16).min(255) as u8,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn ref_composite_rounded_glass(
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
        let (ta, tr, tg, tb) = (
            ch_a(tint_argb),
            ch_r(tint_argb),
            ch_g(tint_argb),
            ch_b(tint_argb),
        );
        let inv_ta = 255 - ta;
        let sx_step = (blur_w as f32) / (dst_w as f32);
        let sy_step = (blur_h as f32) / (dst_h as f32);
        let (max_bx, max_by) = (blur_w - 1, blur_h - 1);
        for y in 0..dst_h {
            let py = y as f32 + 0.5;
            let by = ((py * sy_step) - 0.5).clamp(0.0, max_by as f32);
            let y0 = by as usize;
            let y1 = (y0 + 1).min(max_by);
            let ty = ((by - y0 as f32) * 256.0) as u32;
            let ity = 256 - ty;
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
                let (w00, w10, w01, w11) = (itx * ity, tx * ity, itx * ty, tx * ty);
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
                let sr = (tr + ((br * inv_ta) / 255)).clamp(0, 255) as u32;
                let sg = (tg + ((bg * inv_ta) / 255)).clamp(0, 255) as u32;
                let sb = (tb + ((bb * inv_ta) / 255)).clamp(0, 255) as u32;
                let idx = y * dst_w + x;
                if cov_fp >= 256 {
                    dst[idx] = pack_argb(255, sr as u8, sg as u8, sb as u8);
                } else {
                    let d = dst[idx];
                    let inv = 256 - cov_fp;
                    let oa = ((255 * cov_fp + ch_a(d) as u32 * inv + 128) >> 8).min(255) as u8;
                    let or = ((sr * cov_fp + ch_r(d) as u32 * inv + 128) >> 8).min(255) as u8;
                    let og = ((sg * cov_fp + ch_g(d) as u32 * inv + 128) >> 8).min(255) as u8;
                    let ob = ((sb * cov_fp + ch_b(d) as u32 * inv + 128) >> 8).min(255) as u8;
                    dst[idx] = pack_argb(oa, or, og, ob);
                }
            }
        }
    }

    #[test]
    fn downsample_bit_exact_across_edge_dimensions() {
        let mut seed = 0x1357_9bdf_2468_ace0u64;
        let mut src = [0u32; 33 * 25];
        for p in &mut src {
            *p = next_px(&mut seed);
        }
        let cases = [
            (0, 0, 0, 0),
            (1, 1, 1, 1),
            (1, 1, 3, 2),
            (3, 5, 1, 2),
            (16, 16, 4, 4),
            (20, 12, 5, 3),
            (33, 25, 9, 7),
            (33, 25, 11, 8),
        ];
        for &(sw, sh, dw, dh) in &cases {
            let mut got = [0xA5A5_5A5Au32; 12 * 10];
            let mut exp = got;
            downsample_quarter(&src[..sw * sh], sw, sh, &mut got[..dw * dh + 3], dw, dh);
            ref_downsample_quarter(&src[..sw * sh], sw, sh, &mut exp[..dw * dh + 3], dw, dh);
            assert_eq!(got, exp);
        }
        // Short destination buffer is left untouched.
        let mut short_dst = [0x1122_3344u32; 3];
        downsample_quarter(&src[..16], 4, 4, &mut short_dst, 2, 2);
        assert_eq!(short_dst, [0x1122_3344u32; 3]);
    }

    #[test]
    fn invalid_blur_dimensions_and_unrepresentable_radii_leave_pixels_intact() {
        let mut img = [0xff112233];
        for (w, h, radius) in [(usize::MAX, 2, 4), (1, 1, usize::MAX), (1, 1, 65536)] {
            box_blur_pass(
                &mut img,
                &mut [0],
                &mut [0],
                &mut [0],
                &mut [0],
                &mut [0],
                w,
                h,
                radius,
            );
            assert_eq!(img, [0xff112233]);
        }
    }

    #[test]
    fn box_blur_bit_exact_across_radii_and_edge_sizes() {
        let mut seed = 0xdead_beef_1234_5678u64;
        let dims = [
            (0, 4),
            (4, 0),
            (1, 1),
            (1, 17),
            (17, 1),
            (5, 5),
            (9, 9),
            (10, 10),
            (31, 19),
            (73, 17),
        ];
        let radii = [0, 1, 3, 4, 7, 127, 128];
        for &(w, h) in &dims {
            let n = w * h;
            let mut orig = [0u32; 73 * 19];
            for p in &mut orig[..n] {
                *p = next_px(&mut seed);
            }
            for &rad in &radii {
                if n > 200 && rad > 7 {
                    continue;
                }
                let mut got = orig;
                let mut exp = orig;
                let mut scr_g = [0u32; 73 * 19];
                let mut scr_e = [0u32; 73 * 19];
                let (mut ca, mut cr, mut cg, mut cb) =
                    ([0i32; 73], [0i32; 73], [0i32; 73], [0i32; 73]);
                box_blur_pass(
                    &mut got[..n],
                    &mut scr_g[..n],
                    &mut ca[..w],
                    &mut cr[..w],
                    &mut cg[..w],
                    &mut cb[..w],
                    w,
                    h,
                    rad,
                );
                ref_box_blur_pass(&mut exp[..n], &mut scr_e[..n], w, h, rad);
                assert_eq!(&got[..n], &exp[..n]);
            }
        }
        // All-0xFF saturation clamp at large radius where inv_span rounds up.
        let (w, h) = (13, 7);
        let mut got = [0xffff_ffffu32; 13 * 7];
        let mut exp = got;
        let mut scr_g = [0u32; 13 * 7];
        let mut scr_e = [0u32; 13 * 7];
        let (mut ca, mut cr, mut cg, mut cb) = ([0i32; 13], [0i32; 13], [0i32; 13], [0i32; 13]);
        box_blur_pass(
            &mut got, &mut scr_g, &mut ca, &mut cr, &mut cg, &mut cb, w, h, 387,
        );
        ref_box_blur_pass(&mut exp, &mut scr_e, w, h, 387);
        assert_eq!(got, exp);
    }

    #[test]
    fn composite_rounded_glass_bit_exact_and_edge_cases() {
        let mut seed = 0xfeed_face_cafe_0001u64;
        let mut bg = [0u32; 68 * 48];
        let mut blur = [0u32; 20 * 16];
        for p in &mut bg {
            *p = next_px(&mut seed);
        }
        for p in &mut blur {
            *p = next_px(&mut seed);
        }
        let shapes = [
            (0, 0, 1, 1),
            (1, 1, 1, 1),
            (8, 8, 2, 2),
            (64, 48, 16, 12),
            (68, 44, 17, 11),
            (65, 45, 17, 12),
            (12, 12, 20, 16),
        ];
        let params = [
            (0.0f32, pack_argb(64, 40, 48, 60), 1.0f32),
            (16.0, pack_argb(64, 40, 48, 60), 1.0),
            (16.0, pack_argb(64, 40, 48, 60), 0.85),
            (100.0, pack_argb(0, 255, 255, 255), 0.5),
            (-4.0, pack_argb(255, 10, 20, 30), 1.5),
            (8.0, pack_argb(64, 40, 48, 60), 0.0),
            (8.0, pack_argb(64, 40, 48, 60), 0.001),
            (f32::NAN, pack_argb(64, 40, 48, 60), 1.0),
            (8.0, pack_argb(64, 40, 48, 60), f32::NAN),
        ];
        for &(dw, dh, bw, bh) in &shapes {
            for &(rad, tint, op) in &params {
                let mut got = bg;
                let mut exp = bg;
                composite_rounded_glass(
                    &mut got[..dw * dh],
                    dw,
                    dh,
                    &blur[..bw * bh],
                    bw,
                    bh,
                    rad,
                    tint,
                    op,
                );
                ref_composite_rounded_glass(
                    &mut exp[..dw * dh],
                    dw,
                    dh,
                    &blur[..bw * bh],
                    bw,
                    bh,
                    rad,
                    tint,
                    op,
                );
                assert_eq!(&got[..dw * dh], &exp[..dw * dh]);
            }
        }
    }
}
