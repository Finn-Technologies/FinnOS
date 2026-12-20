//! Native FinnOS windows, controls, live theme preferences and session-backed launcher.
pub use gtk;
pub mod components;
pub mod glass;
pub mod intelligence;
pub mod launcher;
pub mod media;
pub mod preferences;
pub mod spring;
use gtk::{
    gdk_pixbuf::{Colorspace, Pixbuf},
    prelude::*,
    Image, Label,
};
use preferences::Preferences;
pub fn style(w: &impl IsA<gtk::Widget>, name: &str) {
    w.style_context().add_class(name)
}
pub fn label(text: &str) -> Label {
    Label::builder().label(text).xalign(0.).build()
}
/// Decodes the build-time RGBA layout produced by the UI build script.
pub fn icon(bytes: &'static [u8]) -> Image {
    let field = |i: usize| i32::from_le_bytes(bytes[i..i + 4].try_into().unwrap());
    let data = gtk::glib::Bytes::from_static(&bytes[12..]);
    Image::from_pixbuf(Some(&Pixbuf::from_bytes(
        &data,
        Colorspace::Rgb,
        true,
        8,
        field(0),
        field(4),
        field(8),
    )))
}
fn token(key: &str) -> &'static str {
    include_str!("../../../ui/_tokens.fui")
        .lines()
        .filter(|l| !l.trim().starts_with("//"))
        .flat_map(|l| l.split("//").next().unwrap().split([',', ':']))
        .find_map(|s| {
            let mut words = s.split_whitespace();
            (words.next() == Some(key)).then(|| words.next()).flatten()
        })
        .unwrap_or_else(|| panic!("Missing UI token {key}"))
}
pub fn motion() -> u32 {
    token("surface_open")
        .trim_end_matches("ms")
        .parse()
        .unwrap()
}
fn stylesheet(pref: &Preferences) -> String {
    let mut css = concat!(include_str!("style.css"), "\n", include_str!("apps.css")).to_owned();
    for key in [
        "tile_light",
        "bone_light",
        "ink_light",
        "mute_light",
        "hair_light",
        "hair_soft_light",
        "glass_light",
        "nav_sel_light",
        "hero_tint_light",
        "sound_badge_light",
        "accent_light",
        "wp_blue",
        "r_lg",
        "r_sm",
        "r_xl",
        "r_nav",
        "hover_in",
    ] {
        let value = if key == "accent_light" {
            pref.accent.as_deref().unwrap_or_else(|| token(key))
        } else if pref.dark && key.ends_with("_light") {
            token(&key.replace("_light", "_dark"))
        } else {
            token(key)
        };
        css = css.replace(&format!("@{key}"), value);
    }
    css.push_str(&intelligence::theme_css(pref.dark));
    css
}
pub fn theme() {
    let provider = gtk::CssProvider::new();
    fn apply(provider: &gtk::CssProvider, p: &Preferences) {
        if let Some(settings) = gtk::Settings::default() {
            settings.set_gtk_application_prefer_dark_theme(p.dark);
            settings.set_gtk_enable_animations(!p.reduced);
        }
        provider
            .load_from_data(stylesheet(p).as_bytes())
            .expect("Invalid FinnUI style");
    }
    let mut current = Preferences::load();
    preferences::set_snapshot(&current);
    apply(&provider, &current);
    gtk::StyleContext::add_provider_for_screen(
        &gtk::gdk::Screen::default().unwrap(),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    let apply_provider = provider.clone();
    gtk::glib::timeout_add_seconds_local(1, move || {
        let next = Preferences::load();
        if current != next {
            apply(&apply_provider, &next);
            preferences::notify_changed(&next);
            current = next;
        }
        gtk::glib::ControlFlow::Continue
    });
}
#[test]
fn tokens() {
    assert!(motion() > 0);
    assert!(token("tile_light").starts_with('#'));
}

pub fn symbol(name: &str) -> Image {
    // Preserve the original SDK symbol names after moving app artwork into the registry.
    let app = match name {
        "console" => Some("terminal.svg"),
        "photos" => Some("viewer.svg"),
        "settings" => Some("settings-app.svg"),
        "finn-store" => Some("store.svg"),
        "files" => Some("files.svg"),
        "notes" => Some("notes.svg"),
        "calculator" => Some("calculator.svg"),
        _ => None,
    };
    if let Some(image) = app.and_then(large_app_icon) {
        return image;
    }
    include!(concat!(env!("OUT_DIR"), "/symbols.rs"))
}
pub const SYSTEM_SETTINGS: &str = env!("kSettingsPath");
pub const WINDOWS: &str = env!("kWindowListFile");
pub const WINDOW_COMMAND: &str = env!("kWindowCommandFile");
pub const BLUR_RECTS: &str = env!("kBlurRectsFile");
pub const STATE_DIR: &str = env!("kCompositorStateDir");
pub fn app_icon(name: &str) -> Option<Image> {
    app_icon_at(name, 42)
}
pub fn large_app_icon(name: &str) -> Option<Image> {
    app_icon_at(name, 64)
}
/// Render a registry SVG at its native UI size. Supported pixel sizes are
/// 24 (header), 32 (dock), 40 (catalogue), 42 (legacy) and 64 (launcher).
/// Unknown names and unsupported sizes return None.
pub fn app_icon_at(name: &str, size: i32) -> Option<Image> {
    include!(concat!(env!("OUT_DIR"), "/icons.rs"))
}
/// Use the actual tile footprint for dock and launcher slots, excluding export gutters.
pub fn tile_icon(name: &str, size: i32) -> Option<Image> {
    include!(concat!(env!("OUT_DIR"), "/tiles.rs"))
}
pub fn window_bar(win: &gtk::Window) -> gtk::EventBox {
    use gtk::{Box, Button, Orientation::Horizontal};
    let header = gtk::EventBox::new();
    let bar = Box::new(Horizontal, 0);
    header.add(&bar);
    let window = win.downgrade();
    header.connect_button_press_event(move |_, e| {
        if e.button() != 1 {
            return gtk::glib::Propagation::Proceed;
        }
        if let Some(w) = window.upgrade() {
            let (x, y) = e.root();
            w.begin_move_drag(1, x as i32, y as i32, e.time());
        }
        gtk::glib::Propagation::Proceed
    });
    let tools = Box::new(Horizontal, 0);
    style(&tools, "tools");
    for (name, svg) in [
        (
            "Maximize",
            include_bytes!(concat!(env!("OUT_DIR"), "/Expand")).as_slice(),
        ),
        (
            "Minimize",
            include_bytes!(concat!(env!("OUT_DIR"), "/Minimise")),
        ),
        ("Close", include_bytes!(concat!(env!("OUT_DIR"), "/X"))),
    ] {
        let button = Button::new();
        button.set_size_request(28, 28);
        button.set_valign(gtk::Align::Center);
        button.add(&icon(svg));
        button.set_tooltip_text(Some(name));
        let window = win.downgrade();
        button.connect_clicked(move |_| {
            if let Some(w) = window.upgrade() {
                match name {
                    "Close" => w.close(),
                    "Minimize" => w.iconify(),
                    _ if w.is_maximized() => w.unmaximize(),
                    _ => w.maximize(),
                }
            }
        });
        tools.add(&button);
    }
    bar.pack_end(&tools, false, false, 0);
    header
}
