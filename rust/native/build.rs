use std::fmt::Write;
use std::{env, fs, path::PathBuf};

// The standalone SDK may contain only a subset of the shell artwork.
// Embed the available originals without introducing a runtime icon path.
fn status_icons() {
    let mut table = String::from("&[\n");
    let shell = "../../assets/icons/shell";
    let mut missing = false;
    for name in [
        "collapse",
        "user",
        "cpu",
        "globe",
        "wifi",
        "ethernet",
        "volume-mute",
        "volume-min",
        "volume-02",
        "volume-max",
        "volume-slider-min",
        "volume-slider-max",
        "chevrons-up-down",
        "play",
        "battery-empty",
        "battery-low",
        "battery-medium",
        "battery-full",
        "battery-charging",
        "plug",
        "pointer-default",
    ] {
        let path = match name {
            "pointer-default" => "../../assets/pointers/default.svg".to_owned(),
            "volume-slider-min" => "../ui/icons/volume-min.svg".to_owned(),
            "volume-slider-max" => "../ui/icons/volume-max.svg".to_owned(),
            _ => format!("{shell}/{name}.svg"),
        };
        if PathBuf::from(&path).is_file() {
            println!("cargo:rerun-if-changed={path}");
            writeln!(
                table,
                r#"("{name}", include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/{path}"))),"#
            )
            .unwrap();
        } else if name.starts_with("volume-slider-") {
            println!("cargo:rerun-if-changed=../ui/icons");
        } else if name != "pointer-default" {
            missing = true;
        }
    }
    if missing {
        println!("cargo:rerun-if-changed={shell}");
    }
    table.push(']');
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("status_icons.rs"),
        table,
    )
    .unwrap();
}

fn shared_path<'a>(paths: &'a str, key: &str) -> Option<&'a str> {
    let marker = format!(" {key} = \"");
    paths.lines().find_map(|line| {
        let line = line.trim().strip_prefix("inline constexpr ")?;
        let (_, value) = line.split_once(&marker)?;
        value.strip_suffix("\";")
    })
}

fn main() {
    status_icons();
    // Some standalone SDK revisions export only the sidebar artwork.
    // Use the original shell glyph whenever the asset is available.
    println!("cargo:rustc-check-cfg=cfg(has_folder_icon)");
    let folder = "../../assets/icons/shell/folder.svg";
    if PathBuf::from(folder).is_file() {
        println!("cargo:rerun-if-changed={folder}");
        println!("cargo:rustc-cfg=has_folder_icon");
    } else {
        println!("cargo:rerun-if-changed=../../assets/icons/shell");
    }
    let source = "../../ui/_tokens.fui";
    let header = "../../src/common/paths.hpp";
    println!("cargo:rerun-if-changed={source}");
    println!("cargo:rerun-if-changed={header}");
    let paths = fs::read_to_string(header).unwrap();
    for key in [
        "kSettingsPath",
        "kFontDir",
        "kUserSettingsRel",
        "kUserLocaleRel",
        "kWallpaperDir",
        "kDefaultWallpaperPath",
        "kUserWallpapersRel",
        "kDeepSystemBinary",
        "kSessionDirectory",
        "kSessionSocket",
    ] {
        let path = shared_path(&paths, key).unwrap_or_else(|| panic!("Missing {key}"));
        println!("cargo:rustc-env={key}={path}");
    }
    // Earlier SDK exports have no system locale entry. Export an empty
    // value in that case so the build environment cannot supply a path.
    let locale = shared_path(&paths, "kSystemLocalePath").unwrap_or_default();
    println!("cargo:rustc-env=kSystemLocalePath={locale}");
    let mut out = String::new();
    for line in fs::read_to_string(source).unwrap().lines() {
        let line = line.split("//").next().unwrap().trim();
        if let Some(pair) = line.strip_prefix("color: ") {
            let (light, dark) = pair.split_once(',').unwrap();
            let (name, a) = light.split_once(" #").unwrap();
            let Some(name) = name.strip_suffix("_light") else {
                continue;
            };
            let (other, b) = dark.trim().split_once(" #").unwrap();
            assert_eq!(other, format!("{name}_dark"));
            let argb = |s: &str| match s.len() {
                6 => format!("FF{s}"),
                8 => s.to_owned(),
                _ => panic!("invalid color {s}"),
            };
            out += &format!(
                "pub const {}: Pair=Pair(0x{},0x{});\n",
                name.to_uppercase(),
                argb(a),
                argb(b)
            );
        } else if let Some(spec) = line.strip_prefix("motion: ") {
            let mut fields = spec.split_whitespace();
            let name = fields.next().unwrap();
            let Some(ms) = fields.next().and_then(|v| v.strip_suffix("ms")) else {
                continue;
            };
            let ms: u64 = ms.parse().expect("invalid motion duration");
            out += &format!(
                "pub const MOTION_{}: std::time::Duration=std::time::Duration::from_millis({ms});\n",
                name.to_uppercase()
            );
        } else if let Some(spec) = line.strip_prefix("type: ") {
            let mut fields = spec.split_whitespace();
            let name = fields.next().unwrap();
            let size = fields.next().unwrap().split('/').next().unwrap();
            out += &format!("pub const {}: f32={size}.0;\n", name.to_uppercase());
        } else if line.starts_with("radius:") || line.starts_with("spacing:") {
            for pair in line.split_once(':').unwrap().1.split(',') {
                let mut fields = pair.split_whitespace();
                let name = fields.next().unwrap();
                let value = fields.next().unwrap().parse::<f32>().unwrap();
                out += &format!("pub const {}: f32={value:?};\n", name.to_uppercase());
            }
        }
    }
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("tokens.rs"),
        out,
    )
    .unwrap();
}
