//! Shared window layout for native FinnOS applications.
pub use finn_native::{
    tokens::*,
    window::{self, Action, Client, Input, Key, NamedKey, TextLine, TextSelection},
    Area, Frame, Thumbnail,
};
pub type Result<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn window_title(f: &mut Frame, i: &mut Input, w: f32, h: f32, title: &str) {
    f.window_background(w, h, Some(0.));
    i.chrome(f, w);
    f.label(title, SP_3, 21., SECTION, w - 120., WINDOW_INK);
}

pub const FIELD: usize = 1;
pub const ROW: usize = 100;
pub const STEP: f32 = 36.;
pub fn count(h: f32) -> usize {
    ((h - 126.) / STEP).floor().max(1.) as usize
}

pub fn row(
    f: &mut Frame,
    i: &mut Input,
    w: f32,
    n: usize,
    id: usize,
    name: &str,
    detail: &str,
    selected: bool,
) {
    let y = 88. + n as f32 * STEP;
    let a = Area(12., y, w - 24., 34.);
    let action = Action::Control(id);
    i.register(a, action);
    f.rect(
        a,
        R_SM,
        i.highlight(action)
            .unwrap_or(if selected { WINDOW_SELECTION } else { TILE }),
        (i.focus == action).then(|| f.theme.focus()),
    );
    let right = f.measure(detail, LABEL).ceil().min(w * 0.42);
    f.label(name, 23., y + 17., BODY, w - 58. - right, WINDOW_INK);
    f.label(detail, w - 23. - right, y + 17., LABEL, right, WINDOW_HINT);
}

pub fn footer(f: &mut Frame, w: f32, h: f32, text: &str) {
    f.label(text, 16., h - 19., LABEL, w - 32., WINDOW_HINT);
}

pub fn page(key: &Key, start: &mut usize, size: usize, len: usize) -> bool {
    match key {
        Key::Named(NamedKey::PageUp) => *start = start.saturating_sub(size),
        Key::Named(NamedKey::PageDown) => *start = (*start + size).min(len.saturating_sub(size)),
        _ => return false,
    }
    true
}

/// Keep file, catalog and device requests off the Wayland event loop.
pub struct Task<T>(std::sync::mpsc::Receiver<std::result::Result<T, String>>);
impl<T: Send + 'static> Task<T> {
    pub fn spawn(job: impl FnOnce() -> std::result::Result<T, String> + Send + 'static) -> Self {
        let (send, receive) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(job());
        });
        Self(receive)
    }
    pub fn poll(slot: &mut Option<Self>) -> Option<std::result::Result<T, String>> {
        use std::sync::mpsc::TryRecvError;
        let result = match slot.as_ref()?.0.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("Request interrupted".into()),
        };
        *slot = None;
        Some(result)
    }
}

#[derive(Default)]
pub struct Editor {
    pub text: String,
    pub caret: usize,
    anchor: usize,
    offset: f32,
}

impl Editor {
    pub fn new(text: String) -> Self {
        let caret = text.len();
        Self {
            text,
            caret,
            anchor: caret,
            offset: 0.,
        }
    }

    pub fn range(&self) -> std::ops::Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    pub fn select(&mut self, how: TextSelection) {
        match how {
            TextSelection::All => {
                self.anchor = 0;
                self.caret = self.text.len();
            }
            TextSelection::Place(at) | TextSelection::Extend(at) | TextSelection::Word(at) => {
                if !self.text.is_char_boundary(at) {
                    return;
                }
                self.caret = at;
                if !matches!(how, TextSelection::Extend(_)) {
                    self.anchor = at;
                }
                if matches!(how, TextSelection::Word(_)) {
                    self.anchor = self.text[..at]
                        .trim_end_matches(|c: char| !c.is_whitespace())
                        .len();
                    self.caret = self.text.len()
                        - self.text[at..]
                            .trim_start_matches(|c: char| !c.is_whitespace())
                            .len();
                }
            }
        }
    }

    pub fn insert(&mut self, text: &str) {
        self.try_insert(text);
    }

    pub fn try_insert(&mut self, text: &str) -> bool {
        if text.contains('\0')
            || self.text.len() - self.range().len() + text.len() > 16 * 1024 * 1024
        {
            return false;
        }
        let at = self.range().start;
        self.text.replace_range(self.range(), text);
        self.caret = at + text.len();
        self.anchor = self.caret;
        true
    }

    pub fn move_line(&mut self, key: NamedKey, extend: bool) {
        use finn_native::grapheme::boundaries;
        let start = self.text[..self.caret].rfind('\n').map_or(0, |p| p + 1);
        let end = self.text[self.caret..]
            .find('\n')
            .map_or(self.text.len(), |p| self.caret + p);
        let column = boundaries(&self.text[start..self.caret]).count() - 1;
        let at = match key {
            NamedKey::Home => start,
            NamedKey::End => end,
            NamedKey::ArrowUp if start > 0 => {
                let prev = self.text[..start - 1].rfind('\n').map_or(0, |p| p + 1);
                boundaries(&self.text[prev..start - 1])
                    .nth(column)
                    .map_or(start - 1, |p| prev + p)
            }
            NamedKey::ArrowDown if end < self.text.len() => {
                let line = self.text[end + 1..].split('\n').next().unwrap_or_default();
                end + 1 + boundaries(line).nth(column).unwrap_or(line.len())
            }
            _ => return,
        };
        self.select(if extend {
            TextSelection::Extend(at)
        } else {
            TextSelection::Place(at)
        });
    }

    pub fn key(&mut self, key: &Key, i: &mut Input) -> bool {
        use finn_native::grapheme::boundaries;
        if i.shortcut {
            match key {
                Key::Character(c) if c == "a" => self.select(TextSelection::All),
                Key::Character(c) if c == "v" => {
                    i.focus = Action::Control(FIELD);
                    i.request_paste(1 << 20)
                }
                Key::Character(c) if (c == "c" || c == "x") && i.can_copy() => {
                    i.copy(&self.text[self.range()]);
                    if c == "x" {
                        self.insert("");
                    }
                }
                _ => return false,
            }
            return true;
        }
        match key {
            Key::Character(c) => self.insert(c),
            Key::Named(NamedKey::Space) => self.insert(" "),
            Key::Named(
                k @ (NamedKey::Backspace
                | NamedKey::Delete
                | NamedKey::ArrowLeft
                | NamedKey::ArrowRight
                | NamedKey::Home
                | NamedKey::End),
            ) => {
                let at = match k {
                    NamedKey::Home => 0,
                    NamedKey::End => self.text.len(),
                    NamedKey::ArrowLeft if !i.shift && !self.range().is_empty() => {
                        self.range().start
                    }
                    NamedKey::ArrowRight if !i.shift && !self.range().is_empty() => {
                        self.range().end
                    }
                    NamedKey::Backspace | NamedKey::ArrowLeft => {
                        boundaries(&self.text[..self.caret])
                            .filter(|&n| n < self.caret)
                            .last()
                            .unwrap_or(0)
                    }
                    _ => self.caret + boundaries(&self.text[self.caret..]).nth(1).unwrap_or(0),
                };
                if matches!(k, NamedKey::Backspace | NamedKey::Delete) {
                    if self.range().is_empty() {
                        self.anchor = at;
                    }
                    self.insert("");
                } else {
                    self.caret = at;
                    if !i.shift {
                        self.anchor = at;
                    }
                }
            }
            _ => return false,
        }
        true
    }

    pub fn field(&mut self, f: &mut Frame, i: &mut Input, a: Area, hint: &str) {
        let Area(x, y, w, h) = a;
        let focus = i.focus == Action::Control(FIELD);
        f.rect(
            a,
            R_SM,
            TILE,
            Some(if focus { f.theme.focus() } else { HAIR_SOFT }),
        );
        let mut line = TextLine::new(f, x + 10., BODY, &self.text, 0..self.text.len());
        self.offset = line.follow(self.caret, w - 20., self.offset);
        if focus {
            for r in line.highlights(self.range()) {
                f.rect(
                    Area(r.start, y + 5., r.end - r.start, h - 10.),
                    0.,
                    WINDOW_SELECTION,
                    None,
                );
            }
            f.rect(
                Area(line.edge(self.caret), y + 5., 1., h - 10.),
                0.,
                WINDOW_INK,
                None,
            );
        }
        if self.text.is_empty() {
            f.label(hint, x + 10., y + h / 2., BODY, w - 20., WINDOW_HINT);
        } else {
            line.paint(f, &self.text, y + h / 2., BODY, WINDOW_INK);
        }
        i.register_text(a, FIELD, line);
    }
}

pub fn argument() -> Option<std::path::PathBuf> {
    std::env::args_os().nth(1).map(std::path::PathBuf::from)
}

pub fn decode(bytes: &[u8]) -> std::result::Result<Thumbnail, String> {
    use resvg::tiny_skia::{ColorU8, Pixmap};
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16384);
    limits.max_image_height = Some(16384);
    limits.max_alloc = Some(128 << 20);
    reader.limits(limits);
    let image = reader.decode().map_err(|e| e.to_string())?;
    let image = if image.width().max(image.height()) > 2560 {
        image.thumbnail(2560, 2560)
    } else {
        image
    }
    .into_rgba8();
    let mut pixmap = Pixmap::new(image.width(), image.height()).ok_or("Empty image")?;
    for (out, p) in pixmap.pixels_mut().iter_mut().zip(image.pixels()) {
        *out = ColorU8::from_rgba(p[0], p[1], p[2], p[3]).premultiply();
    }
    Ok(Thumbnail::from_pixmap(pixmap))
}

pub fn focused_button(key: &Key, i: &Input) -> Option<usize> {
    if !i.shortcut && matches!(key, Key::Named(NamedKey::Enter | NamedKey::Space)) {
        if let Action::Control(id) = i.focus {
            if id != FIELD {
                return Some(id);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn line_navigation_counts_graphemes_and_clamps_to_short_lines() {
        let mut e = Editor::new("e\u{301}x\nabc\n\nz".into());
        e.select(TextSelection::Place(3));
        e.move_line(NamedKey::ArrowDown, false);
        assert_eq!(&e.text[..e.caret], "e\u{301}x\na");
        e.move_line(NamedKey::ArrowUp, true);
        assert_eq!(&e.text[e.range()], "x\na");
        e.move_line(NamedKey::ArrowDown, false);
        e.move_line(NamedKey::ArrowDown, false);
        assert_eq!(&e.text[e.caret..], "\nz");
        assert!(!e.try_insert("\0"));
        assert_eq!(&e.text[e.caret..], "\nz");
    }
    #[test]
    fn edits_whole_graphemes_and_replaces_selection() {
        let mut e = Editor::new("one e\u{301}".into());
        e.key(&Key::Named(NamedKey::Backspace), &mut Input::default());
        assert_eq!(e.text, "one ");
        e.select(TextSelection::All);
        e.insert("two");
        assert_eq!(e.text, "two");
    }
}
