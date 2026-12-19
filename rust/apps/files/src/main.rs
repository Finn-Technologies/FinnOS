//! Standalone FinnOS glass file manager (`finn-files`).

mod fs_ops;
mod icons;

use finn_ui::{
    glass::{rounded_rect_path, GlassSidebar, GlassWindow, WindowControlsPill},
    media, preferences,
};
use fs_ops::FileEntry;
use gtk::{
    glib, prelude::*, Align, Box, Button, DrawingArea, Entry, EventBox, FlowBox, Label,
    ListBox, Orientation, PolicyType, ScrolledWindow, SelectionMode,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Grid,
    List,
}

struct AppState {
    cwd: PathBuf,
    history: Vec<PathBuf>,
    hist_idx: usize,
    view: ViewMode,
    show_hidden: bool,
    filter: String,
    entries: Vec<FileEntry>,
    selected: Option<PathBuf>,
}

fn svg_icon_btn(id: &'static str, svg: &'static [u8], tooltip: &str) -> Button {
    let btn = Button::new();
    btn.set_relief(gtk::ReliefStyle::None);
    btn.set_tooltip_text(Some(tooltip));
    btn.set_size_request(28, 28);
    let area = DrawingArea::new();
    area.set_size_request(16, 16);
    area.set_halign(Align::Center);
    area.set_valign(Align::Center);
    area.connect_draw(move |w, cr| {
        let scale = w.scale_factor().max(1);
        let tint = if preferences::is_dark() {
            (240, 244, 250, 230)
        } else {
            (20, 24, 30, 215)
        };
        if let Some(pb) = media::render_svg_bytes_tinted_cached(id, svg, 16, 16, scale, tint) {
            cr.save().ok();
            cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
            cr.set_source_pixbuf(&pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&area);
    btn.add(&area);
    btn
}

fn paint_entry_icon(id: &'static str, svg: &'static [u8], px: i32) -> DrawingArea {
    let area = DrawingArea::new();
    area.set_size_request(px, px);
    area.set_halign(Align::Center);
    area.set_valign(Align::Center);
    area.connect_draw(move |w, cr| {
        let scale = w.scale_factor().max(1);
        if let Some(pb) = media::render_svg_bytes_cached(id, svg, px as u32, px as u32, scale) {
            cr.save().ok();
            cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
            cr.set_source_pixbuf(&pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });
    area
}

fn make_sidebar_place(
    label_text: &str,
    icon_id: &'static str,
    svg: &'static [u8],
    target: PathBuf,
    on_nav: Rc<dyn Fn(PathBuf)>,
) -> EventBox {
    let eb = EventBox::new();
    eb.set_visible_window(false);
    let row = Box::new(Orientation::Horizontal, 8);
    row.set_size_request(-1, 30);
    row.set_margin_start(10);
    row.set_margin_end(10);

    let ic = DrawingArea::new();
    ic.set_size_request(16, 16);
    ic.set_valign(Align::Center);
    ic.connect_draw(move |w, cr| {
        let scale = w.scale_factor().max(1);
        let tint = if preferences::is_dark() {
            (225, 232, 240, 220)
        } else {
            (35, 42, 52, 210)
        };
        if let Some(pb) = media::render_svg_bytes_tinted_cached(icon_id, svg, 16, 16, scale, tint) {
            cr.save().ok();
            cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
            cr.set_source_pixbuf(&pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&ic);

    let lbl = Label::new(Some(label_text));
    lbl.set_xalign(0.0);
    lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
    row.pack_start(&ic, false, false, 0);
    row.pack_start(&lbl, true, true, 0);
    eb.add(&row);
    eb.connect_button_release_event(move |_, ev| {
        if ev.button() == 1 {
            on_nav(target.clone());
        }
        glib::Propagation::Stop
    });
    eb
}

fn make_search_box() -> (Box, Entry) {
    let pill = Box::new(Orientation::Horizontal, 6);
    pill.set_size_request(170, 28);
    pill.set_app_paintable(true);
    pill.connect_draw(|w, cr| {
        let width = f64::from(w.allocated_width());
        let height = f64::from(w.allocated_height());
        if width <= 1.0 || height <= 1.0 {
            return glib::Propagation::Proceed;
        }
        rounded_rect_path(cr, 0.5, 0.5, width - 1.0, height - 1.0, height * 0.5);
        if preferences::is_dark() {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.08);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.14);
        } else {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.72);
            let _ = cr.fill_preserve();
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.10);
        }
        cr.set_line_width(0.5);
        let _ = cr.stroke();
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&pill);

    let ic = DrawingArea::new();
    ic.set_size_request(14, 14);
    ic.set_margin_start(8);
    ic.set_valign(Align::Center);
    ic.connect_draw(|w, cr| {
        let scale = w.scale_factor().max(1);
        let tint = if preferences::is_dark() {
            (255, 255, 255, 200)
        } else {
            (0, 0, 0, 185)
        };
        if let Some(pb) =
            media::render_svg_bytes_tinted_cached("files-search", icons::SEARCH, 14, 14, scale, tint)
        {
            cr.save().ok();
            cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
            cr.set_source_pixbuf(&pb, 0.0, 0.0);
            let _ = cr.paint();
            cr.restore().ok();
        }
        glib::Propagation::Proceed
    });
    preferences::repaint_on_change(&ic);

    let entry = Entry::new();
    entry.set_has_frame(false);
    entry.set_placeholder_text(Some("Filter"));
    entry.set_margin_end(8);
    let css = gtk::CssProvider::new();
    let _ = css.load_from_data(b"entry { background: transparent; border: none; box-shadow: none; padding: 0; font-size: 12px; }");
    entry
        .style_context()
        .add_provider(&css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
    pill.pack_start(&ic, false, false, 0);
    pill.pack_start(&entry, true, true, 0);
    (pill, entry)
}

fn build_ui(app: &gtk::Application, start_dir: PathBuf) {
    finn_ui::theme();

    let glass_win = GlassWindow::new("Files", 920, 580, 12.0);
    glass_win.set_tint_alpha(0.70);
    glass_win.window().set_application(Some(app));

    let init_dir = if start_dir.is_dir() {
        start_dir
    } else {
        fs_ops::home_dir()
    };

    let state = Rc::new(RefCell::new(AppState {
        cwd: init_dir.clone(),
        history: vec![init_dir],
        hist_idx: 0,
        view: ViewMode::Grid,
        show_hidden: false,
        filter: String::new(),
        entries: Vec::new(),
        selected: None,
    }));

    let shell = Box::new(Orientation::Horizontal, 0);
    let sidebar = GlassSidebar::new(220);

    let side_hdr = EventBox::new();
    side_hdr.set_visible_window(false);
    let side_title = Label::new(None);
    side_title.set_xalign(0.0);
    side_title.set_margin_start(14);
    side_title.set_margin_top(14);
    side_title.set_margin_bottom(10);
    side_title.set_markup("<span size='large'>Files</span>");
    side_hdr.add(&side_title);
    GlassWindow::attach_drag_handle(glass_win.window(), &side_hdr);
    sidebar.add(&side_hdr);

    // Main right pane.
    let main_pane = Box::new(Orientation::Vertical, 0);

    // Toolbar.
    let hdr_eb = EventBox::new();
    hdr_eb.set_visible_window(false);
    let toolbar = Box::new(Orientation::Horizontal, 6);
    toolbar.set_margin_start(10);
    toolbar.set_margin_end(10);
    toolbar.set_margin_top(8);
    toolbar.set_margin_bottom(6);

    let back_btn = svg_icon_btn("files-back", icons::BACK, "Back");
    let fwd_btn = svg_icon_btn("files-fwd", icons::FORWARD, "Forward");
    let up_btn = svg_icon_btn("files-up", icons::UP, "Up");
    let crumbs_box = Box::new(Orientation::Horizontal, 2);
    crumbs_box.set_hexpand(true);
    let (search_pill, search_entry) = make_search_box();
    let view_btn = Button::new();
    view_btn.set_relief(gtk::ReliefStyle::None);
    view_btn.set_tooltip_text(Some("Toggle Grid / List"));
    view_btn.set_size_request(28, 28);
    {
        let st_ic = state.clone();
        let view_ic = DrawingArea::new();
        view_ic.set_size_request(16, 16);
        view_ic.set_halign(Align::Center);
        view_ic.set_valign(Align::Center);
        view_ic.connect_draw(move |w, cr| {
            let scale = w.scale_factor().max(1);
            let tint = if preferences::is_dark() {
                (240, 244, 250, 230)
            } else {
                (20, 24, 30, 215)
            };
            let (id, svg) = match st_ic.borrow().view {
                ViewMode::Grid => ("files-view-list", icons::LIST),
                ViewMode::List => ("files-view-grid", icons::GRID),
            };
            if let Some(pb) = media::render_svg_bytes_tinted_cached(id, svg, 16, 16, scale, tint) {
                cr.save().ok();
                cr.scale(1.0 / f64::from(scale), 1.0 / f64::from(scale));
                cr.set_source_pixbuf(&pb, 0.0, 0.0);
                let _ = cr.paint();
                cr.restore().ok();
            }
            glib::Propagation::Proceed
        });
        preferences::repaint_on_change(&view_ic);
        view_btn.add(&view_ic);
    }
    let controls = WindowControlsPill::new(glass_win.window());

    toolbar.pack_start(&back_btn, false, false, 0);
    toolbar.pack_start(&fwd_btn, false, false, 0);
    toolbar.pack_start(&up_btn, false, false, 0);
    toolbar.pack_start(&crumbs_box, true, true, 4);
    toolbar.pack_start(&search_pill, false, false, 2);
    toolbar.pack_start(&view_btn, false, false, 2);
    toolbar.pack_end(controls.widget(), false, false, 0);
    hdr_eb.add(&toolbar);
    GlassWindow::attach_drag_handle(glass_win.window(), &hdr_eb);

    // Action / inline prompt bar.
    let action_bar = Box::new(Orientation::Horizontal, 6);
    action_bar.set_margin_start(12);
    action_bar.set_margin_end(12);
    action_bar.set_margin_bottom(6);
    let new_folder_btn = Button::with_label("New Folder");
    let rename_btn = Button::with_label("Rename");
    let dup_btn = Button::with_label("Duplicate");
    let del_btn = Button::with_label("Delete");
    let hidden_btn = Button::with_label("Hidden");
    for b in [&new_folder_btn, &rename_btn, &dup_btn, &del_btn, &hidden_btn] {
        b.set_relief(gtk::ReliefStyle::None);
    }
    action_bar.pack_start(&new_folder_btn, false, false, 0);
    action_bar.pack_start(&rename_btn, false, false, 0);
    action_bar.pack_start(&dup_btn, false, false, 0);
    action_bar.pack_start(&del_btn, false, false, 0);
    action_bar.pack_end(&hidden_btn, false, false, 0);

    // Inline confirmation / input bar (hidden until used).
    let prompt_bar = Box::new(Orientation::Horizontal, 8);
    prompt_bar.set_margin_start(12);
    prompt_bar.set_margin_end(12);
    prompt_bar.set_margin_bottom(6);
    prompt_bar.set_no_show_all(true);
    let prompt_lbl = Label::new(None);
    let prompt_entry = Entry::new();
    prompt_entry.set_hexpand(true);
    let prompt_ok = Button::with_label("Confirm");
    finn_ui::style(&prompt_ok, "suggested-action");
    let prompt_cancel = Button::with_label("Cancel");
    prompt_bar.pack_start(&prompt_lbl, false, false, 0);
    prompt_bar.pack_start(&prompt_entry, true, true, 0);
    prompt_bar.pack_start(&prompt_ok, false, false, 0);
    prompt_bar.pack_start(&prompt_cancel, false, false, 0);

    // Content scroller.
    let scroller = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroller.set_policy(PolicyType::Automatic, PolicyType::Automatic);
    scroller.set_shadow_type(gtk::ShadowType::None);
    let content_holder = Box::new(Orientation::Vertical, 0);
    scroller.add(&content_holder);

    // Status bar.
    let status_bar = Box::new(Orientation::Horizontal, 12);
    status_bar.set_margin_start(14);
    status_bar.set_margin_end(14);
    status_bar.set_margin_top(6);
    status_bar.set_margin_bottom(8);
    let status_lbl = Label::new(None);
    status_lbl.set_xalign(0.0);
    finn_ui::style(&status_lbl, "caption");
    let space_lbl = Label::new(None);
    space_lbl.set_xalign(1.0);
    finn_ui::style(&space_lbl, "caption");
    status_bar.pack_start(&status_lbl, true, true, 0);
    status_bar.pack_end(&space_lbl, false, false, 0);

    let pending_action: Rc<RefCell<Option<std::boxed::Box<dyn FnOnce(&str) -> Result<(), String>>>>> =
        Rc::new(RefCell::new(None));
    let prompt_delete = Rc::new(Cell::new(false));

    let refresh_ui: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Rc::new(RefCell::new(None));
    let navigate: Rc<dyn Fn(PathBuf)> = {
        let st = state.clone();
        let ref_ui = refresh_ui.clone();
        Rc::new(move |dir: PathBuf| {
            if !dir.is_dir() {
                return;
            }
            {
                let mut s = st.borrow_mut();
                if s.cwd != dir {
                    let next_len = s.hist_idx + 1;
                    s.history.truncate(next_len);
                    s.history.push(dir.clone());
                    s.hist_idx = s.history.len() - 1;
                    s.cwd = dir;
                    s.selected = None;
                }
            }
            if let Some(f) = ref_ui.borrow().clone() {
                f();
            }
        })
    };

    let render_fn: Rc<dyn Fn()> = {
        let st = state.clone();
        let holder = content_holder.clone();
        let crumbs = crumbs_box.clone();
        let back_b = back_btn.clone();
        let fwd_b = fwd_btn.clone();
        let status = status_lbl.clone();
        let space = space_lbl.clone();
        let rename_b = rename_btn.clone();
        let dup_b = dup_btn.clone();
        let del_b = del_btn.clone();
        let nav = navigate.clone();
        let ref_self = refresh_ui.clone();

        Rc::new(move || {
            let (cwd, view, show_hidden, filter, selected, can_back, can_fwd) = {
                let s = st.borrow();
                (
                    s.cwd.clone(),
                    s.view,
                    s.show_hidden,
                    s.filter.to_lowercase(),
                    s.selected.clone(),
                    s.hist_idx > 0,
                    s.hist_idx + 1 < s.history.len(),
                )
            };
            back_b.set_sensitive(can_back);
            fwd_b.set_sensitive(can_fwd);
            let has_sel = selected.is_some();
            rename_b.set_sensitive(has_sel);
            dup_b.set_sensitive(has_sel);
            del_b.set_sensitive(has_sel);

            // Breadcrumbs.
            for c in crumbs.children() {
                crumbs.remove(&c);
            }
            for (idx, (label, path)) in fs_ops::breadcrumbs(&cwd).into_iter().enumerate() {
                if idx > 1 {
                    let sep = Label::new(Some("›"));
                    finn_ui::style(&sep, "caption");
                    crumbs.pack_start(&sep, false, false, 1);
                }
                let btn = Button::with_label(&label);
                btn.set_relief(gtk::ReliefStyle::None);
                let nav_c = nav.clone();
                btn.connect_clicked(move |_| nav_c(path.clone()));
                crumbs.pack_start(&btn, false, false, 0);
            }
            crumbs.show_all();

            // Read directory.
            let entries = match fs_ops::list_directory(&cwd, show_hidden) {
                Ok(v) => v,
                Err(e) => {
                    for c in holder.children() {
                        holder.remove(&c);
                    }
                    let err = Label::new(Some(&format!("Cannot read {}: {e}", cwd.display())));
                    err.set_margin_top(24);
                    holder.pack_start(&err, false, false, 0);
                    holder.show_all();
                    status.set_text("Permission or I/O error");
                    return;
                }
            };
            let visible: Vec<FileEntry> = entries
                .iter()
                .filter(|e| filter.is_empty() || e.name.to_lowercase().contains(&filter))
                .cloned()
                .collect();
            st.borrow_mut().entries = entries;

            for c in holder.children() {
                holder.remove(&c);
            }

            if visible.is_empty() {
                let empty = Label::new(Some("No matching items in this folder"));
                empty.set_margin_top(48);
                finn_ui::style(&empty, "caption");
                holder.pack_start(&empty, false, false, 0);
            } else if view == ViewMode::Grid {
                let flow = FlowBox::new();
                flow.set_selection_mode(SelectionMode::None);
                flow.set_column_spacing(8);
                flow.set_row_spacing(10);
                flow.set_margin_start(12);
                flow.set_margin_end(12);
                flow.set_margin_top(8);
                flow.set_margin_bottom(12);
                flow.set_max_children_per_line(12);
                flow.set_valign(Align::Start);

                for entry in &visible {
                    let is_sel = selected.as_ref() == Some(&entry.path);
                    let eb = EventBox::new();
                    eb.set_visible_window(false);
                    let card = Box::new(Orientation::Vertical, 4);
                    card.set_size_request(96, 86);
                    card.set_app_paintable(true);
                    let sel_flag = is_sel;
                    card.connect_draw(move |w, cr| {
                        if sel_flag {
                            let width = f64::from(w.allocated_width());
                            let height = f64::from(w.allocated_height());
                            let a = preferences::accent_rgba();
                            rounded_rect_path(cr, 0.5, 0.5, width - 1.0, height - 1.0, 8.0);
                            cr.set_source_rgba(a.0, a.1, a.2, 0.18);
                            let _ = cr.fill_preserve();
                            cr.set_line_width(1.0);
                            cr.set_source_rgba(a.0, a.1, a.2, 0.45);
                            let _ = cr.stroke();
                        }
                        glib::Propagation::Proceed
                    });
                    let (id, svg) = entry.icon_svg();
                    let ic = paint_entry_icon(id, svg, 44);
                    ic.set_margin_top(8);
                    let name = Label::new(Some(&entry.name));
                    name.set_max_width_chars(12);
                    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    name.set_margin_start(4);
                    name.set_margin_end(4);
                    name.set_margin_bottom(4);
                    card.pack_start(&ic, false, false, 0);
                    card.pack_start(&name, false, false, 0);
                    eb.add(&card);

                    let path_ev = entry.path.clone();
                    let is_dir = entry.is_dir;
                    let st_ev = st.clone();
                    let nav_ev = nav.clone();
                    let ref_ev = ref_self.clone();
                    let status_ev = status.clone();
                    eb.connect_button_press_event(move |_, ev| {
                        if ev.button() == 1 {
                            if ev.event_type() == gtk::gdk::EventType::DoubleButtonPress {
                                if is_dir {
                                    nav_ev(path_ev.clone());
                                } else if let Err(e) = fs_ops::open_with_system(&path_ev) {
                                    status_ev.set_text(&e);
                                }
                            } else {
                                st_ev.borrow_mut().selected = Some(path_ev.clone());
                                if let Some(f) = ref_ev.borrow().clone() {
                                    f();
                                }
                            }
                            return glib::Propagation::Stop;
                        }
                        glib::Propagation::Proceed
                    });
                    flow.add(&eb);
                }
                holder.pack_start(&flow, false, false, 0);
            } else {
                let list = ListBox::new();
                list.set_selection_mode(SelectionMode::None);
                list.set_margin_start(12);
                list.set_margin_end(12);
                list.set_margin_top(6);
                list.set_margin_bottom(12);
                for entry in &visible {
                    let is_sel = selected.as_ref() == Some(&entry.path);
                    let eb = EventBox::new();
                    eb.set_visible_window(false);
                    let row = Box::new(Orientation::Horizontal, 10);
                    row.set_size_request(-1, 32);
                    row.set_app_paintable(true);
                    let sel_flag = is_sel;
                    row.connect_draw(move |w, cr| {
                        if sel_flag {
                            let width = f64::from(w.allocated_width());
                            let height = f64::from(w.allocated_height());
                            let a = preferences::accent_rgba();
                            rounded_rect_path(cr, 0.0, 1.0, width, height - 2.0, 6.0);
                            cr.set_source_rgba(a.0, a.1, a.2, 0.16);
                            let _ = cr.fill();
                        }
                        glib::Propagation::Proceed
                    });
                    let (id, svg) = entry.icon_svg();
                    let ic = paint_entry_icon(id, svg, 22);
                    ic.set_margin_start(6);
                    let name = Label::new(Some(&entry.name));
                    name.set_xalign(0.0);
                    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    let size_lbl = Label::new(Some(&if entry.is_dir {
                        if entry.is_symlink { "Link → Folder".into() } else { "Folder".into() }
                    } else if entry.is_symlink {
                        format!("{} (link)", fs_ops::format_size(entry.size))
                    } else {
                        fs_ops::format_size(entry.size)
                    }));
                    size_lbl.set_width_chars(9);
                    size_lbl.set_xalign(1.0);
                    finn_ui::style(&size_lbl, "caption");
                    let age_lbl = Label::new(Some(&fs_ops::format_relative_age(entry.modified_secs)));
                    age_lbl.set_width_chars(10);
                    age_lbl.set_xalign(1.0);
                    age_lbl.set_margin_end(8);
                    finn_ui::style(&age_lbl, "caption");
                    row.pack_start(&ic, false, false, 0);
                    row.pack_start(&name, true, true, 0);
                    row.pack_start(&size_lbl, false, false, 0);
                    row.pack_end(&age_lbl, false, false, 0);
                    eb.add(&row);

                    let path_ev = entry.path.clone();
                    let is_dir = entry.is_dir;
                    let st_ev = st.clone();
                    let nav_ev = nav.clone();
                    let ref_ev = ref_self.clone();
                    let status_ev = status.clone();
                    eb.connect_button_press_event(move |_, ev| {
                        if ev.button() == 1 {
                            if ev.event_type() == gtk::gdk::EventType::DoubleButtonPress {
                                if is_dir {
                                    nav_ev(path_ev.clone());
                                } else if let Err(e) = fs_ops::open_with_system(&path_ev) {
                                    status_ev.set_text(&e);
                                }
                            } else {
                                st_ev.borrow_mut().selected = Some(path_ev.clone());
                                if let Some(f) = ref_ev.borrow().clone() {
                                    f();
                                }
                            }
                            return glib::Propagation::Stop;
                        }
                        glib::Propagation::Proceed
                    });
                    list.add(&eb);
                }
                holder.pack_start(&list, false, false, 0);
            }
            holder.show_all();

            let sel_note = selected
                .as_ref()
                .and_then(|p| p.file_name())
                .map(|n| format!(" · Selected: {}", n.to_string_lossy()))
                .unwrap_or_default();
            status.set_text(&format!("{} items{sel_note}", visible.len()));
            space.set_text(&match fs_ops::free_space_bytes(&cwd) {
                Some(b) => format!("{} available", fs_ops::format_size(b)),
                None => String::new(),
            });
        })
    };
    *refresh_ui.borrow_mut() = Some(render_fn.clone());

    // Populate sidebar places + live mounted drives.
    let home = fs_ops::home_dir();
    let places: Vec<(&str, &'static str, &'static [u8], PathBuf)> = vec![
        ("Home", "side-home", icons::HOME, home.clone()),
        ("Desktop", "side-desk", icons::FOLDER, home.join("Desktop")),
        ("Documents", "side-docs", icons::FOLDER, home.join("Documents")),
        ("Downloads", "side-dl", icons::FOLDER, home.join("Downloads")),
        ("Pictures", "side-pic", icons::FOLDER, home.join("Pictures")),
        ("Music", "side-mus", icons::FOLDER, home.join("Music")),
        ("Videos", "side-vid", icons::FOLDER, home.join("Videos")),
        ("Root /", "side-root", icons::DRIVE, PathBuf::from("/")),
    ];
    for (name, icon_id, svg, path) in places {
        if path == PathBuf::from("/") || path.exists() {
            sidebar.add(&make_sidebar_place(name, icon_id, svg, path, navigate.clone()));
        }
    }
    let drives = fs_ops::read_mounted_drives();
    if !drives.is_empty() {
        let hdr = Label::new(Some("Drives"));
        hdr.set_xalign(0.0);
        hdr.set_margin_start(14);
        hdr.set_margin_top(12);
        hdr.set_margin_bottom(4);
        finn_ui::style(&hdr, "caption");
        sidebar.add(&hdr);
        for (label, path) in drives.into_iter().take(6) {
            sidebar.add(&make_sidebar_place(&label, "side-drv", icons::DRIVE, path, navigate.clone()));
        }
    }

    // Navigation buttons.
    {
        let st = state.clone();
        let ref_ui = render_fn.clone();
        back_btn.connect_clicked(move |_| {
            {
                let mut s = st.borrow_mut();
                if s.hist_idx > 0 {
                    s.hist_idx -= 1;
                    let next = s.history[s.hist_idx].clone();
                    s.cwd = next;
                    s.selected = None;
                }
            }
            ref_ui();
        });
    }
    {
        let st = state.clone();
        let ref_ui = render_fn.clone();
        fwd_btn.connect_clicked(move |_| {
            {
                let mut s = st.borrow_mut();
                if s.hist_idx + 1 < s.history.len() {
                    s.hist_idx += 1;
                    let next = s.history[s.hist_idx].clone();
                    s.cwd = next;
                    s.selected = None;
                }
            }
            ref_ui();
        });
    }
    {
        let st = state.clone();
        let nav = navigate.clone();
        up_btn.connect_clicked(move |_| {
            let parent = st.borrow().cwd.parent().map(|p| p.to_path_buf());
            if let Some(p) = parent {
                nav(p);
            }
        });
    }
    {
        let st = state.clone();
        let ref_ui = render_fn.clone();
        view_btn.connect_clicked(move |btn| {
            {
                let mut s = st.borrow_mut();
                s.view = match s.view {
                    ViewMode::Grid => ViewMode::List,
                    ViewMode::List => ViewMode::Grid,
                };
            }
            if let Some(c) = btn.child() {
                c.queue_draw();
            }
            ref_ui();
        });
    }
    {
        let st = state.clone();
        let ref_ui = render_fn.clone();
        hidden_btn.connect_clicked(move |_| {
            {
                let mut s = st.borrow_mut();
                s.show_hidden = !s.show_hidden;
            }
            ref_ui();
        });
    }
    {
        let st = state.clone();
        let ref_ui = render_fn.clone();
        search_entry.connect_changed(move |entry| {
            st.borrow_mut().filter = entry.text().to_string();
            ref_ui();
        });
    }

    // Inline prompt helpers.
    let close_prompt = {
        let pb = prompt_bar.clone();
        let pa = pending_action.clone();
        let pd = prompt_delete.clone();
        move || {
            pb.hide();
            pa.borrow_mut().take();
            pd.set(false);
        }
    };
    {
        let cp = close_prompt.clone();
        prompt_cancel.connect_clicked(move |_| cp());
    }
    {
        let pa = pending_action.clone();
        let pe = prompt_entry.clone();
        let pb = prompt_bar.clone();
        let status = status_lbl.clone();
        let ref_ui = render_fn.clone();
        let pd = prompt_delete.clone();
        prompt_ok.connect_clicked(move |_| {
            let text = pe.text().to_string();
            pb.hide();
            pd.set(false);
            if let Some(action) = pa.borrow_mut().take() {
                match action(&text) {
                    Ok(()) => ref_ui(),
                    Err(e) => status.set_text(&e),
                }
            }
        });
    }

    // CRUD action buttons.
    {
        let st = state.clone();
        let pa = pending_action.clone();
        let pb = prompt_bar.clone();
        let pl = prompt_lbl.clone();
        let pe = prompt_entry.clone();
        let ok = prompt_ok.clone();
        new_folder_btn.connect_clicked(move |_| {
            let cwd = st.borrow().cwd.clone();
            pl.set_text("New folder:");
            pe.set_text("New Folder");
            pe.show();
            ok.set_label("Create");
            ok.style_context().remove_class("destructive-action");
            ok.style_context().add_class("suggested-action");
            *pa.borrow_mut() = Some(std::boxed::Box::new(move |name| {
                fs_ops::create_folder(&cwd, name).map(|_| ()).map_err(|e| e.to_string())
            }));
            pb.show_all();
            pe.grab_focus();
        });
    }
    {
        let st = state.clone();
        let pa = pending_action.clone();
        let pb = prompt_bar.clone();
        let pl = prompt_lbl.clone();
        let pe = prompt_entry.clone();
        let ok = prompt_ok.clone();
        rename_btn.connect_clicked(move |_| {
            let Some(sel) = st.borrow().selected.clone() else { return };
            let cur = sel.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            pl.set_text("Rename to:");
            pe.set_text(&cur);
            pe.show();
            ok.set_label("Rename");
            ok.style_context().remove_class("destructive-action");
            ok.style_context().add_class("suggested-action");
            let st_done = st.clone();
            *pa.borrow_mut() = Some(std::boxed::Box::new(move |name| {
                fs_ops::rename_entry(&sel, name)
                    .map(|next| {
                        st_done.borrow_mut().selected = Some(next);
                    })
                    .map_err(|e| e.to_string())
            }));
            pb.show_all();
            pe.grab_focus();
        });
    }
    {
        let st = state.clone();
        let status = status_lbl.clone();
        let ref_ui = render_fn.clone();
        dup_btn.connect_clicked(move |_| {
            let Some(sel) = st.borrow().selected.clone() else { return };
            match fs_ops::duplicate_entry(&sel) {
                Ok(copy) => {
                    st.borrow_mut().selected = Some(copy);
                    ref_ui();
                }
                Err(e) => status.set_text(&format!("Duplicate failed: {e}")),
            }
        });
    }
    {
        let st = state.clone();
        let pa = pending_action.clone();
        let pb = prompt_bar.clone();
        let pl = prompt_lbl.clone();
        let pe = prompt_entry.clone();
        let ok = prompt_ok.clone();
        let pd = prompt_delete.clone();
        del_btn.connect_clicked(move |_| {
            let Some(sel) = st.borrow().selected.clone() else { return };
            let name = sel.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            pl.set_text(&format!("Delete \"{name}\" permanently?"));
            pe.hide();
            ok.set_label("Delete");
            ok.style_context().remove_class("suggested-action");
            ok.style_context().add_class("destructive-action");
            pd.set(true);
            let st_done = st.clone();
            *pa.borrow_mut() = Some(std::boxed::Box::new(move |_| {
                fs_ops::delete_entry(&sel)
                    .map(|_| {
                        st_done.borrow_mut().selected = None;
                    })
                    .map_err(|e| e.to_string())
            }));
            pb.show();
            pl.show();
            ok.show();
            prompt_cancel.show();
        });
    }

    main_pane.pack_start(&hdr_eb, false, false, 0);
    main_pane.pack_start(&action_bar, false, false, 0);
    main_pane.pack_start(&prompt_bar, false, false, 0);
    main_pane.pack_start(&scroller, true, true, 0);
    main_pane.pack_end(&status_bar, false, false, 0);

    shell.pack_start(sidebar.widget(), false, false, 0);
    shell.pack_start(&main_pane, true, true, 0);
    glass_win.set_child(&shell);
    render_fn();
    glass_win.show_all();
}

fn main() {
    let start = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(fs_ops::home_dir);
    let app = gtk::Application::builder()
        .application_id("org.finnos.Files")
        .build();
    app.connect_activate(move |a| build_ui(a, start.clone()));
    app.run_with_args::<&str>(&[]);
}
