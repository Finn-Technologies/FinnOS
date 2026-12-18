use std::{
    env, fs,
    path::{Path, PathBuf},
};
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
    // Minimal guests may have no runtime SVG decoder.
    for dir in ["assets", "icons", "../../assets/icons/apps"] {
        println!("cargo:rerun-if-changed={dir}");
        let mut icons = String::from("match name {");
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
                let replacement = match name {
                    "settings-app.svg" => "settings.svg",
                    "store.svg" => "finn-store.svg",
                    "terminal.svg" => "console.svg",
                    "viewer.svg" => "photos.svg",
                    _ => name,
                };
                let figma = Path::new("icons").join(replacement);
                let image = gdk_pixbuf::Pixbuf::from_file_at_scale(
                    if figma.exists() { figma } else { path.clone() },
                    64,
                    64,
                    true,
                )
                .unwrap();
                pack(image, out.join(Path::new(name)));
                icons.push_str(&format!(r#"{name:?}=>Some(crate::icon(include_bytes!(concat!(env!("OUT_DIR"),"/",{name:?})))), "#));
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
