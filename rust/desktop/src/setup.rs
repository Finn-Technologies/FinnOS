use finn_ui::{style, symbol};
use gtk::{prelude::*, Align, Box, Button, Label, Orientation::*, Overlay, Stack};

fn panel(text: &str, asset: &str, choices: &[&str]) -> Box {
    let row = Box::new(Horizontal, 0);
    row.set_valign(Align::Fill);
    row.set_homogeneous(true);
    let left = Box::new(Vertical, 30);
    left.set_valign(Align::Center);
    left.add(&symbol(asset));
    let title = Label::new(Some(text));
    title.set_justify(gtk::Justification::Center);
    style(&title, "date");
    left.add(&title);
    row.add(&left);
    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_halign(Align::Center);
    scroll.set_width_request(350);
    scroll.set_margin_top(195);
    let list = gtk::ListBox::new();
    style(&list, "choices");
    for choice in choices {
        let l = finn_ui::label(choice);
        l.set_margin_start(10);
        l.set_height_request(33);
        list.add(&l);
    }
    list.select_row(list.row_at_index(0).as_ref());
    scroll.add(&list);
    row.add(&scroll);
    row
}

pub fn populate(stage: &Overlay) {
    let stack = Stack::new();
    stack.set_transition_type(gtk::StackTransitionType::SlideLeftRight);
    stack.set_transition_duration(finn_ui::motion());
    style(&stack, "setup");
    let welcome = Overlay::new();
    let logo = Box::new(Horizontal, 15);
    logo.set_halign(Align::Center);
    logo.set_valign(Align::Start);
    logo.set_margin_top(180);
    logo.add(&symbol("brand"));
    let name = Label::new(Some("FinnOS"));
    style(&name, "username");
    logo.add(&name);
    let greeting = symbol("greeting");
    welcome.add(&greeting);
    welcome.add_overlay(&logo);
    stack.add_named(&welcome, "welcome");
    stack.add_named(
        &panel(
            "How do we talk?",
            "language-skill",
            &[
                "English (UK)",
                "Spanish",
                "Italian",
                "French",
                "Català",
                "German",
                "Afrikaans",
                "Chinese (Simplified)",
                "Hindi",
                "Korean",
                "Japanese",
                "Arabic",
                "Chinese (Traditional)",
                "Portuguese",
            ],
        ),
        "language",
    );
    stack.add_named(
        &panel(
            "A big world. But one country.\nWhere?",
            "globe",
            &[
                "Italy",
                "United Kingdom",
                "France",
                "Switzerland",
                "Germany",
                "Spain",
                "Portugal",
                "United States",
                "India",
                "Korea",
                "Japan",
                "China",
                "Indonesia",
                "Philippines",
            ],
        ),
        "country",
    );
    let appearance = panel(
        "Dark or light? Your choice.",
        "language-skill",
        &["Light", "Dark"],
    );
    stack.add_named(&appearance, "appearance");
    stage.add(&stack);
    let controls = Box::new(Horizontal, 20);
    controls.set_halign(Align::Center);
    controls.set_valign(Align::End);
    controls.set_margin_bottom(145);
    for backwards in [true, false] {
        let button = Button::new();
        button.set_size_request(56, 56);
        style(&button, "round");
        let arrow = symbol("chevron-right");
        if backwards {
            arrow.set_from_pixbuf(arrow.pixbuf().unwrap().flip(true).as_ref());
        }
        button.add(&arrow);
        arrow.show();
        button.set_no_show_all(true);
        button.set_visible(!backwards);
        let weak = button.downgrade();
        let names = ["welcome", "language", "country", "appearance"];
        stack.connect_visible_child_name_notify(move |s| {
            if let Some(b) = weak.upgrade() {
                b.set_visible(
                    s.visible_child_name().as_deref()
                        != Some(if backwards { "welcome" } else { "appearance" }),
                );
            }
        });
        let pages = stack.clone();
        button.connect_clicked(move |_| {
            if let Some(i) = names
                .iter()
                .position(|n| Some(*n) == pages.visible_child_name().as_deref())
            {
                if let Some(target) = names.get(if backwards {
                    i.saturating_sub(1)
                } else {
                    i + 1
                }) {
                    pages.set_visible_child_name(target);
                }
            }
        });
        controls.add(&button);
    }
    stage.add_overlay(&controls);
}
