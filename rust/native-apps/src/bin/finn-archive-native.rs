use finn_native_apps::*;
use std::path::PathBuf;
#[allow(dead_code)]
#[path = "../../../apps/archive/src/archive.rs"]
mod archive;
#[derive(Default)]
struct Archive {
    path: Editor,
    loaded: Option<archive::ArchiveSummary>,
    start: usize,
    count: usize,
    status: String,
    task: Option<Task<(Option<archive::ArchiveSummary>, String)>>,
}
impl Archive {
    fn request(&mut self, id: usize) {
        if self.task.is_some() {
            return;
        }
        let path = PathBuf::from(&self.path.text);
        if id == 3
            && !self
                .loaded
                .as_ref()
                .is_some_and(|s| s.path == path && s.unsafe_count == 0)
        {
            return;
        }
        self.status = "Working…".into();
        self.task = Some(Task::spawn(move || {
            if id == 3 {
                let dir = archive::default_extract_here_dir(&path).map_err(|e| e.to_string())?;
                let report =
                    archive::extract_archive(&path, &dir, false).map_err(|e| e.to_string())?;
                return Ok((
                    None,
                    format!("Extracted {} files to {}", report.files, dir.display()),
                ));
            }
            let target = if id == 4 {
                let mut out = path.as_os_str().to_owned();
                out.push(".zip");
                let target = PathBuf::from(out);
                archive::create_archive(&path, &target).map_err(|e| e.to_string())?;
                target
            } else {
                path
            };
            let data = archive::inspect_archive(&target).map_err(|e| e.to_string())?;
            let info = format!(
                "{}  ·  {} entries  ·  {}  ·  {} unsafe",
                data.format.label(),
                data.entries.len(),
                archive::format_bytes(data.total_uncompressed),
                data.unsafe_count
            );
            Ok((Some(data), info))
        }));
    }
}
impl Client for Archive {
    fn paint(&mut self, f: &mut Frame, i: &mut Input, w: f32, h: f32) {
        window_title(f, i, w, h, "Archive");
        self.path.field(
            f,
            i,
            Area(12., 44., w - 228., 32.),
            "Archive or folder path",
        );
        i.button_enabled(
            f,
            Area(w - 208., 44., 72., 32.),
            2,
            "Open",
            false,
            self.task.is_none(),
        );
        let dir = PathBuf::from(&self.path.text).is_dir();
        i.button_enabled(
            f,
            Area(w - 128., 44., 116., 32.),
            if dir { 4 } else { 3 },
            if dir { "Create ZIP" } else { "Extract here" },
            true,
            self.task.is_none()
                && (dir
                    || self.loaded.as_ref().is_some_and(|s| {
                        s.unsafe_count == 0 && s.path == PathBuf::from(&self.path.text)
                    })),
        );
        self.count = count(h);
        if let Some(data) = &self.loaded {
            for (n, e) in data
                .entries
                .iter()
                .skip(self.start)
                .take(self.count)
                .enumerate()
            {
                let y = 105. + STEP * n as f32;
                f.label(
                    &e.path,
                    18.,
                    y,
                    BODY,
                    w - 150.,
                    if e.is_unsafe { DANGER } else { WINDOW_INK },
                );
                f.label(
                    &archive::format_bytes(e.uncompressed_size),
                    w - 112.,
                    y,
                    LABEL,
                    94.,
                    WINDOW_HINT,
                );
            }
        }
        footer(f, w, h, &self.status);
    }
    fn activate(&mut self, id: usize, _: &mut Input) {
        if matches!(id, 2..=4) {
            self.request(id)
        }
    }
    fn key(&mut self, k: &Key, i: &mut Input) {
        if self.task.is_some() {
            return;
        }
        if let Some(id) = focused_button(k, i) {
            self.activate(id, i);
            return;
        }
        if matches!(k, Key::Named(NamedKey::Enter)) {
            self.request(2);
            return;
        }
        if !page(
            k,
            &mut self.start,
            self.count,
            self.loaded.as_ref().map_or(0, |s| s.entries.len()),
        ) {
            self.path.key(k, i);
        }
    }
    fn wants_paste(&self) -> bool {
        true
    }
    fn wants_clipboard(&self) -> bool {
        true
    }
    fn paste(&mut self, id: usize, t: &str) {
        if id == FIELD && self.task.is_none() {
            self.path.insert(t)
        }
    }
    fn select_text(&mut self, _: usize, s: TextSelection) {
        self.path.select(s)
    }
    fn commit_text(&mut self, _: usize, t: &str) {
        self.path.insert(t)
    }
    fn work_pending(&self) -> bool {
        self.task.is_some()
    }
    fn poll(&mut self) -> bool {
        let Some(res) = Task::poll(&mut self.task) else {
            return false;
        };
        match res {
            Ok((data, status)) => {
                self.status = status;
                if let Some(data) = data {
                    self.path = Editor::new(data.path.to_string_lossy().into());
                    self.loaded = Some(data);
                    self.start = 0;
                }
            }
            Err(e) => {
                self.loaded = None;
                self.status = e;
            }
        }
        true
    }
}
fn main() -> Result {
    let mut app = Archive::default();
    if let Some(p) = argument() {
        app.path = Editor::new(p.to_string_lossy().into());
        if p.is_file() {
            app.request(2)
        }
    }
    window::run("Archive", app)
}
