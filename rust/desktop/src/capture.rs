use gtk::{gdk, gdk_pixbuf::Pixbuf, gio, glib, prelude::*};
use std::{
    cell::RefCell,
    fs::{self, DirBuilder, File, OpenOptions},
    io,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};

struct Pending(PathBuf);

impl Pending {
    fn request(state: &Path) -> io::Result<Self> {
        // The compositor writes as root. Ask it to write into a fresh private
        // directory under its allowed state root, never to a user-selected path.
        let dir = state.join(format!("capture-{}", glib::uuid_string_random()));
        DirBuilder::new().mode(0o700).create(&dir)?;
        let pending = Self(dir);
        let line = format!("{}\n", pending.png().display());
        if line.len() > 1024 || line.lines().count() != 1 {
            return Err(io::Error::other("Invalid compositor capture path"));
        }
        let staged = pending.0.join("request");
        fs::write(&staged, line)?;
        // Publish the complete line atomically without replacing a pending job.
        fs::hard_link(staged, state.join("capture-request")).map_err(|e| {
            if e.kind() == io::ErrorKind::AlreadyExists {
                io::Error::other("Another capture is pending")
            } else {
                e
            }
        })?;
        Ok(pending)
    }
    fn png(&self) -> PathBuf {
        self.0.join("screen.png")
    }
    fn ready(&self) -> io::Result<bool> {
        self.0.join("screen.png.done").try_exists()
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn save(source: &Path, path: &Path) -> io::Result<()> {
    let mut input = File::open(source)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    if let Err(e) = io::copy(&mut input, &mut output).and_then(|_| output.sync_all()) {
        let _ = fs::remove_file(path);
        return Err(e);
    }
    Ok(())
}

async fn capture() -> Result<(PathBuf, Pixbuf), Box<dyn std::error::Error>> {
    let job = Pending::request(Path::new(finn_ui::STATE_DIR))?;
    let start = Instant::now();
    while !job.ready()? {
        if start.elapsed() > Duration::from_secs(5) {
            return Err("The compositor did not finish the screenshot in time".into());
        }
        glib::timeout_future(Duration::from_millis(100)).await;
    }
    // A .done marker also follows failed frame grabs.
    let image = Pixbuf::from_file(job.png())?;
    let folder = glib::user_special_dir(glib::UserDirectory::Pictures)
        .unwrap_or_else(|| glib::home_dir().join("Pictures"))
        .join("Screenshots");
    fs::create_dir_all(&folder)?;
    let stamp = glib::DateTime::now_local()?.format("%Y%m%d-%H%M%S-%f")?;
    let path = folder.join(format!("FinnOS-{stamp}.png"));
    save(&job.png(), &path)?;
    Ok((path, image))
}

pub fn page() -> gtk::Box {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let delay = gtk::SpinButton::with_range(0., 60., 1.);
    let snap = gtk::Button::with_label("Capture screen");
    finn_ui::style(&snap, "suggested-action");
    let copy = gtk::Button::with_label("Copy image");
    let open = gtk::Button::with_label("Open");
    for button in [&copy, &open] {
        button.set_sensitive(false);
    }
    controls.add(&gtk::Label::new(Some("Delay (seconds)")));
    controls.add(&delay);
    controls.add(&snap);
    controls.add(&copy);
    controls.add(&open);
    root.pack_start(&controls, false, false, 0);
    let preview = gtk::Image::new();
    finn_ui::style(&preview, "media-stage");
    root.pack_start(&preview, true, true, 0);
    let status = gtk::Label::new(Some("Capture will hide this window and save a PNG."));
    status.set_line_wrap(true);
    status.set_selectable(true);
    root.pack_start(&status, false, false, 0);

    let last = Rc::new(RefCell::new(None::<(PathBuf, Pixbuf)>));
    copy.connect_clicked({
        let last = last.clone();
        let status = status.clone();
        move |button| {
            if let Some((_, image)) = &*last.borrow() {
                button.clipboard(&gdk::SELECTION_CLIPBOARD).set_image(image);
                status.set_text("Image sent to clipboard");
            }
        }
    });
    open.connect_clicked({
        let last = last.clone();
        let status = status.clone();
        move |_| {
            if let Some((path, _)) = &*last.borrow() {
                let uri = gio::File::for_path(path).uri();
                if let Err(e) =
                    gio::AppInfo::launch_default_for_uri(&uri, gio::AppLaunchContext::NONE)
                {
                    status.set_text(&e.to_string());
                }
            }
        }
    });
    let controls = controls.downgrade();
    snap.connect_clicked(move |button| {
        let Some(window) = button
            .toplevel()
            .and_then(|w| w.downcast::<gtk::Window>().ok())
        else {
            return;
        };
        let Some(toolbar) = controls.upgrade() else {
            return;
        };
        let wait = Duration::from_secs(delay.value_as_int() as u64).max(Duration::from_millis(300));
        toolbar.set_sensitive(false);
        window.hide();
        let (last, preview, status, copy, open) = (
            last.clone(),
            preview.clone(),
            status.clone(),
            copy.clone(),
            open.clone(),
        );
        glib::MainContext::default().spawn_local(async move {
            glib::timeout_future(wait).await;
            match capture().await {
                Ok((path, image)) => {
                    let scale = (560. / image.width() as f64)
                        .min(280. / image.height() as f64)
                        .min(1.);
                    let thumb = image.scale_simple(
                        ((image.width() as f64 * scale) as i32).max(1),
                        ((image.height() as f64 * scale) as i32).max(1),
                        gtk::gdk_pixbuf::InterpType::Bilinear,
                    );
                    preview.set_from_pixbuf(thumb.as_ref());
                    status.set_text(&format!("Saved {}", path.display()));
                    last.replace(Some((path, image)));
                    copy.set_sensitive(true);
                    open.set_sensitive(true);
                }
                Err(e) => status.set_text(&format!("Capture failed — {e}")),
            }
            toolbar.set_sensitive(true);
            window.present();
        });
    });
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exclusive_request_and_save() -> io::Result<()> {
        let state =
            std::env::temp_dir().join(format!("capture-test-{}", glib::uuid_string_random()));
        fs::create_dir(&state)?;
        let pending = Pending::request(&state)?;
        assert!(Pending::request(&state).is_err());
        assert_eq!(
            fs::read_to_string(state.join("capture-request"))?,
            format!("{}\n", pending.png().display())
        );
        assert!(!pending.ready()?);
        fs::write(pending.png(), "first")?;
        fs::write(pending.0.join("screen.png.done"), "ok\n")?;
        assert!(pending.ready()?);
        let target = state.join("saved.png");
        save(&pending.png(), &target)?;
        fs::write(pending.png(), "second")?;
        assert!(save(&pending.png(), &target).is_err());
        assert_eq!(fs::read_to_string(target)?, "first");
        drop(pending);
        fs::remove_dir_all(state)
    }
}
