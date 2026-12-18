mod about;
mod pages;
mod sound;
use finn_ui as ui;
use gtk::{prelude::*, Box, Button, Label, Orientation::*, Window};
use ui::*;

fn details() -> gtk::Grid {
    let grid = gtk::Grid::builder()
        .column_spacing(10)
        .row_spacing(10)
        .column_homogeneous(true)
        .build();
    let hero = Box::new(Horizontal, 10);
    style(&hero, "card");
    style(&hero, "hero");
    let row = Box::new(Horizontal, 10);
    row.set_halign(gtk::Align::Center);
    row.set_valign(gtk::Align::Center);
    row.pack_start(&symbol("Light"), false, false, 0);
    row.add(&Label::new(Some(&format!(
        "FinnOS {}",
        include_str!("../../../VERSION").trim()
    ))));
    hero.pack_start(&row, true, true, 0);
    grid.attach(&hero, 0, 0, 1, 2);
    for ((name, x, y), value) in [
        ("RAM", 1, 0),
        ("Memory", 1, 1),
        ("CPU", 0, 2),
        ("GPU", 1, 2),
    ]
    .into_iter()
    .zip(about::facts())
    {
        let card = Box::new(Vertical, 0);
        style(&card, "card");
        let title = label(name);
        style(&title, "caption");
        let data = label(value.as_deref().unwrap_or("Unavailable"));
        data.set_ellipsize(gtk::pango::EllipsizeMode::End);
        data.set_tooltip_text(value.as_deref());
        card.pack_start(&title, false, false, 0);
        card.pack_end(&data, false, false, 0);
        grid.attach(&card, x, y, 1, 1);
    }
    grid
}

fn main() {
    gtk::init().expect("Settings requires a graphical session");
    theme();
    if std::env::args().nth(1).as_deref() == Some("--apps") {
        let window = Window::builder()
            .title("Applications")
            .decorated(false)
            .default_width(550)
            .default_height(440)
            .build();
        window.fullscreen();
        window.add(&launcher::page());
        window.connect_key_press_event(|w, e| {
            if e.keyval() == gtk::gdk::keys::constants::Escape {
                w.close()
            }
            gtk::glib::Propagation::Proceed
        });
        window.connect_destroy(|_| gtk::main_quit());
        window.show_all();
        gtk::main();
        return;
    }
    let win = Window::builder()
        .title("Settings")
        .default_width(800)
        .default_height(500)
        .decorated(false)
        .build();
    win.connect_destroy(|_| gtk::main_quit());
    let root = Box::new(Horizontal, 0);
    win.add(&root);
    let nav = Box::new(Vertical, 0);
    nav.set_width_request(250);
    style(&nav, "sidebar");
    root.pack_start(&nav, false, false, 0);
    let panel = Box::new(Vertical, 0);
    style(&panel, "panel");
    root.pack_start(&panel, true, true, 0);
    let header = window_bar(&win);
    panel.pack_start(&header, false, false, 0);
    let title = label("About this device");
    style(&title, "heading");
    panel.pack_start(&title, false, false, 0);
    let stack = components::pages();
    stack.add_named(&details(), "About");
    stack.add_named(&sound::page(), "Sound");
    stack.add_named(&pages::preference("dark", "Dark appearance"), "Appearance");
    stack.add_named(
        &pages::preference("reduced_motion", "Reduce motion"),
        "General",
    );
    stack.add_named(&pages::probe("finn-display", &["--list"]), "Display");
    stack.add_named(
        &pages::probe("nmcli", &["-w", "5", "device", "status"]),
        "Network",
    );
    stack.add_named(
        &pages::probe(
            "nmcli",
            &["-w", "5", "device", "wifi", "list", "--rescan", "no"],
        ),
        "Wi-Fi",
    );
    stack.add_named(
        &pages::probe("bluetoothctl", &["--timeout", "5", "devices"]),
        "Bluetooth",
    );

    panel.pack_start(&stack, true, true, 0);
    let heading = label("Settings");
    style(&heading, "heading");
    heading.set_margin_top(34);
    nav.pack_start(&heading, false, false, 0);
    let search = gtk::Entry::new();
    search.set_icon_from_pixbuf(
        gtk::EntryIconPosition::Primary,
        symbol("Search2").pixbuf().as_ref(),
    );
    search.set_placeholder_text(Some("Search anything"));
    nav.pack_start(&search, false, false, 0);
    let mut buttons = vec![];
    macro_rules! item {
        ($name:literal,$file:literal,$color:literal,$gap:literal) => {{
            let b = Button::new();
            b.set_margin_top($gap);
            style(&b, "nav");
            let row = Box::new(Horizontal, 10);
            let badge = Box::new(Horizontal, 0);
            style(&badge, $color);
            badge.set_size_request(26, 26);
            badge.pack_start(&symbol($file), true, true, 0);
            row.add(&badge);
            row.add(&label($name));
            b.add(&row);
            if stack.child_by_name($name).is_none() {
                b.set_sensitive(false);
                b.set_tooltip_text(Some("Unavailable in the Rust preview"));
            }
            nav.pack_start(&b, false, false, 0);
            buttons.push(($name, b));
        }};
    }
    item!("Wi-Fi", "Wifi2", "blue", 20);
    item!("Bluetooth", "Bluetooth", "blue", 5);
    item!("Network", "Globe", "blue", 5);
    item!("General", "Cog", "grey", 20);
    item!("Appearance", "SwatchBook", "black", 5);
    item!("Display", "SunDim", "blue", 5);
    item!("Sound", "Volume3", "red", 5);
    item!("About", "Wifi1", "blue", 20);
    for (name, button) in &buttons {
        let pages = stack.clone();
        let heading = title.clone();
        let name = *name;
        button.connect_clicked(move |_| {
            pages.set_visible_child_name(name);
            heading.set_text(if name == "About" {
                "About this device"
            } else {
                name
            });
        });
        let weak = button.downgrade();
        stack.connect_visible_child_name_notify(move |s| {
            if let Some(b) = weak.upgrade() {
                if s.visible_child_name().as_deref() == Some(name) {
                    style(&b, "active")
                } else {
                    b.style_context().remove_class("active")
                }
            }
        });
    }
    search.connect_changed(move |s| {
        let query = s.text().to_lowercase();
        for (name, b) in &buttons {
            b.set_visible(name.to_lowercase().contains(&query));
        }
    });
    win.show_all();
    gtk::prelude::GtkWindowExt::set_focus(&win, gtk::Widget::NONE);
    stack.set_visible_child_name("About");
    gtk::main();
}
