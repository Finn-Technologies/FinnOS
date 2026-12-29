//! A daily time is always five ASCII bytes, including the fixed separator.
//! Keep incomplete and out-of-range input visible until the user fixes it.
use super::{Action, Area, Edit, Frame, Input, Key, NamedKey, Search, TextLine, TextSelection};
use finn_native::{tokens::*, window::EditState};
use std::ops::Range;

const END: usize = 5;
const MINUTES: usize = 3;
const ALL: Range<usize> = 0..END;
const EMPTY: &str = "--:--";

pub struct Clock {
    field: Search,
    press: Option<usize>,
}

// The input method addresses its own string. In "0625" the third
// digit starts at byte two, but occupies byte three in the mask.
struct Insertion {
    text: String,
    stops: [usize; END + 1],
    len: usize,
}

impl Insertion {
    fn marked(&self) -> Range<usize> {
        self.stops[0]..self.stops[self.len]
    }

    fn cursor(&self, at: usize) -> usize {
        self.stops[at.min(self.len)]
    }
}

fn display(time: u16) -> String {
    format!("{:02}:{:02}", time / 60, time % 60)
}

fn valid(value: &str) -> Option<u16> {
    let [a, b, b':', c, d] = *value.as_bytes() else {
        return None;
    };
    if ![a, b, c, d].iter().all(u8::is_ascii_digit) {
        return None;
    }
    let pair = |x: u8, y: u8| u16::from(x - b'0') * 10 + u16::from(y - b'0');
    let h = pair(a, b);
    let m = pair(c, d);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn stop(pos: usize) -> usize {
    if pos == 2 {
        MINUTES
    } else {
        pos.min(END)
    }
}

impl Clock {
    pub fn new(time: u16) -> Self {
        let mut field = Search::default();
        field.load(&display(time));
        Self { field, press: None }
    }

    pub fn value(&self) -> Option<u16> {
        valid(self.field.text())
    }

    pub fn edit_state(&self) -> EditState {
        self.field.edit_state()
    }

    pub fn select(&mut self, selection: TextSelection) {
        let field = &mut self.field;
        let press = self.press.take();
        match selection {
            TextSelection::Place(at) => {
                let at = stop(at);
                // Leave the initial caret at the end for direct four-digit
                // replacement or Backspace. A drag starts at the press,
                // and another click can place the caret inside the time.
                if press.is_none() && field.range() == (END..END) && !field.text.contains('-') {
                    self.press = Some(at);
                    field.move_to(END, false);
                } else {
                    field.move_to(at, false);
                }
            }
            TextSelection::Extend(to) => {
                if let Some(at) = press {
                    field.move_to(at, false);
                }
                field.move_to(stop(to), true);
            }
            TextSelection::Word(at) => {
                let part = if at < MINUTES {
                    0..MINUTES
                } else {
                    MINUTES..END
                };
                field.move_to(part.start, false);
                field.move_to(part.end, true);
            }
            TextSelection::All => field.select_all(),
        }
    }

    fn put(&mut self, text: String, at: usize, edit: Edit) {
        self.press = None;
        if self.field.text == text {
            self.field.move_to(at, false);
            return;
        }
        self.field.record(edit, |f| {
            f.text = text;
            at
        });
    }

    /// Clipboard offers must represent a complete valid time or one
    /// selected component. Never turn unrelated text into a schedule.
    pub fn paste(&mut self, text: &str, at: Option<usize>) {
        let mut next = self.field.text.clone();
        let target = match at {
            Some(pos) if pos > END => return,
            Some(pos) if pos < MINUTES => 0..MINUTES,
            Some(_) => MINUTES..END,
            None => self.field.range(),
        };
        match text.as_bytes() {
            [_, _, b':', _, _] if valid(text).is_some() => next = text.to_owned(),
            [a, b, c, d] if [a, b, c, d].iter().all(|n| n.is_ascii_digit()) => {
                next = text.to_owned();
                next.insert(2, ':');
                if valid(&next).is_none() {
                    return;
                }
            }
            [a, b] | [a, b, b':'] if a.is_ascii_digit() && b.is_ascii_digit() => {
                let n = (a - b'0') * 10 + (b - b'0');
                if target == (0..MINUTES) && n < 24 {
                    next.replace_range(0..2, &text[..2]);
                } else if target == (MINUTES..END) && n < 60 && text.len() == 2 {
                    next.replace_range(MINUTES..END, text);
                } else {
                    return;
                }
                return self.put(next, target.end, Edit::Single);
            }
            _ => return,
        }
        self.put(next, END, Edit::Single);
    }

    // Preview and commit must fill exactly the same slots. Leave the
    // selection, history and validation alone until a commit arrives.
    fn insertion(&self, text: &str) -> Option<Insertion> {
        if valid(text).is_some() {
            return Some(Insertion {
                text: text.to_owned(),
                stops: [0, 1, 2, 3, 4, 5],
                len: END,
            });
        }
        if text.is_empty() || text.len() > 4 || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut r = self.field.range();
        if r.start == END || text.len() == 4 {
            r = ALL;
        }
        let mut next = self.field.text.clone();
        next.replace_range(r.clone(), &EMPTY[r.clone()]);
        let mut stops = [r.start; END + 1];
        for n in 0..text.len() {
            let pos = stops[n];
            if pos == END {
                return None;
            }
            next.replace_range(pos..pos + 1, &text[n..n + 1]);
            stops[n + 1] = stop(pos + 1);
        }
        Some(Insertion {
            text: next,
            stops,
            len: text.len(),
        })
    }

    pub fn type_text(&mut self, text: &str) {
        if let Some(change) = self.insertion(text) {
            if self.field.range().start == END || text.len() >= 4 {
                self.field.history.separate();
            }
            let end = change.marked().end;
            self.put(change.text, end, Edit::Type);
        }
    }

    pub fn commit(&mut self, text: &str) {
        if let Some(change) = self.insertion(text) {
            let end = change.marked().end;
            self.put(change.text, end, Edit::Single);
        }
    }

    fn step(&self, back: bool, part: bool) -> usize {
        let pos = self.field.caret;
        if part {
            match (back, pos) {
                (true, 4..) => MINUTES,
                (true, _) => 0,
                (false, 0..=1) => MINUTES,
                (false, _) => END,
            }
        } else if back {
            if pos == MINUTES {
                1
            } else {
                pos.saturating_sub(1)
            }
        } else {
            stop(pos + 1)
        }
    }

    fn erase(&mut self, back: bool, part: bool) {
        let mut r = self.field.range();
        let mut edit = Edit::Single;
        if r.is_empty() {
            if back {
                r.start = self.step(true, part);
                edit = Edit::Backspace;
            } else if r.end == END {
                // Keep Delete-to-clear at the end of a complete time.
                r = ALL;
            } else {
                r.end = self.step(false, part);
                edit = Edit::Delete;
            }
        }
        let mut next = self.field.text.clone();
        next.replace_range(r.clone(), &EMPTY[r.clone()]);
        self.put(next, r.start, edit);
    }

    pub fn key(&mut self, key: &Key, input: &mut Input) {
        self.press = None;
        let selection = self.field.range();
        match key {
            Key::Character(c) if input.shortcut => match c.to_ascii_lowercase().as_str() {
                "a" => self.field.select_all(),
                "z" => self.field.recall(input.shift),
                "y" if !input.shift => self.field.recall(true),
                "v" => input.request_paste(END),
                "c" | "x" if !selection.is_empty() && input.can_copy() => {
                    input.copy(&self.field.text[selection]);
                    if c.eq_ignore_ascii_case("x") {
                        self.erase(false, false);
                    }
                }
                _ => {}
            },
            Key::Character(c) => self.type_text(c),
            Key::Named(NamedKey::Home) => self.field.move_to(0, input.shift),
            Key::Named(NamedKey::End) => self.field.move_to(END, input.shift),
            Key::Named(k @ (NamedKey::ArrowLeft | NamedKey::ArrowRight)) => {
                let back = *k == NamedKey::ArrowLeft;
                let edge = if !selection.is_empty() && !input.shift && !input.shortcut {
                    if back {
                        selection.start
                    } else {
                        selection.end
                    }
                } else {
                    self.step(back, input.shortcut)
                };
                self.field.move_to(edge, input.shift);
            }
            Key::Named(NamedKey::Backspace) => self.erase(true, input.shortcut),
            Key::Named(NamedKey::Delete) => self.erase(false, input.shortcut),
            Key::Named(k @ (NamedKey::ArrowUp | NamedKey::ArrowDown)) if !input.shortcut => {
                if let Some(time) = self.value() {
                    let step = if input.shift { 60 } else { 1 };
                    let delta = if *k == NamedKey::ArrowUp {
                        step
                    } else {
                        1440 - step
                    };
                    self.put(display((time + delta) % 1440), END, Edit::Single);
                }
            }
            _ => {}
        }
    }

    pub fn paint(&self, f: &mut Frame, i: &mut Input, area: Area, id: usize, busy: bool) {
        let text = self.field.text();
        let center = area.1 + area.3 * 0.5;
        if busy {
            f.label(
                text,
                area.0 + SP_3,
                center,
                BODY,
                area.2 - SP_3,
                WINDOW_CAPTION,
            );
            return;
        }
        let action = Action::Control(id);
        let focused = i.focus == action;
        let stroke = if focused { f.theme.focus() } else { HAIR_SOFT };
        f.rect(area, R_SM, TILE, Some(stroke));
        if let Some(fill) = i.highlight(action) {
            f.rect(area, R_SM, fill, None);
        }
        let draft = i.preedit(id).and_then(|p| {
            let change = self.insertion(&p.text)?;
            let cursor = p.cursor.map(|(a, b)| (change.cursor(a), change.cursor(b)));
            Some((change, cursor))
        });
        let text = draft.as_ref().map_or(text, |(v, _)| v.text.as_str());
        let x = area.0 + (area.2 - f.measure(text, BODY)) * 0.5;
        let line = TextLine::new(f, x, BODY, text, ALL);
        if focused {
            let (at, anchor, show) = if let Some((change, cursor)) = &draft {
                let marked = change.marked();
                let (at, anchor) = cursor.unwrap_or((marked.end, marked.end));
                for span in line.highlights(marked) {
                    f.rect(
                        Area(span.start, center + 8., span.end - span.start, 1.),
                        0.,
                        f.theme.focus(),
                        None,
                    );
                }
                (at, anchor, cursor.is_some())
            } else {
                (self.field.caret, self.field.anchor, true)
            };
            let caret = Area(line.edge(at), center - 9., 1., 18.);
            i.text_cursor(id, caret);
            if show && at == anchor {
                f.rect(caret, 0., f.theme.focus(), None);
            }
            for span in line.highlights(at.min(anchor)..at.max(anchor)) {
                f.rect(
                    Area(span.start, center - 9., span.end - span.start, 18.),
                    2.,
                    f.theme.focus().scale_alpha(0.25),
                    None,
                );
            }
        }
        line.paint(f, text, center, BODY, WINDOW_INK);
        i.register_editor(area, id, line, !self.field.range().is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(clock: &mut Clock, key: NamedKey, shift: bool) {
        let mut input = Input::default();
        input.shift = shift;
        clock.key(&Key::Named(key), &mut input);
    }

    fn shortcut(clock: &mut Clock, letter: &str) {
        let mut input = Input::default();
        input.shortcut = true;
        clock.key(&Key::Character(letter.into()), &mut input);
    }

    #[test]
    fn preedit_tracks_mask_stops_without_changing_text_selection_or_history() {
        let mut clock = Clock::new(1200);
        clock.select(TextSelection::All);
        for text in ["06:35", "0635"] {
            let draft = clock.insertion(text).unwrap();
            assert_eq!(draft.text, "06:35");
            assert_eq!(draft.marked(), ALL);
            assert_eq!(draft.cursor(2), if text == "0635" { 3 } else { 2 });
            assert_eq!(draft.cursor(usize::MAX), END);
            assert_eq!(clock.field.range(), ALL);
            assert_eq!(clock.value(), Some(1200));
        }
        clock.select(TextSelection::Word(0));
        let draft = clock.insertion("17").unwrap();
        assert_eq!(draft.text, "17:00");
        assert_eq!(draft.marked(), 0..MINUTES);
        assert_eq!(draft.cursor(2), MINUTES);
        clock.select(TextSelection::Word(4));
        let draft = clock.insertion("4").unwrap();
        assert_eq!(draft.text, "20:4-");
        assert_eq!(draft.marked(), MINUTES..4);
        assert_eq!(draft.cursor(0), MINUTES);
        assert_eq!(draft.cursor(1), 4);
        for bad in ["", "06:60", "20450", "123", "5\n", "２", "仮"] {
            assert!(clock.insertion(bad).is_none());
            clock.commit(bad);
        }
        shortcut(&mut clock, "z");
        assert_eq!(clock.field.range(), MINUTES..END);
        assert_eq!(clock.value(), Some(1200));
    }

    #[test]
    fn committing_a_composition_is_one_step_after_keyboard_input() {
        let mut clock = Clock::new(1200);
        clock.type_text("1");
        let draft = clock.insertion("735").unwrap();
        assert_eq!(draft.text, "17:35");
        assert_eq!(draft.marked(), 1..END);
        assert_eq!(draft.cursor(1), MINUTES);
        clock.commit("735");
        assert_eq!(clock.value(), Some(1055));
        shortcut(&mut clock, "z");
        assert_eq!(clock.field.text(), "1-:--");
        assert_eq!(clock.field.caret, 1);
        shortcut(&mut clock, "y");
        assert_eq!(clock.field.text(), draft.text);
        assert_eq!(clock.field.caret, END);
    }

    #[test]
    fn both_paste_formats_round_trip_each_minute_and_discard_invalid_offers() {
        let mut clock = Clock::new(0);
        for time in 0..1440 {
            let value = display(time);
            for text in [value.clone(), value.replace(':', "")] {
                clock.select(TextSelection::All);
                clock.paste(&text, None);
                assert_eq!(clock.value(), Some(time));
                assert_eq!(clock.field.caret, END);
            }
        }
        clock.select(TextSelection::All);
        for text in [
            "", "0", "12", "12:", "24:00", "234", "00123", "2460", "2400", "12:60", "1260", "9:45",
            "12 0", "1234\n", "１２", "1٢3", "a12b", ":4",
        ] {
            clock.paste(text, None);
            assert_eq!(clock.value(), Some(1439));
            assert_eq!(clock.field.range(), ALL);
        }
        shortcut(&mut clock, "z");
        assert_eq!(clock.value(), Some(1438));
    }

    #[test]
    fn replacing_hours_preserves_minutes_and_undo_restores_both_ends() {
        let mut clock = Clock::new(1200);
        key(&mut clock, NamedKey::Home, false);
        for _ in 0..2 {
            key(&mut clock, NamedKey::ArrowRight, true);
        }
        assert_eq!(&clock.field.text[clock.field.range()], "20:");
        clock.type_text("1");
        assert_eq!(clock.field.text(), "1-:00");
        assert_eq!(clock.value(), None);
        clock.type_text("9");
        assert_eq!(clock.value(), Some(1140));
        shortcut(&mut clock, "z");
        assert_eq!(clock.value(), Some(1200));
        assert_eq!(clock.field.range(), 0..MINUTES);
        shortcut(&mut clock, "y");
        assert_eq!(clock.field.range(), MINUTES..MINUTES);
        key(&mut clock, NamedKey::End, false);
        for _ in 0..2 {
            key(&mut clock, NamedKey::ArrowLeft, true);
        }
        assert_eq!(clock.field.range(), MINUTES..END);
        // An unavailable clipboard must not destroy the selected minutes.
        shortcut(&mut clock, "x");
        assert_eq!(clock.value(), Some(1140));
        key(&mut clock, NamedKey::Delete, false);
        assert_eq!(clock.field.text(), "19:--");
        shortcut(&mut clock, "z");
        assert_eq!((clock.field.anchor, clock.field.caret), (END, MINUTES));
        clock.paste("38", None);
        assert_eq!(clock.field.text(), "19:38");
        shortcut(&mut clock, "y");
        assert_eq!(clock.value(), Some(1178));
    }

    #[test]
    fn first_click_keeps_the_last_digit_editable_without_selecting_the_time() {
        let mut clock = Clock::new(1200);
        clock.select(TextSelection::Place(2));
        assert_eq!(clock.edit_state(), EditState::Filled);
        key(&mut clock, NamedKey::Backspace, false);
        assert_eq!(clock.field.text(), "20:0-");
        clock.type_text("5");
        assert_eq!(clock.value(), Some(1205));
        shortcut(&mut clock, "a");
        assert_eq!(clock.edit_state(), EditState::Selected);
        key(&mut clock, NamedKey::Backspace, false);
        assert_eq!(clock.field.text(), EMPTY);
        shortcut(&mut clock, "z");
        assert_eq!(clock.value(), Some(1205));
        assert_eq!(clock.field.range(), ALL);
    }

    #[test]
    fn click_drag_word_and_primary_paste_respect_the_separator() {
        let mut clock = Clock::new(427);
        clock.select(TextSelection::Place(3));
        assert_eq!(clock.field.range(), END..END);
        clock.select(TextSelection::Extend(5));
        assert_eq!(clock.field.range(), MINUTES..END);
        clock.paste("60", None);
        clock.paste("18:", None);
        assert_eq!(clock.value(), Some(427));
        clock.paste("09", None);
        clock.select(TextSelection::Word(1));
        clock.paste("24", None);
        assert_eq!(clock.value(), Some(429));
        clock.paste("17:", None);
        assert_eq!(clock.field.text(), "17:09");
        clock.select(TextSelection::Word(4));
        assert_eq!(clock.field.range(), MINUTES..END);
        clock.paste("06", Some(0));
        assert_eq!(clock.field.text(), "06:09");
        shortcut(&mut clock, "z");
        clock.paste("1200", Some(usize::MAX));
        assert_eq!(clock.field.text(), "17:09");
        assert_eq!(clock.field.range(), MINUTES..END);
        clock.select(TextSelection::Place(1));
        clock.select(TextSelection::Extend(usize::MAX));
        assert_eq!(clock.field.range(), 1..END);
        clock.type_text("0");
        assert_eq!(clock.field.text(), "10:--");
    }

    #[test]
    fn complete_reentry_is_one_step_and_local_to_its_field() {
        let mut a = Clock::new(1200);
        let mut b = Clock::new(420);
        for (field, value) in [(&mut a, "2460"), (&mut b, "2330")] {
            field.select(TextSelection::Place(2));
            for digit in value.chars() {
                field.type_text(&digit.to_string());
            }
        }
        assert_eq!(a.value(), None);
        assert_eq!(b.value(), Some(1410));
        shortcut(&mut a, "z");
        assert_eq!(a.value(), Some(1200));
        assert_eq!(b.value(), Some(1410));
        b.type_text("0459");
        shortcut(&mut b, "z");
        assert_eq!(b.value(), Some(1410));
        shortcut(&mut b, "z");
        assert_eq!(b.value(), Some(420));
    }
}
