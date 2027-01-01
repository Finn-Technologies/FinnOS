//! Pure-Rust, zero-subprocess build-time SVG rasterizer and path token exporter.
use std::{env, fs, path::PathBuf};

fn unpremultiply_rgba(data: &mut [u8]) {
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

fn render_svg_file(path: &std::path::Path, target_w: Option<u32>, target_h: Option<u32>) -> (i32, i32, Vec<u8>) {
    let data = fs::read(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let opts = usvg::Options::default();
    let resolvers = usvg::Resolvers::default();
    let tree = usvg::Tree::from_data(&data, &opts, &resolvers)
        .unwrap_or_else(|e| panic!("parse SVG {}: {e}", path.display()));
    let size = tree.size();
    let (src_w, src_h) = (size.width().max(1.0), size.height().max(1.0));
    let (out_w, out_h, scale, ox, oy) = match (target_w, target_h) {
        (Some(w), Some(h)) => {
            let s = (w as f32 / src_w).min(h as f32 / src_h);
            let rw = src_w * s;
            let rh = src_h * s;
            (w, h, s, (w as f32 - rw) * 0.5, (h as f32 - rh) * 0.5)
        }
        _ => (src_w.round().max(1.0) as u32, src_h.round().max(1.0) as u32, 1.0, 0.0, 0.0),
    };
    let mut pixmap = tiny_skia::Pixmap::new(out_w, out_h)
        .unwrap_or_else(|| panic!("allocate pixmap {out_w}x{out_h} for {}", path.display()));
    let ts = tiny_skia::Transform::from_scale(scale, scale).post_translate(ox, oy);
    resvg::render(&tree, ts, &mut pixmap.as_mut());
    let mut rgba = pixmap.take();
    unpremultiply_rgba(&mut rgba);
    (out_w as i32, out_h as i32, rgba)
}

fn crop_center(width: i32, height: i32, rgba: &[u8], margin: i32, out_w: i32, out_h: i32) -> (i32, i32, Vec<u8>) {
    assert!(margin >= 0 && margin + out_w <= width && margin + out_h <= height);
    let src_stride = (width * 4) as usize;
    let dst_stride = (out_w * 4) as usize;
    let mut out = Vec::with_capacity(dst_stride * out_h as usize);
    for y in 0..out_h {
        let start = ((y + margin) as usize) * src_stride + (margin * 4) as usize;
        out.extend_from_slice(&rgba[start..start + dst_stride]);
    }
    (out_w, out_h, out)
}

fn pack(width: i32, height: i32, rgba: &[u8], path: PathBuf) {
    let rowstride = width * 4;
    assert_eq!(rgba.len(), (rowstride * height) as usize);
    let mut bytes = Vec::with_capacity(12 + rgba.len());
    for n in [width, height, rowstride] {
        bytes.extend(n.to_le_bytes());
    }
    bytes.extend_from_slice(rgba);
    fs::write(path, bytes).unwrap();
}

fn main() {
    let paths = "../../src/common/paths.hpp";
    println!("cargo:rerun-if-changed={paths}");
    let header = fs::read_to_string(paths).unwrap();
    for key in [
        "kCompositorStateDir",
        "kWindowListFile",
        "kWindowCommandFile",
        "kBlurRectsFile",
        "kSettingsPath",
        "kUserSettingsRel",
    ] {
        let marker = format!(" {key} = ");
        let literal = header
            .lines()
            .find_map(|line| line.split_once(&marker))
            .unwrap()
            .1;
        println!("cargo:rustc-env={key}={}", literal.trim_matches(['"', ';']));
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let mut lookup = String::from("match name {");
    let info = std::path::Path::new("../../assets/icons/shell/info.svg");
    println!("cargo:rerun-if-changed={}", info.display());
    let (iw, ih, irgba) = render_svg_file(info, Some(18), Some(18));
    pack(iw, ih, &irgba, out.join("Info"));
    lookup.push_str(r#""Info"=>icon(include_bytes!(concat!(env!("OUT_DIR"),"/Info"))),"#);
    let registry = "../../assets/apps.registry";
    println!("cargo:rerun-if-changed={registry}");
    let catalogue = fs::read_to_string(registry).unwrap();
    let mut tiles = String::from("match (name, size) {");
    // Rasterize with pure-Rust resvg so neither build nor runtime spawns glycin/bwrap.
    for dir in ["assets", "icons", "../../assets/icons/apps"] {
        println!("cargo:rerun-if-changed={dir}");
        let mut icons = String::from("match (name, size) {");
        let mut entries: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|s| s == "svg"))
            .collect();
        entries.sort();
        for path in entries {
            if dir != "../../assets/icons/apps" {
                let (w, h, rgba) = render_svg_file(&path, None, None);
                let key = path.file_stem().unwrap().to_str().unwrap();
                lookup.push_str(&format!(
                    r#"{key:?}=>icon(include_bytes!(concat!(env!("OUT_DIR"),"/",{key:?}))),"#
                ));
                pack(w, h, &rgba, out.join(key));
            } else {
                let name = path.file_name().unwrap().to_str().unwrap();
                // Figma measures the tile body. Registry exports also include a
                // four-unit gutter on each side for shadows in window headers.
                if catalogue
                    .lines()
                    .any(|line| line.split('|').nth(2).map(str::trim) == Some(name))
                {
                    for size in [32i32, 64i32, 128i32] {
                        let margin = size / 16;
                        let canvas = (size + 2 * margin) as u32;
                        let (cw, ch, crgba) = render_svg_file(&path, Some(canvas), Some(canvas));
                        let (tw, th, trgba) = crop_center(cw, ch, &crgba, margin, size, size);
                        let key = format!("tile-{size}-{name}");
                        pack(tw, th, &trgba, out.join(&key));
                        tiles.push_str(&format!(
                            r#"({name:?},{size})=>Some(crate::icon(include_bytes!(concat!(env!("OUT_DIR"),"/",{key:?})))), "#
                        ));
                    }
                }
                for size in [24i32, 32, 40, 42, 64] {
                    let (sw, sh, srgba) = render_svg_file(&path, Some(size as u32), Some(size as u32));
                    let key = format!("{size}-{name}");
                    pack(sw, sh, &srgba, out.join(&key));
                    icons.push_str(&format!(
                        r#"({name:?},{size})=>Some(crate::icon(include_bytes!(concat!(env!("OUT_DIR"),"/",{key:?})))), "#
                    ));
                }
            }
        }
        icons.push_str("_=>None}");
        if dir == "../../assets/icons/apps" {
            fs::write(out.join("icons.rs"), icons).unwrap();
        }
    }
    tiles.push_str("_=>app_icon_at(name,size)}");
    fs::write(out.join("tiles.rs"), tiles).unwrap();
    lookup.push_str("_=>panic!(\"Unknown icon {name}\")}");
    fs::write(out.join("symbols.rs"), lookup).unwrap();
}
