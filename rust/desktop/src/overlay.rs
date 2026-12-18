use gtk::{
    cairo::{RectangleInt, Region},
    prelude::*,
    Box, Button, Label, Orientation, Popover,
};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

fn publish(name: &str, data: &str) -> io::Result<()> {
    let dir = Path::new(finn_ui::STATE_DIR);
    let tmp = dir.join(format!(".{name}.{}", gtk::glib::uuid_string_random()));
    let mut file = fs::File::create_new(&tmp)?;
    let result = file
        .write_all(data.as_bytes())
        .and_then(|_| fs::rename(&tmp, dir.join(name)));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn install(dock: &Box, panel: &gtk::Revealer) {
    let last = std::rc::Rc::new(std::cell::RefCell::new(None));
    let reset = last.clone();
    let update = move |dock: &Box, shown: bool| {
        let Some(win) = dock.toplevel().and_downcast::<gtk::Window>() else {
            return;
        };
        if !win.is_realized() {
            return;
        }
        let region = Region::create();
        let mut blur = String::new();
        for pill in dock.children().into_iter().filter(|w| w.is_visible()) {
            let Some((x, y)) = pill.translate_coordinates(&win, 0, 0) else {
                continue;
            };
            let (w, h) = (pill.allocated_width(), pill.allocated_height());
            if w <= 1 || h <= 1 {
                continue;
            }
            region
                .union_rectangle(&RectangleInt::new(x, y, w, h))
                .unwrap();
            blur.push_str(&format!("{x}\t{y}\t{w}\t{h}\t12\t1.000\n"));
        }

        let key = (blur.clone(), shown);
        if last.borrow().as_ref() == Some(&key) {
            return;
        }
        win.input_shape_combine_region(if shown { None } else { Some(&region) });
        if let Err(e) = publish(finn_ui::BLUR_RECTS, if shown { "" } else { &blur }) {
            eprintln!("Dock blur unavailable: {e}");
        }
        *last.borrow_mut() = Some(key);
    };
    let weak = panel.downgrade();
    let resize = update.clone();
    dock.connect_size_allocate(move |d, _| {
        if let Some(p) = weak.upgrade() {
            resize(d, p.reveals_child())
        }
    });
    let weak_panel = panel.downgrade();
    let mapped = update.clone();
    dock.connect_map(move |d| {
        if let Some(p) = weak_panel.upgrade() {
            mapped(d, p.reveals_child());
        }
    });
    let weak = dock.downgrade();
    panel.connect_reveal_child_notify(move |p| {
        if let Some(d) = weak.upgrade() {
            update(&d, p.reveals_child());
            if !p.reveals_child() {
                let cmd = format!("yield-focus {}\n", std::process::id());
                if let Err(e) = publish(finn_ui::WINDOW_COMMAND, &cmd) {
                    eprintln!("Cannot restore focus: {e}");
                }
            }
        }
    });
    dock.connect_unmap(move |_| {
        reset.borrow_mut().take();
        let _ = publish(finn_ui::BLUR_RECTS, "");
    });
}

fn windows(text: &str) -> impl Iterator<Item = (u64, &str, bool)> {
    text.lines().filter_map(|line| {
        let c: Vec<_> = line.split('\t').collect();
        if c.len() != 10 {
            return None;
        }
        Some((
            c[0].parse().ok()?,
            if c[2].is_empty() { c[1] } else { c[2] },
            c[8] == "1",
        ))
    })
}

pub fn overview(button: &Button, panel: &gtk::Revealer) {
    let weak = panel.downgrade();
    let popup = Popover::new(Some(button));
    popup.set_position(gtk::PositionType::Top);
    let rows = Box::new(Orientation::Vertical, 6);
    rows.set_border_width(12);
    popup.add(&rows);
    button.connect_clicked(move |_| {
        if let Some(panel) = weak.upgrade() {
            panel.set_reveal_child(false);
        }
        for row in rows.children() {
            rows.remove(&row);
        }
        let message = Label::new(None);
        message.set_max_width_chars(40);
        message.set_line_wrap(true);
        rows.add(&message);
        match fs::read_to_string(Path::new(finn_ui::STATE_DIR).join(finn_ui::WINDOWS)) {
            Err(e) => message.set_text(&format!("Window list unavailable: {e}")),
            Ok(data) => {
                message.set_text("No open windows");
                for (id, title, minimized) in windows(&data) {
                    message.set_text("Open windows");
                    let text = if minimized {
                        format!("{title} · Minimized")
                    } else {
                        title.to_owned()
                    };
                    let label = finn_ui::label(&text);
                    label.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    label.set_max_width_chars(32);
                    let b = Button::new();
                    b.add(&label);
                    let weak = popup.downgrade();
                    let error = message.clone();
                    b.connect_clicked(move |_| {
                        match publish(finn_ui::WINDOW_COMMAND, &format!("focus {id}\n")) {
                            Ok(()) => {
                                if let Some(p) = weak.upgrade() {
                                    p.popdown()
                                }
                            }
                            Err(e) => error.set_text(&e.to_string()),
                        }
                    });
                    rows.add(&b);
                }
            }
        }
        rows.show_all();
        popup.popup();
    });
}

#[test]
fn filters_metadata_and_bad_rows() {
    let data = "#OUT\t1280\t832\n7\tapp\tTitle\t1\t1\t42\t50\t0\t1\t0\ninvalid\trow";
    assert_eq!(windows(data).collect::<Vec<_>>(), vec![(7, "Title", true)]);
}
