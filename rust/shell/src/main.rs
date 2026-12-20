//! FinnOS Rust System UI Shell (`finn-shell-rs`).
//!
//! CLI modes (default `shell`):
//! - `shell`: transparent fullscreen Wayland overlay with 4-pill frosted dock,
//!   click-through input mask, live `blur-rects.tsv` publishing, Apps Launcher,
//!   Control Center, Search Spotlight, Calendar, Window Switcher, and Notifications.
//! - `desktop`: maximized standalone desktop preview with embedded live-theme wallpaper.
//! - `wallpaper`: wallpaper viewer following `/var/lib/finn/settings` + `~/.config/finn/settings`.
//! - `lock-preview`: 1:1 Figma `84:389` non-auth lock screen preview.
//! - `lock`: real lock screen wired to `/run/finn/login.sock` (`finn-login-auth`).
//! - `boot-preview`: 1:1 Figma `84:372` boot splash animation.
//! - `setup-preview`: 1:1 Figma `36:2` First Time Setup (all 4 screens + Cairo desk lamp).
//! - `recovery`: read-only drive diagnostics & pure-Rust SHA-512 verification UI.

mod assets;
mod boot;
mod calc;
mod control_center;
mod dock;
mod flyouts;
mod hardware;
mod launcher;
mod lock;
mod notifications;
mod recovery;
mod search;
mod setup;
mod state;

use dock::ActiveSurface;
use finn_ui::{
    glass::{BlurPublisher, BlurRect},
    media, preferences,
};
use gtk::{
    cairo::{self, RectangleInt, Region},
    gdk, glib, prelude::*, Align, DrawingArea, EventBox, Label, Overlay, Widget, Window, WindowType,
};
use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::Rc,
    time::Duration,
};

const SHELL_CSS: &str = r#"
window.shell-transparent, .shell-transparent {
    background: transparent;
    border: none;
    box-shadow: none;
}
.shell-dark { color: #ffffff; }
.shell-light { color: #000000; }
.shell-dark-mute { color: rgba(255, 255, 255, 0.70); }
.shell-light-mute { color: rgba(0, 0, 0, 0.62); }
.shell-dock-clock { font-family: "Fixel Display", sans-serif; font-size: 16px; }
.shell-pill-text { font-family: "Fixel Display", sans-serif; font-size: 16px; }
.shell-launcher-label {
    font-family: "Fixel Display", sans-serif;
    font-size: 16px;
    color: #ffffff;
    text-shadow: 0 1px 3px rgba(0, 0, 0, 0.35);
}
.shell-launcher-status {
    font-family: "Fixel Display", sans-serif;
    font-size: 14px;
    color: rgba(255, 255, 255, 0.85);
}
.shell-entry, .shell-lock-entry {
    background: transparent;
    border: none;
    box-shadow: none;
    outline: none;
    min-height: 0;
    padding: 0;
}
.shell-entry { font-family: "Fixel Display", sans-serif; font-size: 16px; }
.shell-entry.shell-dark { caret-color: #ffffff; }
.shell-entry.shell-light { caret-color: #000000; }
.shell-lock-entry { font-family: "Fixel Display", sans-serif; font-size: 14px; }
.shell-cc-title { font-family: "Fixel Display", sans-serif; font-size: 14px; font-weight: 500; }
.shell-cc-sub { font-family: "Fixel Display", sans-serif; font-size: 12px; }
.shell-cc-media-title { font-family: "Fixel Display", sans-serif; font-size: 12px; font-weight: 500; }
.shell-cc-media-sub { font-family: "Fixel Display", sans-serif; font-size: 12px; }
.shell-cc-media-time { font-family: "Fixel Display", sans-serif; font-size: 9px; }
.shell-search-heading { font-family: "Fixel Display", sans-serif; font-size: 14px; }
.shell-search-app { font-family: "Fixel Display", sans-serif; font-size: 13px; }
.shell-search-chip { font-family: "Fixel Display", sans-serif; font-size: 14px; }
.shell-search-calc { font-family: "Fixel Display", sans-serif; font-size: 20px; font-weight: 600; }
.shell-flyout-title { font-family: "Fixel Display", sans-serif; font-size: 15px; font-weight: 600; }
.shell-lock-date { font-family: "Fixel Display", sans-serif; font-size: 24px; }
.shell-lock-time { font-family: "Fixel Display", sans-serif; font-size: 64px; }
.shell-lock-user { font-family: "Fixel Display", sans-serif; font-size: 20px; }
.shell-lock-feedback { font-family: "Fixel Display", sans-serif; font-size: 13px; }
.shell-oobe-brand { font-family: "Fixel Display", sans-serif; font-size: 20px; }
.shell-oobe-title { font-family: "Fixel Display", sans-serif; font-size: 24px; }
.shell-oobe-hint { font-family: "Fixel Display", sans-serif; font-size: 14px; }
.shell-oobe-pill-label { font-family: "Fixel Display", sans-serif; font-size: 15px; font-weight: 500; }
.shell-oobe-choice { font-family: "Fixel Display", sans-serif; font-size: 18px; }
.shell-oobe-list, .shell-oobe-list row { background: transparent; }
.shell-oobe-list row { border-radius: 10px; margin-bottom: 8px; }
.shell-oobe-list row:selected { background: #ffffff; color: #000000; }
.shell-scroll, .shell-scroll viewport { background: transparent; border: none; }
.shell-calendar { background: transparent; border: none; }
.shell-calendar:selected {
    background-color: #0066db;
    color: #ffffff;
    border-radius: 6px;
}
.shell-status-toast {
    font-family: "Fixel Display", sans-serif;
    font-size: 13px;
    color: #ffffff;
    background: rgba(20, 22, 28, 0.78);
    border-radius: 10px;
    padding: 6px 12px;
}
"#;

fn install_shell_css() {
    let provider = gtk::CssProvider::new();
    provider
        .load_from_data(SHELL_CSS.as_bytes())
        .expect("invalid shell CSS");
    if let Some(screen) = gdk::Screen::default() {
        gtk::StyleContext::add_provider_for_screen(
            &screen,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }
}

fn build_wallpaper(lock_mode: bool) -> Overlay {
    let ov = Overlay::new();
    let area = DrawingArea::new();
    ov.add(&area);

    let warn = Label::new(None);
    warn.set_no_show_all(true);
    warn.set_halign(Align::Center);
    warn.set_valign(Align::Center);
    warn.style_context().add_class("shell-status-toast");
    ov.add_overlay(&warn);

    let light_pb = assets::load_embedded_png(assets::DESKTOP_LIGHT_PNG);
    let dark_pb = assets::load_embedded_png(assets::DESKTOP_DARK_PNG);
    let custom_pb: Rc<RefCell<Option<gtk::gdk_pixbuf::Pixbuf>>> = Rc::new(RefCell::new(None));

    let c_draw = custom_pb.clone();
    area.connect_draw(move |w, cr| {
        let width = f64::from(w.allocated_width());
        let height = f64::from(w.allocated_height());
        if let Some(ref pb) = *c_draw.borrow() {
            assets::paint_cover(cr, pb, width, height, 1.0);
        } else if assets::is_dark() && !lock_mode {
            if let Some(ref pb) = dark_pb {
                assets::paint_cover(cr, pb, width, height, 1.0);
            }
        } else if let Some(ref pb) = light_pb {
            assets::paint_cover(cr, pb, width, height, 1.0);
        }
        glib::Propagation::Stop
    });
    preferences::repaint_on_change(&area);

    let mut last_key = None;
    let weak_area = area.downgrade();
    let mut refresh = move || {
        let Some(a) = weak_area.upgrade() else {
            return glib::ControlFlow::Break;
        };
        let path = state::configured_wallpaper(lock_mode);
        let modified = path
            .as_ref()
            .and_then(|p| p.metadata().ok())
            .and_then(|m| m.modified().ok());
        let key = (path, modified);
        if last_key.as_ref() != Some(&key) {
            warn.hide();
            let loaded = key.0.as_deref().and_then(|p: &Path| match media::load_image_file(p) {
                Ok(pb) => Some(pb),
                Err(err) => {
                    warn.set_text(&format!("Wallpaper unavailable — {err}"));
                    warn.show();
                    None
                }
            });
            *custom_pb.borrow_mut() = loaded;
            a.queue_draw();
            last_key = Some(key);
        }
        glib::ControlFlow::Continue
    };
    let _ = refresh();
    glib::timeout_add_seconds_local(3, refresh);
    ov
}

fn widget_blur_rect(win: &Window, w: &Widget, radius: i32) -> Option<BlurRect> {
    if !w.is_visible() {
        return None;
    }
    let (x, y) = w.translate_coordinates(win, 0, 0)?;
    let (width, height) = (w.allocated_width(), w.allocated_height());
    if width <= 1 || height <= 1 {
        return None;
    }
    Some(BlurRect::new(x, y, width, height, radius, 1.0))
}

fn build_shell_stage(win: &Window, overlay_mode: bool) -> Overlay {
    let stage = Overlay::new();
    if overlay_mode {
        // Transparent base widget so compositor shows live desktop windows behind the shell.
        let clear = DrawingArea::new();
        clear.connect_draw(|_, _| glib::Propagation::Stop);
        stage.add(&clear);
    } else {
        stage.add(&build_wallpaper(false));
    }

    // Transparent click-catcher behind active flyouts so clicking outside dismisses cleanly.
    let catcher = EventBox::new();
    catcher.set_no_show_all(true);
    catcher.set_visible(false);
    catcher.set_visible_window(false);
    catcher.add_events(gdk::EventMask::BUTTON_PRESS_MASK);
    stage.add_overlay(&catcher);

    // Status toast pill above dock for honest error feedback (e.g. session broker or hardware failure).
    let status_lbl = Label::new(None);
    status_lbl.set_no_show_all(true);
    status_lbl.set_visible(false);
    status_lbl.set_halign(Align::Center);
    status_lbl.set_valign(Align::End);
    status_lbl.set_margin_bottom(76);
    status_lbl.style_context().add_class("shell-status-toast");
    let show_status = {
        let lbl = status_lbl.clone();
        let gen = Rc::new(Cell::new(0u64));
        Rc::new(move |msg: String| {
            let ticket = gen.get().wrapping_add(1);
            gen.set(ticket);
            if msg.is_empty() {
                lbl.hide();
                return;
            }
            lbl.set_text(&msg);
            lbl.show();
            let weak = lbl.downgrade();
            let g2 = gen.clone();
            glib::timeout_add_seconds_local_once(4, move || {
                if g2.get() == ticket {
                    if let Some(l) = weak.upgrade() {
                        l.hide();
                    }
                }
            });
        })
    };

    let active_surface = Rc::new(Cell::new(ActiveSurface::None));
    let publisher = Rc::new(BlurPublisher::system());
    let sync_masks_slot: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let switch_slot: Rc<RefCell<Option<Rc<dyn Fn(ActiveSurface)>>>> = Rc::new(RefCell::new(None));

    let trigger_switch = {
        let slot = switch_slot.clone();
        move |target: ActiveSurface| {
            if let Some(f) = slot.borrow().as_ref() {
                f(target);
            }
        }
    };
    let close_all = {
        let slot = switch_slot.clone();
        move || {
            if let Some(f) = slot.borrow().as_ref() {
                f(ActiveSurface::None);
            }
        }
    };

    let dock_widgets = dock::build(trigger_switch.clone(), {
        let ss = show_status.clone();
        move |m| ss(m)
    });

    let launcher_surf = launcher::build(close_all.clone(), {
        let ss = show_status.clone();
        move |m| ss(m)
    });
    let cc_share_switch = trigger_switch.clone();
    let cc_surf = control_center::build(
        close_all.clone(),
        {
            let d = dock_widgets.clone();
            move |hw| d.set_hardware(hw)
        },
        {
            let ss = show_status.clone();
            move |m| ss(m)
        },
        move || cc_share_switch(ActiveSurface::Share),
    );
    let search_surf = search::build(close_all.clone(), {
        let ss = show_status.clone();
        move |m| ss(m)
    });
    let calendar_surf = flyouts::build_calendar();
    let windows_status = show_status.clone();
    let windows_surf = flyouts::build_window_switcher(close_all.clone(), move |m| windows_status(m));
    let share_status = show_status.clone();
    let share_surf = flyouts::build_share_menu(close_all.clone(), move |m| share_status(m));
    let notif_surf = notifications::build({
        let slot = sync_masks_slot.clone();
        move || {
            if let Some(f) = slot.borrow().as_ref() {
                f();
            }
        }
    });

    // Stack order: launcher -> flyout cards -> notifications -> status toast -> dock.
    stage.add_overlay(&launcher_surf.root);
    stage.add_overlay(&cc_surf.card);
    stage.add_overlay(&search_surf.root);
    stage.add_overlay(&calendar_surf.card);
    stage.add_overlay(&windows_surf.card);
    stage.add_overlay(&share_surf.card);
    stage.add_overlay(&notif_surf.root);
    stage.add_overlay(&status_lbl);
    stage.set_overlay_pass_through(&status_lbl, true);
    stage.add_overlay(&dock_widgets.root);

    let sync_masks: Rc<dyn Fn()> = {
        let weak_win = win.downgrade();
        let active = active_surface.clone();
        let dock_w = dock_widgets.clone();
        let launcher_s = launcher_surf.clone();
        let cc_s = cc_surf.clone();
        let search_s = search_surf.clone();
        let cal_s = calendar_surf.clone();
        let win_s = windows_surf.clone();
        let share_s = share_surf.clone();
        let notif_s = notif_surf.clone();
        let pub_ref = publisher.clone();
        Rc::new(move || {
            if !overlay_mode {
                return;
            }
            let Some(w) = weak_win.upgrade() else {
                return;
            };
            if !w.is_realized() {
                return;
            }

            let cur = active.get();
            let mut rects = Vec::new();
            let input_region = Region::create();

            // 1. Always publish & expose all 4 dock pills.
            for pill in dock_w.pill_widgets() {
                if let Some(br) = widget_blur_rect(&w, pill, 12) {
                    let _ = input_region.union_rectangle(&RectangleInt::new(br.x, br.y, br.w, br.h));
                    rects.push(br);
                }
            }

            // 2. Publish visible notification cards (also clickable when no flyout is open).
            for nw in notif_s.active_widgets() {
                if let Some(br) = widget_blur_rect(&w, &nw, 20) {
                    let _ = input_region.union_rectangle(&RectangleInt::new(br.x, br.y, br.w, br.h));
                    rects.push(br);
                }
            }

            // 3. Publish active flyout / spotlight / launcher frosted glass surfaces.
            match cur {
                ActiveSurface::ControlCenter => {
                    if let Some(br) = widget_blur_rect(&w, cc_s.blur_widget(), 12) {
                        rects.push(br);
                    }
                }
                ActiveSurface::Search => {
                    let [pill, card] = search_s.blur_widgets();
                    if let Some(br) = widget_blur_rect(&w, pill, 22) {
                        rects.push(br);
                    }
                    if let Some(br) = widget_blur_rect(&w, card, 12) {
                        rects.push(br);
                    }
                }
                ActiveSurface::Calendar => {
                    if let Some(br) = widget_blur_rect(&w, cal_s.blur_widget(), 12) {
                        rects.push(br);
                    }
                }
                ActiveSurface::Windows => {
                    if let Some(br) = widget_blur_rect(&w, win_s.blur_widget(), 12) {
                        rects.push(br);
                    }
                }
                ActiveSurface::Share => {
                    if let Some(br) = widget_blur_rect(&w, share_s.blur_widget(), 12) {
                        rects.push(br);
                    }
                }
                ActiveSurface::Apps => {
                    for pill in launcher_s.top_pills() {
                        if let Some(br) = widget_blur_rect(&w, pill, 22) {
                            rects.push(br);
                        }
                    }
                }
                ActiveSurface::None => {}
            }

            w.input_shape_combine_region(if cur == ActiveSurface::None {
                Some(&input_region)
            } else {
                None
            });
            state::publish_blur_rects(&pub_ref, &rects);
        })
    };
    *sync_masks_slot.borrow_mut() = Some(sync_masks.clone());

    let set_surface: Rc<dyn Fn(ActiveSurface)> = {
        let active = active_surface.clone();
        let dock_w = dock_widgets.clone();
        let launcher_s = launcher_surf.clone();
        let cc_s = cc_surf.clone();
        let search_s = search_surf.clone();
        let cal_s = calendar_surf.clone();
        let win_s = windows_surf.clone();
        let share_s = share_surf.clone();
        let catcher_w = catcher.clone();
        let sync = sync_masks.clone();
        Rc::new(move |requested: ActiveSurface| {
            let cur = active.get();
            let next = if requested == cur {
                ActiveSurface::None
            } else {
                requested
            };
            active.set(next);
            dock_w.set_active(next);
            catcher_w.set_visible(next != ActiveSurface::None && next != ActiveSurface::Apps);

            launcher_s.set_open(next == ActiveSurface::Apps);
            cc_s.set_open(next == ActiveSurface::ControlCenter);
            search_s.set_open(next == ActiveSurface::Search);
            cal_s.set_open(next == ActiveSurface::Calendar);
            win_s.set_open(next == ActiveSurface::Windows);
            share_s.set_open(next == ActiveSurface::Share);

            if overlay_mode && next == ActiveSurface::None && cur != ActiveSurface::None {
                let _ = state::send_window_cmd(&format!("yield-focus {}", std::process::id()));
            }
            // Sync immediately and once more after layout allocation completes.
            sync();
            let sync_later = sync.clone();
            glib::idle_add_local_once(move || sync_later());
        })
    };
    *switch_slot.borrow_mut() = Some(set_surface.clone());

    catcher.connect_button_press_event({
        let set_s = set_surface.clone();
        move |_, ev| {
            if ev.button() == 1 {
                set_s(ActiveSurface::None);
            }
            glib::Propagation::Stop
        }
    });

    win.connect_key_press_event({
        let active = active_surface.clone();
        let set_s = set_surface;
        move |_, ev| {
            if ev.keyval() == gdk::keys::constants::Escape && active.get() != ActiveSurface::None {
                set_s(ActiveSurface::None);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    });

    // Keep compositor blur rects & input shape in step with geometry changes.
    let sync_alloc = sync_masks.clone();
    stage.connect_size_allocate(move |_, _| sync_alloc());
    let sync_map = sync_masks.clone();
    dock_widgets.root.connect_map(move |_| sync_map());
    let sync_unmap = publisher;
    dock_widgets.root.connect_unmap(move |_| {
        let _ = sync_unmap.clear();
    });

    // Live running indicator dots from /run/finn/state/windows.tsv.
    let dock_win = dock_widgets.clone();
    let poll_windows = move || {
        if let Ok(wins) = state::read_windows() {
            dock_win.set_windows(&wins);
        }
        glib::ControlFlow::Continue
    };
    let _ = poll_windows();
    glib::timeout_add_local(Duration::from_millis(750), poll_windows);

    // Sparse background hardware probe so dock icons reflect live Wi-Fi/volume/battery state.
    let dock_hw = dock_widgets;
    let poll_hw = move || {
        let d = dock_hw.clone();
        glib::MainContext::default().spawn_local(async move {
            let snap = gtk::gio::spawn_blocking(hardware::probe_all)
                .await
                .unwrap_or_default();
            d.set_hardware(snap);
        });
        glib::ControlFlow::Continue
    };
    let _ = poll_hw();
    glib::timeout_add_seconds_local(20, poll_hw);

    // Keep blur rects accurate during flyout slide/fade animation.
    let sync_timer = sync_masks;
    let active_t = active_surface;
    glib::timeout_add_local(Duration::from_millis(120), move || {
        if active_t.get() != ActiveSurface::None {
            sync_timer();
        }
        glib::ControlFlow::Continue
    });

    stage
}

fn configure_transparent_overlay(win: &Window) {
    win.set_app_paintable(true);
    if let Some(screen) = GtkWindowExt::screen(win) {
        if let Some(visual) = screen.rgba_visual() {
            win.set_visual(Some(&visual));
        } else {
            eprintln!("Warning: RGBA visual unavailable; overlay transparency may fail.");
        }
    }
    win.style_context().add_class("shell-transparent");
    win.connect_draw(|_, cr| {
        cr.save().ok();
        cr.set_operator(cairo::Operator::Source);
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.0);
        let _ = cr.paint();
        cr.restore().ok();
        glib::Propagation::Proceed
    });
}

fn main() {
    let mode = std::env::args().nth(1).unwrap_or_else(|| "shell".into());
    gtk::init().expect("A graphical session is required");
    finn_ui::theme();
    install_shell_css();

    let win = Window::new(WindowType::Toplevel);
    win.set_decorated(false);
    win.set_default_size(1280, 832);
    win.connect_destroy(|_| gtk::main_quit());

    match mode.as_str() {
        "shell" => {
            win.set_title("FinnOS Shell");
            configure_transparent_overlay(&win);
            win.fullscreen();
            let stage = build_shell_stage(&win, true);
            win.add(&stage);
        }
        "desktop" => {
            win.set_title("FinnOS Desktop");
            win.maximize();
            let stage = build_shell_stage(&win, false);
            win.add(&stage);
        }
        "wallpaper" => {
            win.set_title("FinnOS Wallpaper");
            win.fullscreen();
            win.add(&build_wallpaper(false));
        }
        "lock-preview" | "lock" => {
            let preview_only = mode == "lock-preview";
            win.set_title(if preview_only {
                "FinnOS Lock Screen Preview"
            } else {
                "FinnOS Lock Screen"
            });
            win.fullscreen();
            let stage = Overlay::new();
            stage.add(&build_wallpaper(true));
            lock::build(&stage, preview_only);
            if preview_only {
                win.connect_key_press_event(|w, ev| {
                    if ev.keyval() == gdk::keys::constants::Escape {
                        w.close();
                    }
                    glib::Propagation::Proceed
                });
            }
            win.add(&stage);
        }
        "boot-preview" => {
            win.set_title("FinnOS Boot Preview");
            win.fullscreen();
            let stage = Overlay::new();
            boot::build(&stage);
            win.connect_key_press_event(|w, ev| {
                if ev.keyval() == gdk::keys::constants::Escape {
                    w.close();
                }
                glib::Propagation::Proceed
            });
            win.add(&stage);
        }
        "setup-preview" => {
            win.set_title("FinnOS Setup Preview");
            win.fullscreen();
            let stage = Overlay::new();
            setup::build(&stage);
            win.connect_key_press_event(|w, ev| {
                if ev.keyval() == gdk::keys::constants::Escape {
                    w.close();
                }
                glib::Propagation::Proceed
            });
            win.add(&stage);
        }
        "recovery" => {
            win.set_title("FinnOS Recovery");
            win.set_default_size(960, 620);
            win.add(&recovery::build());
        }
        other => {
            eprintln!(
                "Unknown mode '{other}'. Expected one of: shell, desktop, wallpaper, lock-preview, lock, boot-preview, setup-preview, recovery"
            );
            std::process::exit(2);
        }
    }

    win.show_all();
    gtk::main();
}
