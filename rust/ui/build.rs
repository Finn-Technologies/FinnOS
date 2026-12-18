use std::{env, fs, path::PathBuf};
fn pack(image: gdk_pixbuf::Pixbuf, path: PathBuf) {
    assert!(image.has_alpha());
    let mut bytes = Vec::new();
    for n in [image.width(), image.height(), image.rowstride()] {
        bytes.extend(n.to_le_bytes());
    }
    bytes.extend(image.read_pixel_bytes().as_ref());
    fs::write(path, bytes).unwrap();
}
fn main() {
    let paths = "../../src/common/paths.hpp";
    println!("cargo:rerun-if-changed={paths}");
    let header = fs::read_to_string(paths).unwrap();
    for key in ["kCompositorStateDir", "kSettingsPath", "kUserSettingsRel"] {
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
    let info = "../../assets/icons/shell/info.svg";
    println!("cargo:rerun-if-changed={info}");
    pack(
        gdk_pixbuf::Pixbuf::from_file_at_scale(info, 18, 18, true).unwrap(),
        out.join("Info"),
    );
    lookup.push_str(r#""Info"=>icon(include_bytes!(concat!(env!("OUT_DIR"),"/Info"))),"#);
    // Minimal guests may have no runtime SVG decoder.
    for dir in ["assets", "icons", "../../assets/icons/apps"] {
        println!("cargo:rerun-if-changed={dir}");
        let mut icons = String::from("match (name, size) {");
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_none_or(|s| s != "svg") {
                continue;
            }
            if dir != "../../assets/icons/apps" {
                let image = gdk_pixbuf::Pixbuf::from_file(&path)
                    .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                let key = path.file_stem().unwrap().to_str().unwrap();
                lookup.push_str(&format!(
                    r#"{key:?}=>icon(include_bytes!(concat!(env!("OUT_DIR"),"/",{key:?}))),"#
                ));
                pack(image, out.join(key));
            } else {
                let name = path.file_name().unwrap().to_str().unwrap();
                for size in [24, 32, 40, 42, 64] {
                    let source = gdk_pixbuf::Pixbuf::from_file_at_scale(&path, size, size, true)
                        .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
                    let square =
                        gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, true, 8, size, size)
                            .unwrap();
                    square.fill(0);
                    source.copy_area(
                        0,
                        0,
                        source.width(),
                        source.height(),
                        &square,
                        (size - source.width()) / 2,
                        (size - source.height()) / 2,
                    );
                    let key = format!("{size}-{name}");
                    pack(square, out.join(&key));
                    icons.push_str(&format!(r#"({name:?},{size})=>Some(crate::icon(include_bytes!(concat!(env!("OUT_DIR"),"/",{key:?})))), "#));
                }
            }
        }
        icons.push_str("_=>None}");
        if dir == "../../assets/icons/apps" {
            fs::write(out.join("icons.rs"), icons).unwrap();
        }
    }
    lookup.push_str("_=>panic!(\"Unknown icon {name}\")}");
    fs::write(out.join("symbols.rs"), lookup).unwrap();
}
