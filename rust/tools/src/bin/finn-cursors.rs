//! Generates binary Xcursor themes (`finn-light` and `finn-dark`) from SVG pointers
//! using pure-Rust `resvg`/`usvg`/`tiny-skia` rasterization.

use finn_tools_rs::xcursor::{
    make_fg_stroke_svg, make_halo_svg, pixmap_to_frame, render_default_arrow, render_forbidden,
    render_stroke_cursor, render_svg_onto, serialize_xcursor, write_cursor_with_aliases,
    ThemePalette, LOADING_FRAMES, LOADING_FRAME_DELAY_MS, SIZES,
};
use resvg::tiny_skia::Pixmap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn read_svg(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap_or_default()
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("Usage: finn-cursors [svg-dir] [out-icons-dir]");
        return ExitCode::SUCCESS;
    }

    let svg_dir = args
        .first()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let local = PathBuf::from("assets/pointers");
            if local.exists() {
                local
            } else {
                PathBuf::from("/usr/share/finn/pointers")
            }
        });
    let out_dir = args
        .get(1)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/usr/share/icons"));

    if let Err(e) = run(&svg_dir, &out_dir) {
        eprintln!("finn-cursors: {e}");
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

fn run(svg_dir: &Path, out_icons_dir: &Path) -> Result<(), String> {
    let default_svg = read_svg(svg_dir, "default.svg");
    let text_svg = read_svg(svg_dir, "text.svg");
    let cross_svg = read_svg(svg_dir, "cross.svg");
    let loading_svg = read_svg(svg_dir, "loading.svg");
    let zoom_in_svg = read_svg(svg_dir, "zoom-in.svg");
    let zoom_out_svg = read_svg(svg_dir, "zoom-out.svg");
    let resize_ew_svg = read_svg(svg_dir, "resize-ew.svg");
    let resize_nwse_svg = read_svg(svg_dir, "resize-nwse.svg");
    let resize_nesw_svg = read_svg(svg_dir, "resize-nesw.svg");

    if default_svg.is_empty() || resize_ew_svg.is_empty() {
        return Err(format!("missing pointer SVGs in {}", svg_dir.display()));
    }

    let palettes = [
        ThemePalette {
            id: "finn-light",
            display_name: "Finn Light",
            comment: "FinnOS Light Pointers",
            body_hex: "#14161b",
            outline_hex: "#ffffff",
            accent_rgb: (0x00, 0x7b, 0xff),
            is_dark: false,
        },
        ThemePalette {
            id: "finn-dark",
            display_name: "Finn Dark",
            comment: "FinnOS Dark Pointers",
            body_hex: "#f4f6fa",
            outline_hex: "#14161b",
            accent_rgb: (0x00, 0x7b, 0xff),
            is_dark: true,
        },
    ];

    for pal in &palettes {
        let theme_root = out_icons_dir.join(pal.id);
        let cursors_dir = theme_root.join("cursors");
        fs::create_dir_all(&cursors_dir)
            .map_err(|e| format!("cannot create {}: {e}", cursors_dir.display()))?;
        fs::write(
            theme_root.join("index.theme"),
            format!(
                "[Icon Theme]\nName={}\nComment={}\n",
                pal.display_name, pal.comment
            ),
        )
        .map_err(|e| format!("cannot write index.theme: {e}"))?;

        let emit_default = |name: &str, aliases: &[&str], badge: bool| -> Result<(), String> {
            let mut frames = Vec::with_capacity(SIZES.len());
            for &sz in &SIZES {
                let pix = render_default_arrow(&default_svg, sz, pal, badge)?;
                frames.push(pixmap_to_frame(&pix, 5.0, 5.0, 50));
            }
            write_cursor_with_aliases(&cursors_dir, name, aliases, &serialize_xcursor(&frames))
        };
        emit_default(
            "left_ptr",
            &[
                "default", "arrow", "top_left_arrow", "right_ptr", "context-menu", "alias",
                "copy", "dnd-copy", "dnd-none", "help", "whats_this", "question_arrow",
            ],
            false,
        )?;
        emit_default("hand2", &["pointer", "pointing_hand", "hand1", "openhand"], true)?;

        let emit_stroke =
            |name: &str, aliases: &[&str], svg: &str, rot: f32, hx: f32, hy: f32| -> Result<(), String> {
                if svg.is_empty() {
                    return Ok(());
                }
                let mut frames = Vec::with_capacity(SIZES.len());
                for &sz in &SIZES {
                    let pix = render_stroke_cursor(svg, sz, pal, rot)?;
                    frames.push(pixmap_to_frame(&pix, hx, hy, 50));
                }
                write_cursor_with_aliases(&cursors_dir, name, aliases, &serialize_xcursor(&frames))
            };
        emit_stroke("xterm", &["ibeam", "text", "vertical-text"], &text_svg, 0.0, 14.0, 14.0)?;
        emit_stroke("crosshair", &["cross", "tcross", "plus", "cell"], &cross_svg, 0.0, 14.0, 14.0)?;
        emit_stroke("zoom-in", &["zoom_in"], &zoom_in_svg, 0.0, 13.0, 13.0)?;
        emit_stroke("zoom-out", &["zoom_out"], &zoom_out_svg, 0.0, 13.0, 13.0)?;
        emit_stroke(
            "ew-resize",
            &[
                "sb_h_double_arrow", "size_hor", "e-resize", "w-resize", "col-resize",
                "h_double_arrow", "left_side", "right_side", "split_h",
            ],
            &resize_ew_svg,
            0.0,
            14.0,
            14.0,
        )?;
        emit_stroke(
            "ns-resize",
            &[
                "size_ver", "sb_v_double_arrow", "n-resize", "s-resize", "row-resize",
                "v_double_arrow", "top_side", "bottom_side", "split_v",
            ],
            &resize_ew_svg,
            90.0,
            14.0,
            14.0,
        )?;
        emit_stroke(
            "nwse-resize",
            &[
                "size_fdiag", "nw-resize", "se-resize", "top_left_corner",
                "bottom_right_corner", "bd_double_arrow",
            ],
            &resize_nwse_svg,
            0.0,
            14.0,
            14.0,
        )?;
        emit_stroke(
            "nesw-resize",
            &[
                "size_bdiag", "ne-resize", "sw-resize", "top_right_corner",
                "bottom_left_corner", "fd_double_arrow",
            ],
            &resize_nesw_svg,
            0.0,
            14.0,
            14.0,
        )?;

        if !loading_svg.is_empty() {
            let halo = make_halo_svg(&loading_svg, pal.outline_hex, 1.4);
            let fg = make_fg_stroke_svg(&loading_svg, pal.body_hex);
            let mut frames = Vec::with_capacity(SIZES.len() * LOADING_FRAMES);
            for &sz in &SIZES {
                for frame in 0..LOADING_FRAMES {
                    let deg = 360.0 * (frame as f32) / (LOADING_FRAMES as f32);
                    let mut pix = Pixmap::new(sz, sz).ok_or("failed to allocate pixmap")?;
                    render_svg_onto(&mut pix, &halo, deg, 0.0)?;
                    render_svg_onto(&mut pix, &fg, deg, 0.0)?;
                    frames.push(pixmap_to_frame(&pix, 14.0, 14.0, LOADING_FRAME_DELAY_MS));
                }
            }
            write_cursor_with_aliases(
                &cursors_dir,
                "watch",
                &["wait", "left_ptr_watch", "progress", "half-busy"],
                &serialize_xcursor(&frames),
            )?;
        }

        // 4-way move cursor
        {
            let halo = make_halo_svg(&resize_ew_svg, pal.outline_hex, 1.6);
            let fg = make_fg_stroke_svg(&resize_ew_svg, pal.body_hex);
            let mut frames = Vec::with_capacity(SIZES.len());
            for &sz in &SIZES {
                let mut pix = Pixmap::new(sz, sz).ok_or("failed to allocate pixmap")?;
                render_svg_onto(&mut pix, &halo, 0.0, 0.0)?;
                render_svg_onto(&mut pix, &halo, 90.0, 0.0)?;
                render_svg_onto(&mut pix, &fg, 0.0, 0.0)?;
                render_svg_onto(&mut pix, &fg, 90.0, 0.0)?;
                frames.push(pixmap_to_frame(&pix, 14.0, 14.0, 50));
            }
            write_cursor_with_aliases(
                &cursors_dir,
                "fleur",
                &[
                    "move", "grab", "grabbing", "all-scroll", "size_all",
                    "closedhand", "dnd-move", "dnd-ask",
                ],
                &serialize_xcursor(&frames),
            )?;
        }

        // Forbidden cursor
        {
            let mut frames = Vec::with_capacity(SIZES.len());
            for &sz in &SIZES {
                let pix = render_forbidden(sz, pal)?;
                frames.push(pixmap_to_frame(&pix, 14.0, 14.0, 50));
            }
            write_cursor_with_aliases(
                &cursors_dir,
                "not-allowed",
                &["forbidden", "crossed_circle", "no-drop", "pirate"],
                &serialize_xcursor(&frames),
            )?;
        }
    }

    let default_dir = out_icons_dir.join("default");
    fs::create_dir_all(&default_dir)
        .map_err(|e| format!("cannot create {}: {e}", default_dir.display()))?;
    fs::write(
        default_dir.join("index.theme"),
        "[Icon Theme]\nName=Default\nComment=Default Cursor Theme\nInherits=finn-light\n",
    )
    .map_err(|e| format!("cannot write default/index.theme: {e}"))?;
    Ok(())
}
