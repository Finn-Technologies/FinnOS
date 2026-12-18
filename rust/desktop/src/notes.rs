use gtk::{
    gio, glib, prelude::*, Box, Button, FileChooserAction, FileChooserDialog, Label, Orientation,
    ResponseType, ScrolledWindow, TextBuffer, TextView, Window,
};
use std::{
    cell::RefCell,
    fs,
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    rc::Rc,
};

struct Document {
    path: PathBuf,
    version: glib::GString,
}

fn load(path: &Path) -> io::Result<(Document, String)> {
    let metadata = path.symlink_metadata()?;
    if !metadata.is_file() || metadata.len() > 16 * 1024 * 1024 {
        return Err(io::Error::other("Choose a regular text file up to 16 MiB"));
    }
    let (bytes, etag) = gio::File::for_path(path)
        .load_contents(gio::Cancellable::NONE)
        .map_err(io::Error::other)?;
    let version = etag.ok_or_else(|| io::Error::other("File version unavailable"))?;
    let text = String::from_utf8(bytes).map_err(io::Error::other)?;
    if text.contains('\0') {
        return Err(io::Error::other("Cannot edit binary files"));
    }
    Ok((
        Document {
            path: path.to_owned(),
            version,
        },
        text,
    ))
}

fn create(path: &Path, text: &str) -> io::Result<Document> {
    // Publishing the completed file with a hard link preserves a racing writer's file.
    let temporary = path.with_file_name(format!(".{}.tmp", glib::uuid_string_random()));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temporary)?;
    let result = (|| {
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::hard_link(&temporary, path)
    })();
    let _ = fs::remove_file(temporary);
    result?;
    let (doc, contents) = load(path)?;
    if contents != text {
        return Err(io::Error::other("File changed during save"));
    }
    Ok(doc)
}

impl Document {
    fn save(&mut self, text: &str) -> io::Result<()> {
        if !self.path.symlink_metadata()?.is_file() {
            return Err(io::Error::other("File replaced"));
        }
        self.version = gio::File::for_path(&self.path)
            .replace_contents(
                text.as_bytes(),
                Some(&self.version),
                false,
                gio::FileCreateFlags::PRIVATE | gio::FileCreateFlags::REPLACE_DESTINATION,
                gio::Cancellable::NONE,
            )
            .map_err(io::Error::other)?
            .ok_or_else(|| io::Error::other("Cannot verify saved file"))?;
        Ok(())
    }
}

fn choose(window: &Window, save: bool) -> Option<PathBuf> {
    let label = if save { "Save as" } else { "Open" };
    let dialog = FileChooserDialog::with_buttons(
        Some(label),
        Some(window),
        if save {
            FileChooserAction::Save
        } else {
            FileChooserAction::Open
        },
        &[
            ("Cancel", ResponseType::Cancel),
            (label, ResponseType::Accept),
        ],
    );
    let dir = glib::user_special_dir(glib::UserDirectory::Documents)
        .unwrap_or_else(glib::home_dir)
        .join("FinnNotes");
    if save {
        let _ = fs::create_dir_all(&dir);
        dialog.set_current_name("Untitled.md");
    }
    if dir.is_dir() {
        dialog.set_current_folder(dir);
    }
    let selected = if dialog.run() == ResponseType::Accept {
        dialog.filename()
    } else {
        None
    };
    dialog.close();
    selected
}

fn discard(window: &Window, buffer: &TextBuffer) -> bool {
    if !buffer.is_modified() {
        return true;
    }
    let dialog = gtk::MessageDialog::new(
        Some(window),
        gtk::DialogFlags::MODAL,
        gtk::MessageType::Warning,
        gtk::ButtonsType::None,
        "Discard unsaved changes?",
    );
    dialog.add_button("Keep editing", ResponseType::Cancel);
    dialog.add_button("Discard", ResponseType::Reject);
    dialog.set_default_response(ResponseType::Cancel);
    let confirmed = dialog.run() == ResponseType::Reject;
    dialog.close();
    confirmed
}

pub fn page() -> Box {
    let page = Box::new(Orientation::Vertical, 8);
    let bar = Box::new(Orientation::Horizontal, 6);
    let status = Label::new(Some("Untitled"));
    status.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    status.set_xalign(0.);
    let view = TextView::new();
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_left_margin(12);
    view.set_right_margin(12);
    view.set_top_margin(10);
    view.set_bottom_margin(10);
    let buffer = view.buffer().unwrap();
    let scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.add(&view);
    page.pack_start(&bar, false, false, 0);
    page.pack_start(&scroll, true, true, 0);
    page.pack_start(&status, false, false, 0);
    let document = Rc::new(RefCell::new(None::<Document>));
    let message = status.clone();
    buffer.connect_modified_changed(move |buffer| {
        if buffer.is_modified() {
            message.set_text("Unsaved changes");
        }
    });
    let tracked = buffer.clone();
    page.connect_realize(move |page| {
        if let Some(window) = page.toplevel().and_downcast::<Window>() {
            let buffer = tracked.downgrade();
            window.connect_delete_event(move |window, _| {
                if buffer.upgrade().is_some_and(|b| !discard(window, &b)) {
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            });
        }
    });
    for action in ["New", "Open", "Save", "Save as"] {
        let button = Button::with_label(action);
        if action == "Save" {
            button.style_context().add_class("suggested-action");
        }
        bar.pack_start(&button, false, false, 0);
        let document = document.clone();
        let buffer = buffer.clone();
        let status = status.clone();
        button.connect_clicked(move |button| {
            let Some(window) = button.toplevel().and_downcast::<Window>() else {
                return;
            };
            let update = || -> io::Result<()> {
                match action {
                    "Open" | "New" => {
                        if !discard(&window, &buffer) {
                            return Ok(());
                        }
                        let (doc, text) = if action == "Open" {
                            let Some(path) = choose(&window, false) else {
                                return Ok(());
                            };
                            let (doc, text) = load(&path)?;
                            (Some(doc), text)
                        } else {
                            (None, String::new())
                        };
                        *document.borrow_mut() = doc;
                        buffer.set_text(&text);
                    }
                    _ => {
                        let (a, b) = buffer.bounds();
                        let text = buffer
                            .text(&a, &b, true)
                            .ok_or_else(|| io::Error::other("Text unavailable"))?;
                        if text.len() > 16 * 1024 * 1024 {
                            return Err(io::Error::other("Note exceeds 16 MiB"));
                        }
                        if action == "Save" && document.borrow().is_some() {
                            document.borrow_mut().as_mut().unwrap().save(&text)?;
                        } else {
                            let Some(path) = choose(&window, true) else {
                                return Ok(());
                            };
                            *document.borrow_mut() = Some(create(&path, &text)?);
                        }
                    }
                }
                buffer.set_modified(false);
                status.set_text(
                    &document
                        .borrow()
                        .as_ref()
                        .map(|doc| doc.path.display().to_string())
                        .unwrap_or_else(|| "Untitled".into()),
                );
                Ok(())
            };
            if let Err(error) = update() {
                status.set_text(&error.to_string());
                status.set_tooltip_text(Some(&error.to_string()));
            } else {
                status.set_tooltip_text(None);
            }
        });
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persist_and_protect() {
        let path = std::env::temp_dir().join(glib::uuid_string_random().as_str());
        let mut doc = create(&path, "初").unwrap();
        assert!(create(&path, "overwrite").is_err());
        assert_eq!(load(&path).unwrap().1, "初");
        doc.save("next").unwrap();
        assert_eq!(load(&path).unwrap().1, "next");
        doc.version = "stale".into();
        assert!(doc.save("lost").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "next");
        fs::write(&path, b"a\0b").unwrap();
        assert!(load(&path).is_err());
        fs::remove_file(path).unwrap();
    }
}
