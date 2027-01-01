//! Pure-Rust build-time wallpaper crop generator and path token exporter.
//! Zero subprocesses or gdk-pixbuf loaders are invoked during build.

use image::imageops::FilterType;
use std::{env, fs, path::PathBuf};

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

fn build_desktop_wallpaper(out: &PathBuf) {
    let path = "../desktop/wallpaper.jpg";
    println!("cargo:rerun-if-changed={path}");
    let src = image::open(path)
        .unwrap_or_else(|e| panic!("open {path}: {e}"))
        .to_rgb8();
    // Scale so height becomes 1280 before rotating 90 deg clockwise -> width 1280.
    // Round to an even width so the centred crop doesn't shift by half a pixel.
    let target_w = 2 * (f64::from(src.width()) * 640.0 / f64::from(src.height())).round().max(416.0) as u32;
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
    println!("cargo:rerun-if-changed={path}");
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
    build_desktop_wallpaper(&out);
    build_dark_wallpaper(&out);
}
