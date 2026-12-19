//! FinnOS Calculator — glass scientific calculator with spring-animated tactile keys.

mod button;
mod expr;

use button::{make_key, KeyKind};
use expr::{evaluate, format_result, AngleMode};
use finn_ui::{
    glass::{GlassWindow, WindowControlsPill},
    gtk::{
        self, gdk, glib, prelude::*, Box, Button, Grid, Label, ListBox, ListBoxRow,
        Orientation, PolicyType, ScrolledWindow, SelectionMode,
    },
    preferences, style,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const COMPACT_W: i32 = 380;
const SCIENTIFIC_W: i32 = 560;
const WIN_H: i32 = 540;
const MAX_HISTORY: usize = 50;

#[derive(Clone)]
struct HistoryEntry {
    expr: String,
    result: String,
    mode: AngleMode,
}

#[derive(Clone)]
struct CalcState {
    window: gtk::Window,
    expression: Rc<RefCell<String>>,
    subtitle: Rc<RefCell<String>>,
    just_evaluated: Rc<Cell<bool>>,
    is_error: Rc<Cell<bool>>,
    mode: Rc<Cell<AngleMode>>,
    sci_open: Rc<Cell<bool>>,
    history_open: Rc<Cell<bool>>,
    history: Rc<RefCell<Vec<HistoryEntry>>>,
    expr_lbl: Label,
    readout_lbl: Label,
    mode_btn: Button,
    sci_btn: Button,
    hist_btn: Button,
    copy_btn: Button,
    sci_panel: Box,
    hist_panel: Box,
    hist_list: ListBox,
}

impl CalcState {
    fn sync_display(&self) {
        let expr_str = self.expression.borrow();
        let display = if expr_str.is_empty() { "0" } else { expr_str.as_str() };
        let len = display.chars().count();
        let ctx = self.readout_lbl.style_context();
        ctx.remove_class("calc-readout-md");
        ctx.remove_class("calc-readout-sm");
        ctx.remove_class("calc-readout-err");
        if self.is_error.get() {
            ctx.add_class("calc-readout-err");
        } else if len > 16 {
            ctx.add_class("calc-readout-sm");
        } else if len > 11 {
            ctx.add_class("calc-readout-md");
        }
        self.readout_lbl.set_text(display);
        self.expr_lbl.set_text(&self.subtitle.borrow());
        self.mode_btn.set_label(self.mode.get().label());
    }

    fn append_token(&self, token: &str, is_op: bool) {
        if self.is_error.get() {
            self.expression.borrow_mut().clear();
            self.is_error.set(false);
        }
        if self.just_evaluated.get() {
            self.just_evaluated.set(false);
            if !is_op {
                self.expression.borrow_mut().clear();
                self.subtitle.borrow_mut().clear();
            }
        }
        let mut expr = self.expression.borrow_mut();
        if expr.len() + token.len() <= 256 {
            expr.push_str(token);
        }
        drop(expr);
        self.sync_display();
    }

    fn clear_all(&self) {
        self.expression.borrow_mut().clear();
        self.subtitle.borrow_mut().clear();
        self.just_evaluated.set(false);
        self.is_error.set(false);
        self.sync_display();
    }

    fn backspace(&self) {
        if self.is_error.get() || self.just_evaluated.get() {
            self.clear_all();
            return;
        }
        self.expression.borrow_mut().pop();
        self.sync_display();
    }

    fn toggle_sign(&self) {
        if self.is_error.get() {
            return;
        }
        let mut expr = self.expression.borrow_mut();
        if expr.is_empty() {
            expr.push('-');
        } else if let Some(stripped) = expr.strip_prefix("-(").and_then(|s| s.strip_suffix(')')) {
            let owned = stripped.to_owned();
            *expr = owned;
        } else if let Some(stripped) = expr.strip_prefix('-') {
            let owned = stripped.to_owned();
            *expr = owned;
        } else if expr.contains(['+', '-', '*', '/', '×', '÷', '−', '^']) {
            let wrapped = format!("-({expr})");
            *expr = wrapped;
        } else {
            expr.insert(0, '-');
        }
        drop(expr);
        self.just_evaluated.set(false);
        self.sync_display();
    }

    fn eval_now(&self) {
        let raw = self.expression.borrow().trim().to_owned();
        if raw.is_empty() {
            return;
        }
        let mode = self.mode.get();
        match evaluate(&raw, mode) {
            Ok(val) => {
                let formatted = format_result(val);
                *self.subtitle.borrow_mut() = format!("{raw} =");
                *self.expression.borrow_mut() = formatted.clone();
                self.is_error.set(false);
                self.just_evaluated.set(true);
                self.push_history(HistoryEntry {
                    expr: raw,
                    result: formatted,
                    mode,
                });
            }
            Err(msg) => {
                *self.subtitle.borrow_mut() = raw;
                *self.expression.borrow_mut() = msg.to_owned();
                self.is_error.set(true);
                self.just_evaluated.set(false);
            }
        }
        self.sync_display();
    }

    fn copy_readout(&self) {
        let text = {
            let expr = self.expression.borrow();
            if expr.is_empty() { "0".to_owned() } else { expr.clone() }
        };
        let cb = gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD);
        cb.set_text(&text);
        self.copy_btn.set_label("Copied");
        let btn = self.copy_btn.downgrade();
        glib::timeout_add_local_once(std::time::Duration::from_millis(1200), move || {
            if let Some(b) = btn.upgrade() {
                b.set_label("Copy");
            }
        });
    }

    fn toggle_mode(&self) {
        self.mode.set(self.mode.get().toggle());
        self.sync_display();
    }

    fn toggle_scientific(&self) {
        let next = !self.sci_open.get();
        self.sci_open.set(next);
        self.sci_panel.set_visible(next);
        self.sci_btn.set_label(if next { "Sci ✓" } else { "Sci" });
        let target_w = if next { SCIENTIFIC_W } else { COMPACT_W };
        self.window.resize(target_w, WIN_H);
    }

    fn toggle_history(&self) {
        let next = !self.history_open.get();
        self.history_open.set(next);
        self.hist_panel.set_visible(next);
        self.hist_btn
            .set_label(if next { "History ✓" } else { "History" });
    }

    fn push_history(&self, entry: HistoryEntry) {
        {
            let mut list = self.history.borrow_mut();
            list.insert(0, entry);
            list.truncate(MAX_HISTORY);
        }
        self.refresh_history();
    }

    fn refresh_history(&self) {
        for child in self.hist_list.children() {
            self.hist_list.remove(&child);
        }
        let entries = self.history.borrow();
        if entries.is_empty() {
            let empty = Label::new(Some("No calculations yet"));
            empty.set_margin_top(14);
            empty.set_margin_bottom(14);
            style(&empty, "calc-hist-empty");
            let row = ListBoxRow::new();
            row.set_selectable(false);
            row.set_activatable(false);
            row.add(&empty);
            row.show_all();
            self.hist_list.add(&row);
            return;
        }
        for entry in entries.iter() {
            let row = ListBoxRow::new();
            let box_ = Box::new(Orientation::Horizontal, 8);
            style(&box_, "calc-hist-row");
            let e_lbl = Label::new(Some(&format!("{} ({})", entry.expr, entry.mode.label())));
            e_lbl.set_xalign(0.0);
            e_lbl.set_ellipsize(gtk::pango::EllipsizeMode::End);
            style(&e_lbl, "calc-hist-expr");
            let r_lbl = Label::new(Some(&format!("= {}", entry.result)));
            r_lbl.set_xalign(1.0);
            style(&r_lbl, "calc-hist-res");
            box_.pack_start(&e_lbl, true, true, 0);
            box_.pack_end(&r_lbl, false, false, 0);
            row.set_widget_name(&entry.result);
            row.add(&box_);
            row.show_all();
            self.hist_list.add(&row);
        }
    }
}

fn install_css(window: &gtk::Window) {
    let build = |pref: &preferences::Preferences| {
        if pref.dark {
            r#"
.calc-title { font-size: 14px; font-weight: 600; color: #F5F7FA; }
.calc-chip {
    background: rgba(255, 255, 255, 0.09);
    color: #E2E8F0;
    border: 1px solid rgba(255, 255, 255, 0.11);
    border-radius: 100px;
    min-height: 24px;
    padding: 0 9px;
    font-size: 11px;
    font-weight: 600;
    box-shadow: none;
}
.calc-chip:hover { background: rgba(255, 255, 255, 0.16); }
.calc-display {
    background: rgba(12, 15, 22, 0.44);
    border: 1px solid rgba(255, 255, 255, 0.08);
    border-radius: 14px;
    padding: 12px 14px;
}
.calc-subtitle { font-size: 13px; color: #9BA4B5; min-height: 18px; }
.calc-readout { font-size: 40px; font-weight: 600; color: #F8FAFC; min-height: 48px; }
.calc-readout-md { font-size: 30px; }
.calc-readout-sm { font-size: 22px; }
.calc-readout-err { font-size: 18px; color: #FCA5A5; }
.calc-hist-panel {
    background: rgba(12, 15, 22, 0.56);
    border: 1px solid rgba(255, 255, 255, 0.09);
    border-radius: 12px;
}
.calc-hist-list, .calc-hist-list row { background: transparent; }
.calc-hist-row { padding: 5px 10px; border-radius: 6px; }
.calc-hist-list row:hover .calc-hist-row { background: rgba(255, 255, 255, 0.08); }
.calc-hist-expr { font-size: 12px; color: #9BA4B5; }
.calc-hist-res { font-size: 13px; font-weight: 600; color: #FF9E42; }
.calc-hist-empty { font-size: 12px; color: #7F899B; }
"#
        } else {
            r#"
.calc-title { font-size: 14px; font-weight: 600; color: #0F141A; }
.calc-chip {
    background: rgba(255, 255, 255, 0.78);
    color: #1E2430;
    border: 1px solid rgba(0, 0, 0, 0.08);
    border-radius: 100px;
    min-height: 24px;
    padding: 0 9px;
    font-size: 11px;
    font-weight: 600;
    box-shadow: none;
}
.calc-chip:hover { background: rgba(0, 0, 0, 0.07); }
.calc-display {
    background: rgba(255, 255, 255, 0.68);
    border: 1px solid rgba(0, 0, 0, 0.06);
    border-radius: 14px;
    padding: 12px 14px;
}
.calc-subtitle { font-size: 13px; color: #646D7A; min-height: 18px; }
.calc-readout { font-size: 40px; font-weight: 600; color: #0F141A; min-height: 48px; }
.calc-readout-md { font-size: 30px; }
.calc-readout-sm { font-size: 22px; }
.calc-readout-err { font-size: 18px; color: #B91C1C; }
.calc-hist-panel {
    background: rgba(255, 255, 255, 0.80);
    border: 1px solid rgba(0, 0, 0, 0.07);
    border-radius: 12px;
}
.calc-hist-list, .calc-hist-list row { background: transparent; }
.calc-hist-row { padding: 5px 10px; border-radius: 6px; }
.calc-hist-list row:hover .calc-hist-row { background: rgba(0, 0, 0, 0.06); }
.calc-hist-expr { font-size: 12px; color: #646D7A; }
.calc-hist-res { font-size: 13px; font-weight: 600; color: #D95E00; }
.calc-hist-empty { font-size: 12px; color: #646D7A; }
"#
        }
    };
    let provider = gtk::CssProvider::new();
    let _ = provider.load_from_data(build(&preferences::current()).as_bytes());
    if let Some(screen) = gtk::gdk::Screen::default() {
        gtk::StyleContext::add_provider_for_screen(
            &screen,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1,
        );
    }
    preferences::subscribe_widget(window, move |_, pref| {
        let _ = provider.load_from_data(build(pref).as_bytes());
    });
}

fn build_ui() -> GlassWindow {
    let glass = GlassWindow::new("Calculator", COMPACT_W, WIN_H, 12.0);
    glass.set_tint_alpha(0.76);
    let win = glass.window().clone();
    win.set_size_request(COMPACT_W, WIN_H);
    install_css(&win);

    let root = Box::new(Orientation::Vertical, 10);
    root.set_margin_start(14);
    root.set_margin_end(14);
    root.set_margin_top(10);
    root.set_margin_bottom(14);

    // Top bar
    let header_eb = gtk::EventBox::new();
    header_eb.set_visible_window(false);
    let header = Box::new(Orientation::Horizontal, 6);
    header_eb.add(&header);
    GlassWindow::attach_drag_handle(&win, &header_eb);

    let title = Label::new(Some("Calculator"));
    style(&title, "calc-title");
    header.pack_start(&title, false, false, 0);

    let mode_btn = Button::with_label("RAD");
    mode_btn.set_focus_on_click(false);
    mode_btn.set_tooltip_text(Some("Toggle Radians / Degrees"));
    style(&mode_btn, "calc-chip");
    let sci_btn = Button::with_label("Sci");
    sci_btn.set_focus_on_click(false);
    sci_btn.set_tooltip_text(Some("Toggle Scientific drawer (Ctrl+S)"));
    style(&sci_btn, "calc-chip");
    let hist_btn = Button::with_label("History");
    hist_btn.set_focus_on_click(false);
    hist_btn.set_tooltip_text(Some("Toggle History drawer (Ctrl+H)"));
    style(&hist_btn, "calc-chip");

    header.pack_start(&mode_btn, false, false, 4);
    header.pack_start(&sci_btn, false, false, 0);
    header.pack_start(&hist_btn, false, false, 0);

    let spacer = Box::new(Orientation::Horizontal, 0);
    header.pack_start(&spacer, true, true, 0);
    let controls = WindowControlsPill::new(&win);
    header.pack_end(controls.widget(), false, false, 0);
    root.pack_start(&header_eb, false, false, 0);

    // Display surface
    let display = Box::new(Orientation::Vertical, 4);
    style(&display, "calc-display");
    let disp_top = Box::new(Orientation::Horizontal, 6);
    let expr_lbl = Label::new(Some(""));
    expr_lbl.set_xalign(0.0);
    expr_lbl.set_ellipsize(gtk::pango::EllipsizeMode::Start);
    style(&expr_lbl, "calc-subtitle");
    let copy_btn = Button::with_label("Copy");
    copy_btn.set_focus_on_click(false);
    copy_btn.set_tooltip_text(Some("Copy result (Ctrl+C)"));
    style(&copy_btn, "calc-chip");
    let bksp_btn = Button::with_label("⌫");
    bksp_btn.set_focus_on_click(false);
    bksp_btn.set_tooltip_text(Some("Backspace"));
    style(&bksp_btn, "calc-chip");
    disp_top.pack_start(&expr_lbl, true, true, 0);
    disp_top.pack_end(&copy_btn, false, false, 0);
    disp_top.pack_end(&bksp_btn, false, false, 0);
    display.pack_start(&disp_top, false, false, 0);

    let readout_lbl = Label::new(Some("0"));
    readout_lbl.set_xalign(1.0);
    readout_lbl.set_selectable(true);
    readout_lbl.set_ellipsize(gtk::pango::EllipsizeMode::Start);
    style(&readout_lbl, "calc-readout");
    display.pack_start(&readout_lbl, false, false, 0);
    root.pack_start(&display, false, false, 0);

    // Collapsible History drawer
    let hist_panel = Box::new(Orientation::Vertical, 0);
    hist_panel.set_size_request(-1, 108);
    hist_panel.set_no_show_all(true);
    style(&hist_panel, "calc-hist-panel");
    let hist_scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    hist_scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
    hist_scroll.set_min_content_height(96);
    hist_scroll.show();
    let hist_list = ListBox::new();
    hist_list.set_selection_mode(SelectionMode::None);
    hist_list.set_activate_on_single_click(true);
    hist_list.show();
    style(&hist_list, "calc-hist-list");
    hist_scroll.add(&hist_list);
    hist_panel.pack_start(&hist_scroll, true, true, 0);
    root.pack_start(&hist_panel, false, false, 0);

    // Key area: optional scientific drawer on the left + standard 4x5 pad on the right
    let key_row = Box::new(Orientation::Horizontal, 8);
    let sci_panel = Box::new(Orientation::Vertical, 0);
    sci_panel.set_width_request(168);
    sci_panel.set_no_show_all(true);
    let sci_grid = Grid::new();
    sci_grid.set_row_spacing(8);
    sci_grid.set_column_spacing(8);
    sci_grid.set_row_homogeneous(true);
    sci_grid.set_column_homogeneous(true);
    sci_grid.show();
    sci_panel.pack_start(&sci_grid, true, true, 0);
    key_row.pack_start(&sci_panel, false, false, 0);

    let std_grid = Grid::new();
    std_grid.set_row_spacing(8);
    std_grid.set_column_spacing(8);
    std_grid.set_row_homogeneous(true);
    std_grid.set_column_homogeneous(true);
    key_row.pack_start(&std_grid, true, true, 0);
    root.pack_start(&key_row, true, true, 0);

    glass.set_child(&root);

    let state = CalcState {
        window: win.clone(),
        expression: Rc::new(RefCell::new(String::new())),
        subtitle: Rc::new(RefCell::new(String::new())),
        just_evaluated: Rc::new(Cell::new(false)),
        is_error: Rc::new(Cell::new(false)),
        mode: Rc::new(Cell::new(AngleMode::Radians)),
        sci_open: Rc::new(Cell::new(false)),
        history_open: Rc::new(Cell::new(false)),
        history: Rc::new(RefCell::new(Vec::new())),
        expr_lbl,
        readout_lbl,
        mode_btn: mode_btn.clone(),
        sci_btn: sci_btn.clone(),
        hist_btn: hist_btn.clone(),
        copy_btn: copy_btn.clone(),
        sci_panel,
        hist_panel,
        hist_list: hist_list.clone(),
    };
    state.refresh_history();

    // Scientific keys (3 columns × 5 rows)
    let sci_keys = [
        [("sin", "sin("), ("cos", "cos("), ("tan", "tan(")],
        [("asin", "asin("), ("acos", "acos("), ("atan", "atan(")],
        [("√", "sqrt("), ("ln", "ln("), ("log", "log(")],
        [("pow", "pow("), ("abs", "abs("), ("^", "^")],
        [("π", "pi"), ("e", "e"), ("n!", "!")],
    ];
    for (r, cols) in sci_keys.into_iter().enumerate() {
        for (c, (lbl, token)) in cols.into_iter().enumerate() {
            let st = state.clone();
            let is_op = token == "^" || token == "!";
            let btn = make_key(lbl, KeyKind::Function, None, move || {
                st.append_token(token, is_op);
            });
            btn.show();
            sci_grid.attach(&btn, c as i32, r as i32, 1, 1);
        }
    }

    // Standard keypad (4 columns × 5 rows)
    let std_keys: [[(&'static str, KeyKind); 4]; 5] = [
        [
            ("AC", KeyKind::Utility),
            ("(", KeyKind::Utility),
            (")", KeyKind::Utility),
            ("÷", KeyKind::Operator),
        ],
        [
            ("7", KeyKind::Digit),
            ("8", KeyKind::Digit),
            ("9", KeyKind::Digit),
            ("×", KeyKind::Operator),
        ],
        [
            ("4", KeyKind::Digit),
            ("5", KeyKind::Digit),
            ("6", KeyKind::Digit),
            ("−", KeyKind::Operator),
        ],
        [
            ("1", KeyKind::Digit),
            ("2", KeyKind::Digit),
            ("3", KeyKind::Digit),
            ("+", KeyKind::Operator),
        ],
        [
            ("±", KeyKind::Utility),
            ("0", KeyKind::Digit),
            (".", KeyKind::Digit),
            ("=", KeyKind::Equals),
        ],
    ];

    for (r, cols) in std_keys.into_iter().enumerate() {
        for (c, (lbl, kind)) in cols.into_iter().enumerate() {
            let st = state.clone();
            let btn = make_key(lbl, kind, None, move || match lbl {
                "AC" => st.clear_all(),
                "=" => st.eval_now(),
                "±" => st.toggle_sign(),
                "÷" | "×" | "−" | "+" => st.append_token(lbl, true),
                _ => st.append_token(lbl, false),
            });
            std_grid.attach(&btn, c as i32, r as i32, 1, 1);
        }
    }

    // Wire header actions
    let st = state.clone();
    mode_btn.connect_clicked(move |_| st.toggle_mode());
    let st = state.clone();
    sci_btn.connect_clicked(move |_| st.toggle_scientific());
    let st = state.clone();
    hist_btn.connect_clicked(move |_| st.toggle_history());
    let st = state.clone();
    copy_btn.connect_clicked(move |_| st.copy_readout());
    let st = state.clone();
    bksp_btn.connect_clicked(move |_| st.backspace());

    let st = state.clone();
    hist_list.connect_row_activated(move |_, row| {
        let val = row.widget_name().to_string();
        if !val.is_empty() {
            *st.expression.borrow_mut() = val;
            st.is_error.set(false);
            st.just_evaluated.set(false);
            st.sync_display();
        }
    });

    // Keyboard input
    let st = state.clone();
    win.connect_key_press_event(move |_, ev| {
        let ctrl = ev.state().contains(gdk::ModifierType::CONTROL_MASK);
        let key = ev.keyval();
        if ctrl {
            match key {
                gdk::keys::constants::c | gdk::keys::constants::C => {
                    st.copy_readout();
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::h | gdk::keys::constants::H => {
                    st.toggle_history();
                    return glib::Propagation::Stop;
                }
                gdk::keys::constants::s | gdk::keys::constants::S => {
                    st.toggle_scientific();
                    return glib::Propagation::Stop;
                }
                _ => {}
            }
        }
        match key {
            gdk::keys::constants::Return
            | gdk::keys::constants::KP_Enter
            | gdk::keys::constants::equal => {
                st.eval_now();
                glib::Propagation::Stop
            }
            gdk::keys::constants::BackSpace => {
                st.backspace();
                glib::Propagation::Stop
            }
            gdk::keys::constants::Escape => {
                st.clear_all();
                glib::Propagation::Stop
            }
            _ => {
                if let Some(ch) = key.to_unicode() {
                    match ch {
                        '0'..='9' | '.' | '(' | ')' | ',' => {
                            st.append_token(&ch.to_string(), false);
                            return glib::Propagation::Stop;
                        }
                        '+' => {
                            st.append_token("+", true);
                            return glib::Propagation::Stop;
                        }
                        '-' => {
                            st.append_token("−", true);
                            return glib::Propagation::Stop;
                        }
                        '*' => {
                            st.append_token("×", true);
                            return glib::Propagation::Stop;
                        }
                        '/' => {
                            st.append_token("÷", true);
                            return glib::Propagation::Stop;
                        }
                        '^' | '%' | '!' => {
                            st.append_token(&ch.to_string(), true);
                            return glib::Propagation::Stop;
                        }
                        'a'..='z' | 'A'..='Z' => {
                            st.append_token(&ch.to_ascii_lowercase().to_string(), false);
                            return glib::Propagation::Stop;
                        }
                        _ => {}
                    }
                }
                glib::Propagation::Proceed
            }
        }
    });

    glass
}

fn main() {
    gtk::init().expect("GTK initialization failed");
    finn_ui::theme();
    let app = build_ui();
    app.window().connect_destroy(|_| gtk::main_quit());
    app.show_all();
    gtk::main();
}
