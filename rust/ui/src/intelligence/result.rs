//! Review card shown after a Writing Tools action: preview result, then
//! Original / Copy / Replace, matching Apple's reviewed text flow.

use super::orb_widget;
use crate::style;
use gtk::{
    self, prelude::*, Align, Box, Button, Label, Orientation, PolicyType, ScrolledWindow,
    TextView, WrapMode,
};

#[derive(Clone)]
pub struct ResultView {
    pub widget: Box,
    pub original_button: Button,
    pub copy_button: Button,
    pub replace_button: Button,
    title_label: Label,
    status_label: Label,
    text_view: TextView,
}

impl ResultView {
    pub fn new(title: &str) -> Self {
        let widget = Box::new(Orientation::Vertical, 10);
        style(&widget, "writing-result");

        let header = Box::new(Orientation::Horizontal, 8);
        header.set_valign(Align::Center);
        let orb = orb_widget(18);
        let title_label = Label::new(Some(title));
        style(&title_label, "writing-title");
        title_label.set_xalign(0.0);
        title_label.set_ellipsize(gtk::pango::EllipsizeMode::End);

        let status_label = Label::new(Some(""));
        style(&status_label, "writing-status");
        status_label.set_xalign(1.0);
        status_label.set_valign(Align::Center);

        header.pack_start(&orb, false, false, 0);
        header.pack_start(&title_label, true, true, 0);
        header.pack_end(&status_label, false, false, 0);
        widget.pack_start(&header, false, false, 0);

        let scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
        scroll.set_policy(PolicyType::Never, PolicyType::Automatic);
        scroll.set_min_content_height(92);
        scroll.set_max_content_height(210);
        scroll.set_propagate_natural_height(true);
        scroll.set_shadow_type(gtk::ShadowType::None);

        let text_view = TextView::new();
        text_view.set_wrap_mode(WrapMode::WordChar);
        text_view.set_editable(false);
        text_view.set_cursor_visible(false);
        text_view.set_left_margin(0);
        text_view.set_right_margin(0);
        text_view.set_top_margin(0);
        text_view.set_bottom_margin(0);
        style(&text_view, "writing-preview");
        scroll.add(&text_view);
        widget.pack_start(&scroll, true, true, 0);

        let footer = Box::new(Orientation::Horizontal, 8);
        footer.set_valign(Align::Center);

        let original_button = Button::with_label("Original");
        original_button.set_focus_on_click(false);
        style(&original_button, "writing-btn");

        let copy_button = Button::with_label("Copy");
        copy_button.set_focus_on_click(false);
        copy_button.set_no_show_all(true);
        style(&copy_button, "writing-btn");

        let replace_button = Button::with_label("Replace");
        replace_button.set_focus_on_click(false);
        replace_button.set_no_show_all(true);
        style(&replace_button, "writing-btn");
        style(&replace_button, "primary");

        footer.pack_start(&original_button, false, false, 0);
        footer.pack_end(&replace_button, false, false, 0);
        footer.pack_end(&copy_button, false, false, 0);
        widget.pack_end(&footer, false, false, 0);

        Self {
            widget,
            original_button,
            copy_button,
            replace_button,
            title_label,
            status_label,
            text_view,
        }
    }

    pub fn set_title(&self, title: &str) {
        self.title_label.set_text(title);
    }

    /// Shows the pending state while the loopback model is answering.
    pub fn set_working(&self) {
        self.status_label.set_text("Writing…");
        self.set_text("");
        self.original_button.set_label("Original");
        self.copy_button.set_visible(false);
        self.replace_button.set_visible(false);
    }

    pub fn set_result(&self, text: &str) {
        self.status_label.set_text("");
        self.set_text(text);
        self.original_button.set_label("Original");
        self.copy_button.set_visible(true);
        self.copy_button.set_label("Copy");
        self.replace_button.set_visible(true);
    }

    pub fn set_error(&self, message: &str) {
        self.status_label.set_text("Couldn't finish");
        self.set_text(message);
        self.original_button.set_label("Close");
        self.copy_button.set_visible(false);
        self.replace_button.set_visible(false);
    }

    pub fn result_text(&self) -> String {
        let buffer = self.text_view.buffer().expect("Result TextView buffer");
        let (start, end) = buffer.bounds();
        buffer
            .text(&start, &end, true)
            .map(|text| text.to_string())
            .unwrap_or_default()
    }

    pub fn set_copied_label(&self) {
        self.copy_button.set_label("Copied");
    }

    pub fn reset_copy_label(&self) {
        self.copy_button.set_label("Copy");
    }

    fn set_text(&self, text: &str) {
        if let Some(buffer) = self.text_view.buffer() {
            buffer.set_text(text);
        }
    }
}
