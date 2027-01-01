//! Pure-Rust, zero-subprocess media engine for SVG and raster image decoding.
//!
//! All SVGs are rasterized in-process with `resvg`/`usvg`/`tiny-skia` and all
//! PNG/JPEG/WebP/GIF images are decoded in-process with `image`. Neither path
//! invokes `gdk-pixbuf` loaders, `glycin-svg`, `glycin-image-rs`, or `bwrap`.
//!
//! Note: `resvg` is compiled without `text`/`system-fonts` to avoid fontconfig
//! overhead and extra dependencies; icon/UI SVGs ship vector paths rather than
//! `<text>` nodes.

use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    fs,
    path::{Path, PathBuf},
};

const MAX_DIMENSION: u32 = 4096;
const MAX_CACHE_ENTRIES: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum CacheKey {
    Path {
        path: PathBuf,
        w: u32,
        h: u32,
        scale: i32,
    },
    Id {
        id: String,
        w: u32,
        h: u32,
        scale: i32,
    },
    TintedId {
        id: String,
        w: u32,
        h: u32,
        scale: i32,
        rgba: (u8, u8, u8, u8),
    },
}

#[derive(Default)]
struct PixbufCache {
    map: HashMap<CacheKey, Pixbuf>,
    order: VecDeque<CacheKey>,
}

impl PixbufCache {
    fn get(&self, key: &CacheKey) -> Option<Pixbuf> {
        self.map.get(key).cloned()
    }

    fn insert(&mut self, key: CacheKey, value: Pixbuf) {
        if self.map.contains_key(&key) {
            self.map.insert(key, value);
            return;
        }
        if self.order.len() >= MAX_CACHE_ENTRIES {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            }
        }
        self.order.push_back(key.clone());
        self.map.insert(key, value);
    }

    fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

thread_local! {
    static CACHE: RefCell<PixbufCache> = RefCell::new(PixbufCache::default());
}

/// Clears the thread-local raster cache.
pub fn clear_cache() {
    CACHE.with(|c| c.borrow_mut().clear());
}

/// Converts premultiplied RGBA pixels (from `tiny-skia`) to straight RGBA for `GdkPixbuf`.
pub(crate) fn unpremultiply_rgba(data: &mut [u8]) {
    for px in data.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a < 255 {
            let a_u32 = u32::from(a);
            px[0] = ((u32::from(px[0]) * 255 + a_u32 / 2) / a_u32).min(255) as u8;
            px[1] = ((u32::from(px[1]) * 255 + a_u32 / 2) / a_u32).min(255) as u8;
            px[2] = ((u32::from(px[2]) * 255 + a_u32 / 2) / a_u32).min(255) as u8;
        }
    }
}

/// Wraps straight tightly-packed RGBA8 bytes into a `GdkPixbuf`.
pub fn rgba_to_pixbuf(rgba: Vec<u8>, width: u32, height: u32) -> Option<Pixbuf> {
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return None;
    }
    let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    if rgba.len() != expected {
        return None;
    }
    let rowstride = i32::try_from(width.checked_mul(4)?).ok()?;
    let w = i32::try_from(width).ok()?;
    let h = i32::try_from(height).ok()?;
    let bytes = gtk::glib::Bytes::from_owned(rgba);
    Some(Pixbuf::from_bytes(&bytes, Colorspace::Rgb, true, 8, w, h, rowstride))
}

fn render_svg_rgba(bytes: &[u8], w: u32, h: u32, preserve_aspect: bool) -> Option<(u32, u32, Vec<u8>)> {
    if w == 0 || h == 0 || w > MAX_DIMENSION || h > MAX_DIMENSION {
        return None;
    }
    let opts = usvg::Options::default();
    let resolvers = usvg::Resolvers::default();
    let tree = usvg::Tree::from_data(bytes, &opts, &resolvers).ok()?;
    let size = tree.size();
    let src_w = size.width().max(1.0);
    let src_h = size.height().max(1.0);

    let (sx, sy, ox, oy) = if preserve_aspect {
        let s = (w as f32 / src_w).min(h as f32 / src_h);
        let rw = src_w * s;
        let rh = src_h * s;
        (s, s, (w as f32 - rw) * 0.5, (h as f32 - rh) * 0.5)
    } else {
        (w as f32 / src_w, h as f32 / src_h, 0.0, 0.0)
    };

    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    let ts = tiny_skia::Transform::from_scale(sx, sy).post_translate(ox, oy);
    resvg::render(&tree, ts, &mut pixmap.as_mut());
    let mut rgba = pixmap.take();
    unpremultiply_rgba(&mut rgba);
    Some((w, h, rgba))
}

/// Rasterizes raw SVG/SVGZ bytes centered into a `w x h` transparent `Pixbuf`.
pub fn render_svg_bytes(bytes: &[u8], w: u32, h: u32) -> Option<Pixbuf> {
    let (rw, rh, rgba) = render_svg_rgba(bytes, w, h, true)?;
    rgba_to_pixbuf(rgba, rw, rh)
}

/// Rasterizes SVG/SVGZ bytes scaled cleanly by `scale` and caches by `(id, w, h, scale)`.
pub fn render_svg_bytes_cached(id: &str, bytes: &[u8], w: u32, h: u32, scale: i32) -> Option<Pixbuf> {
    let s = scale.max(1);
    let key = CacheKey::Id {
        id: id.to_owned(),
        w,
        h,
        scale: s,
    };
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key)) {
        return Some(hit);
    }
    let pw = w.checked_mul(s as u32)?;
    let ph = h.checked_mul(s as u32)?;
    let pixbuf = render_svg_bytes(bytes, pw, ph)?;
    CACHE.with(|c| c.borrow_mut().insert(key, pixbuf.clone()));
    Some(pixbuf)
}

/// Rasterizes monochrome SVG/SVGZ bytes tinted to `rgba` (replacing RGB, multiplying alpha).
pub fn render_svg_bytes_tinted(bytes: &[u8], w: u32, h: u32, rgba: (u8, u8, u8, u8)) -> Option<Pixbuf> {
    let (rw, rh, mut buf) = render_svg_rgba(bytes, w, h, true)?;
    apply_tint(&mut buf, rgba);
    rgba_to_pixbuf(buf, rw, rh)
}

/// Cached variant of [`render_svg_bytes_tinted`] keyed by `(id, w, h, scale, rgba)`.
pub fn render_svg_bytes_tinted_cached(
    id: &str,
    bytes: &[u8],
    w: u32,
    h: u32,
    scale: i32,
    rgba: (u8, u8, u8, u8),
) -> Option<Pixbuf> {
    let s = scale.max(1);
    let key = CacheKey::TintedId {
        id: id.to_owned(),
        w,
        h,
        scale: s,
        rgba,
    };
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key)) {
        return Some(hit);
    }
    let pw = w.checked_mul(s as u32)?;
    let ph = h.checked_mul(s as u32)?;
    let pixbuf = render_svg_bytes_tinted(bytes, pw, ph, rgba)?;
    CACHE.with(|c| c.borrow_mut().insert(key, pixbuf.clone()));
    Some(pixbuf)
}

fn apply_tint(buf: &mut [u8], (tr, tg, tb, ta): (u8, u8, u8, u8)) {
    let alpha_scale = u32::from(ta);
    for px in buf.chunks_exact_mut(4) {
        let a = px[3];
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else {
            px[0] = tr;
            px[1] = tg;
            px[2] = tb;
            px[3] = ((u32::from(a) * alpha_scale + 127) / 255) as u8;
        }
    }
}

/// Rasterizes an SVG/SVGZ file centered into `w x h`, cached in thread-local storage.
pub fn render_svg_file(path: &Path, w: u32, h: u32) -> Option<Pixbuf> {
    render_svg_file_scaled(path, w, h, 1)
}

/// Rasterizes an SVG/SVGZ file at logical size `w x h` multiplied by HiDPI `scale`.
pub fn render_svg_file_scaled(path: &Path, w: u32, h: u32, scale: i32) -> Option<Pixbuf> {
    let s = scale.max(1);
    let key = CacheKey::Path {
        path: path.to_path_buf(),
        w,
        h,
        scale: s,
    };
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&key)) {
        return Some(hit);
    }
    let bytes = fs::read(path).ok()?;
    let pw = w.checked_mul(s as u32)?;
    let ph = h.checked_mul(s as u32)?;
    let pixbuf = render_svg_bytes(&bytes, pw, ph)?;
    CACHE.with(|c| c.borrow_mut().insert(key, pixbuf.clone()));
    Some(pixbuf)
}

fn looks_like_svg(bytes: &[u8]) -> bool {
    if bytes.starts_with(&[0x1f, 0x8b]) {
        return true;
    }
    let prefix = std::str::from_utf8(&bytes[..bytes.len().min(512)]).unwrap_or("");
    let trimmed = prefix.trim_start_matches('\u{feff}').trim_start();
    trimmed.starts_with("<svg") || trimmed.starts_with("<?xml") || trimmed.starts_with("<!--")
}

/// Decodes raw SVG/SVGZ or raster (PNG, JPEG, WebP, GIF) bytes into a `Pixbuf`.
pub fn load_image_bytes(bytes: &[u8]) -> Result<Pixbuf, String> {
    if bytes.is_empty() {
        return Err("Image data is empty".into());
    }
    if looks_like_svg(bytes) {
        let opts = usvg::Options::default();
        let resolvers = usvg::Resolvers::default();
        if let Ok(tree) = usvg::Tree::from_data(bytes, &opts, &resolvers) {
            let size = tree.size();
            let w = size.width().round().clamp(1.0, MAX_DIMENSION as f32) as u32;
            let h = size.height().round().clamp(1.0, MAX_DIMENSION as f32) as u32;
            return render_svg_bytes(bytes, w, h)
                .ok_or_else(|| "Failed to rasterize SVG image".into());
        }
    }
    let img = image::load_from_memory(bytes).map_err(|e| format!("Image decode failed: {e}"))?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    rgba_to_pixbuf(rgba.into_raw(), w, h)
        .ok_or_else(|| format!("Image dimensions {w}x{h} exceed supported bounds"))
}

/// Loads an SVG/SVGZ or raster (PNG, JPEG, WebP, GIF) file from disk with zero subprocesses.
pub fn load_image_file(path: &Path) -> Result<Pixbuf, String> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase);
    if matches!(ext.as_deref(), Some("svg" | "svgz")) {
        let opts = usvg::Options::default();
        let resolvers = usvg::Resolvers::default();
        let tree = usvg::Tree::from_data(&bytes, &opts, &resolvers)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let size = tree.size();
        let w = size.width().round().clamp(1.0, MAX_DIMENSION as f32) as u32;
        let h = size.height().round().clamp(1.0, MAX_DIMENSION as f32) as u32;
        return render_svg_bytes(&bytes, w, h)
            .ok_or_else(|| format!("{}: failed to rasterize SVG", path.display()));
    }
    load_image_bytes(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

/// Loads an image file scaled to `w x h` (in-process pure-Rust SVG or Lanczos3/Triangle resize).
pub fn load_image_file_at_scale(
    path: &Path,
    w: u32,
    h: u32,
    preserve_aspect: bool,
) -> Result<Pixbuf, String> {
    if w == 0 || h == 0 || w > MAX_DIMENSION || h > MAX_DIMENSION {
        return Err(format!("Requested size {w}x{h} is out of bounds"));
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(str::to_ascii_lowercase);
    if matches!(ext.as_deref(), Some("svg" | "svgz")) {
        let key = CacheKey::Path {
            path: path.to_path_buf(),
            w,
            h,
            scale: if preserve_aspect { 1 } else { -1 },
        };
        if let Some(hit) = CACHE.with(|c| c.borrow().get(&key)) {
            return Ok(hit);
        }
        let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (rw, rh, rgba) = render_svg_rgba(&bytes, w, h, preserve_aspect)
            .ok_or_else(|| format!("{}: failed to rasterize SVG", path.display()))?;
        let pixbuf = rgba_to_pixbuf(rgba, rw, rh)
            .ok_or_else(|| format!("{}: failed to create pixbuf", path.display()))?;
        CACHE.with(|c| c.borrow_mut().insert(key, pixbuf.clone()));
        return Ok(pixbuf);
    }

    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if looks_like_svg(&bytes) {
        if let Some((rw, rh, rgba)) = render_svg_rgba(&bytes, w, h, preserve_aspect) {
            return rgba_to_pixbuf(rgba, rw, rh)
                .ok_or_else(|| format!("{}: failed to create pixbuf", path.display()));
        }
    }
    let img = image::load_from_memory(&bytes)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let resized = if preserve_aspect {
        img.resize(w, h, image::imageops::FilterType::Triangle)
    } else {
        img.resize_exact(w, h, image::imageops::FilterType::Triangle)
    };
    let rgba = resized.to_rgba8();
    let (rw, rh) = rgba.dimensions();
    rgba_to_pixbuf(rgba.into_raw(), rw, rh)
        .ok_or_else(|| format!("{}: failed to create scaled pixbuf", path.display()))
}

/// Quarter-resolution, centre-cropped wallpaper for standalone shell previews.
/// The live overlay receives the backdrop directly from the compositor.
pub fn blurred_wallpaper(source: &Pixbuf, width: i32, height: i32, radius: f32) -> Option<Pixbuf> {
    let (w, h) = ((width / 4).max(1), (height / 4).max(1));
    if w > MAX_DIMENSION as i32 || h > MAX_DIMENSION as i32 {
        return None;
    }
    let scale = (w as f64 / source.width() as f64).max(h as f64 / source.height() as f64);
    let small = Pixbuf::new(Colorspace::Rgb, true, 8, w, h)?;
    source.scale(&small, 0, 0, w, h,
        (w as f64 - source.width() as f64 * scale) / 2.,
        (h as f64 - source.height() as f64 * scale) / 2.,
        scale, scale, gtk::gdk_pixbuf::InterpType::Bilinear);
    let pixels = image::RgbaImage::from_raw(w as u32, h as u32, small.read_pixel_bytes().to_vec())?;
    let blurred = image::imageops::fast_blur(&pixels, radius / 8.);
    rgba_to_pixbuf(blurred.into_raw(), w as u32, h as u32)
}

/// Applies an anti-aliased rounded-rectangle alpha mask to a `Pixbuf`.
pub fn clip_rounded_pixbuf(pixbuf: &Pixbuf, radius: f64) -> Option<Pixbuf> {
    let w = pixbuf.width();
    let h = pixbuf.height();
    if w <= 0 || h <= 0 {
        return None;
    }
    let src_bytes = pixbuf.read_pixel_bytes();
    let src = src_bytes.as_ref();
    let stride = pixbuf.rowstride() as usize;
    let n_ch = pixbuf.n_channels() as usize;
    if n_ch < 3 {
        return None;
    }

    let mut out = vec![0u8; (w as usize) * (h as usize) * 4];
    let hw = f64::from(w) * 0.5;
    let hh = f64::from(h) * 0.5;
    let r = radius.clamp(0.0, hw.min(hh));

    for y in 0..h as usize {
        let py = (y as f64 + 0.5) - hh;
        for x in 0..w as usize {
            let px = (x as f64 + 0.5) - hw;
            let qx = px.abs() - (hw - r);
            let qy = py.abs() - (hh - r);
            let dist = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r;
            let coverage = (0.5 - dist).clamp(0.0, 1.0);

            let si = y * stride + x * n_ch;
            let di = (y * (w as usize) + x) * 4;
            let alpha = if n_ch >= 4 { src[si + 3] } else { 255 };
            out[di] = src[si];
            out[di + 1] = src[si + 1];
            out[di + 2] = src[si + 2];
            out[di + 3] = (f64::from(alpha) * coverage).round() as u8;
        }
    }

    rgba_to_pixbuf(out, w as u32, h as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    const RED_SVG: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16" viewBox="0 0 16 16"><rect width="16" height="16" fill="#ff0000"/></svg>"##;

    #[test]
    fn unpremultiply_restores_straight_rgb() {
        // 50% red in premultiplied RGBA is (128, 0, 0, 128).
        let mut px = [128u8, 0, 0, 128, 10, 20, 30, 0, 100, 150, 200, 255];
        unpremultiply_rgba(&mut px);
        assert_eq!(px[0], 255);
        assert_eq!(px[3], 128);
        assert_eq!(&px[4..8], &[0, 0, 0, 0]);
        assert_eq!(&px[8..12], &[100, 150, 200, 255]);
    }

    #[test]
    fn render_svg_bytes_and_tint_and_cache() {
        clear_cache();
        let pb = render_svg_bytes_cached("test-red", RED_SVG, 16, 16, 2).expect("svg rasterize");
        assert_eq!((pb.width(), pb.height()), (32, 32));
        let data = pb.read_pixel_bytes();
        assert_eq!(&data[0..4], &[255, 0, 0, 255]);

        let cached = render_svg_bytes_cached("test-red", b"ignored-on-hit", 16, 16, 2).unwrap();
        assert_eq!(cached.width(), 32);

        let tinted = render_svg_bytes_tinted(RED_SVG, 16, 16, (0, 102, 219, 128)).unwrap();
        let tdata = tinted.read_pixel_bytes();
        assert_eq!(&tdata[0..4], &[0, 102, 219, 128]);
    }

    #[test]
    fn decode_raster_png_and_clip_rounded() {
        let mut png = Vec::new();
        let img = image::RgbaImage::from_pixel(20, 20, image::Rgba([10, 20, 200, 255]));
        img.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let pb = load_image_bytes(&png).expect("png decode");
        assert_eq!((pb.width(), pb.height()), (20, 20));
        let clipped = clip_rounded_pixbuf(&pb, 8.0).expect("clip rounded");
        let bytes = clipped.read_pixel_bytes();
        // Top-left corner pixel is outside the rounded radius; center is opaque.
        assert_eq!(bytes[3], 0);
        let center = (10 * 20 + 10) * 4;
        assert_eq!(bytes[center + 3], 255);
    }

    #[test]
    fn rejects_empty_and_zero_sizes() {
        assert!(load_image_bytes(b"").is_err());
        assert!(render_svg_bytes(RED_SVG, 0, 16).is_none());
        assert!(render_svg_bytes(b"not svg", 16, 16).is_none());
    }

    #[test]
    fn renders_bundled_assets_and_app_icons() {
        let app_svg = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/icons/apps/files.svg");
        let pb = render_svg_file(&app_svg, 64, 64).expect("files.svg");
        assert_eq!((pb.width(), pb.height()), (64, 64));
        assert!(pb.read_pixel_bytes().chunks_exact(4).any(|p| p[3] > 0));
        let loaded = load_image_file_at_scale(&app_svg, 32, 32, true).expect("scaled files.svg");
        assert_eq!((loaded.width(), loaded.height()), (32, 32));
    }
}
