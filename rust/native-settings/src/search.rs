//! Single-line Settings search. Both ends of the selection are UTF-8 boundaries.
#[cfg(feature = "sdk-preferences")]
mod clock;
#[cfg(feature = "sdk-preferences")]
pub use clock::Clock;
mod history;
use super::{Action, Area, Frame, Input, Key, NamedKey, SEARCH};
#[cfg(feature = "sdk-preferences")]
use finn_native::grapheme::boundaries;
use finn_native::tokens::*;
#[cfg(feature = "sdk-preferences")]
use finn_native::window::{TextLine, TextSelection};
use history::{Edit, History};
use std::ops::Range;

pub const CLEAR: usize = super::MENU + 1;
pub(crate) const LIMIT: usize = 128;

#[derive(Clone, Copy, PartialEq)]
enum Decoration {
    Text,
    Search,
    Filter,
}

#[cfg(feature = "sdk-preferences")]
pub fn edits_text(key: &Key) -> bool {
    matches!(
        key,
        Key::Character(_)
            | Key::Named(
                NamedKey::ArrowLeft
                    | NamedKey::ArrowRight
                    | NamedKey::Space
                    | NamedKey::Home
                    | NamedKey::End
                    | NamedKey::Backspace
                    | NamedKey::Delete
            )
    )
}

// The pinned SDK predates grapheme and pointer APIs. Retain its scalar
// editing behavior without a second copy of the Unicode tables.
#[cfg(not(feature = "sdk-preferences"))]
fn boundaries(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.char_indices().map(|(i, _)| i).chain([text.len()])
}

fn at_or_after(text: &str, at: usize) -> usize {
    boundaries(text).find(|&n| n >= at).unwrap_or(text.len())
}

// Use the same separators for double-click and Ctrl+Arrow. A curly
// apostrophe stays in the word, while an ASCII apostrophe stands alone.
fn word_punctuation(c: char) -> bool {
    c.is_ascii_punctuation() && c != '_'
}

#[derive(Default)]
pub struct Search {
    text: String,
    anchor: usize,
    caret: usize,
    history: History,
    #[cfg(feature = "sdk-preferences")]
    scroll: std::cell::Cell<f32>,
}

impl Search {
    #[cfg(feature = "sdk-preferences")]
    pub fn edit_state(&self) -> finn_native::window::EditState {
        use finn_native::window::EditState;
        if self.text.is_empty() {
            EditState::Empty
        } else if self.anchor != self.caret {
            EditState::Selected
        } else {
            EditState::Filled
        }
    }

    #[cfg(feature = "sdk-preferences")]
    fn preview(
        &self,
        preedit: &finn_native::window::Preedit,
    ) -> Option<(Self, Range<usize>, bool)> {
        let selection = self.range();
        let start = selection.start;
        let mut text = self.text.clone();
        if preedit.text.is_empty() || preedit.text.len() > LIMIT - (text.len() - selection.len()) {
            return None;
        }
        text.replace_range(selection, &preedit.text);
        let end = preedit.text.len();
        let (caret, anchor) = preedit.cursor.unwrap_or((end, end));
        Some((
            Self {
                caret: at_or_after(&text, start + caret),
                anchor: at_or_after(&text, start + anchor),
                scroll: self.scroll.clone(),
                history: History::default(),
                text,
            },
            start..start + end,
            preedit.cursor.is_some(),
        ))
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Loading or confirming a stored value starts a new editing session.
    #[cfg(feature = "sdk-preferences")]
    pub fn load(&mut self, value: &str) {
        self.clear();
        if value.len() <= LIMIT && !value.chars().any(char::is_control) {
            self.text.push_str(value);
            self.move_to(value.len(), false);
        }
    }

    pub fn select_all(&mut self) {
        self.history.separate();
        self.anchor = 0;
        self.caret = self.text.len();
    }

    fn range(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn move_to(&mut self, at: usize, extend: bool) {
        self.history.separate();
        self.caret = at;
        if !extend {
            self.anchor = at;
        }
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn select(&mut self, selection: TextSelection) {
        // Pointer offsets refer to the last paint. A queued keystroke may
        // already have replaced a multibyte character at that position.
        let at = match selection {
            TextSelection::All => return self.select_all(),
            TextSelection::Place(at) | TextSelection::Extend(at) | TextSelection::Word(at) => at,
        };
        if !boundaries(&self.text).any(|n| n == at) {
            return;
        }
        if matches!(selection, TextSelection::Word(_)) {
            self.history.separate();
            if self.text.is_empty() {
                return;
            }
            let stops: Vec<_> = boundaries(&self.text).collect();
            let pos = stops.partition_point(|&n| n < at).min(stops.len() - 2);
            let category = |index: usize| {
                let ch = self.text[stops[index]..].chars().next().unwrap();
                (word_punctuation(ch), ch.is_whitespace())
            };
            let chosen = category(pos);
            let mut start = pos;
            let mut end = pos + 1;
            while start > 0 && category(start - 1) == chosen {
                start -= 1;
            }
            while end + 1 < stops.len() && category(end) == chosen {
                end += 1;
            }
            self.anchor = stops[start];
            self.caret = stops[end];
        } else {
            self.move_to(at, matches!(selection, TextSelection::Extend(_)));
        }
    }

    fn word_edge(&self, left: bool) -> usize {
        // Both FinnOS fields stop at the start of a word or an ASCII
        // punctuation run. In "proxy_2://  host" the stops are p, : and h.
        let mut previous = None;
        let mut starts = boundaries(&self.text).filter(|&at| {
            let Some(ch) = self.text[at..].chars().next() else {
                return false;
            };
            if ch.is_whitespace() {
                previous = None;
                return false;
            }
            let punctuation = word_punctuation(ch);
            previous.replace(punctuation) != Some(punctuation)
        });
        if left {
            starts.take_while(|&at| at < self.caret).last().unwrap_or(0)
        } else {
            starts
                .find(|&at| at > self.caret)
                .unwrap_or(self.text.len())
        }
    }

    fn replace(&mut self, insert: &str) {
        self.change(self.range(), insert, Edit::Type);
    }

    fn erase_to(&mut self, edge: usize, edit: Edit) {
        let range = if self.anchor == self.caret {
            edge.min(self.caret)..edge.max(self.caret)
        } else {
            self.range()
        };
        self.change(range, "", edit);
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn paste(&mut self, text: &str) {
        if !text.is_empty() {
            self.change(self.range(), text, Edit::Single);
        }
    }

    /// Middle click inserts where the user clicked, even when another
    /// range is selected. Keep both ends intact until the edit succeeds.
    #[cfg(feature = "sdk-preferences")]
    pub fn paste_at(&mut self, at: usize, text: &str) {
        if boundaries(&self.text).any(|n| n == at) {
            self.change(at..at, text, Edit::Single);
        }
    }

    // Match FinnSearchField and SettingsTextField. The paragraph sets
    // the meaning of Left and Right even inside an embedded number.
    fn previous_arrow(&self, key: &NamedKey) -> bool {
        let left = *key == NamedKey::ArrowLeft;
        #[cfg(feature = "sdk-preferences")]
        let left = left != TextLine::right_to_left(&self.text);
        left
    }

    pub fn edit(&mut self, key: &Key, input: &mut Input) {
        if input.shortcut {
            if let Key::Named(
                k @ (NamedKey::ArrowLeft
                | NamedKey::ArrowRight
                | NamedKey::Backspace
                | NamedKey::Delete),
            ) = key
            {
                let edge = self.word_edge(match k {
                    NamedKey::Backspace => true,
                    NamedKey::Delete => false,
                    _ => self.previous_arrow(k),
                });
                if matches!(k, NamedKey::Backspace | NamedKey::Delete) {
                    self.erase_to(edge, Edit::Single);
                } else {
                    self.move_to(edge, input.shift);
                }
                return;
            }
            if let Key::Character(c) = key {
                match c.to_ascii_lowercase().as_str() {
                    "a" => self.select_all(),
                    "z" => self.recall(input.shift),
                    "y" if !input.shift => self.recall(true),
                    #[cfg(feature = "sdk-preferences")]
                    "v" => input.request_paste(LIMIT),
                    "c" | "x" if !self.range().is_empty() && input.can_copy() => {
                        input.copy(&self.text[self.range()]);
                        if c.eq_ignore_ascii_case("x") {
                            self.change(self.range(), "", Edit::Single);
                        }
                    }
                    _ => {}
                }
            }
            return;
        }
        let (previous, next) = {
            // take_while consumes the current stop as well.
            let mut stops = boundaries(&self.text);
            let previous = stops
                .by_ref()
                .take_while(|&n| n < self.caret)
                .last()
                .unwrap_or(0);
            (previous, stops.next().unwrap_or(self.caret))
        };
        let range = self.range();
        match key {
            Key::Named(NamedKey::Home) => self.move_to(0, input.shift),
            Key::Named(NamedKey::End) => self.move_to(self.text.len(), input.shift),
            Key::Named(k @ (NamedKey::ArrowLeft | NamedKey::ArrowRight)) => {
                let collapse = !input.shift && !range.is_empty();
                let at = match (self.previous_arrow(k), collapse) {
                    (true, true) => range.start,
                    (false, true) => range.end,
                    (true, false) => previous,
                    (false, false) => next,
                };
                self.move_to(at, input.shift);
            }
            Key::Named(NamedKey::Backspace) => self.erase_to(previous, Edit::Backspace),
            Key::Named(NamedKey::Delete) => self.erase_to(next, Edit::Delete),
            Key::Named(NamedKey::Space) => self.replace(" "),
            Key::Character(s) if !s.is_empty() => self.replace(s),
            _ => {}
        }
    }

    // Older standalone SDKs can show only a substring of the edited field.
    #[cfg(any(test, not(feature = "sdk-preferences")))]
    fn visible(&self, f: &Frame, width: f32) -> Range<usize> {
        let fits = |text: &str| f.measure(text, LABEL) <= width;
        if fits(&self.text) {
            return 0..self.text.len();
        }
        let boundaries: Vec<_> = boundaries(&self.text).collect();
        let start =
            boundaries.partition_point(|&i| i < self.caret && !fits(&self.text[i..self.caret]));
        let left = boundaries[start];
        let last = boundaries[start..].partition_point(|&i| fits(&self.text[left..i]));
        left..boundaries[start + last - 1]
    }

    pub fn paint(&self, f: &mut Frame, i: &mut Input, width: f32, language: crate::i18n::Language) {
        self.field(
            f,
            i,
            Area(SP_3, 64., width, 30.),
            (SEARCH, CLEAR),
            language.text("Search anything"),
            true,
        );
    }

    pub fn field(
        &self,
        f: &mut Frame,
        i: &mut Input,
        field: Area,
        ids: (usize, usize),
        hint: &str,
        find: bool,
    ) {
        self.draw_field(
            f,
            i,
            field,
            ids,
            hint,
            if find {
                Decoration::Search
            } else {
                Decoration::Text
            },
        );
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn filter(
        &self,
        f: &mut Frame,
        i: &mut Input,
        field: Area,
        ids: (usize, usize),
        hint: &str,
    ) {
        self.draw_field(f, i, field, ids, hint, Decoration::Filter);
    }

    fn draw_field(
        &self,
        f: &mut Frame,
        i: &mut Input,
        field: Area,
        (id, clear_id): (usize, usize),
        hint: &str,
        decoration: Decoration,
    ) {
        let Area(left, top, width, height) = field;
        let center = top + height * 0.5;
        let focused = i.focus == Action::Control(id);
        // Match the compact FinnSearchField with glassStyle disabled.
        let inline = decoration == Decoration::Filter;
        let size = if inline { LABEL_SM } else { LABEL };
        let text_y = if id == SEARCH {
            crate::i18n::label_center(center, size)
        } else {
            center
        };
        // The sidebar pill has an interior border. Preserve the wider
        // focus indication and the pinned SDK's ordinary stroke.
        let surface = Frame::rect;
        #[cfg(feature = "sdk-preferences")]
        let surface = if id == SEARCH && !focused {
            Frame::inset_rect
        } else {
            surface
        };
        surface(
            f,
            field,
            if inline { R_MD } else { R_PILL },
            if inline { SURFACE_INPUT } else { WINDOW_GLAZE },
            Some(if focused {
                f.theme.focus()
            } else if inline {
                if i.hover == Action::Control(id) {
                    HAIR
                } else {
                    HAIR_SOFT
                }
            } else {
                WINDOW_DIVIDER
            }),
        );
        #[cfg(not(feature = "sdk-preferences"))]
        i.register(field, Action::Control(id));
        let x = match decoration {
            Decoration::Text => left + SP_3,
            Decoration::Search => {
                f.icon("Search2", left + 5., center - 10.);
                left + 35.
            }
            Decoration::Filter => {
                #[cfg(feature = "sdk-preferences")]
                f.monochrome_icon(
                    "Search2",
                    left + 10.,
                    center - 7.5,
                    15.,
                    if focused { INK } else { MUTE },
                );
                left + 32.
            }
        };
        #[cfg(feature = "sdk-preferences")]
        let draft = i.preedit(id).and_then(|value| self.preview(value));
        #[cfg(feature = "sdk-preferences")]
        let display = draft.as_ref().map_or(self, |(field, _, _)| field);
        #[cfg(not(feature = "sdk-preferences"))]
        let display = self;
        if display.text.is_empty() {
            #[cfg(feature = "sdk-preferences")]
            {
                display.scroll.set(0.);
                i.register_editor(field, id, TextLine::new(f, x, size, "", 0..0), false);
                i.text_cursor(id, Area(x - 2., center - 9., 1., 18.));
            }
            f.label(
                hint,
                x,
                text_y,
                size,
                left + width - x - 8.,
                if inline { MUTE } else { WINDOW_HINT },
            );
        } else {
            let clear = Area(field.0 + width - 28., center - 12., 24., 24.);
            let available = (clear.0 - x - SP_1).max(0.);
            #[cfg(not(feature = "sdk-preferences"))]
            let visible = display.visible(f, available);
            #[cfg(feature = "sdk-preferences")]
            let (line, caret, selection, show_caret) = {
                let mut line = TextLine::new(f, x, size, &display.text, 0..display.text.len());
                display
                    .scroll
                    .set(line.follow(display.caret, available, display.scroll.get()));
                let caret = line.edge(display.caret);
                let selection = line.highlights(display.range());
                i.text_cursor(id, Area(caret, center - 9., 1., 18.));
                let mut show = true;
                if let Some((_, marked, visible_cursor)) = &draft {
                    for region in line.highlights(marked.clone()) {
                        f.rect(
                            Area(region.start, center + 8., region.end - region.start, 1.),
                            0.,
                            f.theme.focus(),
                            None,
                        );
                    }
                    line.map_preedit(self.range(), marked.len());
                    show = *visible_cursor;
                }
                (line, caret, selection, show)
            };
            #[cfg(not(feature = "sdk-preferences"))]
            let edge = |pos: usize| {
                x + f.measure(
                    &self.text[visible.start..pos.clamp(visible.start, visible.end)],
                    LABEL,
                )
            };
            #[cfg(not(feature = "sdk-preferences"))]
            let (caret, selection, show_caret) = {
                let (start, end) = (edge(self.range().start), edge(self.range().end));
                (
                    edge(self.caret),
                    (end > start).then_some(start..end).into_iter(),
                    true,
                )
            };
            if focused {
                for region in selection {
                    f.rect(
                        Area(region.start, center - 9., region.end - region.start, 18.),
                        2.,
                        f.theme.focus().scale_alpha(0.25),
                        None,
                    );
                }
            }
            #[cfg(feature = "sdk-preferences")]
            {
                line.paint(
                    f,
                    &display.text,
                    text_y,
                    size,
                    if inline { INK } else { WINDOW_INK },
                );
                i.register_editor(field, id, line, !self.range().is_empty());
            }
            #[cfg(not(feature = "sdk-preferences"))]
            f.label(
                &display.text[visible],
                x,
                text_y,
                LABEL,
                available,
                WINDOW_INK,
            );
            if !self.text.is_empty() {
                let action = Action::Control(clear_id);
                i.register(clear, action);
                f.rect(
                    clear,
                    R_PILL,
                    i.highlight(action).unwrap_or(WINDOW_SELECTION),
                    (i.focus == action).then_some(f.theme.focus()),
                );
                if inline {
                    #[cfg(feature = "sdk-preferences")]
                    f.monochrome_icon("X", clear.0 + 6.5, center - 5.5, 11., MUTE);
                } else {
                    f.icon("X", clear.0 + 2., clear.1 + 2.);
                }
            }
            if focused && show_caret && display.range().is_empty() {
                f.rect(Area(caret, center - 9., 1., 18.), 0., f.theme.focus(), None);
            }
        }
        if focused && display.text.is_empty() {
            f.rect(
                Area(x - 2., center - 9., 1., 18.),
                0.,
                f.theme.focus(),
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn selection_moves_both_ways_and_replaces_whole_characters() {
        let mut search = Search::default();
        let mut input = Input::default();
        search.edit(&Key::Character("İş音".into()), &mut input);
        input.shift = true;
        search.edit(&Key::Named(NamedKey::ArrowLeft), &mut input);
        assert_eq!(&search.text()[search.range()], "音");
        input.shift = false;
        search.edit(&Key::Named(NamedKey::ArrowLeft), &mut input);
        search.edit(&Key::Named(NamedKey::Delete), &mut input);
        assert_eq!(search.text(), "İş");
        search.edit(&Key::Named(NamedKey::Home), &mut input);
        input.shift = true;
        search.edit(&Key::Named(NamedKey::ArrowRight), &mut input);
        search.edit(&Key::Character("A".into()), &mut input);
        assert_eq!(search.text(), "Aş");
        input.shift = false;
        search.edit(&Key::Named(NamedKey::End), &mut input);
        search.edit(&Key::Named(NamedKey::Backspace), &mut input);
        assert_eq!(search.text(), "A");
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn composing_is_temporary_and_commit_replaces_the_original_range() {
        use finn_native::window::Preedit;
        let mut search = Search {
            text: "a漢字e".to_string(),
            caret: 1,
            anchor: 7,
            ..Search::default()
        };
        let mut input = Preedit {
            text: "Türkçe".to_string(),
            cursor: Some((3, 7)),
        };
        let (draft, mark, visible) = search.preview(&input).unwrap();
        assert_eq!(draft.text(), "aTürkçee");
        assert_eq!(draft.range(), 4..8);
        assert_eq!(mark, 1..9);
        assert!(visible);
        input.cursor = None;
        let (hidden, _, visible) = search.preview(&input).unwrap();
        assert!(!visible);
        assert_eq!(hidden.caret, 9);
        input.text = "ü".repeat(64);
        assert!(search.preview(&input).is_none());
        assert_eq!(search.text(), "a漢字e");
        assert_eq!(search.range(), 1..7);
        search.paste("東京");
        assert_eq!(search.text(), "a東京e");
        assert_eq!(search.range(), 7..7);
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn primary_paste_inserts_at_a_grapheme_and_undo_restores_the_selection() {
        let mut field = Search::default();
        field.paste("aé👩‍💻z");
        field.select(TextSelection::Place(1));
        field.select(TextSelection::Extend(3));
        for (at, value) in [
            (2, "split utf8"),
            (7, "split cluster"),
            (999, "stale"),
            (0, "line\n"),
            (0, ""),
            (0, &"Z".repeat(LIMIT)),
        ] {
            field.paste_at(at, value);
            assert_eq!(field.text(), "aé👩‍💻z");
            assert_eq!(field.range(), 1..3);
        }
        field.paste_at(3, "猫");
        assert_eq!(field.text(), "aé猫👩‍💻z");
        assert_eq!(field.range(), 6..6);
        field.recall(false);
        assert_eq!(field.text(), "aé👩‍💻z");
        assert_eq!(field.range(), 1..3);
        field.recall(true);
        assert_eq!(field.text(), "aé猫👩‍💻z");
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn paste_replaces_one_selection_and_rejects_the_entire_invalid_input() {
        let mut field = Search::default();
        field.paste("äb");
        field.select_all();
        for text in ["", "x\ny", "a\0b", &"ö".repeat(65)] {
            field.paste(text);
            assert_eq!(&field.text()[field.range()], "äb");
        }
        field.paste(&"ö".repeat(64));
        assert_eq!(field.text().len(), LIMIT);
        assert!(field.range().is_empty());
    }

    #[test]
    fn clipboard_unavailable_and_invalid_input_preserve_selection() {
        let mut search = Search::default();
        let mut input = Input::default();
        search.replace("sound");
        input.shortcut = true;
        search.edit(&Key::Character("a".into()), &mut input);
        search.edit(&Key::Character("x".into()), &mut input);
        search.replace("a\nb");
        search.replace(&"a".repeat(LIMIT + 1));
        assert_eq!(search.text(), "sound");
        assert_eq!(search.range(), 0..5);
        search.replace(&"a".repeat(LIMIT));
        search.replace("z");
        assert_eq!(search.text().len(), LIMIT);
    }

    #[test]
    fn word_shortcuts_cross_separators_and_respect_selection() {
        let mut field = Search::default();
        let mut input = Input::default();
        input.shortcut = true;
        field.replace("Été   şehir");
        input.shift = true;
        field.edit(&Key::Named(NamedKey::ArrowLeft), &mut input);
        assert_eq!(&field.text[field.range()], "şehir");
        input.shift = false;
        field.edit(&Key::Named(NamedKey::Delete), &mut input);
        assert_eq!(field.text(), "Été   ");
        field.edit(&Key::Named(NamedKey::Backspace), &mut input);
        assert_eq!(field.text(), "");
        field.replace("a-b c");
        field.move_to(1, false);
        field.edit(&Key::Named(NamedKey::ArrowRight), &mut input);
        assert_eq!(field.caret, 2);
    }

    #[test]
    fn word_steps_keep_punctuation_runs_and_following_spaces_together() {
        let mut input = Input::default();
        input.shortcut = true;
        input.shift = true;
        for pieces in [
            &["  ", "go   ", "now  "][..],
            &["https", "://", "proxy_2", ".", "test", ":", "8080"],
            &["192", ".", "0", ".", "2", ".", "10", "/", "24"],
            &["Wi", "-", "Fi ", "6E"],
            &["I’m ", "here", "!  ", "A", "+", "B"],
            &["👩‍🔬 ", "a\u{308}bc  ", "中文 ", "İzmir"],
        ] {
            let mut field = Search::default();
            field.replace(&pieces.concat());
            let mut start = 0;
            for &piece in pieces {
                for at in boundaries(piece) {
                    if at < piece.len() {
                        field.move_to(start + at, false);
                        field.edit(&Key::Named(NamedKey::ArrowRight), &mut input);
                        assert_eq!(&field.text[field.range()], &piece[at..]);
                    }
                    if at > 0 {
                        field.move_to(start + at, false);
                        field.edit(&Key::Named(NamedKey::ArrowLeft), &mut input);
                        assert_eq!(&field.text[field.range()], &piece[..at]);
                    }
                }
                start += piece.len();
            }
        }
    }

    #[test]
    fn word_deletion_preserves_the_next_field_and_can_be_undone() {
        let mut field = Search::default();
        let mut input = Input::default();
        input.shortcut = true;
        field.replace("one   two://three");
        field.move_to(0, false);
        field.edit(&Key::Named(NamedKey::Delete), &mut input);
        assert_eq!(field.text(), "two://three");
        field.edit(&Key::Named(NamedKey::ArrowRight), &mut input);
        field.edit(&Key::Named(NamedKey::ArrowRight), &mut input);
        field.edit(&Key::Named(NamedKey::Backspace), &mut input);
        assert_eq!(field.text(), "twothree");
        field.edit(&Key::Character("z".into()), &mut input);
        assert_eq!((field.text(), field.caret), ("two://three", 6));
        field.edit(&Key::Character("z".into()), &mut input);
        assert_eq!((field.text(), field.caret), ("one   two://three", 0));
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn word_deletion_keeps_the_accent_attached_to_a_separator() {
        let mut field = Search::default();
        let mut input = Input::default();
        input.shortcut = true;
        field.replace("a-\u{301}b");
        field.edit(&Key::Named(NamedKey::Backspace), &mut input);
        assert_eq!(field.text(), "a-\u{301}");
        field.edit(&Key::Named(NamedKey::Backspace), &mut input);
        assert_eq!(field.text(), "a");
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn double_click_keeps_unicode_words_and_separates_ascii_punctuation() {
        for pieces in [
            &["I’m", " ", "here"][..],
            &["can", "'", "t", "  ", "stay"],
            &["new—name", " ", "42"],
            &["http", "://", "host", ".", "io"],
            &["a✈️b", " ", "test👋🏽abc", "!"],
            &["blue_2", "/", "a\u{301}b", ".", "txt"],
            &["אבג—בית", " ", "零。1"],
        ] {
            let mut field = Search::default();
            field.replace(&pieces.concat());
            let mut start = 0;
            for &piece in pieces {
                let end = start + piece.len();
                for at in boundaries(piece).take_while(|&at| at < piece.len()) {
                    field.select(TextSelection::Word(start + at));
                    assert_eq!(field.range(), start..end, "{piece:?} at {at}");
                }
                start = end;
            }
            field.select(TextSelection::Word(field.text.len()));
            assert_eq!(&field.text[field.range()], *pieces.last().unwrap());
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn pointer_selection_keeps_the_anchor_and_rejects_stale_offsets() {
        let mut field = Search::default();
        field.replace("Türkçe Q");
        field.select(TextSelection::Word(3));
        assert_eq!(&field.text[field.range()], "Türkçe");
        field.select(TextSelection::Place(2));
        field.select(TextSelection::Place(55));
        assert_eq!(&field.text[field.range()], "Türkçe");
        field.select(TextSelection::Place(8));
        field.select(TextSelection::Extend(1));
        assert_eq!(&field.text[field.range()], "ürkçe");
        field.replace("ee");
        assert_eq!(field.text(), "Tee Q");
        field.select(TextSelection::All);
        assert_eq!(&field.text[field.range()], "Tee Q");
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn user_perceived_characters_move_and_delete_as_one() {
        let mut input = Input::default();
        for cluster in ["e\u{301}", "🇹🇷", "👩🏽‍💻", "مَ", "क्ष", "한"]
        {
            let mut field = Search::default();
            field.paste(&format!("a{cluster}b"));
            field.edit(&Key::Named(NamedKey::ArrowLeft), &mut input);
            input.shift = true;
            field.edit(&Key::Named(NamedKey::ArrowLeft), &mut input);
            assert_eq!(&field.text[field.range()], cluster);
            input.shift = false;
            field.edit(&Key::Named(NamedKey::ArrowLeft), &mut input);
            assert_eq!(field.caret, 1);
            field.edit(&Key::Named(NamedKey::ArrowRight), &mut input);
            assert_eq!(field.caret, 1 + cluster.len());
            field.edit(&Key::Named(NamedKey::Backspace), &mut input);
            assert_eq!(field.text(), "ab");
            field.paste(cluster);
            field.select(TextSelection::Place(1));
            field.edit(&Key::Named(NamedKey::Delete), &mut input);
            assert_eq!(field.text(), "ab");
            assert_eq!(field.range(), 1..1);
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn combining_marks_stay_in_double_click_and_word_shortcuts() {
        let mut field = Search::default();
        let name = "Zu\u{308}rich";
        field.paste(&format!("go {name}"));
        field.select(TextSelection::Word(4));
        field.select(TextSelection::Place(5)); // stale offset before the mark
        assert_eq!(&field.text[field.range()], name);
        field.select(TextSelection::Place(3));
        let mut input = Input::default();
        input.shortcut = true;
        input.shift = true;
        field.edit(&Key::Named(NamedKey::ArrowRight), &mut input);
        assert_eq!(&field.text[field.range()], name);
        field.edit(&Key::Named(NamedKey::Backspace), &mut input);
        assert_eq!(field.text(), "go ");
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn rejoining_text_repositions_the_caret_and_never_clips_a_sequence() {
        let mut field = Search::default();
        field.paste("👩💻");
        field.select(TextSelection::Place(4));
        field.paste("\u{200d}");
        assert_eq!(field.range(), field.text.len()..field.text.len());
        field.select_all();
        field.paste(&"e\u{301}🇹🇷".repeat(10));
        let mut renderer = Renderer::new().unwrap();
        let f = renderer.frame(400, 480, 1., Theme::default()).unwrap();
        let stops: Vec<_> = boundaries(&field.text).collect();
        for &at in &stops {
            field.move_to(at, false);
            for width in [0., 19., 63.] {
                let visible = field.visible(&f, width);
                assert!(stops.contains(&visible.start) && stops.contains(&visible.end));
                assert!(visible.start <= at && at <= visible.end);
                assert!(f.measure(&field.text[visible], LABEL) <= width);
            }
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn paragraph_arrows_follow_qt_fields_without_reversing_storage() {
        let mut input = Input::default();
        for (text, rtl) in [
            ("ABC אבג XYZ", false),
            ("אבג ABC 12", true),
            ("Aאב12B", false),
            ("شبكة Wi-Fi 5", true),
            ("אב (X)", true),
            ("شبكة 123", true),
            ("ABC אבג XYZ 1234567890 קלדה ABC", false),
            ("שלום", true),
            (
                "אבג 01 02 03 04 05 06 07 08 09 10 11 12 13 14 15 16 17 18 19 20",
                true,
            ),
            ("\u{2067}abc\u{2069} אבּג", true),
            ("2 ثَ 👨🏾‍💻", true),
        ] {
            let mut field = Search::default();
            field.replace(text);
            assert_eq!(field.text(), text);
            let stops: Vec<_> = boundaries(text).collect();
            for (i, &start) in stops.iter().enumerate() {
                for shift in [false, true] {
                    input.shift = shift;
                    let prior = stops[i.saturating_sub(1)];
                    let next = stops[(i + 1).min(stops.len() - 1)];
                    for (key, expected) in [
                        (NamedKey::ArrowLeft, if rtl { next } else { prior }),
                        (NamedKey::ArrowRight, if rtl { prior } else { next }),
                        (NamedKey::Home, 0),
                        (NamedKey::End, text.len()),
                    ] {
                        field.move_to(start, false);
                        field.edit(&Key::Named(key), &mut input);
                        assert_eq!(field.caret, expected, "{text:?} {start} {key:?}");
                        assert_eq!(field.anchor, if shift { start } else { expected });
                    }
                }
            }
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn rtl_selection_collapse_and_word_deletion_use_distinct_directions() {
        let mut field = Search::default();
        let mut input = Input::default();
        field.replace("שלום בית");
        field.select_all();
        field.edit(&Key::Named(NamedKey::ArrowLeft), &mut input);
        assert_eq!(field.caret, field.text.len());
        field.select_all();
        field.edit(&Key::Named(NamedKey::ArrowRight), &mut input);
        assert_eq!(field.caret, 0);
        input.shortcut = true;
        input.shift = true;
        field.edit(&Key::Named(NamedKey::ArrowLeft), &mut input);
        assert_eq!(&field.text[field.range()], "שלום ");
        input.shortcut = false;
        input.shift = false;
        field.edit(&Key::Named(NamedKey::ArrowLeft), &mut input);
        assert_eq!(field.caret, "שלום ".len());
        field.edit(&Key::Named(NamedKey::ArrowRight), &mut input);
        field.edit(&Key::Named(NamedKey::Delete), &mut input);
        assert_eq!(field.text(), "שלוםבית");
        field.edit(&Key::Named(NamedKey::Backspace), &mut input);
        assert_eq!(field.text(), "שלובית");
        input.shortcut = true;
        field.edit(&Key::Named(NamedKey::Backspace), &mut input);
        assert_eq!(field.text(), "בית");
        field.edit(&Key::Named(NamedKey::Delete), &mut input);
        assert_eq!(field.text(), "");
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn sidebar_search_border_respects_the_field_and_focus() {
        let mut renderer = Renderer::new().unwrap();
        let search = Search::default();
        for scale in [1_f32, 1.25, 1.5, 2.] {
            let size = ((260. * scale) as u32, (112. * scale) as u32);
            let mid = (182. * scale) as u32;
            let top = (64. * scale) as u32;
            for dark in [false, true] {
                for (focused, high_contrast) in
                    [(false, false), (true, false), (false, true), (true, true)]
                {
                    let theme = Theme {
                        dark,
                        high_contrast,
                        ..Theme::default()
                    };
                    let mut input = Input::default();
                    if focused {
                        input.focus = Action::Control(SEARCH);
                    }
                    let mut frame = renderer.frame(size.0, size.1, scale, theme).unwrap();
                    search.paint(&mut frame, &mut input, 226., crate::i18n::Language::English);
                    assert_eq!(input.hit(182., 64.), Action::Control(SEARCH));
                    assert_ne!(input.hit(182., 63.), Action::Control(SEARCH));
                    let at = |y| frame.pixels.pixel(mid, y).unwrap();
                    if focused || high_contrast {
                        let pixels = frame.pixels;
                        let mut reference = renderer.frame(size.0, size.1, scale, theme).unwrap();
                        let edge = if focused {
                            theme.focus()
                        } else {
                            WINDOW_DIVIDER
                        };
                        reference.rect(
                            Area(SP_3, 64., 226., 30.),
                            R_PILL,
                            WINDOW_GLAZE,
                            Some(edge),
                        );
                        for y in top - 2..top + 3 {
                            assert_eq!(pixels.pixel(mid, y), reference.pixels.pixel(mid, y));
                        }
                    } else {
                        assert_eq!(at(top - 1).alpha(), 0, "outside search field at {scale}x");
                        assert!(at(top).alpha() > at(top + 1).alpha());
                        assert_eq!(at((94. * scale).ceil() as u32).alpha(), 0);
                    }
                }
            }
        }
    }

    #[test]
    fn long_query_shows_caret_without_hiding_clear() {
        let mut renderer = Renderer::new().unwrap();
        let mut search = Search::default();
        search.replace(&"Şİ".repeat(30));
        let mut input = Input::default();
        input.focus = Action::Control(SEARCH);
        for scale in [1., 1.25, 2.] {
            let mut f = renderer
                .frame(
                    (360. * scale) as u32,
                    (480. * scale) as u32,
                    scale,
                    Theme::default(),
                )
                .unwrap();
            for caret in [0, 60, 120] {
                search.move_to(caret, false);
                let visible = search.visible(&f, 98.);
                assert!(visible.start <= caret && caret <= visible.end);
                assert!(f.measure(&search.text()[visible], LABEL) <= 98.);
            }
            search.paint(&mut f, &mut input, 170., crate::i18n::Language::English);
            assert_eq!(input.hit(166., 79.), Action::Control(CLEAR));
            assert_eq!(input.hit(95., 79.), Action::Control(SEARCH));
        }
    }
}
