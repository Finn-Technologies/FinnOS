use finn_ui::{style, symbol};
use gtk::{glib, prelude::*, Align, Box, Button, Image, Label, Orientation::*, Overlay};
use std::time::Duration;

fn center(w: &impl IsA<gtk::Widget>, y: i32) {
    w.set_halign(Align::Center);
    w.set_valign(Align::Start);
    w.set_margin_top(y);
}

fn clock(format: &'static str, class: &str) -> Label {
    let l = Label::new(None);
    style(&l, class);
    let weak = l.downgrade();
    let refresh = move || {
        let Some(l) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if let Ok(now) = glib::DateTime::now_local().and_then(|d| d.format(format)) {
            l.set_text(&now);
        }
        glib::ControlFlow::Continue
    };
    let _ = refresh();
    glib::timeout_add_seconds_local(1, refresh);
    l
}

fn configured_wallpaper(lock: bool) -> Option<std::path::PathBuf> {
    let (mut desktop, mut locked) = (None, None);
    for path in [
        Some(finn_ui::SYSTEM_SETTINGS.into()),
        finn_ui::preferences::user_path(),
    ]
    .into_iter()
    .flatten()
    {
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
            let setting = match key.trim() {
                "wallpaper" => &mut desktop,
                "lock_wallpaper" => &mut locked,
                _ => continue,
            };
            let value = value.trim();
            *setting = (!value.is_empty()).then(|| std::path::PathBuf::from(value));
        }
    }
    if lock {
        locked.or(desktop)
    } else {
        desktop
    }
}

fn wallpaper(lock: bool) -> Overlay {
    let bg = Overlay::new();
    let area = gtk::DrawingArea::new();
    bg.add(&area);
    let warning = Label::new(None);
    warning.set_no_show_all(true);
    warning.set_line_wrap(true);
    warning.set_max_width_chars(55);
    warning.set_halign(Align::Center);
    warning.set_valign(Align::Center);
    style(&warning, "flyout");
    bg.add_overlay(&warning);
    let image = std::rc::Rc::new(std::cell::RefCell::new(None::<gtk::gdk_pixbuf::Pixbuf>));
    let live = image.clone();
    area.connect_draw(move |area, c| {
        let current = live.borrow();
        let Some(pix) = current.as_ref() else {
            return glib::Propagation::Proceed;
        };
        let (w, h) = (
            area.allocated_width() as f64,
            area.allocated_height() as f64,
        );
        let (iw, ih) = (pix.width() as f64, pix.height() as f64);
        let scale = (w / iw).max(h / ih);
        c.translate((w - iw * scale) / 2., (h - ih * scale) / 2.);
        c.scale(scale, scale);
        c.set_source_pixbuf(pix, 0., 0.);
        let _ = c.paint();
        glib::Propagation::Stop
    });
    let weak = area.downgrade();
    let mut previous = None;
    let mut refresh = move || {
        let Some(area) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let path = configured_wallpaper(lock);
        let modified = path
            .as_ref()
            .and_then(|p| p.metadata().ok())
            .and_then(|m| m.modified().ok());
        let next = (path, modified);
        if previous.as_ref() != Some(&next) {
            warning.hide();
            let pix = if let Some(path) = &next.0 {
                let load = path.metadata().map_err(|e| e.to_string()).and_then(|meta| {
                    if !meta.is_file() {
                        return Err(String::from("Expected a regular image file"));
                    }
                    gtk::gdk_pixbuf::Pixbuf::from_file(path).map_err(|e| e.to_string())
                });
                match load {
                    Ok(pix) => Some(pix),
                    Err(e) => {
                        let message = format!("Wallpaper unavailable — {} ({e})", path.display());
                        eprintln!("{message}");
                        warning.set_text(&message);
                        warning.show();
                        None
                    }
                }
            } else {
                let bytes = glib::Bytes::from_static(include_bytes!(concat!(
                    env!("OUT_DIR"),
                    "/wallpaper"
                )));
                Some(gtk::gdk_pixbuf::Pixbuf::from_bytes(
                    &bytes,
                    gtk::gdk_pixbuf::Colorspace::Rgb,
                    false,
                    8,
                    1280,
                    832,
                    3840,
                ))
            };
            image.replace(pix);
            area.queue_draw();
            previous = Some(next);
        }
        glib::ControlFlow::Continue
    };
    let _ = refresh();
    glib::timeout_add_seconds_local(3, refresh);
    bg
}

fn probe(program: &str, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new("timeout")
        .args(["-k", "1", "3", program])
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn volume(text: &str) -> Option<String> {
    let mut parts = text.strip_prefix("Volume:")?.split_whitespace();
    let level = parts.next()?.parse::<f64>().ok()? * 100.;
    if !level.is_finite() || level < 0. {
        return None;
    }
    match (parts.next(), parts.next()) {
        (None, None) => Some(format!("Default output   {level:.0}%")),
        (Some("[MUTED]"), None) => Some(format!("Muted   {level:.0}%")),
        _ => None,
    }
}

fn wifi(text: &str) -> Option<String> {
    let devices: Vec<_> = text
        .lines()
        .filter_map(|line| {
            let mut fields = line.splitn(4, ':');
            let device = fields.next()?;
            if fields.next()? != "wifi" {
                return None;
            }
            let state = fields.next()?;
            let network = fields.next()?;
            if device.is_empty() || state.is_empty() {
                return None;
            }
            Some(format!("{device}   {state}   {network}").trim().to_owned())
        })
        .collect();
    (!devices.is_empty()).then(|| devices.join("\n"))
}

fn batteries(root: &std::path::Path) -> Option<String> {
    let mut rows = Vec::new();
    for device in std::fs::read_dir(root).ok()?.flatten() {
        let read = |field: &str| {
            std::fs::read_to_string(device.path().join(field))
                .ok()
                .map(|s| s.trim().to_owned())
        };
        if read("type").as_deref() != Some("Battery")
            || read("present").as_deref() == Some("0")
            || read("scope").as_deref() == Some("Device")
        {
            continue;
        }
        let capacity = read("capacity")
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|n| *n <= 100)
            .map(|v| format!("{v}%"))
            .unwrap_or_else(|| "Level unavailable".into());
        let state = read("status")
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Status unavailable".into());
        rows.push(format!(
            "{}   {capacity}   {state}",
            device.file_name().to_string_lossy()
        ));
    }
    rows.sort();
    (!rows.is_empty()).then(|| rows.join("\n"))
}

fn device_status(row: &Box, flyout: &gtk::Revealer) {
    let controls = Box::new(Horizontal, 0);
    row.pack_start(&controls, true, true, 0);
    let panel = Box::new(Vertical, 8);
    panel.set_border_width(14);
    let popover = gtk::Popover::new(Some(&controls));
    popover.set_position(gtk::PositionType::Top);
    popover.add(&panel);
    panel.show();
    let mut items = Vec::new();
    for (asset, active, name) in [
        ("Volume02", "open-180", "Audio"),
        ("Wifi", "open-178", "Wi-Fi"),
        ("battery", "open-175", "Battery"),
    ] {
        let button = switching_icon(asset, active, name, flyout);
        controls.pack_start(&button, true, true, 0);
        let title = finn_ui::label(name);
        style(&title, "heading");
        panel.add(&title);
        let label = finn_ui::label("Checking…");
        label.set_max_width_chars(42);
        label.set_line_wrap(true);
        panel.add(&label);
        let popup = popover.clone();
        button.connect_clicked(move |_| popup.popup());
        items.push((button.downgrade(), label, name));
    }
    panel.show_all();
    let weak = controls.downgrade();
    let popup = popover.downgrade();
    let busy = std::rc::Rc::new(std::cell::Cell::new(false));
    let items = std::rc::Rc::new(items);
    let refresh = std::rc::Rc::new(move || {
        let Some(controls) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if !controls.is_mapped() || busy.get() {
            return glib::ControlFlow::Continue;
        }
        busy.set(true);
        let items = items.clone();
        let done = busy.clone();
        glib::MainContext::default().spawn_local(async move {
            let readings = gtk::gio::spawn_blocking(|| {
                [
                    probe("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])
                        .as_deref()
                        .and_then(volume),
                    probe(
                        "nmcli",
                        &[
                            "-w",
                            "2",
                            "-t",
                            "-e",
                            "no",
                            "-f",
                            "DEVICE,TYPE,STATE,CONNECTION",
                            "device",
                            "status",
                        ],
                    )
                    .as_deref()
                    .and_then(wifi),
                    batteries(std::path::Path::new("/sys/class/power_supply")),
                ]
            })
            .await
            .unwrap_or_default();
            for ((button, label, name), value) in items.iter().zip(readings) {
                let Some(button) = button.upgrade() else {
                    continue;
                };
                let detail = value.as_deref().unwrap_or("Unavailable");
                button.set_tooltip_text(Some(&format!("{name} — {detail}")));
                button.set_opacity(if value.is_some() { 1. } else { 0.45 });
                label.set_text(detail);
            }
            done.set(false);
        });
        glib::ControlFlow::Continue
    });
    controls.connect_map({
        let refresh = refresh.clone();
        move |_| {
            let _ = refresh();
        }
    });
    popover.connect_show({
        let refresh = refresh.clone();
        move |_| {
            let _ = refresh();
        }
    });
    // Keep idle refresh sparse. Only an open popover needs frequent samples.
    glib::timeout_add_seconds_local(30, {
        let refresh = refresh.clone();
        move || refresh()
    });
    glib::timeout_add_seconds_local(3, move || {
        let Some(popup) = popup.upgrade() else {
            return glib::ControlFlow::Break;
        };
        if popup.is_mapped() {
            return refresh();
        }
        glib::ControlFlow::Continue
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn valid_levels_only() {
        assert_eq!(
            volume("Volume: 0.62 [MUTED]").as_deref(),
            Some("Muted   62%")
        );
        assert!(volume("Volume: NaN").is_none());
        assert!(volume("Volume: -1").is_none());
        assert!(volume("Volume: 0.1 bogus").is_none());
    }
    #[test]
    fn battery_readings() -> std::io::Result<()> {
        let root = std::env::temp_dir().join(format!("finn-power-{}", glib::uuid_string_random()));
        let battery = root.join("BAT0");
        std::fs::create_dir_all(&battery)?;
        assert_eq!(batteries(&root), None);
        std::fs::write(battery.join("type"), "Battery\n")?;
        std::fs::write(battery.join("status"), "Discharging\n")?;
        std::fs::write(battery.join("capacity"), "101")?;
        assert!(batteries(&root).unwrap().contains("Level unavailable"));
        std::fs::write(battery.join("capacity"), "23\n")?;
        assert_eq!(
            batteries(&root).as_deref(),
            Some("BAT0   23%   Discharging")
        );
        std::fs::write(battery.join("present"), "0")?;
        assert_eq!(batteries(&root), None);
        std::fs::remove_dir_all(root)
    }
    #[test]
    fn only_wireless_connections() {
        assert!(wifi("eth0:ethernet:connected:home").is_none());
        assert_eq!(
            wifi("wlan0:wifi:connected:campus:guest").as_deref(),
            Some("wlan0   connected   campus:guest")
        );
    }
}
fn lock(stage: &Overlay) {
    let date = clock("%A, %-d %B", "date");
    let time = clock("%H:%M", "time");
    center(&date, 124);
    center(&time, 149);
    stage.add_overlay(&date);
    stage.add_overlay(&time);
    let user = Box::new(Vertical, 10);
    user.add(&symbol("pfp"));
    let name = Label::new(glib::user_name().to_str());
    style(&name, "username");
    user.add(&name);
    user.set_halign(Align::Center);
    user.set_valign(Align::End);
    user.set_margin_bottom(160);
    stage.add_overlay(&user);
    // A visual preview must never accept credentials or imply that it secures a session.
    let password = Box::new(Horizontal, 10);
    style(&password, "pill");
    password.set_size_request(174, 30);
    password.pack_start(&Label::new(Some("Enter password")), true, true, 0);
    password.pack_end(&symbol("arrow-right"), false, false, 8);
    password.set_halign(Align::Center);
    password.set_valign(Align::End);
    password.set_margin_bottom(115);
    password.set_sensitive(false);
    stage.add_overlay(&password);
    let power = Box::new(Horizontal, 15);
    style(&power, "pill");
    power.set_halign(Align::Center);
    power.set_valign(Align::End);
    power.set_margin_bottom(39);
    power.set_size_request(75, 36);
    power.pack_start(&symbol("restart"), false, false, 6);
    power.pack_end(&symbol("power"), false, false, 6);
    power.set_sensitive(false);
    stage.add_overlay(&power);
}

fn boot(stage: &Overlay) {
    let logo = symbol("light");
    logo.set_halign(Align::Center);
    logo.set_valign(Align::Center);
    stage.add_overlay(&logo);
    let area = gtk::DrawingArea::new();
    area.set_size_request(156, 6);
    area.set_halign(Align::Center);
    area.set_valign(Align::Center);
    area.set_margin_top(250);
    let start = std::time::Instant::now();
    area.connect_draw(move |_, ctx| {
        let t = (start.elapsed().as_secs_f64() / 2.).min(1.);
        ctx.set_line_cap(gtk::cairo::LineCap::Round);
        ctx.set_line_width(5.);
        for (length, color, alpha) in [(150., 0.424, 0.4), (15. + 135. * t, 1., 1.)] {
            ctx.set_source_rgba(color, color, color, alpha);
            ctx.move_to(3., 3.);
            ctx.line_to(3. + length, 3.);
            let _ = ctx.stroke();
        }
        glib::Propagation::Stop
    });
    area.add_tick_callback(move |area, _| {
        area.queue_draw();
        if start.elapsed() > Duration::from_secs(2) {
            glib::ControlFlow::Break
        } else {
            glib::ControlFlow::Continue
        }
    });
    stage.add_overlay(&area);
}

fn dock_button(image: Image, name: &str) -> Button {
    let b = Button::new();
    style(&b, "home");
    b.add(&image);
    b.set_tooltip_text(Some(name));
    b
}
fn switching_icon(normal: &str, active: &str, name: &str, panel: &gtk::Revealer) -> Button {
    let a = symbol(normal);
    let b = symbol(active);
    let image = Image::from_pixbuf(a.pixbuf().as_ref());
    let button = dock_button(image.clone(), name);
    panel.connect_reveal_child_notify(move |p| {
        image.set_from_pixbuf(
            if p.reveals_child() {
                b.pixbuf()
            } else {
                a.pixbuf()
            }
            .as_ref(),
        )
    });
    button
}
fn desktop(stage: &Overlay, overlay: bool) {
    let dock = Box::new(Horizontal, 15);
    dock.set_halign(Align::Center);
    dock.set_valign(Align::End);
    dock.set_margin_bottom(15);
    dock.set_margin_start(45);
    let group = |width| {
        let row = Box::new(Horizontal, 0);
        style(&row, "island");
        row.set_size_request(width, 44);
        dock.add(&row);
        row
    };
    let apps = group(254);
    apps.set_homogeneous(true);
    let menu = group(130);
    menu.set_homogeneous(true);
    let devices = group(130);
    let date = group(154);
    let clock_button = Button::new();
    style(&clock_button, "home");
    clock_button.add(&clock("%a %-d %b  %H:%M", "heading"));
    clock_button.set_tooltip_text(Some("Calendar"));
    let calendar = gtk::Popover::new(Some(&clock_button));
    calendar.set_position(gtk::PositionType::Top);
    let month = gtk::Calendar::new();
    calendar.set_border_width(12);
    month.show();
    calendar.add(&month);
    clock_button.connect_clicked(move |_| calendar.popup());
    date.pack_start(&clock_button, true, true, 0);
    let status = Label::new(None);
    status.set_halign(Align::Center);
    status.set_valign(Align::End);
    status.set_margin_bottom(77);
    stage.add_overlay(&status);
    let flyout = gtk::Revealer::new();
    if overlay {
        crate::overlay::install(&dock, &flyout);
    }
    stage.set_overlay_pass_through(&status, true);
    for (id, file) in [
        ("terminal", "terminal.svg"),
        ("files", "files.svg"),
        ("settings", "settings-app.svg"),
        ("store", "store.svg"),
        ("notes", "notes.svg"),
        ("calculator", "calculator.svg"),
    ] {
        let image = finn_ui::tile_icon(file, 32).expect("missing dock icon");
        let b = dock_button(image, id);
        let message = status.clone();
        let panel = flyout.downgrade();
        b.connect_clicked(move |b| {
            if let Some(panel) = panel.upgrade() {
                panel.set_reveal_child(false);
            }
            let b = b.clone();
            b.set_sensitive(false);
            let message = message.clone();
            glib::MainContext::default().spawn_local(async move {
                let result =
                    gtk::gio::spawn_blocking(move || finn_session_client::launch(id, None)).await;
                match result {
                    Ok(Ok(())) => message.set_text(""),
                    Ok(Err(e)) => message.set_text(&e.to_string()),
                    Err(_) => message.set_text("The session broker did not respond"),
                }
                b.set_sensitive(true);
            });
        });
        apps.pack_start(&b, true, true, 0);
    }
    flyout.set_halign(Align::Fill);
    flyout.set_valign(Align::Fill);
    flyout.set_transition_type(gtk::RevealerTransitionType::Crossfade);
    flyout.set_transition_duration(finn_ui::motion());
    let (launcher, search) = finn_ui::launcher::start_menu();
    let dock_weak = dock.downgrade();
    flyout.connect_reveal_child_notify(move |panel| {
        let shown = panel.reveals_child();
        if let Some(dock) = dock_weak.upgrade() {
            if shown {
                style(&dock, "launcher-open");
            } else {
                dock.style_context().remove_class("launcher-open");
            }
        }
        if overlay {
            return;
        }
        if let Some(win) = panel.toplevel().and_downcast::<gtk::Window>() {
            if shown {
                win.fullscreen();
            } else {
                win.unfullscreen();
                win.maximize();
            }
        }
    });
    let weak = flyout.downgrade();
    stage.connect_realize(move |s| {
        if let Some(win) = s.toplevel().and_downcast::<gtk::Window>() {
            let weak = weak.clone();
            win.connect_key_press_event(move |_, event| {
                if let Some(panel) = weak.upgrade() {
                    if event.keyval() == gtk::gdk::keys::constants::Escape && panel.reveals_child()
                    {
                        panel.set_reveal_child(false);
                        return glib::Propagation::Stop;
                    }
                }
                glib::Propagation::Proceed
            });
        }
    });
    let wallpaper = gtk::DrawingArea::new();
    let pix = gtk::gdk_pixbuf::Pixbuf::from_read(std::io::Cursor::new(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/apps.png"
    ))))
    .unwrap();
    wallpaper.connect_draw(move |area, c| {
        let (w, h) = (
            area.allocated_width() as f64,
            area.allocated_height() as f64,
        );
        let (iw, ih) = (pix.width() as f64, pix.height() as f64);
        let scale = (w / iw).max(h / ih);
        c.translate((w - iw * scale) / 2., (h - ih * scale) / 2.);
        c.scale(scale, scale);
        c.set_source_pixbuf(&pix, 0., 0.);
        c.source().set_extend(gtk::cairo::Extend::Pad);
        let _ = c.paint();
        glib::Propagation::Stop
    });
    let content = Overlay::new();
    content.add(&wallpaper);
    content.add_overlay(&launcher);
    flyout.add(&content);
    stage.add_overlay(&flyout);
    for (asset, active, name) in [
        ("Search01", "open-194", "Search"),
        ("Home", "open-189", "Applications"),
        ("ViewOpenWindows", "open-186", "Windows"),
    ] {
        let button = switching_icon(asset, active, name, &flyout);
        if name == "Windows" {
            crate::overlay::overview(&button, &flyout);
        } else {
            let reveal = flyout.clone();
            let entry = search.clone();
            button.connect_clicked(move |_| {
                reveal.set_reveal_child(name == "Search" || !reveal.reveals_child());
                if name == "Search" {
                    entry.grab_focus();
                }
            });
        }
        menu.pack_start(&button, true, true, 0);
    }
    device_status(&devices, &flyout);
    stage.add_overlay(&dock);
}
pub fn screen(id: &str) -> Overlay {
    let stage = Overlay::new();
    match id {
        "shell" => {
            stage.add(&gtk::DrawingArea::new());
            desktop(&stage, true);
        }
        "desktop" | "lock-preview" | "wallpaper" => {
            stage.add(&wallpaper(id == "lock-preview"));
            if id == "desktop" {
                desktop(&stage, false)
            } else if id == "lock-preview" {
                lock(&stage)
            }
        }
        "setup-preview" => crate::setup::populate(&stage),
        "boot-preview" => {
            let bg = Box::new(Vertical, 0);
            style(&bg, "boot");
            stage.add(&bg);
            boot(&stage);
        }
        _ => {
            eprintln!("Unknown application {id}");
            std::process::exit(2)
        }
    }
    stage
}
