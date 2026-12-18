use gtk::{gio, glib, prelude::*, FileChooserAction as Action, ResponseType};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn tool(program: &str) -> Command {
    let mut cmd = Command::new(program);
    // Inherited TAR_OPTIONS can enable command execution during a listing.
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C.UTF-8")
        .stderr(Stdio::null());
    cmd
}

fn listing(path: &Path) -> io::Result<String> {
    if !path.is_file() {
        return Err(io::Error::other("Choose a regular archive file"));
    }
    let input = File::open(path)?;
    // A descriptor keeps user filenames out of unzip's wildcard expansion.
    let mut cmd = if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("zip"))
    {
        let mut cmd = tool("/usr/bin/unzip");
        cmd.args(["-Z1", "/proc/self/fd/0"]);
        cmd
    } else {
        let mut cmd = tool("/usr/bin/tar");
        cmd.args(["--list", "--quoting-style=escape", "--file=/proc/self/fd/0"]);
        cmd
    };
    let mut child = cmd.stdin(input).stdout(Stdio::piped()).spawn()?;
    const LIMIT: u64 = 512 * 1024;
    let mut data = Vec::new();
    let result = child
        .stdout
        .take()
        .unwrap()
        .take(LIMIT + 1)
        .read_to_end(&mut data);
    if result.is_err() || data.len() > LIMIT as usize {
        let _ = child.kill();
        let _ = child.wait();
        result?;
        return Err(io::Error::other(
            "Listing exceeds the 512 KiB preview limit",
        ));
    }
    if !child.wait()?.success() {
        return Err(io::Error::other(
            "Cannot list this archive. Check its format and integrity.",
        ));
    }
    Ok(String::from_utf8_lossy(&data).replace('\0', "�"))
}

fn create(source: &Path, output: &Path) -> io::Result<()> {
    let source = source.canonicalize()?;
    let Some((parent, name)) = source.parent().zip(source.file_name()) else {
        return Err(io::Error::other(
            "Choose a folder other than the filesystem root",
        ));
    };
    let destination = output
        .parent()
        .ok_or_else(|| io::Error::other("Missing output folder"))?
        .canonicalize()?;
    if destination.starts_with(&source) {
        return Err(io::Error::other(
            "Save the archive outside the selected folder",
        ));
    }
    if output.try_exists()? {
        return Err(io::Error::other("Choose a new filename"));
    }
    // Publish only a completed archive. A hard link also prevents overwrite
    // if a different file appears at the destination during compression.
    let temporary = destination.join(format!(".finn-archive-{}.tmp", std::process::id()));
    let file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&temporary)?;
    let result = tool("/usr/bin/tar")
        .current_dir(parent)
        .args(["-czf", "-", "--"])
        .arg(name)
        .stdin(Stdio::null())
        .stdout(file)
        .status()
        .and_then(|status| {
            if status.success() {
                fs::hard_link(&temporary, output)
            } else {
                Err(io::Error::other(
                    "Could not archive all files. Check permissions and disk space.",
                ))
            }
        });
    fs::remove_file(&temporary)?;
    result
}

fn choose(button: &gtk::Button, action: Action, title: &str, accept: &str) -> Option<PathBuf> {
    let window = button.toplevel()?.downcast::<gtk::Window>().ok()?;
    let dialog = gtk::FileChooserDialog::with_buttons(
        Some(title),
        Some(&window),
        action,
        &[
            ("Cancel", ResponseType::Cancel),
            (accept, ResponseType::Accept),
        ],
    );
    if action == Action::Save {
        dialog.set_current_name("Archive.tar.gz");
    }
    let path = (dialog.run() == ResponseType::Accept)
        .then(|| dialog.filename())
        .flatten();
    dialog.close();
    path
}

fn run(toolbar: &gtk::Box, buffer: &gtk::TextBuffer, path: PathBuf, source: Option<PathBuf>) {
    let toolbar = toolbar.clone();
    let buffer = buffer.clone();
    toolbar.set_sensitive(false);
    buffer.set_text(if source.is_some() {
        "Creating archive…"
    } else {
        "Reading archive…"
    });
    glib::MainContext::default().spawn_local(async move {
        let message = gio::spawn_blocking(move || -> io::Result<String> {
            if let Some(folder) = source {
                create(&folder, &path)?;
                return Ok(format!("Saved {}", path.display()));
            }
            Ok(format!("{}\n\n{}", path.display(), listing(&path)?))
        })
        .await;
        match message {
            Ok(Ok(text)) => buffer.set_text(&text),
            Ok(Err(err)) => buffer.set_text(&err.to_string()),
            Err(_) => buffer.set_text("Archive operation interrupted"),
        }
        toolbar.set_sensitive(true);
    });
}

pub fn page() -> gtk::Box {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let open = gtk::Button::with_label("Open archive…");
    finn_ui::style(&open, "suggested-action");
    let new = gtk::Button::with_label("Compress folder…");
    controls.add(&open);
    controls.add(&new);
    root.pack_start(&controls, false, false, 0);
    let view = gtk::TextView::new();
    view.set_editable(false);
    view.set_monospace(true);
    view.set_left_margin(12);
    view.set_top_margin(12);
    let buffer = view.buffer().unwrap();
    buffer.set_text("Open a ZIP or tar archive to browse its contents.");
    let scroll = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    scroll.add(&view);
    root.pack_start(&scroll, true, true, 0);
    if let Some(path) = std::env::args_os().nth(2) {
        run(&controls, &buffer, path.into(), None)
    }
    let bar = controls.downgrade();
    let text = buffer.clone();
    open.connect_clicked(move |button| {
        if let Some(path) = choose(button, Action::Open, "Open archive", "Open") {
            if let Some(bar) = bar.upgrade() {
                run(&bar, &text, path, None)
            }
        }
    });
    let bar = controls.downgrade();
    new.connect_clicked(move |button| {
        let Some(folder) = choose(button, Action::SelectFolder, "Choose a folder", "Select") else {
            return;
        };
        let Some(mut path) = choose(button, Action::Save, "Save compressed tar archive", "Save")
        else {
            return;
        };
        if !path.as_os_str().as_encoded_bytes().ends_with(b".tar.gz") {
            path.as_mut_os_string().push(".tar.gz");
        }
        if let Some(bar) = bar.upgrade() {
            run(&bar, &buffer, path, Some(folder))
        }
    });
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip_without_overwrite() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("archive-test-{}", std::process::id()));
        fs::create_dir(&root)?;
        let folder = root.join("--weird name");
        fs::create_dir(&folder)?;
        fs::write(folder.join("hello"), "abc")?;
        assert!(create(&folder, &folder.join("inside.tar.gz")).is_err());
        let target = root.join("out.tar.gz");
        create(&folder, &target)?;
        assert!(listing(&target)?.contains("--weird name/hello"));
        let original = fs::read(&target)?;
        assert!(create(&folder, &target).is_err());
        assert_eq!(fs::read(&target)?, original);
        fs::remove_dir_all(root)
    }
}
