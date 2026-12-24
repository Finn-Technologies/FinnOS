//! Bake the two Figma fills once so login and desktop never rotate a 4K image.
use image::imageops::{crop_imm, rotate180, rotate90};
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../desktop");
    let out = source.join("../../assets/wallpaper");
    let light = image::open(source.join("wallpaper.jpg"))?.into_rgb8();
    let (w, h) = light.dimensions();
    let span = (h * 832 + 640) / 1280;
    assert!(span <= w);
    rotate90(&crop_imm(&light, (w - span) / 2, 0, span, h).to_image())
        .save(out.join("default.webp"))?;

    let dark = image::open(source.join("apps-background.jpg"))?.into_rgb8();
    rotate180(&crop_imm(&dark, 821, 140, 3238, 2105).to_image()).save(out.join("dark.webp"))?;
    Ok(())
}
