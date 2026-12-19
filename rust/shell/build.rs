//! Pure-Rust build-time wallpaper crop/blur generator and path token exporter.
//! Zero subprocesses or gdk-pixbuf loaders are invoked during build.

use image::{imageops::FilterType, RgbImage};
use std::{env, fs, path::PathBuf};

fn separable_box_blur(img: &mut RgbImage, radius: i32, passes: usize) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let mut pixels = img.as_raw().clone();
    let mut scratch = pixels.clone();
    let denom = (radius * 2 + 1) as u32;
    let half = denom / 2;

    for _ in 0..passes {
        for (dx, dy) in [(1i32, 0i32), (0i32, 1i32)] {
            for y in 0..h {
                for x in 0..w {
                    let mut rgb = [0u32; 3];
                    for i in -radius..=radius {
                        let sx = (x + i * dx).clamp(0, w - 1);
                        let sy = (y + i * dy).clamp(0, h - 1);
                        let idx = ((sy * w + sx) as usize) * 3;
                        rgb[0] += u32::from(pixels[idx]);
                        rgb[1] += u32::from(pixels[idx + 1]);
                        rgb[2] += u32::from(pixels[idx + 2]);
                    }
                    let dst = ((y * w + x) as usize) * 3;
                    scratch[dst] = ((rgb[0] + half) / denom) as u8;
                    scratch[dst + 1] = ((rgb[1] + half) / denom) as u8;
                    scratch[dst + 2] = ((rgb[2] + half) / denom) as u8;
                }
            }
            std::mem::swap(&mut pixels, &mut scratch);
        }
    }
    *img = RgbImage::from_raw(w as u32, h as u32, pixels).expect("valid blurred buffer");
}

fn export_path_tokens() {
    let paths = "../../src/common/paths.hpp";
    println!("cargo:rerun-if-changed={paths}");
    let header = fs::read_to_string(paths).expect("read src/common/paths.hpp");
    for key in [
        "kCompositorStateDir",
        "kWindowListFile",
        "kWindowCommandFile",
        "kBlurRectsFile",
        "kSettingsPath",
        "kUserSettingsRel",
        "kSessionLockPath",
        "kUnlockRequestPath",
    ] {
        let marker = format!(" {key} = ");
        let literal = header
            .lines()
            .find_map(|line| line.split_once(&marker))
            .unwrap_or_else(|| panic!("missing {key} in {paths}"))
            .1;
        println!("cargo:rustc-env={key}={}", literal.trim_matches(['"', ';']));
    }
}

fn build_apps_backdrop(out: &PathBuf) {
    let path = "../desktop/apps-background.jpg";
    println!("cargo:rerun-if-changed={path}");
    let src = image::open(path)
        .unwrap_or_else(|e| panic!("open {path}: {e}"))
        .to_rgb8();
    // Match Figma 144:169 / rust/desktop/build.rs crop & 180-degree rotation.
    let (cw, ch) = (3238.min(src.width()), 2105.min(src.height()));
    let cx = 821.min(src.width().saturating_sub(cw));
    let cy = 140.min(src.height().saturating_sub(ch));
    let cropped = image::imageops::crop_imm(&src, cx, cy, cw, ch).to_image();
    let rotated = image::imageops::rotate180(&cropped);
    let mut small = image::imageops::resize(&rotated, 320, 208, FilterType::Triangle);
    separable_box_blur(&mut small, 3, 3);
    small
        .save_with_format(out.join("apps.png"), image::ImageFormat::Png)
        .expect("write apps.png");
}

fn build_desktop_wallpaper(out: &PathBuf) {
    let path = "../desktop/wallpaper.jpg";
    println!("cargo:rerun-if-changed={path}");
    let src = image::open(path)
        .unwrap_or_else(|e| panic!("open {path}: {e}"))
        .to_rgb8();
    // Scale so height becomes 1280 before rotating 90 deg clockwise -> width 1280.
    let target_w = ((src.width() as u64 * 1280) / src.height().max(1) as u64).max(832) as u32;
    let scaled = image::imageops::resize(&src, target_w, 1280, FilterType::Triangle);
    let rotated = image::imageops::rotate90(&scaled);
    let h = rotated.height();
    let crop_h = 832.min(h);
    let y = (h - crop_h) / 2;
    let final_wp = image::imageops::crop_imm(&rotated, 0, y, 1280.min(rotated.width()), crop_h).to_image();
    final_wp
        .save_with_format(out.join("desktop.png"), image::ImageFormat::Png)
        .expect("write desktop.png");
}

fn build_dark_wallpaper(out: &PathBuf) {
    let path = "../desktop/apps-background.jpg";
    let src = image::open(path)
        .unwrap_or_else(|e| panic!("open {path}: {e}"))
        .to_rgb8();
    // Match Figma 125:97 Desktop - New dark iridescent glass crop.
    let (cw, ch) = (3238.min(src.width()), 2105.min(src.height()));
    let cx = 821.min(src.width().saturating_sub(cw));
    let cy = 140.min(src.height().saturating_sub(ch));
    let cropped = image::imageops::crop_imm(&src, cx, cy, cw, ch).to_image();
    let rotated = image::imageops::rotate180(&cropped);
    let dark_wp = image::imageops::resize(&rotated, 1280, 832, FilterType::Triangle);
    dark_wp
        .save_with_format(out.join("desktop-dark.png"), image::ImageFormat::Png)
        .expect("write desktop-dark.png");
}

fn main() {
    export_path_tokens();
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR missing"));
    build_apps_backdrop(&out);
    build_desktop_wallpaper(&out);
    build_dark_wallpaper(&out);
}
