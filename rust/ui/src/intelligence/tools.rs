//! In-window Writing Tools controller shared by the Rust apps.
//! The Cairo panel lives in a GTK overlay inside the app window (no compositor
//! popup subwindow), anchored beside right-clicked text or a toolbar button
//! with a soft right-side tail. Actions transform the selected text (or the
//! whole field when nothing is selected) through the loopback model and show
//! an Apple-style Original / Copy / Replace review card.

use super::{
    Action, ResultView, WritingPanel, PANEL_HEIGHT, SHELL_HEIGHT, SHELL_PAD, SHELL_WIDTH,
    TAIL_CENTER_Y, TAIL_TIP_X,
};
use crate::gtk::{
    self, gdk, glib, prelude::*, Align, DrawingArea, Fixed, Overlay, TextView,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    time::Duration,
};

const EDGE_MARGIN: i32 = 8;
const TAIL_EDGE_MARGIN: f64 = 22.0;

pub struct WritingTools {
    root_overlay: Overlay,
    layer: Overlay,
    fixed: Fixed,
    panel: WritingPanel,
    view: TextView,
    result: RefCell<Option<ResultView>>,
    generation: Cell<u64>,
    origin: Cell<(i32, i32)>,
    target: Cell<Option<(i32, i32)>>,
    open: Cell<bool>,
}

impl WritingTools {
    pub fn new(view: &TextView, root_overlay: &Overlay) -> Rc<Self> {
        let layer = Overlay::new();
        layer.set_halign(Align::Fill);
        layer.set_valign(Align::Fill);
        layer.set_hexpand(true);
        layer.set_vexpand(true);

        // Transparent full-window catcher: a click outside the panel closes it.
        let catcher = DrawingArea::new();
        catcher.set_hexpand(true);
        catcher.set_vexpand(true);
        catcher.add_events(gdk::EventMask::BUTTON_PRESS_MASK);

        let fixed = Fixed::new();
        fixed.set_halign(Align::Fill);
        fixed.set_valign(Align::Fill);
        fixed.set_hexpand(true);
        fixed.set_vexpand(true);

        layer.add(&catcher);
        layer.add_overlay(&fixed);
        root_overlay.add_overlay(&layer);
        root_overlay.set_overlay_pass_through(&layer, false);
        layer.set_no_show_all(true);
        layer.hide();

        let panel = WritingPanel::new();

        let tools = Rc::new(Self {
            root_overlay: root_overlay.clone(),
            layer,
            fixed,
            panel,
            view: view.clone(),
            result: RefCell::new(None),
            generation: Cell::new(0),
            origin: Cell::new((EDGE_MARGIN, EDGE_MARGIN)),
            target: Cell::new(None),
            open: Cell::new(false),
        });

        {
            let weak = Rc::downgrade(&tools);
            tools.panel.connect_action(move |action| {
                if let Some(tools) = weak.upgrade() {
                    tools.start_action(action);
                }
            });
        }
        {
            let weak = Rc::downgrade(&tools);
            catcher.connect_button_press_event(move |_, _| {
                if let Some(tools) = weak.upgrade() {
                    tools.close();
                }
                glib::Propagation::Stop
            });
        }

        tools
    }

    pub fn close(&self) {
        if !self.open.get() {
            return;
        }
        self.open.set(false);
        self.generation.set(self.generation.get() + 1);
        *self.result.borrow_mut() = None;
        self.layer.hide();
        self.layer.set_no_show_all(true);
    }

    /// Selected text when there is a selection (remembered for Replace),
    /// otherwise the whole note.
    fn editor_text(&self) -> String {
        let Some(buffer) = self.view.buffer() else {
            return String::new();
        };
        if let Some((start, end)) = buffer.selection_bounds() {
            self.target.set(Some((start.offset(), end.offset())));
            return buffer
                .text(&start, &end, true)
                .map(|text| text.to_string())
                .unwrap_or_default();
        }
        self.target.set(None);
        let (start, end) = buffer.bounds();
        buffer
            .text(&start, &end, true)
            .map(|text| text.to_string())
            .unwrap_or_default()
    }

    fn clear_fixed(&self) {
        for child in self.fixed.children() {
            self.fixed.remove(&child);
        }
    }

    fn show_panel_child(&self) {
        self.clear_fixed();
        self.fixed.put(self.panel.widget(), 0, 0);
        self.panel.widget().show_all();
    }

    fn reveal_layer(&self) {
        self.open.set(true);
        self.layer.set_no_show_all(false);
        self.layer.show_all();
        self.layer.show();
    }

    fn place_panel(&self, anchor_x: i32, anchor_y: i32) {
        let window_w = self.root_overlay.allocated_width().max(SHELL_WIDTH + 2 * EDGE_MARGIN);
        let window_h = self.root_overlay.allocated_height().max(SHELL_HEIGHT + 2 * EDGE_MARGIN);
        let x = (anchor_x - TAIL_TIP_X).clamp(
            EDGE_MARGIN,
            (window_w - SHELL_WIDTH - EDGE_MARGIN).max(EDGE_MARGIN),
        );
        let y = (anchor_y - TAIL_CENTER_Y).clamp(
            EDGE_MARGIN,
            (window_h - SHELL_HEIGHT - EDGE_MARGIN).max(EDGE_MARGIN),
        );
        let tail_local = f64::from(anchor_y - y - SHELL_PAD);
        let tail_local = tail_local.clamp(
            TAIL_EDGE_MARGIN,
            f64::from(PANEL_HEIGHT) - TAIL_EDGE_MARGIN,
        );
        self.panel.set_tail_y(tail_local);
        self.fixed.move_(self.panel.widget(), x, y);
        self.origin.set((x, y));
    }

    /// Opens the panel anchored to a toolbar widget (the orb button).
    pub fn show_for_button(self: &Rc<Self>, button: &impl IsA<gtk::Widget>) {
        let widget = button.upcast_ref::<gtk::Widget>();
        let bx = (widget.allocated_width() / 2).max(1);
        let by = (widget.allocated_height() / 2).max(1);
        let anchor = widget
            .translate_coordinates(&self.root_overlay, bx, by)
            .unwrap_or((bx, by));
        self.show_for_point(anchor.0, anchor.1);
    }

    /// Opens the panel anchored to a window point (right-click in the editor).
    pub fn show_for_point(self: &Rc<Self>, x: i32, y: i32) {
        self.generation.set(self.generation.get() + 1);
        *self.result.borrow_mut() = None;
        self.target.set(None);
        self.panel.reset();
        self.show_panel_child();
        self.place_panel(x, y);
        self.reveal_layer();
    }

    fn start_action(self: &Rc<Self>, action: Action) {
        let text = self.editor_text();
        if text.trim().is_empty() {
            self.show_error(
                action.label(),
                "Nothing to write. Type some text in the note first.",
            );
            return;
        }
        let generation = self.generation.get() + 1;
        self.generation.set(generation);

        let view = ResultView::new(action.label());
        view.set_working();

        let weak_original = Rc::downgrade(self);
        view.original_button.connect_clicked(move |_| {
            if let Some(tools) = weak_original.upgrade() {
                tools.close();
            }
        });

        let result_for_copy = view.clone();
        view.copy_button.connect_clicked(move |_| {
            let text = result_for_copy.result_text();
            gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD).set_text(&text);
            result_for_copy.set_copied_label();
            let reset_view = result_for_copy.clone();
            glib::timeout_add_local_once(Duration::from_millis(1300), move || {
                reset_view.reset_copy_label();
            });
        });

        let weak_replace = Rc::downgrade(self);
        let result_for_replace = view.clone();
        view.replace_button.connect_clicked(move |_| {
            let text = result_for_replace.result_text();
            if let Some(tools) = weak_replace.upgrade() {
                if let Some(buffer) = tools.view.buffer() {
                    if let Some((start, end)) = tools.target.get() {
                        let mut start_iter = buffer.iter_at_offset(start);
                        let mut end_iter = buffer.iter_at_offset(end);
                        buffer.delete(&mut start_iter, &mut end_iter);
                        buffer.insert(&mut start_iter, &text);
                    } else {
                        buffer.set_text(&text);
                    }
                }
                tools.close();
            }
        });

        *self.result.borrow_mut() = Some(view.clone());
        self.show_result_child(&view);

        let weak = Rc::downgrade(self);
        let port = super::default_port();
        super::request_action(action, text, port, move |result| {
            let Some(tools) = weak.upgrade() else {
                return;
            };
            if tools.generation.get() != generation || !tools.open.get() {
                return;
            }
            let current = tools.result.borrow().clone();
            if let Some(view) = current {
                match result {
                    Ok(answer) => view.set_result(&answer),
                    Err(message) => view.set_error(&message),
                }
            }
        });
    }

    fn show_result_child(&self, view: &ResultView) {
        self.clear_fixed();
        let (x, y) = self.origin.get();
        self.fixed
            .put(&view.widget, x + SHELL_PAD, y + SHELL_PAD);
        view.widget.show_all();
        if !self.open.get() {
            self.reveal_layer();
        }
    }

    fn show_error(self: &Rc<Self>, title: &str, message: &str) {
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let view = ResultView::new(title);
        view.set_error(message);
        let weak = Rc::downgrade(self);
        view.original_button.connect_clicked(move |_| {
            if let Some(tools) = weak.upgrade() {
                tools.close();
            }
        });
        *self.result.borrow_mut() = Some(view.clone());
        self.show_result_child(&view);
    }
}
