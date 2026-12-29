//! Input method state belongs to one focused and visible editor. The
//! preedit is a rendering hint and never part of the client's stored text.
use super::{Action, Area, Input};
use winit::{
    dpi::{LogicalPosition, LogicalSize},
    event::Ime,
    window::Window,
};

#[derive(Debug, PartialEq)]
pub struct Preedit {
    pub text: String,
    /// Byte offsets within the draft. None requests a hidden caret.
    pub cursor: Option<(usize, usize)>,
}

#[derive(Debug, Default)]
pub(super) struct Composition {
    pub(super) requested: Option<(usize, Area)>,
    active: Option<usize>,
    enabled: bool,
    draft: Option<Preedit>,
    sent: Option<[u32; 4]>,
}

#[derive(Debug, PartialEq)]
pub(super) enum Change {
    Ignore,
    Redraw,
    Commit(usize, String),
}

fn rectangle(Area(x, y, width, height): Area, fit: f32) -> [u32; 4] {
    let logical = |v: f32| (v * fit).round() as u32;
    [
        logical(x),
        logical(y),
        logical(width).max(1),
        logical(height).max(1),
    ]
}

impl Input {
    /// Opt into text input for an editable field on this frame. Coordinates
    /// use the same units as the line, including in a fitted, high-DPI window.
    pub fn text_cursor(&mut self, id: usize, cursor: Area) {
        if self.visible_focus() == Action::Control(id) {
            self.ime.requested = Some((id, cursor));
        }
    }

    pub fn preedit(&self, id: usize) -> Option<&Preedit> {
        if self.visible_focus() == Action::Control(id) && self.ime.active == Some(id) {
            self.ime.draft.as_ref()
        } else {
            None
        }
    }

    pub(super) fn sync_ime(&mut self, window: &Window, fit: f32) {
        let focus = self.visible_focus();
        let target = self
            .ime
            .requested
            .take()
            .filter(|&(id, _)| focus == Action::Control(id) && self.fields.contains(focus));
        let next = target.map(|(id, _)| id);
        if self.ime.active != next {
            self.ime.disconnect(window);
            if next.is_some() {
                self.ime.active = next;
                window.set_ime_allowed(true);
            }
        }
        if let Some((_, cursor)) = target {
            let rect = rectangle(cursor, fit);
            if self.ime.enabled && self.ime.sent != Some(rect) {
                self.ime.sent = Some(rect);
                let [x, y, width, height] = rect;
                window.set_ime_cursor_area(
                    LogicalPosition::new(x, y),
                    LogicalSize::new(width, height),
                );
            }
        }
    }
}

impl Composition {
    pub(super) fn disconnect(&mut self, window: &Window) {
        if self.active.take().is_some() {
            window.set_ime_allowed(false);
        }
        *self = Self::default();
    }

    pub(super) fn cancel_draft(&mut self, window: &Window) -> bool {
        if self.draft.is_none() {
            return false;
        }
        self.disconnect(window);
        true
    }

    pub(super) fn event(&mut self, focus: Action, event: Ime) -> Change {
        if event == Ime::Disabled {
            self.enabled = false;
            self.sent = None;
            return self.replace(None);
        }
        let Some(id) = self.active.filter(|&id| focus == Action::Control(id)) else {
            return Change::Ignore;
        };
        match event {
            Ime::Enabled => {
                self.enabled = true;
                self.sent = None;
                Change::Redraw
            }
            _ if !self.enabled => Change::Ignore,
            Ime::Preedit(text, cursor) => {
                // The Wayland text-input protocol caps strings at 4000 bytes.
                let draft = (!text.is_empty()
                    && text.len() <= 4000
                    && !text.chars().any(char::is_control))
                .then(|| Preedit {
                    cursor: cursor
                        .filter(|&(a, b)| text.is_char_boundary(a) && text.is_char_boundary(b)),
                    text,
                });
                self.replace(draft)
            }
            Ime::Commit(text) if !text.is_empty() => {
                self.draft = None;
                Change::Commit(id, text)
            }
            _ => self.replace(None),
        }
    }

    fn replace(&mut self, draft: Option<Preedit>) -> Change {
        if self.draft == draft {
            return Change::Ignore;
        }
        self.draft = draft;
        Change::Redraw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_active_field_can_receive_a_commit() {
        let mut ime = Composition {
            active: Some(8),
            ..Default::default()
        };
        let field = Action::Control(8);
        let commit = || Ime::Commit("東京".into());
        assert_eq!(ime.event(field, commit()), Change::Ignore);
        assert_eq!(ime.event(field, Ime::Enabled), Change::Redraw);
        assert_eq!(ime.event(Action::None, commit()), Change::Ignore);
        assert_eq!(ime.event(Action::Control(9), commit()), Change::Ignore);
        assert_eq!(ime.event(field, commit()), Change::Commit(8, "東京".into()));
        assert_eq!(ime.event(field, Ime::Disabled), Change::Ignore);
        assert_eq!(ime.event(field, commit()), Change::Ignore);
    }

    #[test]
    fn cursor_offsets_are_utf8_boundaries_and_focus_loss_clears_the_draft() {
        let mut input = Input {
            focus: Action::Control(5),
            ..Default::default()
        };
        input.ime.active = Some(5);
        let focus = input.focus;
        input.ime.event(focus, Ime::Enabled);
        for (range, expected) in [
            (Some((5, 2)), Some((5, 2))),
            (Some((1, 2)), None),
            (Some((5, 6)), None),
            (None, None),
        ] {
            input.ime.event(focus, Ime::Preedit("ä東".into(), range));
            assert_eq!(input.preedit(5).unwrap().cursor, expected);
            assert!(input.preedit(3).is_none());
        }
        input.inactive = true;
        assert!(input.preedit(5).is_none());
        assert_eq!(input.ime.event(Action::None, Ime::Disabled), Change::Redraw);
        assert!(input.ime.draft.is_none());
    }

    #[test]
    fn side_buttons_leave_an_uncommitted_draft_with_its_field() {
        use winit::event::MouseButton;
        let mut input = Input {
            focus: Action::Control(5),
            buttons: vec![Action::Control(6), Action::Control(7)],
            ..Default::default()
        };
        let focus = input.focus;
        input.ime.active = Some(5);
        input.ime.event(focus, Ime::Enabled);
        let ids = (6, 7);
        let back = Some(Action::Control(6));
        assert_eq!(input.history_target(MouseButton::Back, ids), back);
        input
            .ime
            .event(focus, Ime::Preedit("İz".into(), Some((3, 3))));
        for button in [MouseButton::Back, MouseButton::Forward] {
            assert_eq!(input.history_target(button, ids), None);
            assert_eq!(input.preedit(5).unwrap().text, "İz");
        }
        assert_eq!(
            input.ime.event(focus, Ime::Commit("İzmir".into())),
            Change::Commit(5, "İzmir".into())
        );
        assert_eq!(input.history_target(MouseButton::Back, ids), back);
    }

    #[test]
    fn invalid_and_cancelled_drafts_never_commit() {
        let mut ime = Composition {
            active: Some(8),
            enabled: true,
            ..Default::default()
        };
        let field = Action::Control(8);
        for text in [String::new(), "a\nb".to_owned(), "ä".repeat(2001)] {
            let preview = || Ime::Preedit("ü".into(), Some((2, 2)));
            assert_eq!(ime.event(field, preview()), Change::Redraw);
            assert_eq!(ime.event(field, preview()), Change::Ignore);
            assert_eq!(ime.event(field, Ime::Preedit(text, None)), Change::Redraw);
            assert!(ime.draft.is_none());
            assert_eq!(ime.event(field, Ime::Commit(String::new())), Change::Ignore);
        }
    }

    #[test]
    fn fitted_cursor_uses_surface_coordinates_even_at_double_density() {
        let fit = super::super::layout_fit(800, 700, 2.);
        assert_eq!(rectangle(Area(45., 70., 1., 18.), fit), [33, 51, 1, 13]);
    }
}
