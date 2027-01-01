use finn_native_apps::*;
#[allow(dead_code)]
#[path = "../../../apps/capture/src/backend.rs"]
mod backend;

#[derive(Default)]
struct Capture {
    pending: Option<Task<(Thumbnail, String)>>,
    preview: Option<Thumbnail>,
    status: String,
}
impl Client for Capture {
    fn initial_size(&self) -> (u32, u32) {
        (480, 380)
    }
    fn paint(&mut self, f: &mut Frame, i: &mut Input, w: f32, h: f32) {
        window_title(f, i, w, h, "Capture");
        let width = (w - 40.) / 3.;
        for (n, mode) in backend::CaptureMode::ALL.iter().enumerate() {
            i.button_enabled(
                f,
                Area(12. + n as f32 * (width + 8.), 44., width, 32.),
                ROW + n,
                mode.label(),
                n == 0,
                self.pending.is_none(),
            );
        }
        if let Some(preview) = &self.preview {
            f.contain(preview, Area(12., 88., w - 24., h - 126.));
        }
        footer(f, w, h, &self.status);
    }
    fn activate(&mut self, id: usize, _: &mut Input) {
        if self.pending.is_some() {
            return;
        }
        let Some(&mode) = id
            .checked_sub(ROW)
            .and_then(|n| backend::CaptureMode::ALL.get(n))
        else {
            return;
        };
        self.status = "Capturing…".into();
        self.pending = Some(Task::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(mode.delay_secs()));
            let frame = backend::capture_screen()?;
            let image = decode(&frame.png)?;
            let path = backend::default_screenshots_dir().join(backend::default_filename());
            backend::save_png(&path, &frame.png, false).map_err(|e| e.to_string())?;
            Ok((
                image,
                format!(
                    "{} × {}   ·   {}",
                    frame.width,
                    frame.height,
                    path.display()
                ),
            ))
        }));
    }
    fn key(&mut self, k: &Key, i: &mut Input) {
        if let Some(id) = focused_button(k, i) {
            self.activate(id, i)
        } else if matches!(k, Key::Named(NamedKey::Enter)) {
            self.activate(ROW, i)
        }
    }
    fn poll(&mut self) -> bool {
        let Some(result) = Task::poll(&mut self.pending) else {
            return false;
        };
        match result {
            Ok((image, status)) => {
                self.preview = Some(image);
                self.status = status
            }
            Err(e) => self.status = e,
        }
        true
    }
    fn work_pending(&self) -> bool {
        self.pending.is_some()
    }
}
fn main() -> Result {
    window::run("Capture", Capture::default())
}
