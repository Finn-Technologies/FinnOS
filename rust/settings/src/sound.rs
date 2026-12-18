use gtk::{glib, prelude::*, Box, Button, Label, Orientation, Scale};
use std::{
    cell::Cell,
    process::Command,
    rc::Rc,
    sync::mpsc::{channel, RecvTimeoutError},
    time::Duration,
};

const SINK: &str = "@DEFAULT_AUDIO_SINK@";

enum Action {
    Volume(f64),
    Toggle,
}

fn run(args: &[&str]) -> Result<String, &'static str> {
    let output = Command::new("wpctl")
        .env("LC_ALL", "C")
        .args(args)
        .output()
        .map_err(|_| "Cannot run wpctl")?;
    if !output.status.success() {
        return Err("Cannot access the default audio output");
    }
    String::from_utf8(output.stdout).map_err(|_| "Invalid audio response")
}

fn read_output() -> Result<(f64, bool), &'static str> {
    let text = run(&["get-volume", SINK])?;
    parse(&text)
}
fn parse(text: &str) -> Result<(f64, bool), &'static str> {
    let error = "Unknown audio output state";
    let mut fields = text.split_whitespace();
    if fields.next() != Some("Volume:") {
        return Err(error);
    }
    let level = fields
        .next()
        .and_then(|s| s.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0)
        .ok_or(error)?;
    let muted = match fields.next() {
        Some("[MUTED]") => true,
        None => false,
        _ => return Err(error),
    };
    if fields.next().is_some() || !(level * 100.).is_finite() {
        return Err(error);
    }
    Ok((level * 100.0, muted))
}

pub fn page() -> Box {
    let page = Box::new(Orientation::Vertical, 16);
    let alerts = Box::new(Orientation::Vertical, 0);
    finn_ui::style(&alerts, "alerts");
    for title in [
        "Alert sound",
        "Alert volume",
        "Play sound on startup",
        "Play UI sound effects",
        "Play feedback when volume is changed",
    ] {
        let line = Box::new(Orientation::Horizontal, 10);
        line.set_height_request(32);
        line.pack_start(&finn_ui::label(title), true, true, 0);
        // No interface sound service ships in the image. Never infer an enabled state.
        match title {
            "Alert sound" => {
                line.add(&Label::new(Some("Unavailable")));
                line.add(&finn_ui::symbol("chevrons-left-right"));
                line.add(&finn_ui::symbol("play"));
            }
            "Alert volume" => {
                line.add(&finn_ui::symbol("volume-min"));
                let track = gtk::Separator::new(Orientation::Horizontal);
                track.set_width_request(150);
                track.set_valign(gtk::Align::Center);
                line.add(&track);
                line.add(&finn_ui::symbol("volume-max"));
            }
            _ => {
                let unavailable = Label::new(Some("Unavailable"));
                finn_ui::style(&unavailable, "caption");
                line.add(&unavailable);
            }
        }
        alerts.add(&line);
    }
    alerts.set_sensitive(false);
    page.add(&alerts);
    let card = Box::new(Orientation::Vertical, 12);
    card.style_context().add_class("card");
    page.add(&card);
    let row = Box::new(Orientation::Horizontal, 12);
    row.add(&Label::new(Some("Output volume")));
    let status = Label::new(Some("Checking audio output…"));
    row.pack_end(&status, false, false, 0);
    card.add(&row);

    let controls = Box::new(Orientation::Horizontal, 12);
    controls.set_no_show_all(true);
    let volume = Scale::with_range(Orientation::Horizontal, 0., 100., 1.);
    volume.set_draw_value(false);
    volume.set_hexpand(true);
    let mute = Button::new();
    controls.add(&volume);
    controls.add(&mute);
    card.add(&controls);
    controls.set_sensitive(false);

    let (send, receive) = channel();
    let (report, updates) = channel();
    std::thread::spawn(move || {
        let mut state = read_output();
        while report.send(state).is_ok() {
            let action = receive.recv_timeout(Duration::from_secs(2));
            let result = match action {
                Ok(Action::Volume(value)) => {
                    run(&["set-volume", SINK, &format!("{value:.0}%")]).map(|_| ())
                }
                Ok(Action::Toggle) => run(&["set-mute", SINK, "toggle"]).map(|_| ()),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => Ok(()),
            };
            state = result.and_then(|_| read_output());
        }
    });

    // Coalesce drag events so each pointer movement doesn't spawn a process.
    let pending = Rc::new(Cell::new(None));
    let changing = Rc::new(Cell::new(false));
    volume.connect_value_changed({
        let pending = pending.clone();
        let changing = changing.clone();
        move |scale| {
            if !changing.get() {
                pending.set(Some(scale.value()));
            }
        }
    });
    mute.connect_clicked({
        let send = send.clone();
        move |_| {
            let _ = send.send(Action::Toggle);
        }
    });

    let weak_page = page.downgrade();
    glib::timeout_add_local(Duration::from_millis(100), move || {
        if weak_page.upgrade().is_none() {
            return glib::ControlFlow::Break;
        }
        let requested = pending.take();
        if let Some(value) = requested {
            let _ = send.send(Action::Volume(value));
        }
        if let Some(state) = updates.try_iter().last() {
            controls.set_sensitive(state.is_ok());
            match state {
                Ok((level, muted)) => {
                    status.set_text(&format!("{level:.0}%"));
                    mute.set_label(if muted { "Unmute" } else { "Mute" });
                    if requested.is_none() {
                        changing.set(true);
                        volume.set_range(0., level.max(100.));
                        volume.set_value(level);
                        changing.set(false);
                    }
                    volume.show();
                    mute.show();
                    controls.show();
                }
                Err(message) => {
                    controls.hide();
                    status.set_text(message);
                }
            }
        }
        glib::ControlFlow::Continue
    });
    page
}

#[test]
fn sink_readings() {
    assert_eq!(parse("Volume: 0.75 [MUTED]"), Ok((75., true)));
    for s in [
        "Volume: NaN",
        "Volume: -1",
        "Volume: 0.3 [MUTED] extra",
        "Volume: 1e308",
    ] {
        assert!(parse(s).is_err());
    }
}
