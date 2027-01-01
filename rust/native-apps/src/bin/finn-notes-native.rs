use finn_native_apps::*;
use std::path::PathBuf;
#[allow(dead_code)]
#[path = "../../../apps/notes/src/storage.rs"]
mod storage;

const SAVE: usize = 2;
const NEW: usize = 3;
const LIST: usize = 4;
const DISCARD: usize = 5;
const LINE: usize = 100000;
#[derive(Default)]
struct Notes {
    doc: Option<storage::NoteDocument>,
    edit: Editor,
    dirty: bool,
    confirm: bool,
    status: String,
    list: Option<Vec<storage::NoteSummary>>,
    start: usize,
    count: usize,
    lines: Vec<usize>,
    scroll: usize,
    follow: bool,
}
impl Notes {
    fn open(&mut self, path: PathBuf, managed: bool) {
        match storage::load_note(&path, managed) {
            Ok((doc, text)) => {
                *self = Self {
                    doc: Some(doc),
                    edit: Editor::new(text),
                    ..Default::default()
                };
                self.edit.select(TextSelection::Place(0));
            }
            Err(e) => self.status = e.to_string(),
        }
    }
    fn save(&mut self) -> Result {
        if let Some(doc) = &mut self.doc {
            doc.save(&self.edit.text)?;
        } else {
            let dir = storage::notes_dir().ok_or("Notes directory unavailable")?;
            storage::ensure_notes_dir(&dir)?;
            let title = self
                .edit
                .text
                .lines()
                .next()
                .unwrap_or("Note")
                .chars()
                .take(48)
                .collect::<String>();
            let path = storage::allocate_note_path(&dir, &title);
            self.doc = Some(storage::create_note(&path, &self.edit.text, true)?);
        }
        self.dirty = false;
        self.confirm = false;
        self.status = "Saved".into();
        Ok(())
    }
    fn insert(&mut self, text: &str) {
        if self.list.is_none() {
            if self.edit.try_insert(text) {
                self.changed()
            } else {
                self.status = "Notes accept up to 16 MiB of text without NUL characters.".into();
            }
        }
    }
    fn changed(&mut self) {
        self.dirty = true;
        self.confirm = false;
        self.follow = true;
        self.status.clear();
    }
}
impl Client for Notes {
    fn can_close(&mut self) -> bool {
        if self.dirty {
            self.confirm = true;
            self.status = "Save or discard changes before closing.".into();
        }
        !self.dirty
    }
    fn wants_clipboard(&self) -> bool {
        true
    }
    fn wants_paste(&self) -> bool {
        true
    }
    fn paste(&mut self, _: usize, t: &str) {
        self.insert(t)
    }
    fn commit_text(&mut self, _: usize, t: &str) {
        self.insert(t)
    }
    fn select_text(&mut self, id: usize, s: TextSelection) {
        if let Some(&offset) = id.checked_sub(LINE).and_then(|n| self.lines.get(n)) {
            self.edit.select(match s {
                TextSelection::Place(a) => TextSelection::Place(offset + a),
                TextSelection::Extend(a) => TextSelection::Extend(offset + a),
                TextSelection::Word(a) => TextSelection::Word(offset + a),
                other => other,
            });
        }
    }
    fn paint(&mut self, f: &mut Frame, i: &mut Input, w: f32, h: f32) {
        let title = self
            .doc
            .as_ref()
            .and_then(|d| d.path.file_name()?.to_str())
            .unwrap_or("Untitled");
        window_title(
            f,
            i,
            w,
            h,
            &format!("Notes   {title}{}", if self.dirty { " •" } else { "" }),
        );
        i.button(
            f,
            Area(12., 44., 80., 32.),
            LIST,
            if self.list.is_some() { "Back" } else { "Notes" },
            false,
        );
        if let Some(list) = &self.list {
            self.count = count(h);
            for (n, item) in list.iter().skip(self.start).take(self.count).enumerate() {
                row(
                    f,
                    i,
                    w,
                    n,
                    ROW + self.start + n,
                    &item.title,
                    &item.snippet,
                    false,
                );
            }
            footer(f, w, h, &self.status);
            return;
        }
        i.button(f, Area(100., 44., 72., 32.), NEW, "New", false);
        i.button(f, Area(w - 92., 44., 80., 32.), SAVE, "Save", true);
        if self.confirm {
            i.button(f, Area(w - 180., 44., 80., 32.), DISCARD, "Discard", false);
        }
        f.card(Area(12., 88., w - 24., h - 126.), false);
        let text = &self.edit.text;
        let mut offsets = vec![0];
        offsets.extend(text.match_indices('\n').map(|(n, _)| n + 1));
        self.count = ((h - 142.) / 23.).floor().max(1.) as usize;
        let current = offsets
            .partition_point(|&at| at <= self.edit.caret)
            .saturating_sub(1);
        if self.follow {
            self.scroll = self
                .scroll
                .min(current)
                .max((current + 1).saturating_sub(self.count));
            self.follow = false;
        }
        self.scroll = self.scroll.min(offsets.len().saturating_sub(self.count));
        self.lines.clear();
        for (n, &start) in offsets
            .iter()
            .skip(self.scroll)
            .take(self.count)
            .enumerate()
        {
            let end = offsets
                .get(self.scroll + n + 1)
                .map(|p| p - 1)
                .unwrap_or(text.len());
            let s = &text[start..end];
            self.lines.push(start);
            let y = 107. + 23. * n as f32;
            let mut line = TextLine::new(f, 24., SECTION, s, 0..s.len());
            let at = self.edit.caret.clamp(start, end) - start;
            let active = current == self.scroll + n;
            line.follow(if active { at } else { 0 }, w - 48., 0.);
            let sel = self.edit.range();
            for r in line
                .highlights(sel.start.clamp(start, end) - start..sel.end.clamp(start, end) - start)
            {
                f.rect(
                    Area(r.start, y - 10., r.end - r.start, 20.),
                    0.,
                    WINDOW_SELECTION,
                    None,
                );
            }
            line.paint(f, s, y, SECTION, WINDOW_INK);
            if active {
                f.rect(Area(line.edge(at), y - 9., 1., 18.), 0., WINDOW_INK, None);
            }
            i.register_text(Area(16., y - 11., w - 32., 23.), LINE + n, line);
        }
        footer(f, w, h, &self.status);
    }
    fn activate(&mut self, id: usize, i: &mut Input) {
        if self.dirty && matches!(id, NEW | LIST) {
            self.confirm = true;
            self.status = "Save or discard changes first.".into();
            return;
        }
        match id {
            SAVE => {
                if let Err(e) = self.save() {
                    self.status = e.to_string()
                }
            }
            NEW => *self = Self::default(),
            DISCARD if self.confirm => *self = Self::default(),
            LIST => {
                if self.list.take().is_none() {
                    if let Some(dir) = storage::notes_dir() {
                        let list = storage::list_notes(&dir);
                        self.status = format!("{} notes", list.len());
                        self.list = Some(list);
                        self.start = 0;
                    }
                } else {
                    self.status.clear();
                }
            }
            _ if id >= ROW && id < LINE => {
                if let Some(item) = self.list.as_ref().and_then(|l| l.get(id - ROW)) {
                    self.open(item.path.clone(), true)
                }
            }
            _ => return,
        }
        i.focus = Action::None;
    }
    fn key(&mut self, k: &Key, i: &mut Input) {
        if let Some(id) = focused_button(k, i).filter(|id| *id < LINE) {
            self.activate(id, i);
            return;
        }
        if let Some(items) = &self.list {
            page(k, &mut self.start, self.count, items.len());
            return;
        }
        if i.shortcut && matches!(k,Key::Character(s) if s=="s") {
            self.activate(SAVE, i);
            return;
        }
        if i.shortcut && matches!(k, Key::Character(s) if s == "v") {
            i.focus = Action::Control(LINE);
            i.request_paste(1 << 20);
            return;
        }
        if !i.shortcut {
            match k {
                Key::Named(
                    key
                    @ (NamedKey::Home | NamedKey::End | NamedKey::ArrowUp | NamedKey::ArrowDown),
                ) => {
                    self.edit.move_line(*key, i.shift);
                    self.follow = true;
                    return;
                }
                Key::Character(s) => return self.insert(s),
                Key::Named(NamedKey::Space) => return self.insert(" "),
                _ => {}
            }
        }
        if matches!(k, Key::Named(NamedKey::Enter)) {
            self.insert("\n");
            return;
        }
        if matches!(k, Key::Named(NamedKey::Escape)) {
            self.confirm = false;
            self.status.clear();
            return;
        }
        if matches!(k, Key::Named(NamedKey::PageUp | NamedKey::PageDown)) {
            page(
                k,
                &mut self.scroll,
                self.count,
                self.edit.text.split('\n').count(),
            );
            return;
        }
        let before = self.edit.text.len();
        if self.edit.key(k, i) {
            if before != self.edit.text.len() {
                self.changed()
            }
            self.follow = true;
        }
    }
}
fn main() -> Result {
    let mut notes = Notes::default();
    if let Some(path) = argument() {
        notes.open(path, false)
    }
    window::run("Notes", notes)
}
