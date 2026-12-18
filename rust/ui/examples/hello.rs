//! Run with `cargo run --manifest-path rust/ui/Cargo.toml --example hello`.
use finn_ui::components::*;
use gtk::{prelude::*, Box, Orientation::*};

fn demo() -> gtk::Window {
    let root = Box::new(Horizontal, 0);
    let stack = pages();
    root.add(&sidebar(&stack));
    root.pack_start(&stack, true, true, 0);

    let form = Box::new(Vertical, 8);
    let controls = card();
    let name = field("", "Your name");
    let excited = toggle(false);
    let greet = button("Say hello", Emphasis::Primary);
    controls.add(&row("Name", None, &name));
    controls.add(&row(
        "Exclamation mark",
        Some("Add emphasis to the greeting"),
        &excited,
    ));
    controls.add(&greet);
    form.add(&controls);
    let output = gtk::Label::new(None);
    output.set_line_wrap(true);
    form.add(&output);
    greet.connect_clicked(move |_| {
        let input = name.text();
        let who = input.trim();
        if who.is_empty() {
            output.set_text("Enter a name to continue.");
            name.grab_focus();
        } else {
            output.set_text(&format!(
                "Hello, {who}{}",
                if excited.is_active() { "!" } else { "." }
            ));
        }
    });
    stack.add_titled(&form, "hello", "Greeting");
    stack.add_titled(
        &empty_state(
            "No history",
            "This example keeps greetings private and does not save them.",
        ),
        "history",
        "History",
    );
    window("Hello", 600, 320, &root)
}

fn main() {
    gtk::init().expect("A graphical session is required");
    finn_ui::theme();
    let win = demo();
    win.connect_destroy(|_| gtk::main_quit());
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
            // Compare visible artwork, since the canvas alone cannot detect padding changes.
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
            // Antialiasing and edge highlights can shift the contour by a fraction of a pixel.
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
    let win = demo();
    assert!(win.titlebar().is_some());
    win.set_title("Changed");
    win.show_all();
    assert!(win.is_visible());
    win.close();
}
