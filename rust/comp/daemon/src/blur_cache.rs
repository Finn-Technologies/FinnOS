//! Owned, dirty-rect / version-cached wrapper around `finn_comp_core::blur`.
//!
//! Static scenes hit the cache directly with zero per-frame allocations and
//! zero re-blurring work.

use finn_comp_core::blur::{
    blur_frosted_quarter, boost_saturation_premul, composite_rounded_glass, downsample_quarter,
    pack_argb, BACKDROP_MARGIN_PX, BACKDROP_SCALE_DIV, GLASS_SATURATION_FP,
};
use std::collections::HashMap;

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

/// Reusable scratch buffers + backdrop blur cache.
pub struct BlurCache {
    wp_width: usize,
    wp_height: usize,
    wp_quarter: Vec<u32>,
    wp_blurred: Vec<u32>,
    wp_dark: bool,
    wp_version: u64,

    cache_version: u64,
    entries: HashMap<BackdropKey, CachedBackdrop>,
    max_entries: usize,

    crop_buf: Vec<u32>,
    scratch_buf: Vec<u32>,
    col_a: Vec<i32>,
    col_r: Vec<i32>,
    col_g: Vec<i32>,
    col_b: Vec<i32>,

    pub cache_hits: u64,
    pub cache_misses: u64,
}

impl BlurCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            wp_width: 0,
            wp_height: 0,
            wp_quarter: Vec::new(),
            wp_blurred: Vec::new(),
            wp_dark: true,
            wp_version: 0,
            cache_version: 0,
            entries: HashMap::new(),
            max_entries: max_entries.max(8),
            crop_buf: Vec::new(),
            scratch_buf: Vec::new(),
            col_a: Vec::new(),
            col_r: Vec::new(),
            col_g: Vec::new(),
            col_b: Vec::new(),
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
        if self.col_a.len() < w {
            self.col_a.resize(w, 0);
            self.col_r.resize(w, 0);
            self.col_g.resize(w, 0);
            self.col_b.resize(w, 0);
        }
    }

    /// Generates and pre-blurs the default gradient wallpaper once per theme/size change.
    pub fn ensure_default_wallpaper(&mut self, out_w: u32, out_h: u32, dark: bool) {
        let qw = (out_w as usize / BACKDROP_SCALE_DIV).max(16);
        let qh = (out_h as usize / BACKDROP_SCALE_DIV).max(16);
        if self.wp_width == qw && self.wp_height == qh && self.wp_dark == dark && !self.wp_quarter.is_empty() {
            return;
        }
        self.wp_width = qw;
        self.wp_height = qh;
        self.wp_dark = dark;
        self.wp_version = self.wp_version.wrapping_add(1);
        self.wp_quarter.resize(qw * qh, 0);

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
                self.wp_quarter[y * qw + x] = pack_argb(255, r, g, b);
            }
        }
        self.wp_blurred = self.wp_quarter.clone();
        self.ensure_scratch(qw, qh);
        blur_frosted_quarter(
            &mut self.wp_blurred,
            &mut self.scratch_buf,
            &mut self.col_a,
            &mut self.col_r,
            &mut self.col_g,
            &mut self.col_b,
            qw,
            qh,
        );
        boost_saturation_premul(&mut self.wp_blurred, GLASS_SATURATION_FP);
        self.entries.clear();
    }

    pub fn wallpaper_quarter(&self) -> (usize, usize, &[u32]) {
        (self.wp_width, self.wp_height, &self.wp_quarter)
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
            self.entries.clear();
            self.cache_version = key.version;
        }
        if self.entries.contains_key(&key) {
            self.cache_hits += 1;
            return self.entries.get(&key).expect("checked contains_key");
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

        let mut pixels = vec![0u32; cw * ch];
        if wallpaper_only && !self.wp_blurred.is_empty() {
            for y in 0..ch {
                let sy = (oy + y as i32).clamp(0, self.wp_height as i32 - 1) as usize;
                for x in 0..cw {
                    let sx = (ox + x as i32).clamp(0, self.wp_width as i32 - 1) as usize;
                    pixels[y * cw + x] = self.wp_blurred[sy * self.wp_width + sx];
                }
            }
        } else {
            let canvas_w = cw + 2 * BACKDROP_MARGIN_PX;
            let canvas_h = ch + 2 * BACKDROP_MARGIN_PX;
            self.ensure_scratch(canvas_w, canvas_h);
            let bg = if key.dark {
                pack_argb(255, 11, 14, 20)
            } else {
                pack_argb(255, 232, 238, 247)
            };

            let q_scene_w = (scene_w / BACKDROP_SCALE_DIV).max(1);
            let q_scene_h = (scene_h / BACKDROP_SCALE_DIV).max(1);
            let mut down = vec![0u32; q_scene_w * q_scene_h];
            downsample_quarter(scene, scene_w, scene_h, &mut down, q_scene_w, q_scene_h);

            for y in 0..canvas_h {
                let qy = oy + y as i32 - BACKDROP_MARGIN_PX as i32;
                for x in 0..canvas_w {
                    let qx = ox + x as i32 - BACKDROP_MARGIN_PX as i32;
                    let c = if qx >= 0
                        && qy >= 0
                        && (qx as usize) < q_scene_w
                        && (qy as usize) < q_scene_h
                    {
                        down[qy as usize * q_scene_w + qx as usize]
                    } else {
                        bg
                    };
                    self.crop_buf[y * canvas_w + x] = c;
                }
            }
            blur_frosted_quarter(
                &mut self.crop_buf[..canvas_w * canvas_h],
                &mut self.scratch_buf[..canvas_w * canvas_h],
                &mut self.col_a[..canvas_w],
                &mut self.col_r[..canvas_w],
                &mut self.col_g[..canvas_w],
                &mut self.col_b[..canvas_w],
                canvas_w,
                canvas_h,
            );
            for y in 0..ch {
                let src_row = (y + BACKDROP_MARGIN_PX) * canvas_w + BACKDROP_MARGIN_PX;
                pixels[y * cw..(y + 1) * cw].copy_from_slice(&self.crop_buf[src_row..src_row + cw]);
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

        if self.entries.len() >= self.max_entries {
            self.entries.clear();
        }
        self.entries.insert(
            key,
            CachedBackdrop {
                width: cw,
                height: ch,
                pixels,
            },
        );
        self.entries.get(&key).expect("just inserted")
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let first = cache.sample_region(key, &scene, 640, 480, false).pixels.clone();
        let second = cache.sample_region(key, &scene, 640, 480, false).pixels.clone();
        assert_eq!(first, second);
        assert_eq!(cache.cache_misses, 1);
        assert_eq!(cache.cache_hits, 1);

        // Version bump invalidates stale entries cleanly.
        let mut key2 = key;
        key2.version = 2;
        let _ = cache.sample_region(key2, &scene, 640, 480, false);
        assert_eq!(cache.cache_misses, 2);
    }
}
