//! Keep the full-resolution desktop and its blur source on the same centre crop.
use finn_comp_core::blur::pack_argb;
use image::{imageops::FilterType, ImageFormat};

pub fn desktop(width: u32, height: u32, dark: bool) -> Option<Vec<u32>> {
    let source: &[u8] = if dark {
        include_bytes!("../../../../assets/wallpaper/dark.webp")
    } else {
        include_bytes!("../../../../assets/wallpaper/default.webp")
    };
    let original = image::load_from_memory_with_format(source, ImageFormat::WebP)
        .inspect_err(|err| {
            eprintln!("finn-comp-rs: wallpaper decode failed, using gradient ({err})")
        })
        .ok()?;
    // Crop before resizing to avoid allocating a panoramic intermediate on tall displays.
    let (w, h) = (original.width(), original.height());
    let cw = ((h as u64 * width as u64 / height as u64).clamp(1, w as u64)) as u32;
    let ch = ((w as u64 * height as u64 / width as u64).clamp(1, h as u64)) as u32;
    let crop = original.crop_imm((w - cw) / 2, (h - ch) / 2, cw, ch);
    drop(original);
    let scaled = crop
        .resize_exact(width, height, FilterType::Triangle)
        .into_rgb8();
    Some(
        scaled
            .pixels()
            .map(|p| pack_argb(255, p[0], p[1], p[2]))
            .collect(),
    )
}
