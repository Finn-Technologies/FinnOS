//! Pure `#![no_std]` UEFI GOP framebuffer boot splash renderer.
//!
//! Renders the FinnOS boot screen (reference `1280x832`):
//! - Pure black `#000000` background
//! - Centered `50x50` four-quadrant white FinnOS brand mark:
//!   - top-left: rounded square (`22.73x22.73`, radius `6.82`)
//!   - top-right: circle (`22.73x22.73`)
//!   - bottom-left: four-point star (`22.73x22.73`)
//!   - bottom-right: diamond (`16.07x16.07`, radius `1.57`, rotated 45 deg)
//! - Centered `150x5` rounded pill progress bar at `y=541`:
//!   - track: `#6C6C6C66` composited over `#000000`
//!   - fill: `#FFFFFF`

pub const REF_WIDTH: u32 = 1280;
pub const REF_HEIGHT: u32 = 832;
pub const REF_MARK_SIZE: f32 = 50.0;
pub const REF_BAR_WIDTH: f32 = 150.0;
pub const REF_BAR_HEIGHT: f32 = 5.0;
pub const REF_BAR_Y: f32 = 541.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    /// UEFI GOP `PixelBlueGreenRedReserved8BitPerColor` (little-endian `0x00RRGGBB`).
    Bgrx32,
    /// UEFI GOP `PixelRedGreenBlueReserved8BitPerColor` (little-endian `0x00BBGGRR`).
    Rgbx32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FramebufferInfo {
    pub width: u32,
    pub height: u32,
    /// Number of `u32` pixels per scanline (`stride >= width`).
    pub stride: u32,
    pub format: PixelFormat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SplashLayout {
    pub mark_x: i32,
    pub mark_y: i32,
    pub mark_size: u32,
    pub bar_x: i32,
    pub bar_y: i32,
    pub bar_width: u32,
    pub bar_height: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SplashError {
    ZeroDimension,
    InvalidStride,
    BufferTooSmall,
}

#[inline]
fn pack_rgb(r: u8, g: u8, b: u8, format: PixelFormat) -> u32 {
    match format {
        PixelFormat::Bgrx32 => ((r as u32) << 16) | ((g as u32) << 8) | (b as u32),
        PixelFormat::Rgbx32 => ((b as u32) << 16) | ((g as u32) << 8) | (r as u32),
    }
}

#[inline]
fn blend_over_black(r: u8, g: u8, b: u8, a: u8) -> (u8, u8, u8) {
    let alpha = a as u16;
    let rr = ((r as u16 * alpha) + 127) / 255;
    let gg = ((g as u16 * alpha) + 127) / 255;
    let bb = ((b as u16 * alpha) + 127) / 255;
    (rr as u8, gg as u8, bb as u8)
}

#[inline]
fn blend_pixel(dst: u32, r: u8, g: u8, b: u8, a: u8, format: PixelFormat) -> u32 {
    if a == 0 {
        return dst;
    }
    if a == 255 {
        return pack_rgb(r, g, b, format);
    }
    let (dr, dg, db) = match format {
        PixelFormat::Bgrx32 => (((dst >> 16) & 0xff) as u8, ((dst >> 8) & 0xff) as u8, (dst & 0xff) as u8),
        PixelFormat::Rgbx32 => ((dst & 0xff) as u8, ((dst >> 8) & 0xff) as u8, ((dst >> 16) & 0xff) as u8),
    };
    let sa = a as u16;
    let inv = 255 - sa;
    let rr = ((r as u16 * sa + dr as u16 * inv + 127) / 255) as u8;
    let gg = ((g as u16 * sa + dg as u16 * inv + 127) / 255) as u8;
    let bb = ((b as u16 * sa + db as u16 * inv + 127) / 255) as u8;
    pack_rgb(rr, gg, bb, format)
}

#[inline]
fn round_f32(v: f32) -> i32 {
    if v >= 0.0 {
        (v + 0.5) as i32
    } else {
        (v - 0.5) as i32
    }
}

#[inline]
fn clamp_f32(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

#[inline]
fn abs_f32(v: f32) -> f32 {
    if v < 0.0 {
        -v
    } else {
        v
    }
}

/// Fast `#![no_std]` square root using 4 Newton-Raphson iterations seeded via
/// bit-level exponent halving. Accurate well beyond sub-pixel AA needs.
#[inline]
fn sqrt_f32(x: f32) -> f32 {
    if x <= 0.0 {
        return 0.0;
    }
    let mut y = f32::from_bits(0x1fbd_1df5 + (x.to_bits() >> 1));
    y = 0.5 * (y + x / y);
    y = 0.5 * (y + x / y);
    y = 0.5 * (y + x / y);
    0.5 * (y + x / y)
}

/// Compute proportional boot splash geometry for any framebuffer resolution.
pub fn compute_layout(width: u32, height: u32) -> SplashLayout {
    let sx = width as f32 / REF_WIDTH as f32;
    let sy = height as f32 / REF_HEIGHT as f32;
    let scale = if sx < sy { sx } else { sy };

    let mark_size = (round_f32(REF_MARK_SIZE * scale).max(8) as u32).min(width).min(height);
    let mark_x = ((width as i32) - (mark_size as i32)) / 2;
    let mark_y = ((height as i32) - (mark_size as i32)) / 2;

    let bar_width = (round_f32(REF_BAR_WIDTH * scale).max(24) as u32).min(width);
    let bar_height = (round_f32(REF_BAR_HEIGHT * scale).max(2) as u32).min(height);
    let bar_x = ((width as i32) - (bar_width as i32)) / 2;
    let desired_bar_y = round_f32(REF_BAR_Y * sy) - (bar_height as i32) / 2;
    let max_bar_y = (height.saturating_sub(bar_height)) as i32;
    let bar_y = desired_bar_y.clamp(0, max_bar_y);

    SplashLayout {
        mark_x,
        mark_y,
        mark_size,
        bar_x,
        bar_y,
        bar_width,
        bar_height,
    }
}

/// Signed distance to an axis-aligned rounded rectangle centered at origin.
#[inline]
fn sdf_rounded_rect(px: f32, py: f32, half_w: f32, half_h: f32, radius: f32) -> f32 {
    let r = clamp_f32(radius, 0.0, if half_w < half_h { half_w } else { half_h });
    let qx = abs_f32(px) - (half_w - r);
    let qy = abs_f32(py) - (half_h - r);
    let ox = if qx > 0.0 { qx } else { 0.0 };
    let oy = if qy > 0.0 { qy } else { 0.0 };
    let outside = sqrt_f32(ox * ox + oy * oy);
    let inside = if qx > qy { qx } else { qy };
    outside + (if inside < 0.0 { inside } else { 0.0 }) - r
}

/// Signed distance to a circle centered at origin.
#[inline]
fn sdf_circle(px: f32, py: f32, radius: f32) -> f32 {
    sqrt_f32(px * px + py * py) - radius
}

/// Signed distance to a 4-point concave sparkle star matching the bottom-left
/// glyph of the FinnOS mark (unit half-extent `half`, inner pinch `k`).
#[inline]
fn sdf_four_point_star(px: f32, py: f32, half: f32) -> f32 {
    // Use the exact astroid-like envelope |x|^0.55 + |y|^0.55 <= half^0.55 via
    // smooth quadratic approximation of concave circular arcs centered in each
    // outer quadrant so it stays pure #![no_std] with zero transcendental calls.
    let ax = abs_f32(px);
    let ay = abs_f32(py);
    // Four circular cutouts centered at (±half, ±half) of radius ~0.78*half
    // yield sharp cardinal points and gracefully pinched diagonals matching boot.png.
    let hole_r = half * 0.78;
    let dx = ax - half;
    let dy = ay - half;
    let d_hole = sqrt_f32(dx * dx + dy * dy) - hole_r;
    // Also constrain to diamond/square outer bounds so tips terminate cleanly.
    let d_box = (if ax > ay { ax } else { ay }) - half;
    if d_box > -d_hole {
        d_box
    } else {
        -d_hole
    }
}

/// Convert signed distance (in pixels) to 0..=255 anti-aliased coverage.
#[inline]
fn coverage_from_sdf(dist: f32) -> u8 {
    let cov = clamp_f32(0.5 - dist, 0.0, 1.0);
    round_f32(cov * 255.0).clamp(0, 255) as u8
}

/// Render the FinnOS boot splash into `fb`.
///
/// `progress` is clamped to `0.0..=1.0`. Returns `SplashError` on invalid
/// geometry or undersized framebuffer slice instead of panicking.
pub fn render_boot_splash(
    fb: &mut [u32],
    info: FramebufferInfo,
    progress: f32,
) -> Result<SplashLayout, SplashError> {
    if info.width == 0 || info.height == 0 {
        return Err(SplashError::ZeroDimension);
    }
    if info.stride < info.width {
        return Err(SplashError::InvalidStride);
    }
    let required = (info.stride as usize)
        .checked_mul(info.height as usize)
        .ok_or(SplashError::BufferTooSmall)?;
    if fb.len() < required {
        return Err(SplashError::BufferTooSmall);
    }

    let bg = pack_rgb(0, 0, 0, info.format);
    for y in 0..info.height as usize {
        let row_start = y * info.stride as usize;
        fb[row_start..row_start + info.width as usize].fill(bg);
    }

    let layout = compute_layout(info.width, info.height);
    render_mark(fb, info, &layout);
    render_progress_bar(fb, info, &layout, progress);
    Ok(layout)
}

/// Render only the centered FinnOS four-quadrant brand mark.
fn render_mark(fb: &mut [u32], info: FramebufferInfo, layout: &SplashLayout) {
    let size = layout.mark_size as f32;
    let unit = size / REF_MARK_SIZE; // scale factor relative to 50px reference mark
    let tile = 22.73 * unit;
    let half_tile = tile * 0.5;
    let gap = size - 2.0 * tile;
    let left_cx = half_tile;
    let right_cx = tile + gap + half_tile;
    let top_cy = half_tile;
    let bot_cy = tile + gap + half_tile;
    let rect_r = 6.82 * unit;
    let diam_half = (16.07 * unit) * 0.5;
    let diam_r = 1.57 * unit;
    let inv_sqrt2 = core::f32::consts::FRAC_1_SQRT_2;

    let x0 = layout.mark_x.max(0) as u32;
    let y0 = layout.mark_y.max(0) as u32;
    let x1 = (layout.mark_x + layout.mark_size as i32)
        .clamp(0, info.width as i32) as u32;
    let y1 = (layout.mark_y + layout.mark_size as i32)
        .clamp(0, info.height as i32) as u32;

    for y in y0..y1 {
        let ly = (y as i32 - layout.mark_y) as f32 + 0.5;
        let row_start = y as usize * info.stride as usize;
        for x in x0..x1 {
            let lx = (x as i32 - layout.mark_x) as f32 + 0.5;

            let d_tl = sdf_rounded_rect(lx - left_cx, ly - top_cy, half_tile, half_tile, rect_r);
            let d_tr = sdf_circle(lx - right_cx, ly - top_cy, half_tile);
            let d_bl = sdf_four_point_star(lx - left_cx, ly - bot_cy, half_tile);

            let dx = lx - right_cx;
            let dy = ly - bot_cy;
            let rx = (dx + dy) * inv_sqrt2;
            let ry = (dy - dx) * inv_sqrt2;
            let d_br = sdf_rounded_rect(rx, ry, diam_half, diam_half, diam_r);

            let mut d = d_tl;
            if d_tr < d {
                d = d_tr;
            }
            if d_bl < d {
                d = d_bl;
            }
            if d_br < d {
                d = d_br;
            }

            let cov = coverage_from_sdf(d);
            if cov > 0 {
                let idx = row_start + x as usize;
                fb[idx] = blend_pixel(fb[idx], 255, 255, 255, cov, info.format);
            }
        }
    }
}

/// Render only the centered rounded pill progress bar (safe for incremental updates).
pub fn render_progress_bar(
    fb: &mut [u32],
    info: FramebufferInfo,
    layout: &SplashLayout,
    progress: f32,
) {
    if layout.bar_width == 0 || layout.bar_height == 0 {
        return;
    }
    let p = if progress.is_nan() {
        0.0
    } else {
        clamp_f32(progress, 0.0, 1.0)
    };

    let w = layout.bar_width as f32;
    let h = layout.bar_height as f32;
    let half_h = h * 0.5;
    let half_w = w * 0.5;
    let (track_r, track_g, track_b) = blend_over_black(0x6c, 0x6c, 0x6c, 0x66);
    let bg = pack_rgb(0, 0, 0, info.format);

    let fill_w = if p > 0.0 {
        let raw = w * p;
        // Keep the fill as a clean pill once non-zero, matching the 15px capsule at 10%.
        if raw < h { h.min(w) } else { raw }
    } else {
        0.0
    };
    let fill_half_w = fill_w * 0.5;

    let x0 = layout.bar_x.max(0) as u32;
    let y0 = layout.bar_y.max(0) as u32;
    let x1 = (layout.bar_x + layout.bar_width as i32)
        .clamp(0, info.width as i32) as u32;
    let y1 = (layout.bar_y + layout.bar_height as i32)
        .clamp(0, info.height as i32) as u32;

    for y in y0..y1 {
        let ly = (y as i32 - layout.bar_y) as f32 + 0.5;
        let cy = ly - half_h;
        let row_start = y as usize * info.stride as usize;
        for x in x0..x1 {
            let lx = (x as i32 - layout.bar_x) as f32 + 0.5;
            let cx = lx - half_w;

            let mut pixel = bg;
            let d_track = sdf_rounded_rect(cx, cy, half_w, half_h, half_h);
            let track_cov = coverage_from_sdf(d_track);
            if track_cov > 0 {
                pixel = blend_pixel(pixel, track_r, track_g, track_b, track_cov, info.format);
            }

            if fill_w > 0.0 {
                let fill_cx = lx - fill_half_w;
                let d_fill = sdf_rounded_rect(fill_cx, cy, fill_half_w, half_h, half_h);
                let fill_cov = coverage_from_sdf(d_fill);
                if fill_cov > 0 {
                    pixel = blend_pixel(pixel, 255, 255, 255, fill_cov, info.format);
                }
            }

            fb[row_start + x as usize] = pixel;
        }
    }
}
