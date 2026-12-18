//! Run with `cargo run --manifest-path rust/Cargo.toml -p finn-ui --example hello`.
use finn_ui::{
    components::*,
    glass::{
        GlassCard, GlassHeroCard, GlassRowGroup, GlassSidebar, GlassSlider, GlassSwitch,
        GlassWindow, NotificationCard, WindowControlsPill,
    },
    style,
};
use gtk::{prelude::*, Align, Box, Orientation::*};

const SUN_SVG: &[u8] = include_bytes!("../assets/SunDim.svg");

fn demo() -> GlassWindow {
    let gw = GlassWindow::new("FinnOS SDK", 800, 500, 12.0);
    let root = Box::new(Horizontal, 0);

    // 1:1 Figma 21:131 frosted sidebar (250px).
    let side = GlassSidebar::settings();
    let side_inner = Box::new(Vertical, 12);
    side_inner.set_margin_start(12);
    side_inner.set_margin_end(12);
    side_inner.set_margin_top(16);
    side_inner.set_margin_bottom(16);
    let side_title = finn_ui::label("SDK Showcase");
    style(&side_title, "heading");
    let search_box = search("Search components");
    style(&search_box, "glass-search");
    let stack = pages();
    let nav = sidebar(&stack);
    side_inner.add(&side_title);
    side_inner.add(&search_box);
    side_inner.pack_start(&nav, true, true, 0);
    side.widget().pack_start(&side_inner, true, true, 0);
    GlassWindow::attach_drag_handle(gw.window(), &side_title);

    // Main content column with draggable header and Figma 20:106 WindowControlsPill.
    let main_col = Box::new(Vertical, 14);
    main_col.set_margin_start(18);
    main_col.set_margin_end(18);
    main_col.set_margin_top(12);
    main_col.set_margin_bottom(18);

    let header = Box::new(Horizontal, 8);
    let page_title = finn_ui::label("Glass Components");
    style(&page_title, "heading");
    let controls_pill = WindowControlsPill::new(gw.window());
    header.pack_start(&page_title, true, true, 0);
    header.pack_end(controls_pill.widget(), false, false, 0);
    GlassWindow::attach_drag_handle(gw.window(), &header);

    // Overview page: Hero card, cards, switches, sliders.
    let overview = Box::new(Vertical, 12);
    let top_row = Box::new(Horizontal, 12);
    let hero = GlassHeroCard::new();
    hero.widget().set_size_request(258, 120);
    let hero_pad = Box::new(Vertical, 6);
    hero_pad.set_margin_start(16);
    hero_pad.set_margin_end(16);
    hero_pad.set_margin_top(20);
    hero_pad.set_margin_bottom(20);
    hero_pad.set_valign(Align::Center);
    let hero_title = finn_ui::label("FinnOS One Preview");
    style(&hero_title, "heading");
    let hero_sub = finn_ui::label("Pure-Rust media, spring physics, and frosted glass.");
    style(&hero_sub, "caption");
    hero_sub.set_line_wrap(true);
    hero_pad.add(&hero_title);
    hero_pad.add(&hero_sub);
    hero.add(&hero_pad);

    let stat_card = GlassCard::new();
    let stat_pad = Box::new(Vertical, 4);
    stat_pad.set_margin_start(14);
    stat_pad.set_margin_end(14);
    stat_pad.set_margin_top(14);
    stat_pad.set_margin_bottom(14);
    let stat_lbl = finn_ui::label("Rendering");
    style(&stat_lbl, "caption");
    let stat_val = finn_ui::label("0 subprocesses · 60fps springs");
    stat_val.set_line_wrap(true);
    stat_pad.add(&stat_lbl);
    stat_pad.add(&stat_val);
    stat_card.add(&stat_pad);

    top_row.pack_start(hero.widget(), true, true, 0);
    top_row.pack_start(stat_card.widget(), true, true, 0);
    overview.add(&top_row);

    let output = finn_ui::label("Adjust controls to inspect live spring updates.");
    style(&output, "caption");

    let group = GlassRowGroup::new();
    let motion_sw = GlassSwitch::new(true);
    let out_sw = output.clone();
    motion_sw.on_changed(move |on| {
        out_sw.set_text(if on {
            "Live springs enabled"
        } else {
            "Live springs paused"
        });
    });
    group.add_row(&row(
        "Spring animations",
        Some("60fps damped harmonic motion"),
        motion_sw.widget(),
    ));

    let volume = GlassSlider::new_volume(0.0, 100.0, 72.0);
    group.add_row(&row("Alert volume", None, volume.widget()));

    let brightness = GlassSlider::new_pill(SUN_SVG, 0.0, 100.0, 64.0);
    group.add_row(&row("Display brightness", None, brightness.widget()));
    overview.add(group.widget());

    let out_vol = output.clone();
    volume.on_changed(move |v| out_vol.set_text(&format!("Alert volume: {:.0}%", v)));
    let out_bri = output.clone();
    brightness.on_changed(move |v| out_bri.set_text(&format!("Brightness: {:.0}%", v)));
    overview.add(&output);

    stack.add_titled(&overview, "overview", "Overview");

    // Notifications page: single and stacked depth-peek cards.
    let notifs = Box::new(Vertical, 18);
    let icon_pb = finn_ui::tile_icon("settings-app.svg", 40).and_then(|i| i.pixbuf());
    let single = NotificationCard::new(
        "Appearance Updated",
        "Glass surfaces switched cleanly without restarting.",
        "now",
        icon_pb.as_ref(),
        None,
        1,
    );
    let stacked = NotificationCard::new(
        "3 System Updates",
        "Core components are ready when you choose to apply them.",
        "2m",
        icon_pb.as_ref(),
        None,
        3,
    );
    notifs.add(single.widget());
    notifs.add(stacked.widget());
    stack.add_titled(&notifs, "notifications", "Notifications");

    main_col.pack_start(&header, false, false, 0);
    main_col.pack_start(&stack, true, true, 0);

    root.pack_start(side.widget(), false, false, 0);
    root.pack_start(&main_col, true, true, 0);
    gw.set_child(&root);
    gw
}

fn main() {
    gtk::init().expect("A graphical session is required");
    finn_ui::theme();
    let win = demo();
    win.window().connect_destroy(|_| gtk::main_quit());
    win.show_all();
    gtk::main();
}

#[test]
#[ignore = "requires a graphical session"]
fn builds_native_window() {
    gtk::init().unwrap();
    finn_ui::theme();
    for entry in include_str!("../../../assets/apps.registry")
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let icon = entry.split('|').nth(2).unwrap().trim();
        for size in [32, 64] {
            let tile = finn_ui::tile_icon(icon, size)
                .expect(icon)
                .pixbuf()
                .unwrap();
            assert_eq!((tile.width(), tile.height()), (size, size));
            let rgba = tile.read_pixel_bytes();
            assert!(rgba[3] < 32, "corner of {icon}");
            assert!(rgba[(size * 2 + 3) as usize] > 127, "top edge of {icon}");
        }
        for size in [24, 32, 40, 42, 64] {
            let image = finn_ui::app_icon_at(icon, size)
                .expect(icon)
                .pixbuf()
                .unwrap();
            let reference = finn_ui::app_icon_at("files.svg", size)
                .unwrap()
                .pixbuf()
                .unwrap();
            let different = image
                .read_pixel_bytes()
                .chunks_exact(4)
                .zip(reference.read_pixel_bytes().chunks_exact(4))
                .filter(|(a, b)| (a[3] >= 128) != (b[3] >= 128))
                .count();
            assert!(
                different * 100 <= (size * size * 3) as usize,
                "{icon} at {size}px differs at {different} pixels"
            );
            assert_eq!((image.width(), image.height()), (size, size), "{icon}");
            assert!(
                image.read_pixel_bytes().chunks_exact(4).any(|p| p[3] != 0),
                "{icon}"
            );
        }
    }
    for name in ["start-pfp", "pfp"] {
        let photo = finn_ui::symbol(name).pixbuf().unwrap();
        let radius = f64::from(photo.width()) / 2.0;
        let pixels = photo.read_pixel_bytes();
        for y in 0..photo.height() {
            for x in 0..photo.width() {
                let d = (f64::from(x) + 0.5 - radius).hypot(f64::from(y) + 0.5 - radius);
                if d > radius + 1.0 {
                    assert_eq!(
                        pixels[(y * photo.rowstride() + x * 4 + 3) as usize],
                        0,
                        "{name} at {x},{y}"
                    );
                }
            }
        }
    }
    assert!(finn_ui::app_icon_at("missing.svg", 32).is_none());
    let gw = demo();
    assert!(!gw.window().is_decorated());
    gw.window().set_title("Changed");
    gw.show_all();
    assert!(gw.window().is_visible());
    gw.window().close();
}
