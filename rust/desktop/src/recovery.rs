use gtk::{
    glib, prelude::*, Box, Button, Entry, FileChooserAction, FileChooserButton, Label,
    Orientation::*, ScrolledWindow, TextView,
};
use std::{fs::File, path::Path, process::Command, sync::mpsc, time::Duration};

fn output(command: &mut Command) -> Result<String, String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let result = command.output().map_err(|e| format!("{name}: {e}"))?;
    if !result.status.success() {
        return Err(format!(
            "{name} ({}): {}",
            result.status,
            String::from_utf8_lossy(&result.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&result.stdout).into_owned())
}

fn valid_digest(text: &str) -> bool {
    text.len() == 128 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn verify(path: &Path, expected: &str) -> Result<String, String> {
    if !valid_digest(expected) {
        return Err("Enter exactly 128 hexadecimal digits for SHA-512.".into());
    }
    if !path.is_file() {
        return Err("Select a regular image file.".into());
    }
    let file = File::open(path).map_err(|e| e.to_string())?;
    check_stream(file.into(), expected)
}

fn check_stream(file: std::process::Stdio, expected: &str) -> Result<String, String> {
    // Using stdin avoids interpreting paths as options or parsing escaped filenames.
    let text = output(Command::new("sha512sum").stdin(file))?;
    let actual = text
        .split_whitespace()
        .next()
        .filter(|s| valid_digest(s))
        .ok_or("Invalid sha512sum output")?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err("SHA-512 mismatch. Do not use this image.".into());
    }
    Ok("SHA-512 matches the supplied digest.".into())
}

fn task(
    control: &impl IsA<gtk::Widget>,
    work: impl FnOnce() -> Result<String, String> + Send + 'static,
    show: impl Fn(String) + 'static,
) {
    control.set_sensitive(false);
    let weak = control.as_ref().downgrade();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    glib::timeout_add_local(Duration::from_millis(100), move || {
        let Some(widget) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        match rx.try_recv() {
            Ok(Ok(text)) => show(text),
            Ok(Err(error)) => show(format!("Error: {error}")),
            Err(mpsc::TryRecvError::Empty) => return glib::ControlFlow::Continue,
            Err(_) => show("Recovery task interrupted".into()),
        }
        widget.set_sensitive(true);
        glib::ControlFlow::Break
    });
}

pub fn page() -> Box {
    let page = Box::new(Vertical, 10);
    let refresh = Button::with_label("Refresh storage devices");
    refresh.set_halign(gtk::Align::Start);
    page.add(&refresh);
    let scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    let drives = TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .monospace(true)
        .build();
    drives.set_left_margin(14);
    drives.set_top_margin(12);
    scroll.add(&drives);
    page.pack_start(&scroll, true, true, 0);
    refresh.connect_clicked(move |b| {
        let buffer = drives.buffer().expect("TextView creates its buffer");
        buffer.set_text("Reading device list…");
        task(
            b,
            || {
                output(
                    Command::new("lsblk")
                        .args(["--output", "NAME,TYPE,SIZE,FSTYPE,LABEL,MOUNTPOINTS,RO"]),
                )
            },
            move |s| buffer.set_text(&s),
        );
    });
    refresh.emit_clicked();

    let note=Label::new(Some("Read-only diagnostics. Use a SHA-512 digest from a trusted source. A match checks file integrity only. It does not authenticate the publisher or test bootability."));
    note.set_line_wrap(true);
    note.set_xalign(0.);
    page.add(&note);
    let bar = Box::new(Horizontal, 8);
    let image = FileChooserButton::new("Select a recovery image", FileChooserAction::Open);
    image.set_local_only(true);
    image.set_width_chars(18);
    let digest = Entry::new();
    digest.set_placeholder_text(Some("Expected SHA-512"));
    let check = Button::with_label("Verify image");
    finn_ui::style(&check, "suggested-action");
    bar.add(&image);
    bar.pack_start(&digest, true, true, 0);
    bar.add(&check);
    page.add(&bar);
    let status = Label::new(None);
    status.set_line_wrap(true);
    status.set_xalign(0.);
    page.add(&status);
    let message = status.clone();
    image.connect_selection_changed(move |_| message.set_text(""));
    let message = status.clone();
    digest.connect_changed(move |_| message.set_text(""));
    let weak = bar.downgrade();
    check.connect_clicked(move |_| {
        let Some(bar) = weak.upgrade() else { return };
        let Some(path) = image.filename() else {
            status.set_text("Select a local recovery image.");
            return;
        };
        let expected = digest.text().trim().to_owned();
        status.set_text("Computing SHA-512…");
        let message = status.clone();
        task(
            &bar,
            move || verify(&path, &expected),
            move |s| message.set_text(&s),
        );
    });
    page
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_full_hex_digests() {
        assert!(super::valid_digest(&"aF".repeat(64)));
        for s in ["a".repeat(127), "0".repeat(129), "x".repeat(128)] {
            assert!(!super::valid_digest(&s));
        }
    }

    #[test]
    fn empty_stream_matches_only_its_digest() {
        let expected = concat!(
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce",
            "47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
        );
        assert!(super::check_stream(std::process::Stdio::null(), &expected.to_uppercase()).is_ok());
        assert!(super::check_stream(std::process::Stdio::null(), &"0".repeat(128)).is_err());
    }

    #[test]
    fn rejects_directories() {
        assert!(super::verify(std::path::Path::new("."), &"0".repeat(128)).is_err());
    }
}
