//! Read-only drive diagnostics & pure-Rust SHA-512 verification UI using `finn_recovery`.

use finn_recovery::{detect_firmware_mode, detect_oses, parse_lsblk_json, sha512_file_hex, GIB};
use finn_ui::{
    glass::{GlassCard, GlassRowGroup},
    preferences,
};
use gtk::{
    glib, prelude::*, Align, Box, Button, Entry, FileChooserAction, FileChooserButton, Label,
    Orientation, ScrolledWindow, TextView,
};
use std::{path::Path, process::Command};

fn format_bytes(bytes: u64) -> String {
    if bytes >= GIB {
        format!("{:.1} GiB", bytes as f64 / GIB as f64)
    } else {
        format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn valid_sha512_hex(text: &str) -> bool {
    text.len() == 128 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn inspect_drives() -> String {
    let fw = detect_firmware_mode(Path::new("/sys/firmware/efi"));
    let mut out = format!("Firmware mode: {fw:?}\n\n");

    let cmd = Command::new("lsblk")
        .args([
            "--json",
            "--bytes",
            "--output",
            "NAME,PATH,MODEL,TRAN,ROTA,SIZE,PTTYPE,RM,RO,TYPE,FSTYPE,LABEL,MOUNTPOINT,PARTTYPE",
        ])
        .output();
    match cmd {
        Err(e) => out.push_str(&format!("Cannot run lsblk: {e}\n")),
        Ok(res) if !res.status.success() => {
            out.push_str(&format!(
                "lsblk failed ({}): {}\n",
                res.status,
                String::from_utf8_lossy(&res.stderr).trim()
            ));
        }
        Ok(res) => {
            let json = String::from_utf8_lossy(&res.stdout);
            match parse_lsblk_json(&json, "") {
                Err(e) => out.push_str(&format!("Failed parsing lsblk JSON: {e}\n")),
                Ok(disks) if disks.is_empty() => {
                    out.push_str("No physical block devices reported.\n");
                }
                Ok(disks) => {
                    let oses = detect_oses(&disks);
                    if !oses.is_empty() {
                        out.push_str("Detected operating systems:\n");
                        for os in &oses {
                            out.push_str(&format!(
                                "  • {:?} — {} ({})\n",
                                os.kind, os.name, os.partition_path
                            ));
                        }
                        out.push('\n');
                    }
                    out.push_str("Storage devices (read-only):\n");
                    for d in &disks {
                        out.push_str(&format!(
                            "  {}  {}  {}  table={:?}  ro={}  rm={}\n",
                            d.path,
                            format_bytes(d.size_bytes),
                            if d.model.is_empty() { "unknown model" } else { &d.model },
                            d.table_kind,
                            d.read_only,
                            d.removable
                        ));
                        for p in &d.partitions {
                            out.push_str(&format!(
                                "    ├─ {}  {}  fs={}  label={}  mount={}\n",
                                p.path,
                                format_bytes(p.size_bytes),
                                if p.fstype.is_empty() { "-" } else { &p.fstype },
                                if p.label.is_empty() { "-" } else { &p.label },
                                if p.mountpoint.is_empty() { "-" } else { &p.mountpoint }
                            ));
                        }
                    }
                }
            }
        }
    }
    out
}

fn verify_image_sha512(path: &Path, expected: &str) -> Result<String, String> {
    if !valid_sha512_hex(expected) {
        return Err("Enter exactly 128 hexadecimal digits for SHA-512.".into());
    }
    if !path.is_file() {
        return Err("Select a regular local image file.".into());
    }
    let actual = sha512_file_hex(path).map_err(|e| format!("Read failed: {e}"))?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(format!(
            "SHA-512 mismatch.\nExpected: {expected}\nActual:   {actual}"
        ));
    }
    Ok(format!("Verified OK — SHA-512 matches:\n{actual}"))
}

pub fn build() -> Box {
    let page = Box::new(Orientation::Vertical, 14);
    page.set_margin_start(28);
    page.set_margin_end(28);
    page.set_margin_top(24);
    page.set_margin_bottom(24);

    let header = Label::new(Some("Recovery Diagnostics"));
    header.set_xalign(0.0);
    header.style_context().add_class("shell-oobe-title");
    header
        .style_context()
        .add_class(if preferences::is_dark() { "shell-dark" } else { "shell-light" });
    preferences::subscribe_widget(&header, |l, p| {
        l.style_context()
            .add_class(if p.dark { "shell-dark" } else { "shell-light" });
        l.style_context()
            .remove_class(if p.dark { "shell-light" } else { "shell-dark" });
    });
    page.pack_start(&header, false, false, 0);

    let sub = Label::new(Some(
        "Read-only drive inventory and pure-Rust SHA-512 integrity check. No disk writes are performed here.",
    ));
    sub.set_xalign(0.0);
    sub.set_line_wrap(true);
    sub.style_context().add_class(if preferences::is_dark() {
        "shell-dark-mute"
    } else {
        "shell-light-mute"
    });
    page.pack_start(&sub, false, false, 0);

    let refresh_btn = Button::with_label("Refresh drives");
    refresh_btn.set_halign(Align::Start);
    page.pack_start(&refresh_btn, false, false, 0);

    let card = GlassCard::with_radius(10.0);
    let scroll = ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    let drives_view = TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .monospace(true)
        .build();
    drives_view.set_left_margin(14);
    drives_view.set_top_margin(12);
    drives_view.set_right_margin(14);
    drives_view.set_bottom_margin(12);
    scroll.add(&drives_view);
    card.widget().pack_start(&scroll, true, true, 0);
    page.pack_start(card.widget(), true, true, 0);

    refresh_btn.connect_clicked({
        let tv = drives_view;
        move |b| {
            let btn = b.clone();
            let buf = tv.buffer().expect("TextView buffer");
            btn.set_sensitive(false);
            buf.set_text("Scanning block devices (read-only)…");
            glib::MainContext::default().spawn_local(async move {
                let text = gtk::gio::spawn_blocking(inspect_drives)
                    .await
                    .unwrap_or_else(|_| "Device scan interrupted".into());
                buf.set_text(&text);
                btn.set_sensitive(true);
            });
        }
    });
    refresh_btn.emit_clicked();

    let verify_group = GlassRowGroup::with_radius(10.0);
    let bar = Box::new(Orientation::Horizontal, 8);
    let picker = FileChooserButton::new("Select image file", FileChooserAction::Open);
    picker.set_local_only(true);
    picker.set_width_chars(18);
    let digest = Entry::new();
    digest.set_placeholder_text(Some("Expected SHA-512 (128 hex chars)"));
    let verify_btn = Button::with_label("Verify SHA-512");
    finn_ui::style(&verify_btn, "suggested-action");
    bar.add(&picker);
    bar.pack_start(&digest, true, true, 0);
    bar.add(&verify_btn);
    verify_group.add_row(&bar);

    let status = Label::new(None);
    status.set_xalign(0.0);
    status.set_line_wrap(true);
    verify_group.add_row(&status);
    page.pack_start(verify_group.widget(), false, false, 0);

    picker.connect_selection_changed({
        let s = status.clone();
        move |_| s.set_text("")
    });
    digest.connect_changed({
        let s = status.clone();
        move |_| s.set_text("")
    });
    verify_btn.connect_clicked(move |b| {
        let Some(path) = picker.filename() else {
            status.set_text("Select a local recovery image first.");
            return;
        };
        let expected = digest.text().trim().to_owned();
        let btn = b.clone();
        let st = status.clone();
        btn.set_sensitive(false);
        st.set_text("Computing SHA-512 in pure Rust…");
        glib::MainContext::default().spawn_local(async move {
            let result = gtk::gio::spawn_blocking(move || verify_image_sha512(&path, &expected)).await;
            match result {
                Ok(Ok(ok)) => st.set_text(&ok),
                Ok(Err(err)) => st.set_text(&format!("Error: {err}")),
                Err(_) => st.set_text("Verification interrupted"),
            }
            btn.set_sensitive(true);
        });
    });

    page
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_sha512_and_empty_file() {
        assert!(valid_sha512_hex(&"aF".repeat(64)));
        assert!(!valid_sha512_hex(&"a".repeat(127)));
        assert!(!valid_sha512_hex(&"z".repeat(128)));

        let tmp = std::env::temp_dir().join(format!("finn-recovery-ui-{}.bin", std::process::id()));
        std::fs::write(&tmp, b"").unwrap();
        let expected = concat!(
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce",
            "47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
        );
        assert!(verify_image_sha512(&tmp, expected).is_ok());
        assert!(verify_image_sha512(&tmp, &"0".repeat(128)).is_err());
        let _ = std::fs::remove_file(&tmp);
    }
}
