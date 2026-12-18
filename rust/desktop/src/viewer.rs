use gtk::{
    gdk_pixbuf::Pixbuf, glib, prelude::*, Box, Button, DrawingArea, FileChooserAction,
    FileChooserDialog, FileFilter, Label, Orientation, ResponseType, Window,
};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
};

fn fit(w: i32, h: i32, iw: i32, ih: i32) -> f64 {
    (w.max(1) as f64 / iw as f64)
        .min(h.max(1) as f64 / ih as f64)
        .min(1.)
}

#[derive(Default)]
struct View {
    image: RefCell<Option<Pixbuf>>,
    zoom: Cell<Option<f64>>,
}

pub fn page() -> Box {
    let page = Box::new(Orientation::Vertical, 8);
    let bar = Box::new(Orientation::Horizontal, 6);
    page.add(&bar);
    let open = Button::with_label("Open image");
    finn_ui::style(&open, "suggested-action");
    bar.add(&open);
    let info = Label::new(Some("Choose an image to view"));
    info.set_line_wrap(true);
    page.add(&info);
    let canvas = DrawingArea::new();
    finn_ui::style(&canvas, "media-stage");
    page.pack_start(&canvas, true, true, 0);
    let state = Rc::new(View::default());
    canvas.connect_draw({
        let state = state.clone();
        move |area, ctx| {
            if let Some(pix) = state.image.borrow().as_ref() {
                let (w, h) = (area.allocated_width(), area.allocated_height());
                let scale = state
                    .zoom
                    .get()
                    .unwrap_or_else(|| fit(w, h, pix.width(), pix.height()));
                ctx.translate(
                    (w as f64 - scale * pix.width() as f64) / 2.,
                    (h as f64 - scale * pix.height() as f64) / 2.,
                );
                ctx.scale(scale, scale);
                ctx.set_source_pixbuf(pix, 0., 0.);
                let _ = ctx.paint();
            }
            glib::Propagation::Proceed
        }
    });
    for (label, factor) in [
        ("Fit", None),
        ("100%", Some(1.)),
        ("−", Some(0.8)),
        ("+", Some(1.25)),
    ] {
        let button = Button::with_label(label);
        bar.add(&button);
        button.set_sensitive(false);
        let state = state.clone();
        let area = canvas.clone();
        button.connect_clicked(move |_| {
            let image = state.image.borrow();
            let Some(pix) = image.as_ref() else { return };
            let current = state.zoom.get().unwrap_or_else(|| {
                fit(
                    area.allocated_width(),
                    area.allocated_height(),
                    pix.width(),
                    pix.height(),
                )
            });
            state.zoom.set(factor.map(|f| {
                if f == 1. {
                    1.
                } else {
                    (current * f).clamp(0.001, 16.)
                }
            }));
            area.queue_draw();
        });
    }
    let zoom_buttons: Vec<_> = bar.children().into_iter().skip(1).collect();
    let load = move |path: PathBuf| match Pixbuf::from_file(&path) {
        Ok(image) => {
            let image = image.apply_embedded_orientation().unwrap_or(image);
            info.set_text(&format!(
                "{}  ·  {} × {}",
                path.file_name().unwrap_or_default().to_string_lossy(),
                image.width(),
                image.height()
            ));
            state.image.replace(Some(image));
            state.zoom.set(None);
            for button in &zoom_buttons {
                button.set_sensitive(true)
            }
            canvas.queue_draw();
        }
        Err(e) => info.set_text(&e.to_string()),
    };
    if let Some(path) = std::env::args_os().nth(2) {
        load(path.into())
    }
    open.connect_clicked(move |button| {
        let parent = button.toplevel().and_then(|w| w.downcast::<Window>().ok());
        let dialog =
            FileChooserDialog::new(Some("Open image"), parent.as_ref(), FileChooserAction::Open);
        dialog.add_buttons(&[
            ("Cancel", ResponseType::Cancel),
            ("Open", ResponseType::Accept),
        ]);
        let filter = FileFilter::new();
        filter.add_pixbuf_formats();
        dialog.add_filter(filter);
        if dialog.run() == ResponseType::Accept {
            if let Some(path) = dialog.filename() {
                load(path)
            }
        }
        dialog.close();
    });
    page
}

#[cfg(test)]
mod tests {
    #[test]
    fn fitting_preserves_bounds() {
        assert_eq!(super::fit(600, 400, 1200, 400), 0.5);
        assert_eq!(super::fit(600, 400, 200, 1600), 0.25);
        assert_eq!(super::fit(600, 400, 100, 100), 1.);
    }
}
