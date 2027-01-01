use finn_native::{
    tokens::*,
    window::{Key, NamedKey},
    Area, Frame,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default, Clone)]
pub struct Editor {
    pub text: String,
    pos: usize,
    anchor: usize,
}
impl Editor {
    pub fn new(text: String) -> Self {
        Self {
            pos: text.len(),
            anchor: text.len(),
            text,
        }
    }
    pub fn range(&self) -> Range<usize> {
        self.pos.min(self.anchor)..self.pos.max(self.anchor)
    }
    pub fn selected(&self) -> &str {
        &self.text[self.range()]
    }
    fn left(&self) -> usize {
        self.text[..self.pos]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }
    fn right(&self) -> usize {
        self.pos
            + self.text[self.pos..]
                .graphemes(true)
                .next()
                .map_or(0, str::len)
    }
    pub fn insert(&mut self, s: &str) -> bool {
        let r = self.range();
        if self.text.chars().count() - self.selected().chars().count() + s.chars().count() > 8000 {
            return false;
        }
        self.pos = r.start + s.len();
        self.anchor = self.pos;
        self.text.replace_range(r, s);
        true
    }
    pub fn key(&mut self, key: &Key, ctrl: bool, shift: bool) -> bool {
        let pos = match key {
            Key::Character(c) if ctrl && c.eq_ignore_ascii_case("a") => {
                self.anchor = 0;
                self.pos = self.text.len();
                return true;
            }
            Key::Named(NamedKey::ArrowLeft) => {
                if ctrl {
                    0
                } else if !shift && self.pos != self.anchor {
                    self.range().start
                } else {
                    self.left()
                }
            }
            Key::Named(NamedKey::ArrowRight) => {
                if ctrl {
                    self.text.len()
                } else if !shift && self.pos != self.anchor {
                    self.range().end
                } else {
                    self.right()
                }
            }
            Key::Named(NamedKey::Home) => 0,
            Key::Named(NamedKey::End) => self.text.len(),
            Key::Named(NamedKey::Backspace | NamedKey::Delete) => {
                if self.pos == self.anchor {
                    self.anchor = if matches!(key, Key::Named(NamedKey::Delete)) {
                        self.right()
                    } else {
                        self.left()
                    }
                }
                return self.insert("");
            }
            Key::Named(NamedKey::Space) if !ctrl => return self.insert(" "),
            Key::Character(c) if !ctrl => return self.insert(c),
            _ => return true,
        };
        self.pos = pos;
        if !shift {
            self.anchor = pos
        }
        true
    }
    pub fn paint(&self, f: &mut Frame, area: Area, hint: &str, focus: bool, secret: bool) {
        self.paint_at(f, area, hint, focus, secret, BODY)
    }
    pub fn paint_at(
        &self,
        f: &mut Frame,
        area: Area,
        hint: &str,
        focus: bool,
        secret: bool,
        size: f32,
    ) {
        let Area(x, y, w, h) = area;
        let leading = size + 6.;
        let mid = leading / 2.;
        if self.text.is_empty() {
            f.label(hint, x + 2., y + mid, size, w - 4., WINDOW_CAPTION);
        }
        let display = if secret {
            "•".repeat(self.text.chars().count())
        } else {
            self.text.clone()
        };
        let index = |i| {
            if secret {
                self.text[..i].chars().count() * '•'.len_utf8()
            } else {
                i
            }
        };
        let pos = index(self.pos);
        let selection = index(self.range().start)..index(self.range().end);
        let rows = wrap_at(f, &display, w - 4., size);
        let row = rows.iter().rposition(|r| r.start <= pos).unwrap_or(0);
        let count = (h / leading).floor().max(1.) as usize;
        let start = if focus {
            (row + 1).saturating_sub(count)
        } else {
            0
        };
        for (i, r) in rows.iter().enumerate().skip(start).take(count) {
            let text = &display[r.clone()];
            let xx = |idx: usize| x + f.measure(&display[r.start..idx.clamp(r.start, r.end)], size);
            let cy = y + (i - start) as f32 * leading + mid;
            let (left, right, cursor) = (xx(selection.start), xx(selection.end), xx(pos));
            if focus && left < right {
                f.rect(
                    Area(left, cy - mid + 1., right - left, leading - 2.),
                    1.,
                    f.theme.focus().scale_alpha(0.24),
                    None,
                )
            }
            f.label(text, x, cy, size, w, INK);
            if focus && i == row {
                f.rect(
                    Area(cursor, cy - size / 2. - 1., 1.65, size + 2.),
                    0.8,
                    f.theme.focus(),
                    None,
                )
            }
        }
    }
}

// Shape only a bounded prefix. Very long lines (URLs, source) must make progress.
pub fn wrap_at(f: &Frame, text: &str, width: f32, size: f32) -> Vec<Range<usize>> {
    // Shape repeated graphemes once per wrap, especially for pasted source
    // and paragraphs arriving in a long stream.
    let mut widths = std::collections::HashMap::new();
    let mut result = Vec::new();
    let mut offset = 0;
    for line in text.split('\n') {
        let mut rest = line;
        if rest.is_empty() {
            result.push(offset..offset)
        }
        while !rest.is_empty() {
            let mut end = 0;
            let mut space = None;
            let mut advance = 0.;
            for (i, g) in rest.grapheme_indices(true) {
                let a = *widths.entry(g).or_insert_with(|| f.measure(g, size));
                if advance + a > width && i > 0 {
                    end = space.unwrap_or(i);
                    break;
                }
                advance += a;
                end = i + g.len();
                if g == " " {
                    space = Some(end)
                }
            }
            result.push(offset..offset + end);
            offset += end;
            rest = &rest[end..];
        }
        offset += 1;
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graphemes() {
        let mut e = Editor::new("x👩‍💻".into());
        e.key(&Key::Named(NamedKey::Backspace), false, false);
        assert_eq!(e.text, "x");
        e.key(&Key::Named(NamedKey::ArrowLeft), false, true);
        assert_eq!(e.selected(), "x");
        assert!(e.insert("ü"));
        assert_eq!(e.text, "ü")
    }
}
