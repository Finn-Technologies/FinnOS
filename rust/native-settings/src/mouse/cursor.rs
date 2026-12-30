//! Logical pixels, independent of the current display mode. Show the
//! same preference for a physical seat and for a window in a test shell.
use super::{Page, Pointer, REFRESH};
use crate::i18n::{wrapped, Language};
use finn_native::{
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};

pub(crate) const OPEN: usize = 430;
pub(super) const CLOSE: usize = OPEN + 1;
pub(super) const SLIDER: usize = CLOSE + 1;
const FIRST: usize = SLIDER + 1;
const PRESETS: [u16; 4] = [Pointer::DEFAULT_CURSOR, 36, 48, 64];

fn preset(id: usize) -> Option<u16> {
    PRESETS.get(id.checked_sub(FIRST)?).copied()
}

pub(super) fn editing(pressed: Action) -> bool {
    matches!(pressed, Action::Control(id) if id == SLIDER || preset(id).is_some())
}

fn position(size: u16) -> f32 {
    f32::from(size - Pointer::MIN_CURSOR) / f32::from(Pointer::MAX_CURSOR - Pointer::MIN_CURSOR)
}

fn logical_size(value: f32) -> u16 {
    Pointer::MIN_CURSOR
        + (value.clamp(0., 1.) * f32::from(Pointer::MAX_CURSOR - Pointer::MIN_CURSOR)).round()
            as u16
}

fn next_size(size: u16, key: NamedKey) -> Option<u16> {
    Some(match key {
        NamedKey::ArrowLeft => (size - 1).max(Pointer::MIN_CURSOR),
        NamedKey::ArrowRight => (size + 1).min(Pointer::MAX_CURSOR),
        NamedKey::Home => Pointer::MIN_CURSOR,
        NamedKey::End => Pointer::MAX_CURSOR,
        _ => return None,
    })
}

impl Page {
    pub fn leave(&mut self) {
        self.sizing = false;
        self.restore = None;
    }

    pub fn navigate(&mut self, id: usize, i: &mut Input) -> bool {
        use crate::navigation::{BACK, FORWARD};
        match id {
            OPEN if !self.sizing => {
                // A direct search result can open this view before the
                // first asynchronous pointer read has completed.
                self.sizing = true;
                i.forget_buttons(|n| (super::FIRST..=super::MORE).contains(&n) || n == OPEN);
                i.focus = Action::None;
                self.restore = Some(SLIDER);
            }
            CLOSE | BACK if self.sizing => {
                self.leave();
                i.forget_buttons(|n| matches!(n, SLIDER | REFRESH | CLOSE) || preset(n).is_some());
                i.focus = Action::Control(OPEN);
            }
            FORWARD | super::MORE if self.sizing => {}
            _ => return false,
        }
        true
    }

    fn save_size(&mut self, prefs: Pointer, size: u16) {
        if size != prefs.cursor_size() {
            self.restore = Some(SLIDER);
            self.start(move || prefs.save_cursor_size(size));
        }
    }

    pub(super) fn size_action(&mut self, id: usize, prefs: Pointer, i: &mut Input) {
        let size = if id == SLIDER {
            i.slider_fraction(id).map(logical_size)
        } else {
            preset(id)
        };
        if let Some(size) = size {
            // The selected preset is disabled on the next frame, even
            // if the save finished before the first pending paint.
            i.focus = Action::Control(SLIDER);
            self.save_size(prefs, size);
        }
    }

    pub(super) fn size_key(&mut self, key: NamedKey, i: &mut Input) -> bool {
        if i.shortcut || i.shift {
            return false;
        }
        if key == NamedKey::Space && i.focus == Action::Control(CLOSE) {
            return self.navigate(CLOSE, i);
        }
        let (Some(prefs), Action::Control(id)) = (self.current, i.focus) else {
            return false;
        };
        if id == SLIDER {
            if let Some(size) = next_size(prefs.cursor_size(), key) {
                self.save_size(prefs, size);
                return true;
            }
        }
        if preset(id).is_some() {
            if let Some(target) = i.choice_key(key, FIRST..FIRST + PRESETS.len()) {
                self.size_action(target, prefs, i);
                return true;
            }
            return matches!(
                key,
                NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Home | NamedKey::End
            );
        }
        false
    }

    pub(super) fn size_panel(
        &self,
        f: &mut Frame,
        i: &mut Input,
        origin: (f32, f32),
        busy: bool,
        labels: Language,
    ) {
        let (x, w) = origin;
        let active = !busy && !self.pending();
        if let Some(prefs) = self.current {
            f.card(Area(x, 96., w, 232.), false);
            let pos = i.slider(
                f,
                Area(x + SP_4, 220., w - 2. * SP_4, 36.),
                SLIDER,
                position(prefs.cursor_size()),
                active,
            );
            let size = logical_size(pos);
            let left = x + SP_4;
            let text_width = w - 142.;
            f.label(
                labels.text("Pointer size"),
                left,
                124.,
                BODY,
                text_width,
                WINDOW_CAPTION,
            );
            f.label(
                &format!("{size} px"),
                left,
                157.,
                24.,
                text_width,
                WINDOW_INK,
            );
            let default = labels
                .text("Default size  %1 px")
                .replace("%1", &Pointer::DEFAULT_CURSOR.to_string());
            f.label(&default, left, 190., LABEL, text_width, WINDOW_CAPTION);

            // Use the original pointer, centered in a fixed preview. A
            // standalone SDK can omit this asset without losing the editor.
            let side = f32::from(size);
            let center = x + w - 68.;
            if !f.status_icon(
                "pointer-default",
                center - side / 2.,
                156. - side / 2.,
                side,
                WINDOW_INK,
            ) {
                wrapped(
                    f,
                    labels.text("Preview unavailable"),
                    center - 52.,
                    156.,
                    LABEL,
                    104.,
                    WINDOW_HINT,
                );
            }
            f.rect(
                Area(left, 213., w - 2. * SP_4, 0.5),
                0.,
                WINDOW_DIVIDER,
                None,
            );
            let width = (w - 2. * SP_4 - 3. * 8.) / 4.;
            for (index, value) in PRESETS.into_iter().enumerate() {
                i.button_enabled(
                    f,
                    Area(left + (width + 8.) * index as f32, 274., width, 36.),
                    FIRST + index,
                    &format!("{value} px"),
                    value == size,
                    active && value != size,
                );
            }
            let note = if self.pending() {
                "Saving pointer settings…"
            } else {
                "The desktop applies the display scale to this size."
            };
            wrapped(f, labels.text(note), x, 362., LABEL, w, WINDOW_CAPTION);
        } else if let Some(error) = &self.error {
            f.label(
                labels.text("Cannot access pointer settings"),
                x,
                121.,
                BODY,
                w,
                DANGER,
            );
            wrapped(f, labels.text(error), x, 151., LABEL, w, WINDOW_CAPTION);
        } else {
            f.label(
                labels.text("Reading pointer settings…"),
                x,
                121.,
                LABEL,
                w,
                WINDOW_CAPTION,
            );
        }
        let half = (w - 8.) / 2.;
        i.button_enabled(
            f,
            Area(x, 406., half, 36.),
            REFRESH,
            labels.text("Refresh"),
            false,
            active,
        );
        i.button_enabled(
            f,
            Area(x + half + 8., 406., half, 36.),
            CLOSE,
            labels.text("Done"),
            false,
            !busy,
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn all_cursor_steps_round_trip_without_using_screen_scale() {
        for size in 16..=96 {
            assert_eq!(logical_size(position(size)), size);
            for (key, expected) in [
                (NamedKey::ArrowLeft, (size - 1).max(16)),
                (NamedKey::ArrowRight, (size + 1).min(96)),
                (NamedKey::Home, 16),
                (NamedKey::End, 96),
            ] {
                assert_eq!(next_size(size, key), Some(expected));
            }
        }
        assert_eq!(logical_size(-0.5), 16);
        assert_eq!(logical_size(2.), 96);
        for (slot, value) in PRESETS.into_iter().enumerate() {
            assert_eq!(preset(FIRST + slot), Some(value));
            assert!(editing(Action::Control(FIRST + slot)));
        }
        assert_eq!(preset(OPEN), None);
        assert_eq!(preset(FIRST + PRESETS.len()), None);
        assert_eq!(next_size(40, NamedKey::ArrowUp), None);
    }

    #[test]
    fn pointer_size_and_mouse_title_fit_the_existing_header() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.25, 2.] {
            let f = renderer
                .frame(
                    (360. * scale) as u32,
                    (480. * scale) as u32,
                    scale,
                    Theme::default(),
                )
                .unwrap();
            for lang in [English, German, Turkish] {
                let title = f.measure(lang.text("Mouse & Touchpad"), SECTION);
                let button = (f.measure(lang.text("Pointer size"), BODY).ceil() + SP_6).max(106.);
                assert!(title + button + 6. <= 360. - SP_6, "{title}, {button}");
                let caption = lang.text("Default size  %1 px").replace("%1", "28");
                assert!(f.measure(&caption, LABEL) < 360. - SP_6 - 142.);
                let hint = lang.text("The desktop applies the display scale to this size.");
                let (line, more) = crate::i18n::lines(&f, hint, LABEL, 360. - SP_6);
                for row in [line, more.unwrap_or("")] {
                    assert!(f.measure(row, LABEL) <= 360. - SP_6);
                }
            }
        }
    }

    #[test]
    fn closing_a_loading_editor_cancels_the_previous_targets() {
        let mut page = Page::default();
        let mut input = Input::default();
        let (_tx, rx) = std::sync::mpsc::channel();
        page.pending = Some(rx);
        input.pressed = Action::Control(super::super::TAP);
        assert!(page.navigate(OPEN, &mut input));
        assert_eq!(input.pressed, Action::None);
        assert_eq!(page.restore, Some(SLIDER));
        assert!(page.navigate(crate::navigation::FORWARD, &mut input));
        assert!(page.sizing);
        input.pressed = Action::Control(FIRST + 2);
        assert!(page.key(NamedKey::Escape, &mut input));
        assert!(!page.sizing && page.restore.is_none());
        assert_eq!(input.pressed, Action::None);
        assert_eq!(input.focus, Action::Control(OPEN));
    }
}
