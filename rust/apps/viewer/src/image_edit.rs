//! Non-destructive image adjustments and export helpers. The source file is
//! never modified; export writes a new copy.

use image::{imageops, Rgba, RgbaImage};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageEdit {
    pub brightness: i32,
    pub contrast: i32,
    pub saturation: i32,
    pub sharpness: i32,
    pub shadows: i32,
}

impl Default for ImageEdit {
    fn default() -> Self {
        Self {
            brightness: 0,
            contrast: 0,
            saturation: 0,
            sharpness: 0,
            shadows: 0,
        }
    }
}

impl ImageEdit {
    pub fn is_identity(&self) -> bool {
        self.brightness == 0
            && self.contrast == 0
            && self.saturation == 0
            && self.sharpness == 0
            && self.shadows == 0
    }
}

#[derive(Debug, Clone)]
pub struct PaintStroke {
    pub points: Vec<(f32, f32)>,
    pub color: Rgba<u8>,
    pub width: f32,
}

pub fn pixbuf_to_rgba(pixbuf: &gtk::gdk_pixbuf::Pixbuf) -> Option<RgbaImage> {
    let width = u32::try_from(pixbuf.width()).ok()?;
    let height = u32::try_from(pixbuf.height()).ok()?;
    let channels = usize::try_from(pixbuf.n_channels()).ok()?;
    let stride = usize::try_from(pixbuf.rowstride()).ok()?;
    if pixbuf.bits_per_sample() != 8 || !(channels == 3 || channels == 4) {
        return None;
    }
    let bytes = pixbuf.pixel_bytes()?;
    let data = bytes.as_ref();
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height as usize {
        let row = y * stride;
        for x in 0..width as usize {
            let offset = row + x * channels;
            if offset + channels > data.len() {
                return None;
            }
            out.extend_from_slice(&data[offset..offset + 3]);
            out.push(if channels == 4 { data[offset + 3] } else { 255 });
        }
    }
    RgbaImage::from_raw(width, height, out)
}

pub fn rgba_to_pixbuf(image: &RgbaImage) -> Option<gtk::gdk_pixbuf::Pixbuf> {
    finn_ui::media::rgba_to_pixbuf(image.as_raw().clone(), image.width(), image.height())
}

pub fn apply_filters(source: &RgbaImage, edit: &ImageEdit) -> RgbaImage {
    if edit.is_identity() {
        return source.clone();
    }
    let (w, h) = source.dimensions();
    let mut base = source.clone();

    let brightness = edit.brightness as f32 * 2.55;
    let contrast_factor = if edit.contrast == 0 {
        1.0
    } else {
        let c = edit.contrast as f32 * 2.55;
        (259.0 * (c + 255.0)) / (255.0 * (259.0 - c))
    };
    let saturation = 1.0 + edit.saturation as f32 / 100.0;
    let shadows = edit.shadows as f32 / 100.0;

    for pixel in base.pixels_mut() {
        let mut r = pixel[0] as f32;
        let mut g = pixel[1] as f32;
        let mut b = pixel[2] as f32;
        r += brightness;
        g += brightness;
        b += brightness;
        r = (r - 128.0) * contrast_factor + 128.0;
        g = (g - 128.0) * contrast_factor + 128.0;
        b = (b - 128.0) * contrast_factor + 128.0;
        if saturation != 1.0 {
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            r = luma + (r - luma) * saturation;
            g = luma + (g - luma) * saturation;
            b = luma + (b - luma) * saturation;
        }
        if shadows > 0.0 {
            let lift = |value: f32| -> f32 {
                let t = value / 255.0;
                let lifted = 1.0 - (1.0 - t).powf(1.0 + shadows * 0.8);
                lifted * 255.0
            };
            r = lift(r.clamp(0.0, 255.0));
            g = lift(g.clamp(0.0, 255.0));
            b = lift(b.clamp(0.0, 255.0));
        } else if shadows < 0.0 {
            let gamma = 1.0 + (-shadows) * 0.8;
            r = (r.clamp(0.0, 255.0) / 255.0).powf(gamma) * 255.0;
            g = (g.clamp(0.0, 255.0) / 255.0).powf(gamma) * 255.0;
            b = (b.clamp(0.0, 255.0) / 255.0).powf(gamma) * 255.0;
        }
        pixel[0] = r.round().clamp(0.0, 255.0) as u8;
        pixel[1] = g.round().clamp(0.0, 255.0) as u8;
        pixel[2] = b.round().clamp(0.0, 255.0) as u8;
    }

    if edit.sharpness != 0 && w > 2 && h > 2 {
        let amount = edit.sharpness as f32 / 100.0;
        let blurred = imageops::blur(&base, 1.0);
        let mut sharpened = base.clone();
        for ((x, y, pixel), blurred_pixel) in sharpened.enumerate_pixels_mut().zip(blurred.pixels()) {
            let _ = (x, y);
            for channel in 0..3 {
                let original = pixel[channel] as f32;
                let soft = blurred_pixel[channel] as f32;
                pixel[channel] = (original + (original - soft) * amount).round().clamp(0.0, 255.0) as u8;
            }
        }
        return sharpened;
    }
    base
}

pub fn transform_view(
    source: &RgbaImage,
    rotation_quarter_turns: i32,
    flip_h: bool,
    flip_v: bool,
) -> RgbaImage {
    let mut image = source.clone();
    match rotation_quarter_turns.rem_euclid(4) {
        1 => image = imageops::rotate90(&image),
        2 => image = imageops::rotate180(&image),
        3 => image = imageops::rotate270(&image),
        _ => {}
    }
    if flip_h {
        image = imageops::flip_horizontal(&image);
    }
    if flip_v {
        image = imageops::flip_vertical(&image);
    }
    image
}

pub fn crop_normalized(source: &RgbaImage, rect: (f32, f32, f32, f32)) -> RgbaImage {
    let (nx, ny, nw, nh) = rect;
    let w = source.width() as f32;
    let h = source.height() as f32;
    let x = (nx.clamp(0.0, 1.0) * w).round() as u32;
    let y = (ny.clamp(0.0, 1.0) * h).round() as u32;
    let width = (nw.clamp(0.0, 1.0) * w).round().max(1.0) as u32;
    let height = (nh.clamp(0.0, 1.0) * h).round().max(1.0) as u32;
    let x = x.min(source.width().saturating_sub(1));
    let y = y.min(source.height().saturating_sub(1));
    let width = width.min(source.width() - x);
    let height = height.min(source.height() - y);
    imageops::crop_imm(source, x, y, width, height).to_image()
}

pub fn burn_strokes(image: &mut RgbaImage, strokes: &[PaintStroke]) {
    let (w, h) = image.dimensions();
    for stroke in strokes {
        if stroke.points.len() < 2 {
            continue;
        }
        let radius = (stroke.width / 2.0).max(0.5);
        for pair in stroke.points.windows(2) {
            let (x0, y0) = (pair[0].0 * w as f32, pair[0].1 * h as f32);
            let (x1, y1) = (pair[1].0 * w as f32, pair[1].1 * h as f32);
            let steps = ((x1 - x0).abs().max((y1 - y0).abs())).ceil().max(1.0) as usize;
            for step in 0..=steps {
                let t = step as f32 / steps as f32;
                stamp_circle(image, x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, radius, stroke.color);
            }
        }
    }
}

fn stamp_circle(image: &mut RgbaImage, cx: f32, cy: f32, radius: f32, color: Rgba<u8>) {
    let (w, h) = image.dimensions();
    let x0 = (cx - radius).floor().max(0.0) as u32;
    let y0 = (cy - radius).floor().max(0.0) as u32;
    let x1 = ((cx + radius).ceil().max(0.0) as u32).min(w.saturating_sub(1));
    let y1 = ((cy + radius).ceil().max(0.0) as u32).min(h.saturating_sub(1));
    for y in y0..=y1 {
        for x in x0..=x1 {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            if dx * dx + dy * dy <= radius * radius {
                let pixel = image.get_pixel_mut(x, y);
                let alpha = color[3] as f32 / 255.0;
                for channel in 0..3 {
                    pixel[channel] = (pixel[channel] as f32 * (1.0 - alpha)
                        + color[channel] as f32 * alpha)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
                pixel[3] = 255;
            }
        }
    }
}

pub fn save_image_copy(image: &RgbaImage, path: &Path) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "png".into());
    let format = match ext.as_str() {
        "jpg" | "jpeg" => image::ImageFormat::Jpeg,
        "webp" => image::ImageFormat::WebP,
        "bmp" => image::ImageFormat::Bmp,
        "tif" | "tiff" => image::ImageFormat::Tiff,
        _ => image::ImageFormat::Png,
    };
    image
        .save_with_format(path, format)
        .map_err(|error| format!("The image could not be saved: {error}"))
}


pub fn save_image_with_options(image: &RgbaImage, path: &Path, quality: u8) -> Result<(), String> {
    let ext = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "png".into());
    match ext.as_str() {
        "jpg" | "jpeg" => {
            let file = std::fs::File::create(path)
                .map_err(|error| format!("The image could not be saved: {error}"))?;
            let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(
                std::io::BufWriter::new(file),
                quality.clamp(1, 100),
            );
            encoder
                .encode_image(&image::DynamicImage::ImageRgba8(image.clone()))
                .map_err(|error| format!("The image could not be saved: {error}"))
        }
        "webp" => {
            let file = std::fs::File::create(path)
                .map_err(|error| format!("The image could not be saved: {error}"))?;
            let mut encoder = image::codecs::webp::WebPEncoder::new_lossless(std::io::BufWriter::new(file));
            encoder
                .encode(
                    image.as_raw(),
                    image.width(),
                    image.height(),
                    image::ExtendedColorType::Rgba8,
                )
                .map_err(|error| format!("The image could not be saved: {error}"))
        }
        _ => save_image_copy(image, path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_uses_normalized_rect() {
        let image = RgbaImage::from_pixel(100, 80, Rgba([10, 20, 30, 255]));
        let cropped = crop_normalized(&image, (0.25, 0.25, 0.5, 0.5));
        assert_eq!(cropped.dimensions(), (50, 40));
    }

    #[test]
    fn transforms_swap_dimensions_for_quarter_turn() {
        let image = RgbaImage::from_pixel(100, 60, Rgba([1, 2, 3, 255]));
        let rotated = transform_view(&image, 1, false, false);
        assert_eq!(rotated.dimensions(), (60, 100));
    }

    #[test]
    fn filters_change_pixels() {
        let image = RgbaImage::from_pixel(4, 4, Rgba([100, 120, 140, 255]));
        let edited = apply_filters(
            &image,
            &ImageEdit {
                brightness: 20,
                ..ImageEdit::default()
            },
        );
        assert!(edited.get_pixel(0, 0)[0] > 100);
    }
}
