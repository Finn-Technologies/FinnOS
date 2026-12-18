//! 1:1 Figma Lock Screen (`84:389`).
//!
//! - `lock-preview`: explicitly non-auth preview with disabled password field & power buttons.
//! - `lock`: authenticates strictly against `/run/finn/login.sock` using
//!   `finn_system::login_protocol` (zero fake auth!). Refuses unlock loudly if the PAM
//!   helper socket is unreachable.

use crate::{assets, state};
use finn_system::login_protocol::{self, Reply, LOGIN_SOCKET_PATH};
use finn_ui::{glass::rounded_rect_path, preferences};
use gtk::{gdk, glib, prelude::*, Align, Box, DrawingArea, Entry, EventBox, Label, Orientation, Overlay};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    time::Duration,
};

fn zeroize(bytes: &mut [u8]) {
    for b in bytes {
        unsafe {
            std::ptr::write_volatile(b, 0);
        }
    }
    std::sync::atomic::fence(std::sync::atomic::Ordering::SeqCst);
}

fn send_auth_request(username: &str, password: &mut Vec<u8>) -> Result<Reply, String> {
    if password.len() > login_protocol::MAX_PASSWORD_BYTES {
        zeroize(password);
        return Err("Password exceeds maximum length".into());
    }
    let header = format!("AUTH {username} {}\n", password.len());
    login_protocol::parse_request_header(&header)?;

    let mut stream = UnixStream::connect(LOGIN_SOCKET_PATH)
        .map_err(|e| format!("Authentication service unavailable ({LOGIN_SOCKET_PATH}): {e}"))?;
    let timeout = Some(Duration::from_secs(10));
    let _ = stream.set_read_timeout(timeout);
    let _ = stream.set_write_timeout(timeout);

    stream
        .write_all(header.as_bytes())
        .and_then(|_| stream.write_all(password))
        .and_then(|_| stream.flush())
        .map_err(|e| {
            zeroize(password);
            format!("Failed to send authentication request: {e}")
        })?;
    zeroize(password);

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|e| format!("Failed reading authentication reply: {e}"))?;
    let (reply, code) = Reply::parse(&line);
    if reply == Reply::Locked {
        return Err(format!("Account locked. Try again in {code}s."));
    }
    Ok(reply)
}

fn send_power_request(action: &str) -> Result<Reply, String> {
    let header = format!("POWER {action}\n");
    login_protocol::parse_request_header(&header)?;
    let mut stream = UnixStream::connect(LOGIN_SOCKET_PATH)
        .map_err(|e| format!("Login helper unavailable ({LOGIN_SOCKET_PATH}): {e}"))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    stream
        .write_all(header.as_bytes())
        .and_then(|_| stream.flush())
        .map_err(|e| format!("Failed to send power request: {e}"))?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader
        .read_line(&mut line)
        .map_err(|e| format!("Failed reading power reply: {e}"))?;
    Ok(Reply::parse(&line).0)
}

pub fn build(stage: &Overlay, preview_only: bool) {
    let date = Label::new(None);
    date.style_context().add_class("shell-lock-date");
    date.set_halign(Align::Center);
    date.set_valign(Align::Start);
    date.set_margin_top(124);

    let time = Label::new(None);
    time.style_context().add_class("shell-lock-time");
    time.set_halign(Align::Center);
    time.set_valign(Align::Start);
    time.set_margin_top(161);

    let apply_fg = {
        let d = date.clone();
        let t = time.clone();
        move |dark: bool| {
            let cls = if dark { "shell-dark" } else { "shell-light" };
            let old = if dark { "shell-light" } else { "shell-dark" };
            for l in [&d, &t] {
                l.style_context().add_class(cls);
                l.style_context().remove_class(old);
            }
        }
    };
    apply_fg(assets::is_dark());
    preferences::subscribe_widget(&date, move |_, p| apply_fg(p.dark));

    let weak_date = date.downgrade();
    let weak_time = time.downgrade();
    let tick = move || {
        let (Some(d), Some(t)) = (weak_date.upgrade(), weak_time.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        if let Ok(now) = glib::DateTime::now_local() {
            if let Ok(ds) = now.format("%A, %-d %B") {
                d.set_text(&ds);
            }
            if let Ok(ts) = now.format("%H:%M") {
                t.set_text(&ts);
            }
        }
        glib::ControlFlow::Continue
    };
    let _ = tick();
    glib::timeout_add_seconds_local(1, tick);

    stage.add_overlay(&date);
    stage.add_overlay(&time);

    // User avatar (60x60 blue gradient) + username (20px)
    let user_col = Box::new(Orientation::Vertical, 15);
    user_col.set_halign(Align::Center);
    user_col.set_valign(Align::End);
    user_col.set_margin_bottom(168);

    let avatar = DrawingArea::new();
    avatar.set_size_request(60, 60);
    avatar.set_halign(Align::Center);
    avatar.connect_draw(|_, cr| {
        assets::paint_avatar(cr, 30.0, 30.0, 60.0);
        glib::Propagation::Proceed
    });

    let username = glib::user_name().to_string_lossy().into_owned();
    let name_lbl = Label::new(Some(&username));
    name_lbl.style_context().add_class("shell-lock-user");
    name_lbl
        .style_context()
        .add_class(if assets::is_dark() { "shell-dark" } else { "shell-light" });
    preferences::subscribe_widget(&name_lbl, |l, p| {
        l.style_context()
            .add_class(if p.dark { "shell-dark" } else { "shell-light" });
        l.style_context()
            .remove_class(if p.dark { "shell-light" } else { "shell-dark" });
    });
    user_col.add(&avatar);
    user_col.add(&name_lbl);
    stage.add_overlay(&user_col);

    // Password pill (174x30, radius 15)
    let pw_box = Box::new(Orientation::Horizontal, 6);
    pw_box.set_size_request(192, 32);
    pw_box.set_halign(Align::Center);
    pw_box.set_valign(Align::End);
    pw_box.set_margin_bottom(115);
    pw_box.set_app_paintable(true);
    pw_box.connect_draw(|w, cr| {
        let cw = f64::from(w.allocated_width());
        let ch = f64::from(w.allocated_height());
        let dark = assets::is_dark();
        rounded_rect_path(cr, 0.25, 0.25, (cw - 0.5).max(0.0), (ch - 0.5).max(0.0), ch * 0.5);
        if dark {
            cr.set_source_rgba(0.18, 0.18, 0.20, 0.65);
        } else {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.65);
        }
        let _ = cr.fill_preserve();
        cr.set_line_width(0.5);
        if dark {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.16);
        } else {
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.06);
        }
        let _ = cr.stroke();
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&pw_box);

    let pw_entry = Entry::new();
    pw_entry.set_has_frame(false);
    pw_entry.set_visibility(false);
    pw_entry.set_placeholder_text(Some("Enter password"));
    pw_entry.set_margin_start(12);
    pw_entry.style_context().add_class("shell-lock-entry");
    pw_entry
        .style_context()
        .add_class(if assets::is_dark() { "shell-dark" } else { "shell-light" });
    preferences::subscribe_widget(&pw_entry, |e, p| {
        e.style_context()
            .add_class(if p.dark { "shell-dark" } else { "shell-light" });
        e.style_context()
            .remove_class(if p.dark { "shell-light" } else { "shell-dark" });
    });

    let submit_eb = EventBox::new();
    submit_eb.set_visible_window(false);
    submit_eb.set_size_request(28, 30);
    submit_eb.set_margin_end(4);
    let submit_ico = DrawingArea::new();
    submit_ico.set_size_request(18, 18);
    submit_ico.set_halign(Align::Center);
    submit_ico.set_valign(Align::Center);
    submit_ico.connect_draw(|w, cr| {
        assets::paint_svg_tinted(
            cr,
            w.upcast_ref(),
            "lock-arrow-right",
            assets::SVG_ARROW_RIGHT,
            0.0,
            0.0,
            18,
            assets::icon_tint(assets::is_dark(), true),
        );
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&submit_ico);
    submit_eb.add(&submit_ico);

    pw_box.pack_start(&pw_entry, true, true, 0);
    pw_box.pack_end(&submit_eb, false, false, 0);
    stage.add_overlay(&pw_box);

    let feedback = Label::new(if preview_only {
        Some("Preview only — authentication disabled")
    } else {
        None
    });
    feedback.set_halign(Align::Center);
    feedback.set_valign(Align::End);
    feedback.set_margin_bottom(86);
    feedback.style_context().add_class("shell-lock-feedback");
    feedback.style_context().add_class(if assets::is_dark() {
        "shell-dark-mute"
    } else {
        "shell-light-mute"
    });
    stage.add_overlay(&feedback);

    // Power pill (75x36, radius 18)
    let power_box = Box::new(Orientation::Horizontal, 10);
    power_box.set_size_request(75, 36);
    power_box.set_halign(Align::Center);
    power_box.set_valign(Align::End);
    power_box.set_margin_bottom(39);
    power_box.set_homogeneous(true);
    power_box.set_app_paintable(true);
    power_box.connect_draw(|w, cr| {
        let cw = f64::from(w.allocated_width());
        let ch = f64::from(w.allocated_height());
        let dark = assets::is_dark();
        rounded_rect_path(cr, 0.25, 0.25, (cw - 0.5).max(0.0), (ch - 0.5).max(0.0), ch * 0.5);
        if dark {
            cr.set_source_rgba(0.18, 0.18, 0.20, 0.65);
        } else {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.65);
        }
        let _ = cr.fill_preserve();
        cr.set_line_width(0.5);
        if dark {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.16);
        } else {
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.06);
        }
        let _ = cr.stroke();
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&power_box);

    for (verb, tooltip, id, svg) in [
        ("reboot", "Restart", "lock-restart", assets::SVG_RESTART),
        ("poweroff", "Shut down", "lock-power", assets::SVG_POWER),
    ] {
        let btn = DrawingArea::new();
        btn.set_size_request(28, 32);
        btn.set_tooltip_text(Some(if preview_only {
            "Preview only — disabled"
        } else {
            tooltip
        }));
        btn.connect_draw(move |w, cr| {
            let cw = f64::from(w.allocated_width());
            let ch = f64::from(w.allocated_height());
            assets::paint_svg_tinted(
                cr,
                w.upcast_ref(),
                id,
                svg,
                (cw - 20.0) * 0.5,
                (ch - 20.0) * 0.5,
                20,
                assets::icon_tint(assets::is_dark(), !preview_only),
            );
            glib::Propagation::Proceed
        });
        if !preview_only {
            btn.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);
            let fb = feedback.clone();
            btn.connect_button_release_event(move |_, ev| {
                if ev.button() == 1 {
                    let fb2 = fb.clone();
                    glib::MainContext::default().spawn_local(async move {
                        let res = gtk::gio::spawn_blocking(move || send_power_request(verb)).await;
                        match res {
                            Ok(Ok(Reply::Ok)) => fb2.set_text(&format!("{tooltip} requested…")),
                            Ok(Ok(other)) => fb2.set_text(&format!("{tooltip} refused: {other:?}")),
                            Ok(Err(e)) => fb2.set_text(&e),
                            Err(_) => fb2.set_text("Login helper did not respond"),
                        }
                    });
                }
                glib::Propagation::Stop
            });
        }
        preferences::repaint_on_change(&btn);
        power_box.pack_start(&btn, true, true, 0);
    }
    stage.add_overlay(&power_box);

    if preview_only {
        pw_box.set_sensitive(false);
        pw_entry.set_sensitive(false);
        power_box.set_sensitive(false);
        pw_box.set_tooltip_text(Some("Preview only — authentication disabled"));
        return;
    }

    // Notify compositor that this lock surface owns focus while locked.
    let _ = state::request_lock_marker();

    // Real authentication flow wired strictly to /run/finn/login.sock.
    let attempt_unlock = {
        let entry = pw_entry.clone();
        let fb = feedback.clone();
        let box_ref = pw_box.clone();
        move || {
            let mut secret = entry.text().as_str().as_bytes().to_vec();
            entry.set_text("");
            if secret.is_empty() {
                fb.set_text("Enter your password");
                return;
            }
            box_ref.set_sensitive(false);
            fb.set_text("Checking password…");
            let user = username.clone();
            let fb2 = fb.clone();
            let box2 = box_ref.clone();
            let entry2 = entry.clone();
            glib::MainContext::default().spawn_local(async move {
                let res = gtk::gio::spawn_blocking(move || send_auth_request(&user, &mut secret)).await;
                box2.set_sensitive(true);
                match res {
                    Ok(Ok(Reply::LoggedIn)) | Ok(Ok(Reply::Ok)) => {
                        let _ = state::request_unlock_marker();
                        if let Some(win) = entry2.toplevel().and_downcast::<gtk::Window>() {
                            win.close();
                        }
                    }
                    Ok(Ok(Reply::AuthFailed)) => {
                        fb2.set_text("Incorrect password");
                        entry2.grab_focus();
                    }
                    Ok(Ok(Reply::PasswordChangeRequired)) => {
                        fb2.set_text("Password change required");
                    }
                    Ok(Ok(other)) => {
                        fb2.set_text(&format!("Unlock refused ({other:?})"));
                    }
                    Ok(Err(e)) => {
                        fb2.set_text(&e);
                    }
                    Err(_) => {
                        fb2.set_text("Authentication request interrupted");
                    }
                }
            });
        }
    };

    let au_enter = attempt_unlock.clone();
    pw_entry.connect_activate(move |_| au_enter());
    submit_eb.add_events(gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK);
    submit_eb.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            attempt_unlock();
        }
        glib::Propagation::Stop
    });
    pw_entry.grab_focus();
}
