use finn_native_apps::*;
use std::path::PathBuf;
#[allow(dead_code)]
#[path = "../../../apps/files/src/fs_ops.rs"]
mod fs_ops;
#[allow(dead_code)]
#[path = "../../../apps/files/src/icons.rs"]
mod icons;

const UP: usize = 2;
const HIDDEN: usize = 3;
const NEW: usize = 4;
const RENAME: usize = 5;
const OPEN: usize = 6;
const APPLY: usize = 7;
const CANCEL: usize = 8;
#[derive(Default)]
struct Files {
    dir: PathBuf,
    entries: Vec<fs_ops::FileEntry>,
    start: usize,
    count: usize,
    selected: Option<usize>,
    hidden: bool,
    editing: Option<usize>,
    field: Editor,
    status: String,
    task: Option<Task<(PathBuf, Vec<fs_ops::FileEntry>, String)>>,
}
impl Files {
    fn load(&mut self, dir: PathBuf) {
        let hidden = self.hidden;
        self.selected = None;
        self.editing = None;
        self.status = "Loading…".into();
        self.task = Some(Task::spawn(move || {
            let entries = fs_ops::list_directory(&dir, hidden).map_err(|e| e.to_string())?;
            let space = fs_ops::free_space_bytes(&dir)
                .map(|v| format!(" · {} free", fs_ops::format_size(v)))
                .unwrap_or_default();
            let status = format!("{} items{space}", entries.len());
            Ok((dir, entries, status))
        }));
    }
    fn open(&mut self) {
        if let Some(e) = self.selected.and_then(|n| self.entries.get(n)) {
            if e.path.is_dir() {
                self.load(e.path.clone())
            } else if let Err(err) = fs_ops::open_with_system(&e.path) {
                self.status = err;
            }
        }
    }
}
impl Client for Files {
    fn paint(&mut self, f: &mut Frame, i: &mut Input, w: f32, h: f32) {
        window_title(f, i, w, h, &format!("Files   {}", self.dir.display()));
        self.count = count(h);
        if self.editing.is_some() {
            self.field
                .field(f, i, Area(12., 44., w - 184., 32.), "Name");
            i.button(f, Area(w - 164., 44., 72., 32.), CANCEL, "Cancel", false);
            i.button(f, Area(w - 84., 44., 72., 32.), APPLY, "Apply", true);
        } else if self.task.is_none() {
            let width = (w - 56.) / 5.;
            for (n, (id, name)) in [
                (UP, "Up"),
                (
                    HIDDEN,
                    if self.hidden {
                        "Hide dotfiles"
                    } else {
                        "Show hidden"
                    },
                ),
                (NEW, "New folder"),
                (RENAME, "Rename"),
                (OPEN, "Open"),
            ]
            .into_iter()
            .enumerate()
            {
                i.button_enabled(
                    f,
                    Area(12. + n as f32 * (width + 8.), 44., width, 32.),
                    id,
                    name,
                    false,
                    id < RENAME || self.selected.is_some(),
                );
            }
            for (n, e) in self
                .entries
                .iter()
                .skip(self.start)
                .take(self.count)
                .enumerate()
            {
                let idx = self.start + n;
                let info = if e.is_dir {
                    "Folder".into()
                } else {
                    fs_ops::format_size(e.size)
                };
                row(
                    f,
                    i,
                    w,
                    n,
                    ROW + idx,
                    &e.name,
                    &info,
                    self.selected == Some(idx),
                );
            }
        }
        footer(f, w, h, &self.status);
    }
    fn activate(&mut self, id: usize, i: &mut Input) {
        if self.task.is_some() {
            return;
        }
        if let Some(mode) = self.editing {
            if id == CANCEL {
                self.editing = None
            }
            if id == APPLY {
                let res = if mode == NEW {
                    fs_ops::create_folder(&self.dir, &self.field.text)
                } else if let Some(e) = self.selected.and_then(|n| self.entries.get(n)) {
                    fs_ops::rename_entry(&e.path, &self.field.text)
                } else {
                    return;
                };
                match res {
                    Ok(_) => self.load(self.dir.clone()),
                    Err(e) => self.status = e.to_string(),
                }
            }
            return;
        }
        match id {
            UP => {
                if let Some(dir) = self.dir.parent() {
                    self.load(dir.to_owned())
                }
            }
            HIDDEN => {
                self.hidden = !self.hidden;
                self.load(self.dir.clone())
            }
            OPEN => self.open(),
            NEW | RENAME => {
                self.field = Editor::default();
                if id == RENAME {
                    let Some(e) = self.selected.and_then(|n| self.entries.get(n)) else {
                        return;
                    };
                    self.field = Editor::new(e.name.clone());
                    self.field.select(TextSelection::All);
                }
                self.editing = Some(id);
                i.focus = Action::Control(FIELD);
            }
            _ if id >= ROW && id - ROW < self.entries.len() => {
                if self.selected == Some(id - ROW) {
                    self.open()
                } else {
                    self.selected = Some(id - ROW)
                }
            }
            _ => {}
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
        if self.editing.is_some() {
            match k {
                Key::Named(NamedKey::Escape) => self.activate(CANCEL, i),
                Key::Named(NamedKey::Enter) => self.activate(APPLY, i),
                _ => {
                    self.field.key(k, i);
                }
            }
        } else if !page(k, &mut self.start, self.count, self.entries.len()) {
            match k {
                Key::Named(NamedKey::Backspace) => self.activate(UP, i),
                Key::Named(NamedKey::F5) => self.load(self.dir.clone()),
                Key::Named(NamedKey::Enter) => self.open(),
                _ => {}
            }
        }
    }
    fn wants_paste(&self) -> bool {
        true
    }
    fn wants_clipboard(&self) -> bool {
        true
    }
    fn paste(&mut self, id: usize, t: &str) {
        if id == FIELD && self.editing.is_some() {
            self.field.insert(t)
        }
    }
    fn select_text(&mut self, _: usize, s: TextSelection) {
        self.field.select(s)
    }
    fn commit_text(&mut self, _: usize, t: &str) {
        self.field.insert(t)
    }
    fn poll(&mut self) -> bool {
        let Some(res) = Task::poll(&mut self.task) else {
            return false;
        };
        match res {
            Ok((dir, entries, status)) => {
                self.dir = dir;
                self.entries = entries;
                self.start = 0;
                self.status = status;
            }
            Err(e) => self.status = e,
        }
        true
    }
    fn work_pending(&self) -> bool {
        self.task.is_some()
    }
}
fn main() -> Result {
    let mut files = Files {
        dir: fs_ops::home_dir(),
        ..Files::default()
    };
    let dir = argument()
        .map(|p| {
            if p.is_file() {
                p.parent().unwrap_or(&files.dir).to_owned()
            } else {
                p
            }
        })
        .unwrap_or_else(|| files.dir.clone());
    files.load(dir);
    window::run("Files", files)
}
