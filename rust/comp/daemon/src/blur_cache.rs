//! Owned, dirty-rect / version-cached wrapper around `finn_comp_core::blur`.
//!
//! Static scenes hit the cache directly with zero per-frame allocations and
//! zero re-blurring work.

use finn_comp_core::blur::{
    blur_frosted_quarter, boost_saturation_premul, box_blur_pass, pack_argb, rounded_rect_sdf, BACKDROP_MARGIN_PX,
    BACKDROP_SCALE_DIV, GLASS_SATURATION_FP,
};
use std::collections::HashMap;

/// Cap total pooled quarter-res backdrop pixels retained across frames (~2 MiB).
const MAX_FREE_POOL_ELEMS: usize = 512 * 1024;
const MIN_RECYCLE_CAP: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BackdropKey {
    pub version: u64,
    pub exclude_id: u64,
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub dark: bool,
    pub dim_alpha: u8,
}

#[derive(Clone, Debug)]
pub struct CachedBackdrop {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u32>,
}

impl CachedBackdrop {
    pub fn pixel(&self, x: usize, y: usize, width: usize, height: usize) -> u32 {
        let axis = |pos: usize, src: usize, dst: usize| {
            let p = ((pos as f32 + 0.5) * src as f32 / dst as f32 - 0.5)
                .clamp(0.0, (src - 1) as f32);
            let lo = p as usize;
            (lo, (lo + 1).min(src - 1), ((p - lo as f32) * 256.0) as u32)
        };
        let (x0, x1, tx) = axis(x, self.width, width);
        let (y0, y1, ty) = axis(y, self.height, height);
        let mix = |a: u32, b: u32, t: u32| {
            let inv = 256 - t;
            let rb = ((a & 0xff00ff) * inv + (b & 0xff00ff) * t + 0x800080) >> 8;
            let g = ((a & 0xff00) * inv + (b & 0xff00) * t + 0x8000) >> 8;
            0xff000000 | (rb & 0xff00ff) | (g & 0xff00)
        };
        let row = |i| mix(self.pixels[i * self.width + x0], self.pixels[i * self.width + x1], tx);
        mix(row(y0), row(y1), ty)
    }

    /// Hoists the vertical bilinear parameters and source row slices once per scanline.
    #[inline]
    pub(crate) fn row_params(&self, y: usize, height: usize) -> (&[u32], &[u32], u32) {
        let p = ((y as f32 + 0.5) * self.height as f32 / height as f32 - 0.5)
            .clamp(0.0, (self.height - 1) as f32);
        let y0 = p as usize;
        let y1 = (y0 + 1).min(self.height - 1);
        let ty = ((p - y0 as f32) * 256.0) as u32;
        let row0 = &self.pixels[y0 * self.width..(y0 + 1) * self.width];
        let row1 = &self.pixels[y1 * self.width..(y1 + 1) * self.width];
        (row0, row1, ty)
    }

    /// Returns true when the horizontal 4x stepping matches CachedBackdrop::pixel bit-for-bit.
    /// Bounding self.width <= 1448 keeps (2*x + 1) * self.width < 2^24 so f32 math is exact.
    #[inline]
    pub(crate) fn is_4x_exact(&self, width: usize) -> bool {
        self.width >= 2 && self.width <= 1448 && width == self.width * 4
    }

    /// Precomputes horizontal bilinear sample coordinates once per window.
    pub(crate) fn build_x_lut(&self, width: usize, out: &mut Vec<(u32, u32, u32)>) {
        out.clear();
        out.reserve(width);
        let src_f = self.width as f32;
        let dst_f = width as f32;
        let max_x = (self.width - 1) as f32;
        let last = self.width - 1;
        for x in 0..width {
            let p = ((x as f32 + 0.5) * src_f / dst_f - 0.5).clamp(0.0, max_x);
            let lo = p as usize;
            let hi = (lo + 1).min(last);
            let tx = ((p - lo as f32) * 256.0) as u32;
            out.push((lo as u32, hi as u32, tx));
        }
    }

    #[inline(always)]
    const fn unpack_rgb64(px: u32) -> u64 {
        let x = px as u64;
        ((x & 0x00ff_0000) << 16) | ((x & 0x0000_ff00) << 8) | (x & 0x0000_00ff)
    }

    #[inline(always)]
    const fn pack_rgb64(rgb: u64) -> u32 {
        0xff00_0000
            | (((rgb >> 16) as u32) & 0x00ff_0000)
            | (((rgb >> 8) as u32) & 0x0000_ff00)
            | ((rgb as u32) & 0xff)
    }

    #[inline(always)]
    fn blend_translucent_to_rgb64(src: u32, dst_rgb: u64) -> u64 {
        const M8: u64 = 0x0000_00ff_00ff_00ff;
        const R127: u64 = 0x0000_007f_007f_007f;
        const R1: u64 = 0x0000_0001_0001_0001;
        let inv = (255 - (src >> 24)) as u64;
        let t = dst_rgb * inv + R127;
        let d = ((t + R1 + ((t >> 8) & M8)) >> 8) & M8;
        let sum = Self::unpack_rgb64(src) + d;
        let ov = (sum >> 8) & R1;
        (sum | ((ov << 8) - ov)) & M8
    }

    #[inline(always)]
    fn blend_translucent_rgb64(src: u32, dst_rgb: u64) -> u32 {
        Self::pack_rgb64(Self::blend_translucent_to_rgb64(src, dst_rgb))
    }

    #[inline(always)]
    fn blend_opaque_rgb64(src: u32, dst_rgb: u64) -> u32 {
        if src >= 0xff00_0000 {
            return src;
        }
        Self::blend_translucent_rgb64(src, dst_rgb)
    }

    #[inline(always)]
    fn blend_opaque_src_rgb64(full_rgb: u64, dst: u32, opacity: u32) -> u32 {
        const M8: u64 = 0x0000_00ff_00ff_00ff;
        const R127: u64 = 0x0000_007f_007f_007f;
        const R1: u64 = 0x0000_0001_0001_0001;
        let op = opacity as u64;
        let inv = 255 - op;
        let t = full_rgb * op + Self::unpack_rgb64(dst) * inv + R127;
        let out = ((t + R1 + ((t >> 8) & M8)) >> 8) & M8;
        Self::pack_rgb64(out)
    }

    #[inline(always)]
    fn mix_rgb64(a: u64, b: u64, t: u64) -> u64 {
        const M8: u64 = 0x0000_00ff_00ff_00ff;
        const R128: u64 = 0x0000_0080_0080_0080;
        let inv = 256 - t;
        ((a * inv + b * t + R128) >> 8) & M8
    }

    #[inline(always)]
    fn sample_lut_rgb64(
        row0: &[u32],
        row1: &[u32],
        ty: u64,
        x0: usize,
        x1: usize,
        tx: u64,
    ) -> u64 {
        let a0 = Self::unpack_rgb64(row0[x0]);
        let h0 = if tx == 0 {
            a0
        } else {
            Self::mix_rgb64(a0, Self::unpack_rgb64(row0[x1]), tx)
        };
        if ty == 0 {
            return h0;
        }
        let a1 = Self::unpack_rgb64(row1[x0]);
        let h1 = if tx == 0 {
            a1
        } else {
            Self::mix_rgb64(a1, Self::unpack_rgb64(row1[x1]), tx)
        };
        Self::mix_rgb64(h0, h1, ty)
    }

    #[inline(always)]
    fn interp4_rgb64(a: u64, b: u64) -> [u64; 4] {
        const M8: u64 = 0x0000_00ff_00ff_00ff;
        const R4: u64 = 0x0000_0004_0004_0004;
        let sum = a + b;
        let sum3 = sum + (sum << 1);
        let a2 = a << 1;
        let b2 = b << 1;
        [
            (((a << 2) + a2 + sum + R4) >> 3) & M8,
            ((a2 + sum3 + R4) >> 3) & M8,
            ((b2 + sum3 + R4) >> 3) & M8,
            (((b << 2) + b2 + sum + R4) >> 3) & M8,
        ]
    }

    #[inline(always)]
    fn blend_over_backdrop(src: u32, dst: u32, bg: u64, opacity: u32) -> u32 {
        if opacity == 255 {
            Self::blend_opaque_rgb64(src, bg)
        } else {
            let full_rgb = if src >= 0xff00_0000 {
                Self::unpack_rgb64(src)
            } else {
                Self::blend_translucent_to_rgb64(src, bg)
            };
            Self::blend_opaque_src_rgb64(full_rgb, dst, opacity)
        }
    }

    /// Composites a 1:1 blurred span when vw == self.width * 4, matching CachedBackdrop::pixel
    /// bit-for-bit while skipping backdrop lookups on opaque pixels and sharing loads across 4-px blocks.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn composite_span_1to1_4x(
        &self,
        dst: &mut [u32],
        src: &[u32],
        x_off: usize,
        row0: &[u32],
        row1: &[u32],
        ty: u32,
        opacity: u32,
    ) {
        let vw = self.width * 4;
        let x_end = x_off + dst.len();
        let mut x = x_off;
        let mut i = 0usize;
        let ty64 = ty as u64;
        let ity64 = 256 - ty64;

        if x < 2 && x < x_end {
            let a0 = Self::unpack_rgb64(row0[0]);
            let bg = if ty == 0 {
                a0
            } else {
                Self::mix_rgb64(a0, Self::unpack_rgb64(row1[0]), ty64)
            };
            let lim = x_end.min(2);
            while x < lim {
                let s = src[i];
                dst[i] = if s >= 0xff00_0000 {
                    if opacity == 255 {
                        s
                    } else {
                        Self::blend_opaque_src_rgb64(Self::unpack_rgb64(s), dst[i], opacity)
                    }
                } else {
                    Self::blend_over_backdrop(s, dst[i], bg, opacity)
                };
                x += 1;
                i += 1;
            }
        }

        let main_end = x_end.min(vw - 2);
        const TX_4X: [u64; 4] = [32, 96, 160, 224];
        while x < main_end && ((x - 2) & 3) != 0 {
            let s = src[i];
            if s >= 0xff00_0000 {
                dst[i] = if opacity == 255 {
                    s
                } else {
                    Self::blend_opaque_src_rgb64(Self::unpack_rgb64(s), dst[i], opacity)
                };
            } else {
                let k = (x - 2) >> 2;
                let tx = TX_4X[(x - 2) & 3];
                let bg = Self::sample_lut_rgb64(row0, row1, ty64, k, k + 1, tx);
                dst[i] = Self::blend_over_backdrop(s, dst[i], bg, opacity);
            }
            x += 1;
            i += 1;
        }

        if x + 4 <= main_end {
            let blocks = (main_end - x) >> 2;
            let k0 = (x - 2) >> 2;
            let dst_main = &mut dst[i..i + blocks * 4];
            let src_main = &src[i..i + blocks * 4];
            let r0 = &row0[k0..=k0 + blocks];
            let r1 = &row1[k0..=k0 + blocks];
            const M8: u64 = 0x0000_00ff_00ff_00ff;
            const R128: u64 = 0x0000_0080_0080_0080;

            let mut a0 = Self::unpack_rgb64(r0[0]);
            let mut a1 = Self::unpack_rgb64(r1[0]);

            if opacity == 255 && ty != 0 {
                for ((d4, s4), (&b0_px, &b1_px)) in dst_main
                    .chunks_exact_mut(4)
                    .zip(src_main.chunks_exact(4))
                    .zip(r0[1..].iter().zip(r1[1..].iter()))
                {
                    let (s0, s1, s2, s3) = (s4[0], s4[1], s4[2], s4[3]);
                    let b0 = Self::unpack_rgb64(b0_px);
                    let b1 = Self::unpack_rgb64(b1_px);
                    if (s0 & s1 & s2 & s3) >= 0xff00_0000 {
                        d4.copy_from_slice(s4);
                    } else {
                        let h0 = Self::interp4_rgb64(a0, b0);
                        let h1 = Self::interp4_rgb64(a1, b1);
                        let bg0 = ((h0[0] * ity64 + h1[0] * ty64 + R128) >> 8) & M8;
                        let bg1 = ((h0[1] * ity64 + h1[1] * ty64 + R128) >> 8) & M8;
                        let bg2 = ((h0[2] * ity64 + h1[2] * ty64 + R128) >> 8) & M8;
                        let bg3 = ((h0[3] * ity64 + h1[3] * ty64 + R128) >> 8) & M8;
                        if (s0 | s1 | s2 | s3) < 0xff00_0000 {
                            d4[0] = Self::blend_translucent_rgb64(s0, bg0);
                            d4[1] = Self::blend_translucent_rgb64(s1, bg1);
                            d4[2] = Self::blend_translucent_rgb64(s2, bg2);
                            d4[3] = Self::blend_translucent_rgb64(s3, bg3);
                        } else {
                            d4[0] = Self::blend_opaque_rgb64(s0, bg0);
                            d4[1] = Self::blend_opaque_rgb64(s1, bg1);
                            d4[2] = Self::blend_opaque_rgb64(s2, bg2);
                            d4[3] = Self::blend_opaque_rgb64(s3, bg3);
                        }
                    }
                    a0 = b0;
                    a1 = b1;
                }
            } else if opacity == 255 {
                for ((d4, s4), &b0_px) in dst_main
                    .chunks_exact_mut(4)
                    .zip(src_main.chunks_exact(4))
                    .zip(r0[1..].iter())
                {
                    let (s0, s1, s2, s3) = (s4[0], s4[1], s4[2], s4[3]);
                    let b0 = Self::unpack_rgb64(b0_px);
                    if (s0 & s1 & s2 & s3) >= 0xff00_0000 {
                        d4.copy_from_slice(s4);
                    } else {
                        let h0 = Self::interp4_rgb64(a0, b0);
                        d4[0] = Self::blend_opaque_rgb64(s0, h0[0]);
                        d4[1] = Self::blend_opaque_rgb64(s1, h0[1]);
                        d4[2] = Self::blend_opaque_rgb64(s2, h0[2]);
                        d4[3] = Self::blend_opaque_rgb64(s3, h0[3]);
                    }
                    a0 = b0;
                }
            } else {
                for ((d4, s4), (&b0_px, &b1_px)) in dst_main
                    .chunks_exact_mut(4)
                    .zip(src_main.chunks_exact(4))
                    .zip(r0[1..].iter().zip(r1[1..].iter()))
                {
                    let (s0, s1, s2, s3) = (s4[0], s4[1], s4[2], s4[3]);
                    let b0 = Self::unpack_rgb64(b0_px);
                    let b1 = Self::unpack_rgb64(b1_px);
                    if (s0 & s1 & s2 & s3) >= 0xff00_0000 {
                        d4[0] = Self::blend_opaque_src_rgb64(Self::unpack_rgb64(s0), d4[0], opacity);
                        d4[1] = Self::blend_opaque_src_rgb64(Self::unpack_rgb64(s1), d4[1], opacity);
                        d4[2] = Self::blend_opaque_src_rgb64(Self::unpack_rgb64(s2), d4[2], opacity);
                        d4[3] = Self::blend_opaque_src_rgb64(Self::unpack_rgb64(s3), d4[3], opacity);
                    } else if ty == 0 {
                        let h0 = Self::interp4_rgb64(a0, b0);
                        d4[0] = Self::blend_over_backdrop(s0, d4[0], h0[0], opacity);
                        d4[1] = Self::blend_over_backdrop(s1, d4[1], h0[1], opacity);
                        d4[2] = Self::blend_over_backdrop(s2, d4[2], h0[2], opacity);
                        d4[3] = Self::blend_over_backdrop(s3, d4[3], h0[3], opacity);
                    } else {
                        let h0 = Self::interp4_rgb64(a0, b0);
                        let h1 = Self::interp4_rgb64(a1, b1);
                        let bg0 = ((h0[0] * ity64 + h1[0] * ty64 + R128) >> 8) & M8;
                        let bg1 = ((h0[1] * ity64 + h1[1] * ty64 + R128) >> 8) & M8;
                        let bg2 = ((h0[2] * ity64 + h1[2] * ty64 + R128) >> 8) & M8;
                        let bg3 = ((h0[3] * ity64 + h1[3] * ty64 + R128) >> 8) & M8;
                        d4[0] = Self::blend_over_backdrop(s0, d4[0], bg0, opacity);
                        d4[1] = Self::blend_over_backdrop(s1, d4[1], bg1, opacity);
                        d4[2] = Self::blend_over_backdrop(s2, d4[2], bg2, opacity);
                        d4[3] = Self::blend_over_backdrop(s3, d4[3], bg3, opacity);
                    }
                    a0 = b0;
                    a1 = b1;
                }
            }
            let done = blocks * 4;
            x += done;
            i += done;
        }

        while x < main_end {
            let s = src[i];
            if s >= 0xff00_0000 {
                dst[i] = if opacity == 255 {
                    s
                } else {
                    Self::blend_opaque_src_rgb64(Self::unpack_rgb64(s), dst[i], opacity)
                };
            } else {
                let k = (x - 2) >> 2;
                let tx = TX_4X[(x - 2) & 3];
                let bg = Self::sample_lut_rgb64(row0, row1, ty64, k, k + 1, tx);
                dst[i] = Self::blend_over_backdrop(s, dst[i], bg, opacity);
            }
            x += 1;
            i += 1;
        }

        if x < x_end {
            let last = self.width - 1;
            let a0 = Self::unpack_rgb64(row0[last]);
            let bg = if ty == 0 {
                a0
            } else {
                Self::mix_rgb64(a0, Self::unpack_rgb64(row1[last]), ty64)
            };
            while x < x_end {
                let s = src[i];
                dst[i] = if s >= 0xff00_0000 {
                    if opacity == 255 {
                        s
                    } else {
                        Self::blend_opaque_src_rgb64(Self::unpack_rgb64(s), dst[i], opacity)
                    }
                } else {
                    Self::blend_over_backdrop(s, dst[i], bg, opacity)
                };
                x += 1;
                i += 1;
            }
        }
    }

    /// General 1:1 blurred span using precomputed horizontal sample coordinates.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn composite_span_1to1_lut(
        dst: &mut [u32],
        src: &[u32],
        x_lut: &[(u32, u32, u32)],
        row0: &[u32],
        row1: &[u32],
        ty: u32,
        opacity: u32,
    ) {
        let ty64 = ty as u64;
        if opacity == 255 {
            let mut d_chunks = dst.chunks_exact_mut(4);
            let mut s_chunks = src.chunks_exact(4);
            let mut l_chunks = x_lut.chunks_exact(4);
            for ((d4, s4), l4) in (&mut d_chunks).zip(&mut s_chunks).zip(&mut l_chunks) {
                if (s4[0] & s4[1] & s4[2] & s4[3]) >= 0xff00_0000 {
                    d4.copy_from_slice(s4);
                    continue;
                }
                for j in 0..4 {
                    let s = s4[j];
                    if s >= 0xff00_0000 {
                        d4[j] = s;
                    } else {
                        let (x0, x1, tx) = l4[j];
                        let bg = Self::sample_lut_rgb64(
                            row0,
                            row1,
                            ty64,
                            x0 as usize,
                            x1 as usize,
                            tx as u64,
                        );
                        d4[j] = Self::blend_translucent_rgb64(s, bg);
                    }
                }
            }
            for ((d, &s), &(x0, x1, tx)) in d_chunks
                .into_remainder()
                .iter_mut()
                .zip(s_chunks.remainder().iter())
                .zip(l_chunks.remainder().iter())
            {
                *d = if s >= 0xff00_0000 {
                    s
                } else {
                    let bg = Self::sample_lut_rgb64(
                        row0,
                        row1,
                        ty64,
                        x0 as usize,
                        x1 as usize,
                        tx as u64,
                    );
                    Self::blend_translucent_rgb64(s, bg)
                };
            }
        } else {
            for ((d, &s), &(x0, x1, tx)) in dst.iter_mut().zip(src.iter()).zip(x_lut.iter()) {
                *d = if s >= 0xff00_0000 {
                    Self::blend_opaque_src_rgb64(Self::unpack_rgb64(s), *d, opacity)
                } else {
                    let bg = Self::sample_lut_rgb64(
                        row0,
                        row1,
                        ty64,
                        x0 as usize,
                        x1 as usize,
                        tx as u64,
                    );
                    Self::blend_opaque_src_rgb64(
                        Self::blend_translucent_to_rgb64(s, bg),
                        *d,
                        opacity,
                    )
                };
            }
        }
    }

    /// Scaled blurred span using precomputed source X indices and backdrop X coordinates.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn composite_span_scaled_lut(
        dst: &mut [u32],
        src_row: &[u32],
        sx_lut: &[u32],
        x_lut: &[(u32, u32, u32)],
        row0: &[u32],
        row1: &[u32],
        ty: u32,
        opacity: u32,
    ) {
        let ty64 = ty as u64;
        if opacity == 255 {
            for ((d, &sx), &(x0, x1, tx)) in dst.iter_mut().zip(sx_lut.iter()).zip(x_lut.iter()) {
                let s = src_row[sx as usize];
                *d = if s >= 0xff00_0000 {
                    s
                } else {
                    let bg = Self::sample_lut_rgb64(
                        row0,
                        row1,
                        ty64,
                        x0 as usize,
                        x1 as usize,
                        tx as u64,
                    );
                    Self::blend_translucent_rgb64(s, bg)
                };
            }
        } else {
            for ((d, &sx), &(x0, x1, tx)) in dst.iter_mut().zip(sx_lut.iter()).zip(x_lut.iter()) {
                let s = src_row[sx as usize];
                *d = if s >= 0xff00_0000 {
                    Self::blend_opaque_src_rgb64(Self::unpack_rgb64(s), *d, opacity)
                } else {
                    let bg = Self::sample_lut_rgb64(
                        row0,
                        row1,
                        ty64,
                        x0 as usize,
                        x1 as usize,
                        tx as u64,
                    );
                    Self::blend_opaque_src_rgb64(
                        Self::blend_translucent_to_rgb64(s, bg),
                        *d,
                        opacity,
                    )
                };
            }
        }
    }
}

struct CacheSlot {
    key: BackdropKey,
    backdrop: CachedBackdrop,
    last_used: u64,
}

type WallpaperSource = fn(u32, u32, bool) -> Option<Vec<u32>>;

/// Reusable scratch buffers + backdrop blur cache.
pub struct BlurCache {
    scale: usize,
    wp_width: usize,
    wp_height: usize,
    wp_quarter: Vec<u32>,
    wp_blurred: Vec<u32>,
    fullscreen: Option<(Option<u64>, CachedBackdrop)>,
    wp_dark: bool,
    source: Option<WallpaperSource>,
    output: (u32, u32),
    desktop: Vec<u32>,

    cache_version: u64,
    access_tick: u64,
    slots: Vec<CacheSlot>,
    index: HashMap<BackdropKey, usize>,
    free_bufs: Vec<Vec<u32>>,
    free_pool_elems: usize,
    max_entries: usize,

    crop_buf: Vec<u32>,
    scratch_buf: Vec<u32>,
    col_buf: Vec<i32>,

    pub cache_hits: u64,
    pub cache_misses: u64,
}

impl BlurCache {
    pub fn new(max_entries: usize) -> Self {
        let max_entries = max_entries.max(8);
        Self {
            scale: 1,
            wp_width: 0,
            wp_height: 0,
            wp_quarter: Vec::new(),
            wp_blurred: Vec::new(),
            fullscreen: None,
            wp_dark: true,
            source: None,
            output: (0, 0),
            desktop: Vec::new(),
            cache_version: 0,
            access_tick: 0,
            slots: Vec::new(),
            index: HashMap::new(),
            free_bufs: Vec::new(),
            free_pool_elems: 0,
            max_entries,
            crop_buf: Vec::new(),
            scratch_buf: Vec::new(),
            col_buf: Vec::new(),
            cache_hits: 0,
            cache_misses: 0,
        }
    }

    fn ensure_scratch(&mut self, w: usize, h: usize) {
        let len = w * h;
        if self.crop_buf.len() < len {
            self.crop_buf.resize(len, 0);
        }
        if self.scratch_buf.len() < len {
            self.scratch_buf.resize(len, 0);
        }
        self.ensure_col_buf(w);
    }

    fn ensure_col_buf(&mut self, w: usize) {
        let needed = w.saturating_mul(4);
        if self.col_buf.len() < needed {
            self.col_buf.resize(needed, 0);
        }
    }

    /// Moves active entry pixel buffers into the one-generation free pool,
    /// dropping any older pooled buffers that went unused during the previous version.
    fn recycle_entries(&mut self) {
        self.index.clear();
        self.free_bufs.clear();
        self.free_pool_elems = 0;
        for slot in self.slots.drain(..) {
            let cap = slot.backdrop.pixels.capacity();
            if cap > 0
                && self.free_bufs.len() < self.max_entries
                && self.free_pool_elems.saturating_add(cap) <= MAX_FREE_POOL_ELEMS
            {
                self.free_pool_elems += cap;
                self.free_bufs.push(slot.backdrop.pixels);
            }
        }
    }

    #[inline]
    fn cap_fits(cap: usize, len: usize) -> bool {
        let max_cap = len.saturating_mul(2).max(MIN_RECYCLE_CAP);
        cap >= len && cap <= max_cap
    }

    /// Acquires a `Vec<u32>` of exact length `len`, reusing a close-fit pooled
    /// allocation when available so steady-state frames allocate zero heap memory.
    fn take_pixel_buf(&mut self, len: usize) -> Vec<u32> {
        let mut best_idx = None;
        let mut best_cap = usize::MAX;
        for (i, buf) in self.free_bufs.iter().enumerate() {
            let cap = buf.capacity();
            if Self::cap_fits(cap, len) && cap < best_cap {
                best_cap = cap;
                best_idx = Some(i);
                if cap == len {
                    break;
                }
            }
        }
        if let Some(i) = best_idx {
            let mut buf = self.free_bufs.swap_remove(i);
            self.free_pool_elems -= buf.capacity();
            if buf.len() >= len {
                buf.truncate(len);
            } else {
                buf.resize(len, 0);
            }
            return buf;
        }
        vec![0u32; len]
    }

    #[inline]
    fn next_tick(&mut self) -> u64 {
        self.access_tick = self.access_tick.wrapping_add(1);
        self.access_tick
    }

    pub fn with_wallpaper(max_entries: usize, source: WallpaperSource) -> Self {
        Self {
            source: Some(source),
            ..Self::new(max_entries)
        }
    }

    pub fn desktop(&self) -> &[u32] {
        &self.desktop
    }

    // Widths differing by a single pixel can have the same quarter-resolution
    // extent but different centre crops. Key the cache by the full output.
    #[cfg(test)]
    fn ensure_default_wallpaper(&mut self, out_w: u32, out_h: u32, dark: bool) {
        self.ensure_output(out_w, out_h, dark, 1);
    }

    pub fn ensure_output(&mut self, out_w: u32, out_h: u32, dark: bool, scale: u32) {
        // The Figma blur is measured in logical pixels. Bound the scratch
        // margin even if the command line supplies a nonsensical scale.
        let scale = scale.clamp(1, 8) as usize;
        let qw = (out_w as usize / BACKDROP_SCALE_DIV).max(16);
        let qh = (out_h as usize / BACKDROP_SCALE_DIV).max(16);
        if self.output == (out_w, out_h) && self.wp_dark == dark && self.scale == scale && !self.wp_quarter.is_empty() {
            return;
        }
        self.scale = scale;
        self.fullscreen = None;
        self.wp_width = qw;
        self.wp_height = qh;
        self.wp_dark = dark;
        self.output = (out_w, out_h);
        let wp_len = qw * qh;
        self.wp_quarter.resize(wp_len, 0);
        if self.wp_quarter.capacity() > wp_len.saturating_mul(2) {
            self.wp_quarter.shrink_to(wp_len);
        }

        let (w, h) = (out_w as usize, out_h as usize);
        self.desktop.clear();
        if let Some(pixels) = self
            .source
            .and_then(|load| load(out_w, out_h, dark))
            .filter(|pixels| pixels.len() == w * h)
        {
            self.desktop = pixels;
            finn_comp_core::blur::downsample_quarter(
                &self.desktop,
                w,
                h,
                &mut self.wp_quarter,
                qw,
                qh,
            );
        } else {
            fill_default_wallpaper(&mut self.wp_quarter, qw, qh, dark);
            self.desktop.reserve(w * h);
            for y in 0..h {
                let row = &self.wp_quarter[(y * qh / h) * qw..];
                self.desktop.extend((0..w).map(|x| row[x * qw / w]));
            }
        }

        // Reuse the blurred wallpaper allocation across theme toggles.
        self.wp_blurred.resize(wp_len, 0);
        if self.wp_blurred.capacity() > wp_len.saturating_mul(2) {
            self.wp_blurred.shrink_to(wp_len);
        }
        self.wp_blurred.copy_from_slice(&self.wp_quarter);

        // Avoid permanently inflating `crop_buf` / `scratch_buf` to full-screen
        // wallpaper size when only small glass overlays are blurred later.
        self.ensure_col_buf(qw);
        let (col_a, rest) = self.col_buf.split_at_mut(qw);
        let (col_r, rest) = rest.split_at_mut(qw);
        let (col_g, col_b) = rest.split_at_mut(qw);
        if self.scratch_buf.len() >= wp_len {
            blur_at_scale(
                self.scale,
                &mut self.wp_blurred,
                &mut self.scratch_buf[..wp_len],
                col_a,
                col_r,
                col_g,
                &mut col_b[..qw],
                qw,
                qh,
            );
        } else {
            let mut tmp_scratch = vec![0u32; wp_len];
            blur_at_scale(
                self.scale,
                &mut self.wp_blurred,
                &mut tmp_scratch,
                col_a,
                col_r,
                col_g,
                &mut col_b[..qw],
                qw,
                qh,
            );
        }
        boost_saturation_premul(&mut self.wp_blurred, GLASS_SATURATION_FP);
        self.recycle_entries();
    }

    #[cfg(test)]
    pub fn wallpaper_quarter(&self) -> (usize, usize, &[u32]) {
        (self.wp_width, self.wp_height, &self.wp_quarter)
    }

    /// Full-screen glass uses the 24 px effect from 183:169. The smaller
    /// panels use the stronger 35 px effect. A bare wallpaper stays valid
    /// across overlay animation frames until ensure_output changes it.
    pub fn fullscreen_glass(&mut self, scene: &[u32], version: Option<u64>) -> &CachedBackdrop {
        let (width, height) = (self.wp_width, self.wp_height);
        if self.fullscreen.as_ref().is_none_or(|(saved, _)| *saved != version) {
            let mut pixels = self.fullscreen.take().map(|(_, b)| b.pixels).unwrap_or_default();
            pixels.resize(width * height, 0);
            if version.is_none() {
                pixels.copy_from_slice(&self.wp_quarter);
            } else {
                finn_comp_core::blur::downsample_quarter(
                    scene, self.output.0 as usize, self.output.1 as usize, &mut pixels, width, height,
                );
            }
            self.scratch_buf.resize(width * height, 0);
            self.ensure_col_buf(width);
            let (a, rest) = self.col_buf.split_at_mut(width);
            let (r, rest) = rest.split_at_mut(width);
            let (g, b) = rest.split_at_mut(width);
            // Three box passes approximate sigma 12 at quarter resolution.
            let radius = 3 * self.scale;
            for rad in [radius - 1, radius - 1, radius] {
                box_blur_pass(&mut pixels, &mut self.scratch_buf, a, r, g, b, width, height, rad);
            }
            self.fullscreen = Some((version, CachedBackdrop { width, height, pixels }));
        }
        &self.fullscreen.as_ref().unwrap().1
    }

    /// Samples a blurred quarter-res crop of `scene` (full-resolution ARGB8888
    /// snapshot of everything below the glass surface), reusing cached pixels
    /// whenever `key` matches.
    pub fn sample_region(
        &mut self,
        key: BackdropKey,
        scene: &[u32],
        scene_w: usize,
        scene_h: usize,
        wallpaper_only: bool,
    ) -> &CachedBackdrop {
        if self.cache_version != key.version {
            self.recycle_entries();
            self.cache_version = key.version;
        }
        if let Some(&slot_idx) = self.index.get(&key) {
            self.cache_hits += 1;
            let tick = self.next_tick();
            self.slots[slot_idx].last_used = tick;
            return &self.slots[slot_idx].backdrop;
        }
        self.cache_misses += 1;

        let ox = key.x.div_euclid(BACKDROP_SCALE_DIV as i32);
        let oy = key.y.div_euclid(BACKDROP_SCALE_DIV as i32);
        let rx = key.x - ox * BACKDROP_SCALE_DIV as i32;
        let ry = key.y - oy * BACKDROP_SCALE_DIV as i32;
        let cw = (((key.w as i32 + rx + BACKDROP_SCALE_DIV as i32 - 1) / BACKDROP_SCALE_DIV as i32)
            .max(2)) as usize;
        let ch = (((key.h as i32 + ry + BACKDROP_SCALE_DIV as i32 - 1) / BACKDROP_SCALE_DIV as i32)
            .max(2)) as usize;

        let len = cw * ch;
        // When at capacity, evict the single least-recently-used slot and reuse
        // its allocation directly if it is a close size match.
        let reuse_slot = if self.slots.len() >= self.max_entries {
            let victim = self
                .slots
                .iter()
                .enumerate()
                .min_by_key(|(_, s)| s.last_used)
                .map(|(i, _)| i)
                .expect("slots non-empty at capacity");
            let old_key = self.slots[victim].key;
            self.index.remove(&old_key);
            Some(victim)
        } else {
            None
        };

        let mut pixels = if let Some(victim) = reuse_slot {
            let old_buf = std::mem::take(&mut self.slots[victim].backdrop.pixels);
            reuse_or_take_buf(self, old_buf, len)
        } else {
            self.take_pixel_buf(len)
        };

        if wallpaper_only && !self.wp_blurred.is_empty() {
            copy_clamped_region(
                &self.wp_blurred,
                self.wp_width,
                self.wp_height,
                ox,
                oy,
                &mut pixels,
                cw,
                ch,
            );
        } else {
            let margin = BACKDROP_MARGIN_PX * self.scale;
            let canvas_w = cw + 2 * margin;
            let canvas_h = ch + 2 * margin;
            self.ensure_scratch(canvas_w, canvas_h);
            let bg = if key.dark {
                pack_argb(255, 11, 14, 20)
            } else {
                pack_argb(255, 232, 238, 247)
            };

            downsample_quarter_crop(
                scene,
                scene_w,
                scene_h,
                &mut self.crop_buf[..canvas_w * canvas_h],
                canvas_w,
                canvas_h,
                ox as i64 - margin as i64,
                oy as i64 - margin as i64,
                bg,
            );

            let (col_a, rest) = self.col_buf.split_at_mut(canvas_w);
            let (col_r, rest) = rest.split_at_mut(canvas_w);
            let (col_g, col_b) = rest.split_at_mut(canvas_w);
            blur_at_scale(
                self.scale,
                &mut self.crop_buf[..canvas_w * canvas_h],
                &mut self.scratch_buf[..canvas_w * canvas_h],
                col_a,
                col_r,
                col_g,
                &mut col_b[..canvas_w],
                canvas_w,
                canvas_h,
            );
            for (y, dst_row) in pixels.chunks_exact_mut(cw).enumerate() {
                let src_row = (y + margin) * canvas_w + margin;
                dst_row.copy_from_slice(&self.crop_buf[src_row..src_row + cw]);
            }
            boost_saturation_premul(&mut pixels, GLASS_SATURATION_FP);
        }

        if key.dim_alpha > 0 {
            let da = key.dim_alpha as u32;
            let inv = 255 - da;
            let rb_base = ((9 * da) << 16) | (16 * da);
            let gb = 11 * da;
            for px in &mut pixels {
                let c = *px;
                let rb = rb_base + (c & 0x00ff_00ff) * inv;
                let rb_div = ((rb + 0x0001_0001 + ((rb >> 8) & 0x00ff_00ff)) >> 8) & 0x00ff_00ff;
                let g = div255_u32(gb + ((c >> 8) & 0xff) * inv);
                *px = 0xff00_0000 | rb_div | (g << 8);
            }
        }

        let tick = self.next_tick();
        let slot_idx = if let Some(victim) = reuse_slot {
            self.slots[victim] = CacheSlot {
                key,
                backdrop: CachedBackdrop {
                    width: cw,
                    height: ch,
                    pixels,
                },
                last_used: tick,
            };
            victim
        } else {
            let idx = self.slots.len();
            self.slots.push(CacheSlot {
                key,
                backdrop: CachedBackdrop {
                    width: cw,
                    height: ch,
                    pixels,
                },
                last_used: tick,
            });
            idx
        };
        self.index.insert(key, slot_idx);
        &self.slots[slot_idx].backdrop
    }

    /// Composites a rounded frosted glass overlay rect onto `dst` at `(rx, ry)`.
    #[allow(clippy::too_many_arguments)]
    pub fn composite_glass_rect(
        dst: &mut [u32],
        dst_w: usize,
        dst_h: usize,
        rx: i32,
        ry: i32,
        rw: u32,
        rh: u32,
        radius: f32,
        tint_argb: u32,
        opacity: f32,
        blur: &CachedBackdrop,
    ) {
        if rw == 0 || rh == 0 || opacity <= 0.01 {
            return;
        }
        let x0 = rx.max(0) as usize;
        let y0 = ry.max(0) as usize;
        let x1 = (rx.saturating_add(rw as i32)).clamp(0, dst_w as i32) as usize;
        let y1 = (ry.saturating_add(rh as i32)).clamp(0, dst_h as i32) as usize;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let sub_w = x1 - x0;
        let sub_h = y1 - y0;
        composite_rounded_glass_strided(
            &mut dst[y0 * dst_w..y1 * dst_w],
            dst_w,
            x0,
            sub_w,
            sub_h,
            &blur.pixels,
            blur.width,
            blur.height,
            radius,
            tint_argb,
            opacity,
        );
    }
}

/// Exact `x / 255` for all `0 <= x <= 65_534`.
#[inline]
const fn div255_u32(x: u32) -> u32 {
    (x + 1 + (x >> 8)) >> 8
}

fn reuse_or_take_buf(cache: &mut BlurCache, mut old_buf: Vec<u32>, len: usize) -> Vec<u32> {
    if BlurCache::cap_fits(old_buf.capacity(), len) {
        if old_buf.len() >= len {
            old_buf.truncate(len);
        } else {
            old_buf.resize(len, 0);
        }
        return old_buf;
    }
    let cap = old_buf.capacity();
    if cap > 0
        && cache.free_bufs.len() < cache.max_entries
        && cache.free_pool_elems.saturating_add(cap) <= MAX_FREE_POOL_ELEMS
    {
        cache.free_pool_elems += cap;
        cache.free_bufs.push(old_buf);
    }
    cache.take_pixel_buf(len)
}

#[allow(clippy::too_many_arguments)]
fn blur_at_scale(scale: usize, pixels: &mut [u32], scratch: &mut [u32],
                 a: &mut [i32], r: &mut [i32], g: &mut [i32], b: &mut [i32],
                 width: usize, height: usize) {
    if scale == 1 {
        return blur_frosted_quarter(pixels, scratch, a, r, g, b, width, height);
    }
    for _ in 0..3 {
        box_blur_pass(pixels, scratch, a, r, g, b, width, height, 4 * scale);
    }
}

/// Fills the default quarter-res gradient wallpaper with bit-exact arithmetic
/// while keeping destination writes sequential row-by-row for cache efficiency.
fn fill_default_wallpaper(dst: &mut [u32], qw: usize, qh: usize, dark: bool) {
    const MAX_STACK_W: usize = 1024;
    let denom_x = qw.saturating_sub(1).max(1) as f32;
    let denom_y = qh.saturating_sub(1).max(1) as f32;

    if dark {
        let mut xr = [0.0f32; MAX_STACK_W];
        let mut xg = [0.0f32; MAX_STACK_W];
        let mut xb = [0.0f32; MAX_STACK_W];
        let mut x0 = 0;
        while x0 < qw {
            let len = (qw - x0).min(MAX_STACK_W);
            for i in 0..len {
                let tx = (x0 + i) as f32 / denom_x;
                xr[i] = 11.0 + tx * 24.0;
                xg[i] = tx * 14.0;
                xb[i] = 34.0 + (1.0 - tx) * 48.0;
            }
            for y in 0..qh {
                let ty = y as f32 / denom_y;
                let yr = (1.0 - ty) * 18.0;
                let yg = 18.0 + ty * 22.0;
                let yb = ty * 28.0;
                let row = &mut dst[y * qw + x0..y * qw + x0 + len];
                for i in 0..len {
                    let r = (xr[i] + yr) as u8;
                    let g = (yg + xg[i]) as u8;
                    let b = (xb[i] + yb) as u8;
                    row[i] = pack_argb(255, r, g, b);
                }
            }
            x0 += len;
        }
    } else {
        let mut xr = [0u32; MAX_STACK_W];
        let mut x0 = 0;
        while x0 < qw {
            let len = (qw - x0).min(MAX_STACK_W);
            for i in 0..len {
                let tx = (x0 + i) as f32 / denom_x;
                xr[i] = ((212.0 + tx * 26.0) as u8 as u32) << 16;
            }
            for y in 0..qh {
                let ty = y as f32 / denom_y;
                let g = (224.0 + (1.0 - ty) * 20.0) as u8 as u32;
                let b = (242.0 + ty * 12.0) as u8 as u32;
                let agb = 0xff00_0000 | (g << 8) | b;
                let row = &mut dst[y * qw + x0..y * qw + x0 + len];
                for i in 0..len {
                    row[i] = agb | xr[i];
                }
            }
            x0 += len;
        }
    }
}

/// Copies a clamped `(cw, ch)` window starting at `(ox, oy)` from `src`,
/// using slice copies across the in-bounds interior.
#[allow(clippy::too_many_arguments)]
fn copy_clamped_region(
    src: &[u32],
    src_w: usize,
    src_h: usize,
    ox: i32,
    oy: i32,
    dst: &mut [u32],
    cw: usize,
    ch: usize,
) {
    let max_x = src_w as i32 - 1;
    let max_y = src_h as i32 - 1;
    let left_clamp = (-(ox as i64)).clamp(0, cw as i64) as usize;
    let right_start = (src_w as i64 - ox as i64).clamp(left_clamp as i64, cw as i64) as usize;
    let mid_len = right_start - left_clamp;
    let src_x0 = (ox as i64 + left_clamp as i64).clamp(0, max_x as i64) as usize;

    for (y, drow) in dst.chunks_exact_mut(cw).take(ch).enumerate() {
        let sy = (oy.saturating_add(y as i32)).clamp(0, max_y) as usize;
        let srow = &src[sy * src_w..(sy + 1) * src_w];
        if left_clamp > 0 {
            drow[..left_clamp].fill(srow[0]);
        }
        if mid_len > 0 {
            drow[left_clamp..right_start].copy_from_slice(&srow[src_x0..src_x0 + mid_len]);
        }
        if right_start < cw {
            drow[right_start..].fill(srow[src_w - 1]);
        }
    }
}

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

/// Downsamples only the visible `(canvas_w, canvas_h)` quarter-resolution crop
/// directly from `scene`, filling out-of-bounds margins with `bg`.
///
/// Produces bit-exact output to downsampling all of `scene` via
/// `finn_comp_core::blur::downsample_quarter` and then cropping with `bg`.
#[allow(clippy::too_many_arguments)]
fn downsample_quarter_crop(
    scene: &[u32],
    scene_w: usize,
    scene_h: usize,
    crop: &mut [u32],
    canvas_w: usize,
    canvas_h: usize,
    qx_base: i64,
    qy_base: i64,
    bg: u32,
) {
    let q_scene_w = (scene_w / BACKDROP_SCALE_DIV).max(1);
    let q_scene_h = (scene_h / BACKDROP_SCALE_DIV).max(1);

    let y_start = (-qy_base).clamp(0, canvas_h as i64) as usize;
    let y_end = (q_scene_h as i64 - qy_base).clamp(y_start as i64, canvas_h as i64) as usize;
    let x_start = (-qx_base).clamp(0, canvas_w as i64) as usize;
    let x_end = (q_scene_w as i64 - qx_base).clamp(x_start as i64, canvas_w as i64) as usize;

    if y_start > 0 {
        crop[..y_start * canvas_w].fill(bg);
    }
    if y_end < canvas_h {
        crop[y_end * canvas_w..canvas_h * canvas_w].fill(bg);
    }
    if x_start >= x_end {
        crop[y_start * canvas_w..y_end * canvas_w].fill(bg);
        return;
    }

    let valid_scene = scene_w > 0
        && scene_h > 0
        && scene_w
            .checked_mul(scene_h)
            .is_some_and(|n| scene.len() >= n);
    let full_blocks = valid_scene && scene_w >= BACKDROP_SCALE_DIV && scene_h >= BACKDROP_SCALE_DIV;
    let qx0 = (qx_base + x_start as i64) as usize;
    let in_w = x_end - x_start;
    const M: u32 = 0x00ff_00ff;

    for y in y_start..y_end {
        let row = &mut crop[y * canvas_w..(y + 1) * canvas_w];
        if x_start > 0 {
            row[..x_start].fill(bg);
        }
        if x_end < canvas_w {
            row[x_end..].fill(bg);
        }
        let mid = &mut row[x_start..x_end];
        if !valid_scene {
            mid.fill(0);
            continue;
        }
        let qy = (qy_base + y as i64) as usize;
        if full_blocks {
            let sy0 = qy * BACKDROP_SCALE_DIV;
            let sx0 = qx0 * BACKDROP_SCALE_DIV;
            let src_span = in_w * BACKDROP_SCALE_DIV;
            let r0 = &scene[sy0 * scene_w + sx0..sy0 * scene_w + sx0 + src_span];
            let r1 = &scene[(sy0 + 1) * scene_w + sx0..(sy0 + 1) * scene_w + sx0 + src_span];
            let r2 = &scene[(sy0 + 2) * scene_w + sx0..(sy0 + 2) * scene_w + sx0 + src_span];
            let r3 = &scene[(sy0 + 3) * scene_w + sx0..(sy0 + 3) * scene_w + sx0 + src_span];

            let mut d_chunks = mid.chunks_exact_mut(4);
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
        } else {
            let sy0 = (qy * BACKDROP_SCALE_DIV).min(scene_h - 1);
            for (i, out) in mid.iter_mut().enumerate() {
                let sx0 = ((qx0 + i) * BACKDROP_SCALE_DIV).min(scene_w - 1);
                *out = avg_clamped_block(scene, scene_w, scene_h, sy0, sx0);
            }
        }
    }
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
    let ag = (0x00ff_0000 | sg) * cov_fp + ((dst_px >> 8) & 0x00ff_00ff) * inv + 0x0080_0080;
    let rb = ((sr << 16) | sb) * cov_fp + (dst_px & 0x00ff_00ff) * inv + 0x0080_0080;
    (ag & 0xff00_ff00) | ((rb >> 8) & 0x00ff_00ff)
}

/// Precomputed per-channel tint tables for fast interior glass compositing.
///
/// For opaque glass (`cov_fp >= 256`), `r[c]` stores `0xff00_0000 | (sr << 16)`,
/// `g[c]` stores `sg << 8`, and `b[c]` stores `sb`.
/// For translucent glass (`cov_fp < 256`), `r[c]` stores `(sr * cov_fp + 128) << 16`,
/// `g[c]` stores `((255 * cov_fp + 128) << 16) | (sg * cov_fp + 128)`, and
/// `b[c]` stores `sb * cov_fp + 128`, ready for 2-multiply SWAR blending.
struct TintLut {
    r: [u32; 256],
    g: [u32; 256],
    b: [u32; 256],
}

impl TintLut {
    fn new(tr: u32, tg: u32, tb: u32, inv_ta: u32, cov_fp: u32) -> Self {
        let mut lut = Self {
            r: [0; 256],
            g: [0; 256],
            b: [0; 256],
        };
        if cov_fp >= 256 {
            for c in 0..256u32 {
                let d = div255_u32(c * inv_ta);
                let sr = (tr + d).min(255);
                let sg = (tg + d).min(255);
                let sb = (tb + d).min(255);
                let i = c as usize;
                lut.r[i] = 0xff00_0000 | (sr << 16);
                lut.g[i] = sg << 8;
                lut.b[i] = sb;
            }
        } else {
            let oa_hi = (255 * cov_fp + 128) << 16;
            for c in 0..256u32 {
                let d = div255_u32(c * inv_ta);
                let sr = (tr + d).min(255);
                let sg = (tg + d).min(255);
                let sb = (tb + d).min(255);
                let i = c as usize;
                lut.r[i] = (sr * cov_fp + 128) << 16;
                lut.g[i] = oa_hi | (sg * cov_fp + 128);
                lut.b[i] = sb * cov_fp + 128;
            }
        }
        lut
    }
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
    cov_fp: u32,
    blur_w: usize,
    lut: &TintLut,
) {
    let dst_w = blur_w * 4;
    let opaque = cov_fp >= 256;
    let inv = 256u32.saturating_sub(cov_fp);

    #[inline(always)]
    fn v_rgb(c0: u32, c1: u32, ity: u32, ty: u32) -> (i32, i32, i32) {
        (
            (((c0 >> 16) & 0xff) * ity + ((c1 >> 16) & 0xff) * ty) as i32,
            (((c0 >> 8) & 0xff) * ity + ((c1 >> 8) & 0xff) * ty) as i32,
            ((c0 & 0xff) * ity + (c1 & 0xff) * ty) as i32,
        )
    }

    #[inline(always)]
    fn shade_px(
        dst_px: u32,
        br: usize,
        bg: usize,
        bb: usize,
        opaque: bool,
        inv: u32,
        lut: &TintLut,
    ) -> u32 {
        if opaque {
            lut.r[br] | lut.g[bg] | lut.b[bb]
        } else {
            let ag = lut.g[bg] + ((dst_px >> 8) & 0x00ff_00ff) * inv;
            let rb = (lut.r[br] | lut.b[bb]) + (dst_px & 0x00ff_00ff) * inv;
            (ag & 0xff00_ff00) | ((rb >> 8) & 0x00ff_00ff)
        }
    }

    let mut x = x_start;
    if x < 2 && x < x_end {
        let (vr, vg, vb) = v_rgb(row0[0], row1[0], ity, ty);
        let br = ((vr + 128) >> 8) as usize;
        let bg = ((vg + 128) >> 8) as usize;
        let bb = ((vb + 128) >> 8) as usize;
        let lim = x_end.min(2);
        if opaque {
            drow[x..lim].fill(lut.r[br] | lut.g[bg] | lut.b[bb]);
            x = lim;
        } else {
            while x < lim {
                drow[x] = shade_px(drow[x], br, bg, bb, false, inv, lut);
                x += 1;
            }
        }
    }

    let main_end = x_end.min(dst_w - 2);
    const W0: [i32; 4] = [7, 5, 3, 1];
    const W1: [i32; 4] = [1, 3, 5, 7];
    while x < main_end && ((x - 2) & 3) != 0 {
        let k = (x - 2) / 4;
        let phase = (x - 2) % 4;
        let (v0r, v0g, v0b) = v_rgb(row0[k], row1[k], ity, ty);
        let (v1r, v1g, v1b) = v_rgb(row0[k + 1], row1[k + 1], ity, ty);
        let w0 = W0[phase];
        let w1 = W1[phase];
        let br = ((v0r * w0 + v1r * w1 + 1024) >> 11) as usize;
        let bg = ((v0g * w0 + v1g * w1 + 1024) >> 11) as usize;
        let bb = ((v0b * w0 + v1b * w1 + 1024) >> 11) as usize;
        drow[x] = shade_px(drow[x], br, bg, bb, opaque, inv, lut);
        x += 1;
    }

    if x + 4 <= main_end {
        let k0 = (x - 2) / 4;
        let k_end = (main_end - 2) / 4;
        let (mut r0, mut g0, mut b0) = v_rgb(row0[k0], row1[k0], ity, ty);
        let d_slice = &mut drow[4 * k0 + 2..4 * k_end + 2];
        let r0_tail = &row0[k0 + 1..=k_end];
        let r1_tail = &row1[k0 + 1..=k_end];

        if opaque {
            for (dout, (&c0, &c1)) in d_slice
                .chunks_exact_mut(4)
                .zip(r0_tail.iter().zip(r1_tail.iter()))
            {
                let (r1, g1, b1) = v_rgb(c0, c1, ity, ty);
                let dr = r1 - r0;
                let dg = g1 - g0;
                let db = b1 - b0;
                let dr2 = dr << 1;
                let dg2 = dg << 1;
                let db2 = db << 1;
                let mut tr_acc = (r0 << 3) + dr + 1024;
                let mut tg_acc = (g0 << 3) + dg + 1024;
                let mut tb_acc = (b0 << 3) + db + 1024;
                dout[0] = lut.r[(tr_acc >> 11) as usize]
                    | lut.g[(tg_acc >> 11) as usize]
                    | lut.b[(tb_acc >> 11) as usize];
                tr_acc += dr2;
                tg_acc += dg2;
                tb_acc += db2;
                dout[1] = lut.r[(tr_acc >> 11) as usize]
                    | lut.g[(tg_acc >> 11) as usize]
                    | lut.b[(tb_acc >> 11) as usize];
                tr_acc += dr2;
                tg_acc += dg2;
                tb_acc += db2;
                dout[2] = lut.r[(tr_acc >> 11) as usize]
                    | lut.g[(tg_acc >> 11) as usize]
                    | lut.b[(tb_acc >> 11) as usize];
                tr_acc += dr2;
                tg_acc += dg2;
                tb_acc += db2;
                dout[3] = lut.r[(tr_acc >> 11) as usize]
                    | lut.g[(tg_acc >> 11) as usize]
                    | lut.b[(tb_acc >> 11) as usize];
                r0 = r1;
                g0 = g1;
                b0 = b1;
            }
        } else {
            for (dout, (&c0, &c1)) in d_slice
                .chunks_exact_mut(4)
                .zip(r0_tail.iter().zip(r1_tail.iter()))
            {
                let (r1, g1, b1) = v_rgb(c0, c1, ity, ty);
                let dr = r1 - r0;
                let dg = g1 - g0;
                let db = b1 - b0;
                let dr2 = dr << 1;
                let dg2 = dg << 1;
                let db2 = db << 1;
                let mut tr_acc = (r0 << 3) + dr + 1024;
                let mut tg_acc = (g0 << 3) + dg + 1024;
                let mut tb_acc = (b0 << 3) + db + 1024;
                for px in dout.iter_mut() {
                    let d = *px;
                    let ag = lut.g[(tg_acc >> 11) as usize] + ((d >> 8) & 0x00ff_00ff) * inv;
                    let rb = (lut.r[(tr_acc >> 11) as usize] | lut.b[(tb_acc >> 11) as usize])
                        + (d & 0x00ff_00ff) * inv;
                    *px = (ag & 0xff00_ff00) | ((rb >> 8) & 0x00ff_00ff);
                    tr_acc += dr2;
                    tg_acc += dg2;
                    tb_acc += db2;
                }
                r0 = r1;
                g0 = g1;
                b0 = b1;
            }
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
        let br = ((v0r * w0 + v1r * w1 + 1024) >> 11) as usize;
        let bg = ((v0g * w0 + v1g * w1 + 1024) >> 11) as usize;
        let bb = ((v0b * w0 + v1b * w1 + 1024) >> 11) as usize;
        drow[x] = shade_px(drow[x], br, bg, bb, opaque, inv, lut);
        x += 1;
    }

    if x < x_end {
        let last = blur_w - 1;
        let (vr, vg, vb) = v_rgb(row0[last], row1[last], ity, ty);
        let br = ((vr + 128) >> 8) as usize;
        let bg = ((vg + 128) >> 8) as usize;
        let bb = ((vb + 128) >> 8) as usize;
        if opaque {
            drow[x..x_end].fill(lut.r[br] | lut.g[bg] | lut.b[bb]);
        } else {
            while x < x_end {
                drow[x] = shade_px(drow[x], br, bg, bb, false, inv, lut);
                x += 1;
            }
        }
    }
}

/// In-place strided variant of `finn_comp_core::blur::composite_rounded_glass`
/// operating directly on sub-rectangles of `dst` without intermediate copies.
#[allow(clippy::too_many_arguments)]
fn composite_rounded_glass_strided(
    dst_rows: &mut [u32],
    stride: usize,
    x_off: usize,
    sub_w: usize,
    sub_h: usize,
    blur: &[u32],
    blur_w: usize,
    blur_h: usize,
    radius: f32,
    tint_argb: u32,
    opacity: f32,
) {
    if sub_w == 0 || sub_h == 0 || blur_w == 0 || blur_h == 0 || opacity <= 0.0 {
        return;
    }
    let Some(blur_len) = blur_w.checked_mul(blur_h) else {
        return;
    };
    if blur.len() < blur_len {
        return;
    }
    let op = opacity.clamp(0.0, 1.0);
    let hx = sub_w as f32 * 0.5;
    let hy = sub_h as f32 * 0.5;
    let max_r = if hx < hy { hx } else { hy };
    let r = radius.clamp(0.0, max_r);
    if op.is_nan() || r.is_nan() {
        return;
    }
    let interior_cov_fp = (op * 256.0) as u32;
    if interior_cov_fp == 0 {
        return;
    }

    let ta = (tint_argb >> 24) & 0xff;
    let tr = (tint_argb >> 16) & 0xff;
    let tg = (tint_argb >> 8) & 0xff;
    let tb = tint_argb & 0xff;
    let inv_ta = 255 - ta;

    let sx_step = (blur_w as f32) / (sub_w as f32);
    let sy_step = (blur_h as f32) / (sub_h as f32);
    let max_bx = blur_w - 1;
    let max_by = blur_h - 1;
    let blur = &blur[..blur_len];

    let safe_geom = sub_w <= 65_536 && sub_h <= 65_536;
    let edge = (r + 1.0) as usize;
    let left_end = edge.min(sub_w);
    let right_start = sub_w.saturating_sub(edge).max(left_end);
    let lut = TintLut::new(tr, tg, tb, inv_ta, interior_cov_fp);

    if safe_geom && sub_w == blur_w * 4 && blur_w >= 2 {
        for (y, full_row) in dst_rows.chunks_exact_mut(stride).take(sub_h).enumerate() {
            let drow = &mut full_row[x_off..x_off + sub_w];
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
                    sub_w,
                    row0,
                    row1,
                    ity,
                    ty,
                    interior_cov_fp,
                    blur_w,
                    &lut,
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
                        interior_cov_fp,
                        blur_w,
                        &lut,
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

    const TILE: usize = 128;
    let mut x0_arr = [0u16; TILE];
    let mut x1_arr = [0u16; TILE];
    let mut tx_arr = [0u32; TILE];
    let mut itx_arr = [0u32; TILE];
    let opaque = interior_cov_fp >= 256;
    let inv = 256u32.saturating_sub(interior_cov_fp);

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
    while x_tile < sub_w {
        let tlen = (sub_w - x_tile).min(TILE);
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

        for (y, full_row) in dst_rows.chunks_exact_mut(stride).take(sub_h).enumerate() {
            let py = y as f32 + 0.5;
            let by = ((py * sy_step) - 0.5).clamp(0.0, max_by as f32);
            let y0 = by as usize;
            let y1 = (y0 + 1).min(max_by);
            let ty = ((by - y0 as f32) * 256.0) as u32;
            let ity = 256 - ty;
            let row0 = &blur[y0 * blur_w..(y0 + 1) * blur_w];
            let row1 = &blur[y1 * blur_w..(y1 + 1) * blur_w];
            let dslice = &mut full_row[x_off + x_tile..x_off + x_tile + tlen];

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
                        let br = ((g0r[i] * itx + g1r[i] * tx + 32_768) >> 16) as usize;
                        let bg = ((g0g[i] * itx + g1g[i] * tx + 32_768) >> 16) as usize;
                        let bb = ((g0b[i] * itx + g1b[i] * tx + 32_768) >> 16) as usize;
                        dslice[i] = lut.r[br] | lut.g[bg] | lut.b[bb];
                    }
                } else {
                    for i in 0..tlen {
                        let itx = itx_arr[i];
                        let tx = tx_arr[i];
                        let br = ((g0r[i] * itx + g1r[i] * tx + 32_768) >> 16) as usize;
                        let bg = ((g0g[i] * itx + g1g[i] * tx + 32_768) >> 16) as usize;
                        let bb = ((g0b[i] * itx + g1b[i] * tx + 32_768) >> 16) as usize;
                        let d = dslice[i];
                        let ag = lut.g[bg] + ((d >> 8) & 0x00ff_00ff) * inv;
                        let rb = (lut.r[br] | lut.b[bb]) + (d & 0x00ff_00ff) * inv;
                        dslice[i] = (ag & 0xff00_ff00) | ((rb >> 8) & 0x00ff_00ff);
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

#[cfg(test)]
mod tests {
    use super::*;
    use finn_comp_core::blur::{composite_rounded_glass, downsample_quarter};

    fn next_px(seed: &mut u64) -> u32 {
        let mut x = *seed;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *seed = x;
        (x >> 16) as u32
    }

    fn ref_sample_region(
        key: BackdropKey,
        scene: &[u32],
        scene_w: usize,
        scene_h: usize,
        wp_blurred: &[u32],
        wp_w: usize,
        wp_h: usize,
        wallpaper_only: bool,
    ) -> CachedBackdrop {
        let ox = key.x.div_euclid(BACKDROP_SCALE_DIV as i32);
        let oy = key.y.div_euclid(BACKDROP_SCALE_DIV as i32);
        let rx = key.x - ox * BACKDROP_SCALE_DIV as i32;
        let ry = key.y - oy * BACKDROP_SCALE_DIV as i32;
        let cw = (((key.w as i32 + rx + BACKDROP_SCALE_DIV as i32 - 1) / BACKDROP_SCALE_DIV as i32)
            .max(2)) as usize;
        let ch = (((key.h as i32 + ry + BACKDROP_SCALE_DIV as i32 - 1) / BACKDROP_SCALE_DIV as i32)
            .max(2)) as usize;

        let mut pixels = vec![0u32; cw * ch];
        if wallpaper_only && !wp_blurred.is_empty() {
            for y in 0..ch {
                let sy = (oy + y as i32).clamp(0, wp_h as i32 - 1) as usize;
                for x in 0..cw {
                    let sx = (ox + x as i32).clamp(0, wp_w as i32 - 1) as usize;
                    pixels[y * cw + x] = wp_blurred[sy * wp_w + sx];
                }
            }
        } else {
            let canvas_w = cw + 2 * BACKDROP_MARGIN_PX;
            let canvas_h = ch + 2 * BACKDROP_MARGIN_PX;
            let bg = if key.dark {
                pack_argb(255, 11, 14, 20)
            } else {
                pack_argb(255, 232, 238, 247)
            };
            let q_scene_w = (scene_w / BACKDROP_SCALE_DIV).max(1);
            let q_scene_h = (scene_h / BACKDROP_SCALE_DIV).max(1);
            let mut down = vec![0u32; q_scene_w * q_scene_h];
            downsample_quarter(scene, scene_w, scene_h, &mut down, q_scene_w, q_scene_h);
            let mut crop = vec![0u32; canvas_w * canvas_h];
            for y in 0..canvas_h {
                let qy = oy + y as i32 - BACKDROP_MARGIN_PX as i32;
                for x in 0..canvas_w {
                    let qx = ox + x as i32 - BACKDROP_MARGIN_PX as i32;
                    crop[y * canvas_w + x] = if qx >= 0
                        && qy >= 0
                        && (qx as usize) < q_scene_w
                        && (qy as usize) < q_scene_h
                    {
                        down[qy as usize * q_scene_w + qx as usize]
                    } else {
                        bg
                    };
                }
            }
            let mut scratch = vec![0u32; canvas_w * canvas_h];
            let mut ca = vec![0i32; canvas_w];
            let mut cr = vec![0i32; canvas_w];
            let mut cg = vec![0i32; canvas_w];
            let mut cb = vec![0i32; canvas_w];
            blur_frosted_quarter(
                &mut crop,
                &mut scratch,
                &mut ca,
                &mut cr,
                &mut cg,
                &mut cb,
                canvas_w,
                canvas_h,
            );
            for y in 0..ch {
                let src_row = (y + BACKDROP_MARGIN_PX) * canvas_w + BACKDROP_MARGIN_PX;
                pixels[y * cw..(y + 1) * cw].copy_from_slice(&crop[src_row..src_row + cw]);
            }
            boost_saturation_premul(&mut pixels, GLASS_SATURATION_FP);
        }

        if key.dim_alpha > 0 {
            let da = key.dim_alpha as i32;
            let inv = 255 - da;
            for px in &mut pixels {
                let r = ((9 * da + (((*px >> 16) & 0xff) as i32 * inv)) / 255) as u8;
                let g = ((11 * da + (((*px >> 8) & 0xff) as i32 * inv)) / 255) as u8;
                let b = ((16 * da + ((*px & 0xff) as i32 * inv)) / 255) as u8;
                *px = pack_argb(255, r, g, b);
            }
        }
        CachedBackdrop {
            width: cw,
            height: ch,
            pixels,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn ref_composite_glass_rect(
        dst: &mut [u32],
        dst_w: usize,
        dst_h: usize,
        rx: i32,
        ry: i32,
        rw: u32,
        rh: u32,
        radius: f32,
        tint_argb: u32,
        opacity: f32,
        blur: &CachedBackdrop,
    ) {
        if rw == 0 || rh == 0 || opacity <= 0.01 {
            return;
        }
        let x0 = rx.max(0) as usize;
        let y0 = ry.max(0) as usize;
        let x1 = (rx.saturating_add(rw as i32)).clamp(0, dst_w as i32) as usize;
        let y1 = (ry.saturating_add(rh as i32)).clamp(0, dst_h as i32) as usize;
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let sub_w = x1 - x0;
        let sub_h = y1 - y0;
        let mut sub = vec![0u32; sub_w * sub_h];
        for y in 0..sub_h {
            let src = (y0 + y) * dst_w + x0;
            sub[y * sub_w..(y + 1) * sub_w].copy_from_slice(&dst[src..src + sub_w]);
        }
        composite_rounded_glass(
            &mut sub,
            sub_w,
            sub_h,
            &blur.pixels,
            blur.width,
            blur.height,
            radius,
            tint_argb,
            opacity,
        );
        for y in 0..sub_h {
            let out = (y0 + y) * dst_w + x0;
            dst[out..out + sub_w].copy_from_slice(&sub[y * sub_w..(y + 1) * sub_w]);
        }
    }

    #[test]
    fn div255_is_exact_across_full_domain() {
        for x in 0..=65_534u32 {
            assert_eq!(div255_u32(x), x / 255, "mismatch at x={x}");
        }
    }

    #[test]
    fn fullscreen_glass_uses_a_lighter_blur_and_tracks_the_scene() {
        let mut cache = BlurCache::with_wallpaper(8, |w, h, _| {
            Some((0..w*h).map(|p| if p % w < w/2 { 0xff000000 } else { 0xffffffff }).collect())
        });
        for scale in [1, 2] {
            cache.ensure_output(320, 128, false, scale);
            let at = 40 - 4 * scale as usize;
            let panel = cache.wp_blurred[at] & 255;
            let full = cache.fullscreen_glass(&[], None).pixels[at] & 255;
            assert!(full < panel);
            let white = vec![0xffffffff; 320 * 128];
            assert_eq!(cache.fullscreen_glass(&white, Some(1)).pixels[at], 0xffffffff);
            assert_eq!(cache.fullscreen_glass(&[], None).pixels[at] & 255, full);
        }
    }

    #[test]
    fn scale_change_rebuilds_glass_even_at_the_same_output_size() {
        let mut cache = BlurCache::with_wallpaper(8, |w, h, _| {
            Some((0..w*h).map(|p| if p % w < w/2 { 0xff000000 } else { 0xffffffff }).collect())
        });
        cache.ensure_output(320, 128, false, 1);
        let one = cache.wp_blurred.clone();
        cache.ensure_output(320, 128, false, 2);
        // A sample 32 physical pixels from the edge should be close to
        // the 1x sample 16 physical pixels away.
        let level = |pixels: &[u32], x: usize| (pixels[x] & 255) as i32;
        assert!(level(&cache.wp_blurred, 32) > level(&one, 32) + 20);
        assert!((level(&cache.wp_blurred, 32) - level(&one, 36)).abs() < 12);
        cache.ensure_output(320, 128, false, 1);
        assert_eq!(cache.wp_blurred, one);
    }

    #[test]
    fn wallpaper_and_blur_follow_every_output_pixel_and_theme() {
        let mut cache = BlurCache::with_wallpaper(8, |w, h, dark| {
            let color = if dark { 0xff111111 } else { 0xffeeeeee };
            Some(vec![color; (w * h) as usize])
        });
        cache.ensure_default_wallpaper(1280, 832, false);
        assert_eq!(cache.desktop().len(), 1280 * 832);
        assert_eq!(cache.wallpaper_quarter().2[0], 0xffeeeeee);
        let ptr = cache.desktop().as_ptr();
        cache.ensure_default_wallpaper(1280, 832, false);
        assert_eq!(cache.desktop().as_ptr(), ptr);
        cache.ensure_default_wallpaper(1281, 832, false);
        assert_eq!(cache.desktop().len(), 1281 * 832);
        cache.ensure_default_wallpaper(1281, 832, true);
        assert_eq!(cache.wallpaper_quarter().2[0], 0xff111111);
        assert_eq!(cache.desktop()[0], 0xff111111);
    }

    #[test]
    fn static_scene_hits_blur_cache_without_recomputing() {
        let mut cache = BlurCache::new(32);
        cache.ensure_default_wallpaper(640, 480, true);
        let scene = vec![pack_argb(255, 20, 40, 80); 640 * 480];
        let key = BackdropKey {
            version: 1,
            exclude_id: 0,
            x: 100,
            y: 100,
            w: 240,
            h: 80,
            dark: true,
            dim_alpha: 0,
        };
        let first = cache
            .sample_region(key, &scene, 640, 480, false)
            .pixels
            .clone();
        let second = cache
            .sample_region(key, &scene, 640, 480, false)
            .pixels
            .clone();
        assert_eq!(first, second);
        assert_eq!(cache.cache_misses, 1);
        assert_eq!(cache.cache_hits, 1);

        // Version bump invalidates stale entries cleanly.
        let mut key2 = key;
        key2.version = 2;
        let _ = cache.sample_region(key2, &scene, 640, 480, false);
        assert_eq!(cache.cache_misses, 2);
    }

    #[test]
    fn default_wallpaper_is_bit_exact_and_reuses_buffers_across_toggles() {
        for &(out_w, out_h) in &[(64, 64), (320, 200), (640, 480), (1920, 1080)] {
            for &dark in &[true, false] {
                let mut cache = BlurCache::new(16);
                cache.ensure_default_wallpaper(out_w, out_h, dark);
                let (qw, qh, got) = cache.wallpaper_quarter();
                let mut exp = vec![0u32; qw * qh];
                for y in 0..qh {
                    let ty = y as f32 / (qh.saturating_sub(1).max(1) as f32);
                    for x in 0..qw {
                        let tx = x as f32 / (qw.saturating_sub(1).max(1) as f32);
                        let (r, g, b) = if dark {
                            (
                                (11.0 + tx * 24.0 + (1.0 - ty) * 18.0) as u8,
                                (18.0 + ty * 22.0 + tx * 14.0) as u8,
                                (34.0 + (1.0 - tx) * 48.0 + ty * 28.0) as u8,
                            )
                        } else {
                            (
                                (212.0 + tx * 26.0) as u8,
                                (224.0 + (1.0 - ty) * 20.0) as u8,
                                (242.0 + ty * 12.0) as u8,
                            )
                        };
                        exp[y * qw + x] = pack_argb(255, r, g, b);
                    }
                }
                assert_eq!(got, exp.as_slice());
                // Ensure wallpaper preblur does not inflate crop_buf or scratch_buf.
                assert_eq!(cache.crop_buf.len(), 0);
                assert_eq!(cache.scratch_buf.len(), 0);
            }
        }

        // Theme toggle reuses wp_blurred allocation without reallocating.
        let mut cache = BlurCache::new(16);
        cache.ensure_default_wallpaper(640, 480, true);
        let ptr_before = cache.wp_blurred.as_ptr();
        cache.ensure_default_wallpaper(640, 480, false);
        assert_eq!(cache.wp_blurred.as_ptr(), ptr_before);
    }

    #[test]
    fn sample_region_bit_exact_across_crops_clamping_and_edge_scenes() {
        let mut seed = 0x1357_9bdf_2468_ace1u64;
        let scene_dims = [(0, 0), (1, 1), (3, 5), (20, 12), (133, 97), (320, 200)];
        let mut cache = BlurCache::new(32);
        cache.ensure_default_wallpaper(320, 200, true);
        let wp_blurred = cache.wp_blurred.clone();
        let (wp_w, wp_h) = (cache.wp_width, cache.wp_height);

        let mut ver = 1u64;
        for &(sw, sh) in &scene_dims {
            let mut scene = vec![0u32; sw * sh];
            for px in &mut scene {
                *px = next_px(&mut seed);
            }
            let rects = [
                (0, 0, 64u32, 48u32),
                (-20, -12, 80, 60),
                (13, 19, 101, 55),
                (sw as i32 - 24, sh as i32 - 20, 72, 64),
                (sw as i32 + 64, sh as i32 + 64, 40, 40),
                (-200, -200, 32, 32),
                (0, 0, 1, 1),
            ];
            for &(x, y, w, h) in &rects {
                for &wallpaper_only in &[false, true] {
                    for &dark in &[true, false] {
                        for &dim_alpha in &[0u8, 64, 255] {
                            ver += 1;
                            let key = BackdropKey {
                                version: ver,
                                exclude_id: 0,
                                x,
                                y,
                                w,
                                h,
                                dark,
                                dim_alpha,
                            };
                            let got = cache
                                .sample_region(key, &scene, sw, sh, wallpaper_only)
                                .clone();
                            let exp = ref_sample_region(
                                key,
                                &scene,
                                sw,
                                sh,
                                &wp_blurred,
                                wp_w,
                                wp_h,
                                wallpaper_only,
                            );
                            assert_eq!(got.width, exp.width);
                            assert_eq!(got.height, exp.height);
                            assert_eq!(
                                got.pixels, exp.pixels,
                                "mismatch for scene=({sw},{sh}) rect=({x},{y},{w},{h}) wp={wallpaper_only} dark={dark} dim={dim_alpha}"
                            );
                        }
                    }
                }
            }
        }

        // Short scene slice must match reference (zero-filled interior + bg margin).
        ver += 1;
        let key = BackdropKey {
            version: ver,
            exclude_id: 0,
            x: 8,
            y: 8,
            w: 40,
            h: 40,
            dark: true,
            dim_alpha: 0,
        };
        let short_scene = [0xffff_ffffu32; 10];
        let got = cache
            .sample_region(key, &short_scene, 64, 64, false)
            .clone();
        let exp = ref_sample_region(key, &short_scene, 64, 64, &wp_blurred, wp_w, wp_h, false);
        assert_eq!(got.pixels, exp.pixels);
    }

    #[test]
    fn same_version_distinct_exclude_id_reads_updated_scene() {
        let mut cache = BlurCache::new(16);
        let scene_a = vec![pack_argb(255, 220, 20, 20); 128 * 128];
        let scene_b = vec![pack_argb(255, 20, 20, 220); 128 * 128];
        let key_a = BackdropKey {
            version: 7,
            exclude_id: 1,
            x: 16,
            y: 16,
            w: 64,
            h: 64,
            dark: true,
            dim_alpha: 0,
        };
        let key_b = BackdropKey {
            exclude_id: 2,
            ..key_a
        };
        let pa = cache
            .sample_region(key_a, &scene_a, 128, 128, false)
            .pixels
            .clone();
        let pb = cache
            .sample_region(key_b, &scene_b, 128, 128, false)
            .pixels
            .clone();
        assert_ne!(pa, pb);
        assert!(((pa[0] >> 16) & 0xff) > ((pa[0]) & 0xff));
        assert!(((pb[0]) & 0xff) > ((pb[0] >> 16) & 0xff));
    }

    #[test]
    fn composite_glass_rect_bit_exact_across_strided_full_and_clipped_rects() {
        let mut seed = 0xfeed_face_cafe_1234u64;
        let (dst_w, dst_h) = (160, 120);
        let mut bg = vec![0u32; dst_w * dst_h];
        for px in &mut bg {
            *px = next_px(&mut seed);
        }
        let make_blur = |bw: usize, bh: usize, s: &mut u64| -> CachedBackdrop {
            let mut pixels = vec![0u32; bw * bh];
            for px in &mut pixels {
                *px = next_px(s);
            }
            CachedBackdrop {
                width: bw,
                height: bh,
                pixels,
            }
        };

        let cases = [
            // (rx, ry, rw, rh, blur_w, blur_h)
            (0, 0, 160, 120, 40, 30),   // full screen, exact 4x
            (0, 12, 160, 28, 40, 7),    // full width top bar, exact 4x
            (24, 16, 64, 48, 16, 12),   // strided interior, exact 4x
            (25, 17, 65, 45, 17, 12),   // strided interior, non-4x
            (-12, 20, 48, 40, 12, 10),  // left-clipped strided
            (130, -8, 60, 44, 15, 11),  // top-right clipped strided
            (159, 119, 8, 8, 2, 2),     // 1x1 clipped corner
            (200, 200, 40, 40, 10, 10), // fully offscreen
            (10, 10, 0, 40, 2, 10),     // zero width
            (10, 10, 40, 40, 0, 0),     // empty blur
            (10, 10, 12, 12, 20, 16),   // blur larger than dst rect
        ];
        let params = [
            (0.0f32, pack_argb(135, 24, 26, 32), 1.0f32),
            (16.0, pack_argb(135, 24, 26, 32), 1.0),
            (16.0, pack_argb(150, 248, 250, 254), 0.85),
            (100.0, pack_argb(0, 255, 255, 255), 0.5),
            (-4.0, pack_argb(255, 10, 20, 30), 1.5),
            (8.0, pack_argb(64, 40, 48, 60), 0.01),
            (8.0, pack_argb(64, 40, 48, 60), 0.02),
            (f32::NAN, pack_argb(64, 40, 48, 60), 1.0),
            (8.0, pack_argb(64, 40, 48, 60), f32::NAN),
        ];

        for &(rx, ry, rw, rh, bw, bh) in &cases {
            let blur = make_blur(bw, bh, &mut seed);
            for &(radius, tint, opacity) in &params {
                let mut got = bg.clone();
                let mut exp = bg.clone();
                BlurCache::composite_glass_rect(
                    &mut got, dst_w, dst_h, rx, ry, rw, rh, radius, tint, opacity, &blur,
                );
                ref_composite_glass_rect(
                    &mut exp, dst_w, dst_h, rx, ry, rw, rh, radius, tint, opacity, &blur,
                );
                assert_eq!(
                    got, exp,
                    "mismatch for rect=({rx},{ry},{rw},{rh}) blur=({bw},{bh}) r={radius} op={opacity}"
                );
            }
        }
    }

    #[test]
    fn lru_eviction_preserves_hot_entries_and_respects_capacity() {
        let mut cache = BlurCache::new(8);
        let scene = vec![pack_argb(255, 30, 60, 90); 256 * 128];
        let make_key = |i: i32| BackdropKey {
            version: 1,
            exclude_id: 0,
            x: i * 8,
            y: 16,
            w: 32,
            h: 32,
            dark: true,
            dim_alpha: 0,
        };

        // Fill all 8 slots: keys 0..7.
        for i in 0..8 {
            let _ = cache.sample_region(make_key(i), &scene, 256, 128, false);
        }
        assert_eq!(cache.slots.len(), 8);
        assert_eq!(cache.index.len(), 8);

        // Refresh keys 1..7 so key 0 is the sole least-recently-used entry.
        for i in 1..8 {
            let _ = cache.sample_region(make_key(i), &scene, 256, 128, false);
        }
        let hits_before = cache.cache_hits;

        // Inserting key 8 must evict only key 0, leaving keys 1..7 hot.
        let _ = cache.sample_region(make_key(8), &scene, 256, 128, false);
        assert_eq!(cache.slots.len(), 8);
        assert_eq!(cache.index.len(), 8);
        assert!(!cache.index.contains_key(&make_key(0)));

        for i in 1..=8 {
            let _ = cache.sample_region(make_key(i), &scene, 256, 128, false);
        }
        assert_eq!(cache.cache_hits - hits_before, 8);
    }

    #[test]
    fn version_bump_recycles_matching_buffers_and_drops_stale_sizes() {
        let mut cache = BlurCache::new(16);
        let scene = vec![pack_argb(255, 40, 80, 120); 256 * 256];
        let key_small = BackdropKey {
            version: 1,
            exclude_id: 0,
            x: 16,
            y: 16,
            w: 64,
            h: 48,
            dark: true,
            dim_alpha: 0,
        };
        let ptr_v1 = cache
            .sample_region(key_small, &scene, 256, 256, false)
            .pixels
            .as_ptr();

        // Same rect on version 2 reuses the exact pooled buffer allocation.
        let key_small_v2 = BackdropKey {
            version: 2,
            ..key_small
        };
        let ptr_v2 = cache
            .sample_region(key_small_v2, &scene, 256, 256, false)
            .pixels
            .as_ptr();
        assert_eq!(ptr_v1, ptr_v2);
        assert!(cache.free_bufs.is_empty());

        // A larger rect on version 3 leaves the small buffer unused; version 4 drops it.
        let key_large_v3 = BackdropKey {
            version: 3,
            exclude_id: 0,
            x: 0,
            y: 0,
            w: 256,
            h: 256,
            dark: true,
            dim_alpha: 0,
        };
        let _ = cache.sample_region(key_large_v3, &scene, 256, 256, false);
        assert_eq!(cache.free_bufs.len(), 1);
        let key_tiny_v4 = BackdropKey {
            version: 4,
            exclude_id: 0,
            x: 0,
            y: 0,
            w: 16,
            h: 16,
            dark: true,
            dim_alpha: 0,
        };
        let _ = cache.sample_region(key_tiny_v4, &scene, 256, 256, false);
        // Only the v3 large buffer remains in free_bufs; the v2 small buffer was dropped.
        assert_eq!(cache.free_bufs.len(), 1);
        assert_eq!(cache.free_bufs[0].len(), 64 * 64);
    }
}
