//! Window-local history stores only native destinations, never launch requests.
use finn_native::{
    tokens::*,
    window::{Action, Input, Key, NamedKey},
    Area, Frame,
};
use std::collections::VecDeque;

pub const BACK: usize = 18;
pub const FORWARD: usize = 19;
const LIMIT: usize = 32;

#[derive(Default)]
pub struct History {
    back: VecDeque<usize>,
    forward: Vec<usize>,
}

impl History {
    pub fn visit(&mut self, current: usize, next: usize) {
        if current != next {
            self.forward.clear();
            if self.back.len() == LIMIT {
                self.back.pop_front();
            }
            self.back.push_back(current);
        }
    }

    pub fn take(&mut self, current: usize, action: usize) -> Option<usize> {
        match action {
            BACK => {
                let page = self.back.pop_back()?;
                self.forward.push(current);
                Some(page)
            }
            FORWARD => {
                let page = self.forward.pop()?;
                self.back.push_back(current);
                Some(page)
            }
            _ => None,
        }
    }

    pub fn paint(&self, f: &mut Frame, i: &mut Input, width: f32, busy: bool) {
        if self.back.is_empty() && self.forward.is_empty() {
            return;
        }
        for (id, text, dx, empty) in [
            (BACK, "‹", 164., self.back.is_empty()),
            (FORWARD, "›", 132., self.forward.is_empty()),
        ] {
            let area = Area(width - dx, 6., 28., 28.);
            if empty || busy {
                // Cover the drag region, but keep disabled buttons out of Tab order.
                i.register(area, Action::None);
                let offset = (area.2 - f.measure(text, SECTION)) * 0.5;
                f.label(text, area.0 + offset, 20., SECTION, area.2, WINDOW_HINT);
            } else {
                i.button(f, area, id, text, false);
            }
        }
    }
}

pub fn shortcut(key: &Key, input: &Input) -> Option<usize> {
    match key {
        Key::Named(NamedKey::BrowserBack) => Some(BACK),
        Key::Named(NamedKey::BrowserForward) => Some(FORWARD),
        Key::Character(s) if input.shortcut && s == "[" => Some(BACK),
        Key::Character(s) if input.shortcut && s == "]" => Some(FORWARD),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_visits_branch_and_history_is_bounded() {
        let mut history = History::default();
        assert_eq!(history.take(0, BACK), None);
        for page in 1..=LIMIT + 2 {
            history.visit(page - 1, page);
        }
        for page in (3..=LIMIT + 2).rev() {
            assert_eq!(history.take(page, BACK), Some(page - 1));
        }
        assert_eq!(history.take(2, BACK), None);
        history.visit(2, 2);
        assert_eq!(history.take(2, FORWARD), Some(3));
        history.visit(3, 1);
        assert_eq!(history.take(1, FORWARD), None);
        assert_eq!(history.take(1, BACK), Some(3));
        assert_eq!(history.take(3, BACK), Some(2));
    }
}
