//! Standalone translucent glass tabbed terminal (`finn-terminal`) powered by `libc::openpty`
//! and a pure-Rust VT100/ANSI Cairo renderer.

mod pty;
mod vt;

use finn_ui::{
    glass::{rounded_rect_path, GlassWindow, WindowControlsPill},
    preferences,
};
use gtk::{
    cairo, gdk, glib, pango, prelude::*, Box, Button, Clipboard, DrawingArea, EventBox, Label,
    Orientation,
};
use pty::PtySession;
use std::{cell::RefCell, rc::Rc};
use vt::{resolve_rgb, TerminalGrid};

struct TermTab {
    id: u64,
    grid: Rc<RefCell<TerminalGrid>>,
    pty: Option<Rc<PtySession>>,
    area: DrawingArea,
    tab_pill: Box,
    dead: Rc<RefCell<bool>>,
    fd_source: Rc<RefCell<Option<glib::SourceId>>>,
}

fn measure_cell(cr: &cairo::Context, font_pt: f64) -> (f64, f64, f64) {
    cr.select_font_face("monospace", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
    cr.set_font_size(font_pt * 1.333);
    let (height, ascent) = match cr.font_extents() {
        Ok(fe) => (fe.height(), fe.ascent()),
        Err(_) => (font_pt * 1.4, font_pt),
    };
    let cw = match cr.text_extents("M") {
        Ok(te) => te.x_advance().max(6.0),
        Err(_) => (font_pt * 0.78).max(6.0),
    };
    let ch = height.ceil().max(12.0);
    (cw, ch, ascent)
}

fn draw_terminal(
    area: &DrawingArea,
    cr: &cairo::Context,
    grid: &TerminalGrid,
    font_pt: f64,
) {
    let width = f64::from(area.allocated_width());
    let height = f64::from(area.allocated_height());
    let dark = preferences::is_dark();

    // Subtle translucent fill so compositor backdrop blur stays visible behind terminal text.
    let bg = resolve_rgb(vt::Color::DefaultBg, false, dark);
    cr.set_source_rgba(bg.0, bg.1, bg.2, if dark { 0.72 } else { 0.78 });
    cr.rectangle(0.0, 0.0, width, height);
    let _ = cr.fill();

    let (cw, ch, ascent) = measure_cell(cr, font_pt);
    let pad_x = 12.0;
    let pad_y = 8.0;
    let mut buf = [0u8; 4];

    for vy in 0..grid.rows {
        let row = grid.visible_row(vy);
        let y_top = pad_y + vy as f64 * ch;
        let baseline = y_top + ascent;

        for (x, cell) in row.iter().enumerate() {
            let x_left = pad_x + x as f64 * cw;
            let (mut fg, mut bg_c) = (cell.style.fg, cell.style.bg);
            if cell.style.inverse {
                std::mem::swap(&mut fg, &mut bg_c);
            }
            if bg_c != vt::Color::DefaultBg {
                let (r, g, b) = resolve_rgb(bg_c, false, dark);
                cr.set_source_rgba(r, g, b, 0.92);
                cr.rectangle(x_left, y_top, cw + 0.5, ch + 0.5);
                let _ = cr.fill();
            }
            if cell.ch != ' ' && cell.ch != '\0' {
                let weight = if cell.style.bold {
                    cairo::FontWeight::Bold
                } else {
                    cairo::FontWeight::Normal
                };
                let slant = if cell.style.italic {
                    cairo::FontSlant::Italic
                } else {
                    cairo::FontSlant::Normal
                };
                cr.select_font_face("monospace", slant, weight);
                cr.set_font_size(font_pt * 1.333);
                let (r, g, b) = resolve_rgb(fg, true, dark);
                let alpha = if cell.style.dim { 0.62 } else { 1.0 };
                cr.set_source_rgba(r, g, b, alpha);
                cr.move_to(x_left, baseline);
                let _ = cr.show_text(cell.ch.encode_utf8(&mut buf));
                if cell.style.underline {
                    cr.set_line_width(1.0);
                    cr.move_to(x_left, baseline + 2.0);
                    cr.line_to(x_left + cw, baseline + 2.0);
                    let _ = cr.stroke();
                }
                if cell.style.strike {
                    cr.set_line_width(1.0);
                    let mid = y_top + ch * 0.52;
                    cr.move_to(x_left, mid);
                    cr.line_to(x_left + cw, mid);
                    let _ = cr.stroke();
                }
            }
        }
    }

    // Draw cursor when at the bottom of scrollback.
    if grid.scroll_offset == 0 && grid.cursor_visible {
        let cx = pad_x + grid.cursor_x as f64 * cw;
        let cy = pad_y + grid.cursor_y as f64 * ch;
        let accent = preferences::accent_rgba();
        rounded_rect_path(cr, cx, cy + 1.0, cw.max(2.0), (ch - 2.0).max(4.0), 2.0);
        cr.set_source_rgba(accent.0, accent.1, accent.2, 0.78);
        let _ = cr.fill();
    }
}

fn encode_key(ev: &gdk::EventKey, app_cursor: bool) -> Option<Vec<u8>> {
    let state = ev.state();
    let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
    let alt = state.contains(gdk::ModifierType::MOD1_MASK);
    let key = ev.keyval();
    use gdk::keys::constants as k;

    let mut out = match key {
        k::Return | k::KP_Enter => b"\r".to_vec(),
        k::BackSpace => vec![0x7f],
        k::Tab => b"\t".to_vec(),
        k::ISO_Left_Tab => b"\x1b[Z".to_vec(),
        k::Escape => vec![0x1b],
        k::Up => if app_cursor { b"\x1bOA".to_vec() } else { b"\x1b[A".to_vec() },
        k::Down => if app_cursor { b"\x1bOB".to_vec() } else { b"\x1b[B".to_vec() },
        k::Right => if app_cursor { b"\x1bOC".to_vec() } else { b"\x1b[C".to_vec() },
        k::Left => if app_cursor { b"\x1bOD".to_vec() } else { b"\x1b[D".to_vec() },
        k::Home => b"\x1b[H".to_vec(),
        k::End => b"\x1b[F".to_vec(),
        k::Insert => b"\x1b[2~".to_vec(),
        k::Delete => b"\x1b[3~".to_vec(),
        k::Page_Up => b"\x1b[5~".to_vec(),
        k::Page_Down => b"\x1b[6~".to_vec(),
        _ => {
            if ctrl {
                if let Some(ch) = key.to_unicode() {
                    let b = ch.to_ascii_lowercase() as u8;
                    if (b'a'..=b'z').contains(&b) {
                        vec![b - b'a' + 1]
                    } else if b == b'[' {
                        vec![0x1b]
                    } else if b == b'\\' {
                        vec![0x1c]
                    } else if b == b']' {
                        vec![0x1d]
                    } else if b == b' ' {
                        vec![0x00]
                    } else {
                        return None;
                    }
                } else {
                    return None;
                }
            } else if let Some(ch) = key.to_unicode() {
                let mut s = [0u8; 4];
                ch.encode_utf8(&mut s).as_bytes().to_vec()
            } else {
                return None;
            }
        }
    };
    if alt {
        out.insert(0, 0x1b);
    }
    Some(out)
}

fn create_tab(
    id: u64,
    active_id: Rc<RefCell<u64>>,
    on_select: Rc<dyn Fn(u64)>,
    on_close: Rc<dyn Fn(u64)>,
    font_pt: Rc<RefCell<f64>>,
) -> TermTab {
    let grid = Rc::new(RefCell::new(TerminalGrid::new(92, 26)));
    let dead = Rc::new(RefCell::new(false));
    let fd_source: Rc<RefCell<Option<glib::SourceId>>> = Rc::new(RefCell::new(None));

    let pty = match PtySession::spawn(92, 26) {
        Ok(p) => Some(Rc::new(p)),
        Err(e) => {
            grid.borrow_mut()
                .feed_bytes(format!("Failed to start shell PTY: {e}\r\n").as_bytes());
            *dead.borrow_mut() = true;
            None
        }
    };

    let tab_pill = Box::new(Orientation::Horizontal, 6);
    tab_pill.set_size_request(110, 26);
    tab_pill.set_app_paintable(true);
    let act_draw = active_id.clone();
    tab_pill.connect_draw(move |w, cr| {
        let width = f64::from(w.allocated_width());
        let height = f64::from(w.allocated_height());
        let is_active = *act_draw.borrow() == id;
        rounded_rect_path(cr, 0.5, 0.5, width - 1.0, height - 1.0, 6.0);
        if preferences::is_dark() {
            cr.set_source_rgba(1.0, 1.0, 1.0, if is_active { 0.14 } else { 0.05 });
            let _ = cr.fill_preserve();
            cr.set_source_rgba(1.0, 1.0, 1.0, if is_active { 0.18 } else { 0.06 });
        } else {
            cr.set_source_rgba(1.0, 1.0, 1.0, if is_active { 0.85 } else { 0.35 });
            let _ = cr.fill_preserve();
            cr.set_source_rgba(0.0, 0.0, 0.0, if is_active { 0.10 } else { 0.04 });
        }
        cr.set_line_width(0.5);
        let _ = cr.stroke();
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&tab_pill);

    let title_eb = EventBox::new();
    title_eb.set_visible_window(false);
    let tab_label = Label::new(Some("Terminal"));
    tab_label.set_ellipsize(pango::EllipsizeMode::End);
    tab_label.set_max_width_chars(18);
    tab_label.set_margin_start(10);
    title_eb.add(&tab_label);
    let sel_cb = on_select.clone();
    title_eb.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            sel_cb(id);
        }
        glib::Propagation::Stop
    });

    let close_btn = Button::with_label("×");
    close_btn.set_relief(gtk::ReliefStyle::None);
    close_btn.set_margin_end(2);
    let close_cb = on_close.clone();
    close_btn.connect_clicked(move |_| close_cb(id));

    tab_pill.pack_start(&title_eb, true, true, 0);
    tab_pill.pack_end(&close_btn, false, false, 0);

    let area = DrawingArea::new();
    area.set_can_focus(true);
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.add_events(
        gdk::EventMask::KEY_PRESS_MASK
            | gdk::EventMask::SCROLL_MASK
            | gdk::EventMask::BUTTON_PRESS_MASK,
    );

    let g_draw = grid.clone();
    let f_draw = font_pt.clone();
    area.connect_draw(move |a, cr| {
        draw_terminal(a, cr, &g_draw.borrow(), *f_draw.borrow());
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&area);

    // Resize PTY & grid when allocated size changes.
    let g_resize = grid.clone();
    let p_resize = pty.clone();
    let f_resize = font_pt.clone();
    area.connect_size_allocate(move |_, alloc| {
        if let Ok(surf) = cairo::ImageSurface::create(cairo::Format::ARgb32, 16, 16) {
            if let Ok(cr) = cairo::Context::new(&surf) {
                let (cw, ch, _) = measure_cell(&cr, *f_resize.borrow());
                let cols = ((f64::from(alloc.width()) - 24.0) / cw).floor().max(10.0) as usize;
                let rows = ((f64::from(alloc.height()) - 16.0) / ch).floor().max(4.0) as usize;
                g_resize.borrow_mut().resize(cols, rows);
                if let Some(ref p) = p_resize {
                    p.resize(cols as u16, rows as u16);
                }
            }
        }
    });

    // Click focuses terminal area.
    area.connect_button_press_event(|a, _| {
        a.grab_focus();
        glib::Propagation::Proceed
    });

    // Mouse wheel scrollback.
    let g_scroll = grid.clone();
    area.connect_scroll_event(move |a, ev| {
        match ev.direction() {
            gdk::ScrollDirection::Up => g_scroll.borrow_mut().scroll_by(3),
            gdk::ScrollDirection::Down => g_scroll.borrow_mut().scroll_by(-3),
            gdk::ScrollDirection::Smooth => {
                let (_, dy) = ev.delta();
                if dy < -0.1 {
                    g_scroll.borrow_mut().scroll_by(3);
                } else if dy > 0.1 {
                    g_scroll.borrow_mut().scroll_by(-3);
                }
            }
            _ => {}
        }
        a.queue_draw();
        glib::Propagation::Stop
    });

    // Register GLib UNIX FD watch so idle terminal consumes 0% CPU.
    if let Some(ref p) = pty {
        let p_io = p.clone();
        let g_io = grid.clone();
        let a_io = area.clone();
        let lbl_io = tab_label.clone();
        let dead_io = dead.clone();
        let src_id = glib::source::unix_fd_add_local(
            p.master_fd,
            glib::IOCondition::IN | glib::IOCondition::HUP | gdk::glib::IOCondition::ERR,
            move |_, cond| {
                let mut buf = [0u8; 4096];
                let mut eof = false;
                loop {
                    match p_io.read_available(&mut buf) {
                        Ok(Some(0)) => {
                            eof = true;
                            break;
                        }
                        Ok(Some(n)) => {
                            let mut g = g_io.borrow_mut();
                            let prev_title = g.title.clone();
                            g.feed_bytes(&buf[..n]);
                            if g.title != prev_title {
                                lbl_io.set_text(&g.title);
                            }
                        }
                        Ok(None) => break,
                        Err(_) => {
                            eof = true;
                            break;
                        }
                    }
                }
                if eof || cond.contains(glib::IOCondition::HUP) || p_io.try_reap() {
                    g_io.borrow_mut().feed_bytes(b"\r\n[Process exited]\r\n");
                    *dead_io.borrow_mut() = true;
                    a_io.queue_draw();
                    return glib::ControlFlow::Break;
                }
                a_io.queue_draw();
                glib::ControlFlow::Continue
            },
        );
        *fd_source.borrow_mut() = Some(src_id);
    }

    TermTab {
        id,
        grid,
        pty,
        area,
        tab_pill,
        dead,
        fd_source,
    }
}

fn copy_active(tabs: &Rc<RefCell<Vec<TermTab>>>, active_id: u64) {
    if let Some(tab) = tabs.borrow().iter().find(|t| t.id == active_id) {
        let text = tab.grid.borrow().screen_text();
        let cb = Clipboard::get(&gdk::SELECTION_CLIPBOARD);
        cb.set_text(&text);
    }
}

fn paste_active(tabs: &Rc<RefCell<Vec<TermTab>>>, active_id: u64) {
    let cb = Clipboard::get(&gdk::SELECTION_CLIPBOARD);
    if let Some(text) = cb.wait_for_text() {
        if let Some(tab) = tabs.borrow().iter().find(|t| t.id == active_id) {
            if let Some(ref p) = tab.pty {
                tab.grid.borrow_mut().scroll_to_bottom();
                p.write_all(text.as_bytes());
            }
        }
    }
}

fn build_ui(app: &gtk::Application) {
    finn_ui::theme();

    let glass_win = GlassWindow::new("Terminal", 820, 520, 12.0);
    glass_win.set_tint_alpha(0.68);
    glass_win.window().set_application(Some(app));

    let root = Box::new(Orientation::Vertical, 0);

    // Sleek top glass tab bar.
    let hdr_eb = EventBox::new();
    hdr_eb.set_visible_window(false);
    let topbar = Box::new(Orientation::Horizontal, 6);
    topbar.set_margin_start(10);
    topbar.set_margin_end(10);
    topbar.set_margin_top(6);
    topbar.set_margin_bottom(6);

    let tabs_bar = Box::new(Orientation::Horizontal, 6);
    let add_btn = Button::with_label("+");
    add_btn.set_relief(gtk::ReliefStyle::None);
    add_btn.set_tooltip_text(Some("New Tab"));

    let zoom_out = Button::with_label("A−");
    zoom_out.set_relief(gtk::ReliefStyle::None);
    zoom_out.set_tooltip_text(Some("Decrease font size"));
    let zoom_in = Button::with_label("A+");
    zoom_in.set_relief(gtk::ReliefStyle::None);
    zoom_in.set_tooltip_text(Some("Increase font size"));
    let copy_btn = Button::with_label("Copy");
    copy_btn.set_relief(gtk::ReliefStyle::None);
    let paste_btn = Button::with_label("Paste");
    paste_btn.set_relief(gtk::ReliefStyle::None);
    let controls = WindowControlsPill::new(glass_win.window());

    topbar.pack_start(&tabs_bar, false, false, 0);
    topbar.pack_start(&add_btn, false, false, 0);
    let spacer = Box::new(Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    topbar.pack_start(&spacer, true, true, 0);
    topbar.pack_start(&zoom_out, false, false, 0);
    topbar.pack_start(&zoom_in, false, false, 0);
    topbar.pack_start(&copy_btn, false, false, 0);
    topbar.pack_start(&paste_btn, false, false, 0);
    topbar.pack_end(controls.widget(), false, false, 0);
    hdr_eb.add(&topbar);
    GlassWindow::attach_drag_handle(glass_win.window(), &hdr_eb);

    let stack = gtk::Stack::new();
    stack.set_hexpand(true);
    stack.set_vexpand(true);

    let tabs: Rc<RefCell<Vec<TermTab>>> = Rc::new(RefCell::new(Vec::new()));
    let next_id = Rc::new(RefCell::new(1u64));
    let active_id = Rc::new(RefCell::new(0u64));
    let font_pt = Rc::new(RefCell::new(11.0_f64));

    let select_tab: Rc<dyn Fn(u64)> = {
        let st = stack.clone();
        let act = active_id.clone();
        let ts = tabs.clone();
        Rc::new(move |id: u64| {
            *act.borrow_mut() = id;
            st.set_visible_child_name(&format!("tab-{id}"));
            for t in ts.borrow().iter() {
                t.tab_pill.queue_draw();
                if t.id == id {
                    t.area.grab_focus();
                }
            }
        })
    };

    let close_tab_slot: Rc<RefCell<Option<Rc<dyn Fn(u64)>>>> = Rc::new(RefCell::new(None));
    let add_tab: Rc<dyn Fn()> = {
        let ts = tabs.clone();
        let nid = next_id.clone();
        let act = active_id.clone();
        let tb = tabs_bar.clone();
        let st = stack.clone();
        let sel = select_tab.clone();
        let cls_slot = close_tab_slot.clone();
        let fp = font_pt.clone();
        Rc::new(move || {
            let id = {
                let mut n = nid.borrow_mut();
                let cur = *n;
                *n += 1;
                cur
            };
            let on_close: Rc<dyn Fn(u64)> = {
                let slot = cls_slot.clone();
                Rc::new(move |tid| {
                    if let Some(f) = slot.borrow().clone() {
                        f(tid);
                    }
                })
            };
            let tab = create_tab(id, act.clone(), sel.clone(), on_close, fp.clone());

            // Wire keyboard input directly to this tab's PTY.
            let p_key = tab.pty.clone();
            let g_key = tab.grid.clone();
            let d_key = tab.dead.clone();
            let ts_key = ts.clone();
            let act_key = act.clone();
            let fp_key = fp.clone();
            tab.area.connect_key_press_event(move |a, ev| {
                let mod_st = ev.state();
                let ctrl = mod_st.contains(gdk::ModifierType::CONTROL_MASK);
                let shift = mod_st.contains(gdk::ModifierType::SHIFT_MASK);
                if ctrl && shift {
                    match ev.keyval() {
                        gdk::keys::constants::C => {
                            copy_active(&ts_key, *act_key.borrow());
                            return glib::Propagation::Stop;
                        }
                        gdk::keys::constants::V => {
                            paste_active(&ts_key, *act_key.borrow());
                            return glib::Propagation::Stop;
                        }
                        _ => {}
                    }
                }
                if ctrl && matches!(ev.keyval(), gdk::keys::constants::plus | gdk::keys::constants::equal) {
                    let mut sz = fp_key.borrow_mut();
                    *sz = (*sz + 1.0).min(24.0);
                    a.queue_draw();
                    return glib::Propagation::Stop;
                }
                if ctrl && ev.keyval() == gdk::keys::constants::minus {
                    let mut sz = fp_key.borrow_mut();
                    *sz = (*sz - 1.0).max(7.0);
                    a.queue_draw();
                    return glib::Propagation::Stop;
                }
                if !*d_key.borrow() {
                    let app_cursor = g_key.borrow().app_cursor_keys;
                    if let (Some(ref p), Some(bytes)) = (&p_key, encode_key(ev, app_cursor)) {
                        g_key.borrow_mut().scroll_to_bottom();
                        p.write_all(&bytes);
                        a.queue_draw();
                    }
                }
                glib::Propagation::Stop
            });

            tb.pack_start(&tab.tab_pill, false, false, 0);
            st.add_named(&tab.area, &format!("tab-{id}"));
            tab.tab_pill.show_all();
            tab.area.show();
            ts.borrow_mut().push(tab);
            sel(id);
        })
    };

    let close_tab: Rc<dyn Fn(u64)> = {
        let ts = tabs.clone();
        let tb = tabs_bar.clone();
        let st = stack.clone();
        let sel = select_tab.clone();
        let win_close = glass_win.window().downgrade();
        Rc::new(move |id: u64| {
            let mut list = ts.borrow_mut();
            let Some(pos) = list.iter().position(|t| t.id == id) else {
                return;
            };
            let removed = list.remove(pos);
            if let Some(src) = removed.fd_source.borrow_mut().take() {
                src.remove();
            }
            tb.remove(&removed.tab_pill);
            st.remove(&removed.area);
            let next = list.last().map(|t| t.id);
            drop(list);
            match next {
                Some(nid) => sel(nid),
                None => {
                    if let Some(w) = win_close.upgrade() {
                        w.close();
                    }
                }
            }
        })
    };
    *close_tab_slot.borrow_mut() = Some(close_tab);

    let add_cb = add_tab.clone();
    add_btn.connect_clicked(move |_| add_cb());

    {
        let fp = font_pt.clone();
        let ts = tabs.clone();
        zoom_out.connect_clicked(move |_| {
            let mut sz = fp.borrow_mut();
            *sz = (*sz - 1.0).max(7.0);
            for t in ts.borrow().iter() {
                t.area.queue_draw();
            }
        });
    }
    {
        let fp = font_pt.clone();
        let ts = tabs.clone();
        zoom_in.connect_clicked(move |_| {
            let mut sz = fp.borrow_mut();
            *sz = (*sz + 1.0).min(24.0);
            for t in ts.borrow().iter() {
                t.area.queue_draw();
            }
        });
    }
    {
        let ts = tabs.clone();
        let act = active_id.clone();
        copy_btn.connect_clicked(move |_| copy_active(&ts, *act.borrow()));
    }
    {
        let ts = tabs.clone();
        let act = active_id.clone();
        paste_btn.connect_clicked(move |_| paste_active(&ts, *act.borrow()));
    }

    root.pack_start(&hdr_eb, false, false, 0);
    root.pack_start(&stack, true, true, 0);
    glass_win.set_child(&root);
    glass_win.show_all();
    add_tab();
}

fn main() {
    let app = gtk::Application::builder()
        .application_id("org.finnos.Terminal")
        .build();
    app.connect_activate(build_ui);
    app.run_with_args::<&str>(&[]);
}
