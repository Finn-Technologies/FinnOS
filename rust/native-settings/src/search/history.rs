//! A field owns its history. Each snapshot has the same 128-byte bound as
//! the editor. Capture both endpoints so a later caret move cannot change
//! what redo would restore.
use super::{at_or_after, Search, LIMIT};
use std::{collections::VecDeque, ops::Range};

const STEPS: usize = 64;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Edit {
    Type,
    Backspace,
    Delete,
    Single,
}

struct State {
    text: String,
    anchor: usize,
    caret: usize,
}

struct Change {
    before: State,
    after: State,
}

#[derive(Default)]
pub(super) struct History {
    changes: VecDeque<Change>,
    position: usize,
    group: Option<Edit>,
}

impl History {
    pub(super) fn separate(&mut self) {
        self.group = None;
    }
}

impl Search {
    fn snapshot(&self) -> State {
        State {
            text: self.text.clone(),
            anchor: self.anchor,
            caret: self.caret,
        }
    }

    pub(super) fn recall(&mut self, redo: bool) {
        self.history.separate();
        let history = &mut self.history;
        let state = if redo {
            let Some(next) = history.changes.get(history.position) else {
                return;
            };
            history.position += 1;
            &next.after
        } else {
            let Some(previous) = history.position.checked_sub(1) else {
                return;
            };
            history.position = previous;
            &history.changes[previous].before
        };
        self.text.clone_from(&state.text);
        self.anchor = state.anchor;
        self.caret = state.caret;
    }

    pub(super) fn change(&mut self, range: Range<usize>, insert: &str, edit: Edit) {
        if (range.is_empty() && insert.is_empty())
            || insert.len() > LIMIT - (self.text.len() - range.len())
            || insert.chars().any(char::is_control)
        {
            return;
        }
        let end = range.start + insert.len();
        self.record(edit, |field| {
            field.text.replace_range(range, insert);
            // Insertion or deletion can join a mark or emoji on the right
            // to its new neighbour on the left.
            at_or_after(&field.text, end)
        });
    }

    // A masked field can overwrite several slots while advancing by one
    // digit. Snapshot the actual caret, including on redo.
    pub(super) fn record(&mut self, edit: Edit, apply: impl FnOnce(&mut Self) -> usize) {
        let join = edit != Edit::Single && self.history.group == Some(edit);
        let before = (!join).then(|| self.snapshot());
        self.caret = apply(self);
        self.anchor = self.caret;
        let after = self.snapshot();
        let history = &mut self.history;
        if let Some(before) = before {
            history.changes.truncate(history.position);
            if history.changes.len() == STEPS {
                history.changes.pop_front();
            }
            history.changes.push_back(Change { before, after });
            history.position = history.changes.len();
        } else if let Some(change) = history.changes.back_mut() {
            change.after = after;
        }
        history.group = Some(edit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Input, Key, NamedKey};

    fn shortcut(field: &mut Search, text: &str, shift: bool) {
        let mut input = Input::default();
        input.shortcut = true;
        input.shift = shift;
        field.edit(&Key::Character(text.into()), &mut input);
    }

    #[test]
    fn typing_is_one_step_and_both_redo_shortcuts_follow_cursor_boundaries() {
        let mut field = Search::default();
        for c in "alpha beta".chars() {
            field.replace(&c.to_string());
        }
        shortcut(&mut field, "z", false);
        assert_eq!(field.text(), "");
        shortcut(&mut field, "Z", true);
        assert_eq!(field.text(), "alpha beta");
        field.edit(&Key::Named(NamedKey::ArrowLeft), &mut Input::default());
        field.replace("x");
        field.recall(false);
        assert_eq!((field.text(), field.caret), ("alpha beta", 9));
        field.recall(false);
        assert_eq!(field.text(), "");
        shortcut(&mut field, "y", false);
        assert_eq!((field.text(), field.caret), ("alpha beta", 10));
        field.recall(true);
        assert_eq!((field.text(), field.caret), ("alpha betxa", 10));
    }

    #[test]
    fn replacement_recovers_the_original_selection_and_direction() {
        let mut field = Search::default();
        field.replace("abcde");
        field.move_to(3, true);
        field.replace("x");
        field.replace("yz");
        field.recall(false);
        assert_eq!(field.text(), "abcde");
        assert_eq!((field.anchor, field.caret), (5, 3));
        field.recall(true);
        assert_eq!((field.text(), field.caret), ("abcxyz", 6));
        assert!(field.range().is_empty());
    }

    #[test]
    fn group_backspaces_and_forward_deletions_but_split_word_removals() {
        let mut input = Input::default();
        for (key, start, expected) in [
            (NamedKey::Delete, 0, "cde"),
            (NamedKey::Backspace, 5, "abc"),
        ] {
            let mut field = Search::default();
            field.replace("abcde");
            field.move_to(start, false);
            for _ in 0..2 {
                field.edit(&Key::Named(key), &mut input);
            }
            assert_eq!(field.text(), expected);
            field.recall(false);
            assert_eq!((field.text(), field.caret), ("abcde", start));
            assert!(field.range().is_empty());
        }
        input.shortcut = true;
        let mut field = Search::default();
        field.replace("alpha beta gamma");
        for _ in 0..2 {
            field.edit(&Key::Named(NamedKey::Backspace), &mut input);
        }
        field.recall(false);
        assert_eq!(field.text(), "alpha beta ");
        assert_eq!((field.anchor, field.caret), (11, 11));
    }

    #[test]
    fn failed_changes_leave_redo_intact_and_branches_forget_it() {
        let mut field = Search::default();
        field.replace("seed");
        field.select_all();
        field.replace("sound");
        field.recall(false);
        field.replace("a\nb");
        field.replace(&"a".repeat(LIMIT + 1));
        field.recall(true);
        assert_eq!(field.text(), "sound");
        field.recall(false);
        field.replace("power");
        field.recall(true);
        assert_eq!(field.text(), "power");
        field.clear();
        field.recall(false);
        field.recall(true);
        assert!(field.text().is_empty());
    }

    #[test]
    fn history_evicts_whole_steps() {
        let mut field = Search::default();
        for n in 0..STEPS + 5 {
            field.select_all();
            field.replace(&n.to_string());
            assert!(field.history.changes.len() <= STEPS);
        }
        for _ in 0..STEPS + 2 {
            field.recall(false);
        }
        assert_eq!(field.text(), "4");
        for _ in 0..STEPS + 2 {
            field.recall(true);
        }
        assert_eq!(field.text(), (STEPS + 4).to_string());
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn loaded_values_are_not_edits_and_pastes_keep_joined_graphemes_intact() {
        use finn_native::window::TextSelection;
        let mut field = Search::default();
        field.load("👩💻");
        field.select(TextSelection::Place("👩".len()));
        field.paste("\u{200d}");
        field.replace("a");
        field.recall(false);
        assert_eq!((field.text(), field.caret), ("👩‍💻", "👩‍💻".len()));
        field.recall(false);
        assert_eq!((field.text(), field.caret), ("👩💻", "👩".len()));
        field.recall(false);
        assert_eq!(field.text(), "👩💻");
        field.load("new");
        field.recall(true);
        field.recall(false);
        assert_eq!(field.text(), "new");
    }
}
