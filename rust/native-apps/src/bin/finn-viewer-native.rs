use finn_native_apps::*;
use std::{io::Read, path::Path};
#[allow(dead_code)]
#[path = "../../../apps/viewer/src/document.rs"]
mod document;
#[allow(dead_code)]
#[path = "../../../apps/viewer/src/engine.rs"]
mod engine;
use document::DocumentKind;

enum Content {
    Image(Thumbnail),
    Text(Vec<String>),
}
struct Page {
    content: Content,
    number: usize,
    pages: usize,
    path: String,
}
fn read(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    if !file.metadata()?.is_file() {
        return Err("Expected a regular file".into());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err("Document exceeds preview limit".into());
    }
    Ok(bytes)
}
fn open(path: String, number: usize) -> Result<Page> {
    let p = Path::new(&path);
    let kind = DocumentKind::from_path(p);
    let mut pages = 1;
    let content = if let Some(name) = kind.engine_kind() {
        let mut client = engine::EngineClient::new();
        let doc = client.open(&path, name, None);
        if !doc.ok {
            return Err(doc.error.into());
        }
        pages = doc.pages.len().max(1);
        if number >= pages {
            return Err("No such page".into());
        }
        let rendered = client.render(number, 1.5)?;
        Content::Image(decode(&read(&rendered.path, 64 << 20)?)?)
    } else if kind.is_image() {
        if p.extension().is_some_and(|s| s.eq_ignore_ascii_case("svg")) {
            use resvg::{
                tiny_skia::{Pixmap, Transform},
                usvg,
            };
            let tree = usvg::Tree::from_data(&read(p, 4 << 20)?, &usvg::Options::default())?;
            let size = tree.size();
            let scale = 1600. / size.width().max(size.height());
            let mut image = Pixmap::new(
                (size.width() * scale).ceil() as u32,
                (size.height() * scale).ceil() as u32,
            )
            .ok_or("Invalid SVG size")?;
            resvg::render(
                &tree,
                Transform::from_scale(scale, scale),
                &mut image.as_mut(),
            );
            Content::Image(Thumbnail::from_pixmap(image))
        } else {
            Content::Image(decode(&read(p, 64 << 20)?)?)
        }
    } else if kind.is_text_like() || kind == DocumentKind::Csv {
        Content::Text(
            String::from_utf8(read(p, 4 << 20)?)?
                .lines()
                .map(String::from)
                .collect(),
        )
    } else {
        return Err("Unsupported document format".into());
    };
    Ok(Page {
        content,
        number,
        pages,
        path,
    })
}
#[derive(Default)]
struct Viewer {
    path: Editor,
    current: Option<Page>,
    task: Option<Task<Page>>,
    status: String,
    start: usize,
    count: usize,
}
impl Viewer {
    fn load(&mut self, path: String, number: usize) {
        if self.task.is_some() {
            return;
        }
        self.status = "Opening…".into();
        self.task = Some(Task::spawn(move || {
            open(path, number).map_err(|e| e.to_string())
        }));
    }
}
impl Client for Viewer {
    fn paint(&mut self, f: &mut Frame, i: &mut Input, w: f32, h: f32) {
        window_title(f, i, w, h, "Viewer");
        let paged = self.current.as_ref().is_some_and(|p| p.pages > 1);
        let right = if paged { w - 174. } else { w - 12. };
        self.path
            .field(f, i, Area(12., 44., right - 92., 32.), "File path");
        i.button_enabled(
            f,
            Area(right - 72., 44., 72., 32.),
            2,
            "Open",
            true,
            self.task.is_none(),
        );
        self.count = ((h - 126.) / 22.).floor().max(1.) as usize;
        if let Some(p) = &self.current {
            if paged {
                i.button_enabled(
                    f,
                    Area(w - 166., 44., 80., 32.),
                    3,
                    "Previous",
                    false,
                    p.number > 0 && self.task.is_none(),
                );
                i.button_enabled(
                    f,
                    Area(w - 78., 44., 66., 32.),
                    4,
                    "Next",
                    false,
                    p.number + 1 < p.pages && self.task.is_none(),
                );
            }
            match &p.content {
                Content::Image(image) => f.contain(image, Area(12., 88., w - 24., h - 126.)),
                Content::Text(lines) => {
                    for (n, text) in lines.iter().skip(self.start).take(self.count).enumerate() {
                        f.label(text, 16., 99. + 22. * n as f32, BODY, w - 32., WINDOW_INK);
                    }
                }
            }
        }
        footer(f, w, h, &self.status);
        i.file_drop_target(Area(12., 88., w - 24., h - 126.));
    }
    fn activate(&mut self, id: usize, _: &mut Input) {
        if id == 2 {
            self.load(self.path.text.clone(), 0)
        } else if let Some(p) = &self.current {
            match id {
                3 if p.number > 0 => self.load(p.path.clone(), p.number - 1),
                4 if p.number + 1 < p.pages => self.load(p.path.clone(), p.number + 1),
                _ => {}
            }
        }
    }
    fn key(&mut self, k: &Key, i: &mut Input) {
        if let Some(id) = focused_button(k, i) {
            self.activate(id, i);
            return;
        }
        if let Some(Page {
            content: Content::Text(lines),
            ..
        }) = &self.current
        {
            if page(k, &mut self.start, self.count, lines.len()) {
                return;
            }
        }
        match k {
            Key::Named(NamedKey::Enter) => self.activate(2, i),
            Key::Named(NamedKey::PageUp) => self.activate(3, i),
            Key::Named(NamedKey::PageDown) => self.activate(4, i),
            _ => {
                self.path.key(k, i);
            }
        }
    }
    fn wants_paste(&self) -> bool {
        true
    }
    fn wants_clipboard(&self) -> bool {
        true
    }
    fn paste(&mut self, id: usize, text: &str) {
        if id == FIELD {
            self.path.insert(text)
        }
    }
    fn select_text(&mut self, _: usize, s: TextSelection) {
        self.path.select(s)
    }
    fn commit_text(&mut self, _: usize, t: &str) {
        self.path.insert(t)
    }
    fn file_dropped(&mut self, path: std::path::PathBuf, _: &mut Input) {
        if let Some(path) = path.to_str() {
            self.load(path.to_owned(), 0)
        }
    }
    fn work_pending(&self) -> bool {
        self.task.is_some()
    }
    fn poll(&mut self) -> bool {
        let Some(result) = Task::poll(&mut self.task) else {
            return false;
        };
        match result {
            Ok(p) => {
                self.path = Editor::new(p.path.clone());
                self.status = if p.pages > 1 {
                    format!("{} / {}", p.number + 1, p.pages)
                } else {
                    String::new()
                };
                self.start = 0;
                self.current = Some(p);
            }
            Err(e) => {
                self.status = e;
                self.current = None;
            }
        }
        true
    }
}
fn main() -> Result {
    let mut viewer = Viewer::default();
    if let Some(path) = argument() {
        viewer.load(
            path.into_os_string()
                .into_string()
                .map_err(|_| "Invalid path")?,
            0,
        );
    }
    window::run("Viewer", viewer)
}
