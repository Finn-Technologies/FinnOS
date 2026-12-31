//! Adjust preferences without assuming a device is connected.
mod cursor;
pub(crate) use cursor::OPEN as SIZE;
use finn_native::{
    preferences::pointer::{Change, Pointer, Speed},
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};
use std::{
    io,
    sync::mpsc::{self, Receiver, TryRecvError},
};

const FIRST: usize = 70;
const TAP: usize = FIRST + 4;
const NATURAL: usize = TAP + 1;
const REFRESH: usize = NATURAL + 1;
pub const MORE: usize = REFRESH + 1;

const SWITCHES: [(usize, f32, &str, &str); 2] = [
    (
        TAP,
        321.,
        "Tap to click",
        "Turn off to require a physical press on the trackpad.",
    ),
    (
        NATURAL,
        368.,
        "Natural scrolling",
        "Content moves in the same direction as your fingers.",
    ),
];

fn switch_sizes(f: &Frame, labels: crate::i18n::Language, width: f32) -> (f32, f32) {
    let rows = SWITCHES.map(|(_, _, title, detail)| (labels.text(title), labels.text(detail)));
    crate::i18n::switch_sizes(f, width, &rows)
}

// Match the installed slider's logarithmic scale on each side of 100%.
fn fraction(percent: u16) -> f32 {
    let speed = f32::from(percent) / 100.;
    if speed <= 1. {
        0.5 * (speed * 4.).log(4.)
    } else {
        0.5 + 0.5 * speed.log(3.)
    }
}

fn percent(position: f32) -> u16 {
    let speed = if position <= 0.5 {
        0.25 * 4_f32.powf(position * 2.)
    } else {
        3_f32.powf(position * 2. - 1.)
    };
    (speed * 100.).round() as u16
}

fn speed_label(speed: Speed) -> &'static str {
    match speed {
        Speed::Mouse => "Mouse speed",
        Speed::Trackpad => "Trackpad speed",
        Speed::Wheel => "Wheel scroll speed",
        Speed::Fingers => "Two-finger scroll speed",
    }
}

fn speed(id: usize) -> Option<Speed> {
    Speed::ALL.get(id.checked_sub(FIRST)?).copied()
}

#[derive(Default)]
pub struct Page {
    pub sizing: bool,
    current: Option<Pointer>,
    observed: Option<Pointer>,
    pending: Option<Receiver<io::Result<Pointer>>>,
    error: Option<String>,
    restore: Option<usize>,
}

impl Page {
    pub fn check_preferences(&mut self) -> bool {
        // Keep a conflict or failed read visible until an explicit
        // refresh. A save supplies its own readback.
        if self.current.is_none() || self.pending() {
            return false;
        }
        let Ok(latest) = Pointer::load() else {
            return false;
        };
        if self.current == Some(latest) {
            self.observed = None;
            return false;
        }
        self.observed.replace(latest) != Some(latest)
    }

    fn present_preferences(&mut self, pressed: Action) {
        // Save compares the edited field with the value shown at press
        // time. A change made during a drag must not rebase that edit.
        if !matches!(pressed, Action::Control(FIRST..=NATURAL)) && !cursor::editing(pressed) {
            if let Some(next) = self.observed.take() {
                self.current = Some(next);
            }
        }
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn refresh(&mut self) {
        if self.pending.is_none() {
            self.restore = self.sizing.then_some(cursor::SLIDER);
            self.current = None;
            self.start(Pointer::load);
        }
    }

    fn start(&mut self, task: impl FnOnce() -> io::Result<Pointer> + Send + 'static) {
        self.observed = None;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.error = None;
        std::thread::spawn(move || {
            let _ = tx.send(task());
        });
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        let result = match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(_) => Err(io::Error::other("Pointer request interrupted")),
            Ok(result) => result,
        };
        match result {
            Ok(prefs) => self.current = Some(prefs),
            Err(e) => {
                self.error = Some(e.to_string());
                self.current = None;
                // A failed read hides the sliders and switches. Keep the retry.
                self.restore = self.restore.filter(|&id| id == REFRESH);
            }
        }
        self.pending = None;
        true
    }

    fn save(&mut self, prefs: Pointer, id: usize, change: Change) {
        if let Change::Speed(speed, value) = change {
            if prefs.percent(speed) == value {
                return;
            }
        }
        self.restore = Some(id);
        self.start(move || prefs.save(change));
    }

    pub fn activate(&mut self, id: usize, input: &mut Input) {
        if self.pending.is_some() {
            return;
        }
        if id == REFRESH {
            self.refresh();
            // A pending frame temporarily hides this button. Restore it
            // after the read unless the user moved to another control.
            if input.focus == Action::Control(REFRESH) {
                self.restore = Some(REFRESH);
            }
            return;
        }
        let Some(prefs) = self.current else { return };
        if self.sizing {
            self.size_action(id, prefs, input);
            return;
        }
        let change = match id {
            TAP => Change::Tap(!prefs.tap),
            NATURAL => Change::Natural(!prefs.natural),
            _ => {
                let (Some(speed), Some(pos)) = (speed(id), input.slider_fraction(id)) else {
                    return;
                };
                Change::Speed(speed, percent(pos))
            }
        };
        self.save(prefs, id, change);
    }

    pub fn space_button(&self, id: usize) -> bool {
        match id {
            cursor::CLOSE => self.sizing,
            _ if self.pending() => false,
            REFRESH => true,
            MORE => !self.sizing,
            SIZE | TAP | NATURAL => !self.sizing && self.current.is_some(),
            _ => false,
        }
    }

    pub fn key(&mut self, key: NamedKey, input: &mut Input) -> bool {
        if self.sizing && key == NamedKey::Escape {
            return self.navigate(cursor::CLOSE, input);
        }
        if input.shortcut || input.shift {
            return false;
        }
        if key == NamedKey::F5 {
            self.activate(REFRESH, input);
            return true;
        }
        if self.pending.is_some() {
            return false;
        }
        if self.sizing {
            return self.size_key(key, input);
        }
        let (Some(prefs), Action::Control(id)) = (self.current, input.focus) else {
            return false;
        };
        let Some(speed) = speed(id) else { return false };
        let current = prefs.percent(speed);
        let value = match key {
            NamedKey::ArrowLeft => (current - 5).max(Speed::MIN),
            NamedKey::ArrowRight => (current + 5).min(Speed::MAX),
            NamedKey::Home => Speed::MIN,
            NamedKey::End => Speed::MAX,
            _ => return false,
        };
        self.save(prefs, id, Change::Speed(speed, value));
        true
    }

    pub fn paint(
        &mut self,
        f: &mut Frame,
        i: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        labels: crate::i18n::Language,
    ) {
        let x = left + SP_3;
        let w = width - SP_6;
        let active = !busy && self.pending.is_none();
        if active {
            self.present_preferences(i.pressed);
            if let Some(id) = self.restore.take() {
                if i.focus == Action::None {
                    i.focus = Action::Control(id);
                }
            }
        }
        if self.sizing {
            self.size_panel(f, i, (x, w), busy, labels);
            return;
        }
        let info = match (self.pending.is_some(), self.current.is_some()) {
            (true, true) => "Saving pointer settings…",
            (true, false) => "Reading pointer settings…",
            _ => "Applies to mice and touchpads.",
        };
        f.label(labels.text(info), x, 77., LABEL, w, WINDOW_CAPTION);
        if let Some(prefs) = self.current {
            let label = labels.text("Pointer size");
            let button = (f.measure(label, BODY).ceil() + SP_6).max(106.);
            i.button_enabled(
                f,
                Area(x + w - button, 36., button, 26.),
                SIZE,
                label,
                false,
                active,
            );
            f.card(Area(x, 96., w, 192.), false);
            for (n, speed) in Speed::ALL.into_iter().enumerate() {
                let title = speed_label(speed);
                let y = 120. + 48. * n as f32;
                if n > 0 {
                    f.rect(
                        Area(x + SP_3, y - 24., w - SP_6, 0.5),
                        0.,
                        WINDOW_DIVIDER,
                        None,
                    );
                }
                let label = 180_f32.min(w * 0.48);
                let size = if w < 380. { LABEL } else { BODY };
                let (first, second) = crate::i18n::lines(f, labels.text(title), size, label - SP_3);
                if let Some(second) = second {
                    f.label(first, x + SP_3, y - 9., size, label - SP_3, WINDOW_INK);
                    f.label(second, x + SP_3, y + 9., size, label - SP_3, WINDOW_INK);
                } else {
                    f.label(first, x + SP_3, y, size, label - SP_3, WINDOW_INK);
                }
                let area = Area(x + label, y - 16., w - label - 58., 32.);
                let pos = i.slider(f, area, FIRST + n, fraction(prefs.percent(speed)), active);
                let text = labels.percent(percent(pos));
                let tw = f.measure(&text, LABEL);
                f.label(
                    &text,
                    x + w - SP_3 - tw,
                    y,
                    LABEL,
                    tw.ceil(),
                    WINDOW_CAPTION,
                );
            }
            f.card(Area(x, 298., w, 94.), false);
            f.rect(
                Area(x + SP_3, 345., w - SP_6, 0.5),
                0.,
                WINDOW_DIVIDER,
                None,
            );
            let sizes = switch_sizes(f, labels, w - 86.);
            for (id, y, label, description) in SWITCHES {
                // The title, description and knob share the original row target.
                let on = if id == TAP { prefs.tap } else { prefs.natural };
                let row = Area(x, y - 21., w, 42.);
                i.switch(f, row, id, "", on, active);
                crate::i18n::switch_labels(
                    f,
                    row,
                    labels.text(label),
                    labels.text(description),
                    sizes,
                );
            }
        } else if let Some(error) = self.error.as_deref() {
            f.label(
                labels.text("Cannot access pointer settings"),
                x,
                121.,
                BODY,
                w,
                DANGER,
            );
            crate::i18n::wrapped(f, labels.text(error), x, 151., LABEL, w, WINDOW_CAPTION);
        }
        if active {
            i.button(
                f,
                Area(x, 406., 90., 36.),
                REFRESH,
                labels.text("Refresh"),
                false,
            );
            i.button(
                f,
                Area(x + 98., 406., w - 98., 36.),
                MORE,
                labels.text("Open full pointer settings"),
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn pointer_keys_keep_refresh_on_both_panels_after_a_failed_read() {
        use finn_native::window::{Client, Key};

        let mut renderer = Renderer::new().unwrap();
        for sizing in [false, true] {
            for key in [NamedKey::Space, NamedKey::F5] {
                let mut s = crate::Settings::new();
                s.page = crate::MOUSE;
                s.mouse.sizing = sizing;
                let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
                let mut i = Input::default();
                s.paint(&mut f, &mut i, 360., 480.);
                i.focus = i.hit(50., 422.);
                assert_eq!(i.focus, Action::Control(REFRESH));
                s.key(&Key::Named(key), &mut i);
                assert!(s.mouse.pending());

                // Hold the reply until Refresh has left the Tab order.
                let (tx, rx) = mpsc::channel();
                s.mouse.pending = Some(rx);
                i = Input::default();
                s.paint(&mut f, &mut i, 360., 480.);
                assert_eq!(i.hit(50., 422.), Action::None);
                drop(tx);
                assert!(s.poll());
                i = Input::default();
                s.paint(&mut f, &mut i, 360., 480.);
                assert_eq!(i.focus, Action::Control(REFRESH));
                assert!(s.mouse.error.is_some());
                s.key(&Key::Named(NamedKey::Space), &mut i);
                assert!(s.mouse.pending());

                let (tx, rx) = mpsc::channel();
                s.mouse.pending = Some(rx);
                drop(tx);
                assert!(s.poll());
                let mut sidebar = Input::default();
                sidebar.focus = Action::Control(crate::SEARCH);
                let mut wide = renderer.frame(800, 500, 1., Theme::default()).unwrap();
                s.paint(&mut wide, &mut sidebar, 800., 500.);
                assert_eq!(sidebar.focus, Action::Control(crate::SEARCH));
                assert!(s.mouse.restore.is_none());
            }
        }
    }

    #[test]
    fn pointer_keys_require_a_presented_button_and_allow_done_while_loading() {
        use finn_native::window::{Client, Key};

        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut s = crate::Settings::new();
        s.page = crate::MOUSE;
        s.mouse.sizing = true;
        let space = Key::Named(NamedKey::Space);
        let mut i = Input::default();
        i.focus = Action::Control(cursor::CLOSE);
        s.key(&space, &mut i);
        assert!(s.mouse.sizing);
        let (_tx, rx) = mpsc::channel();
        s.mouse.pending = Some(rx);
        s.paint(&mut f, &mut i, 360., 480.);
        i.focus = i.hit(285., 420.);
        assert_eq!(i.focus, Action::Control(cursor::CLOSE));
        i.shift = true;
        s.key(&space, &mut i);
        i.shift = false;
        i.shortcut = true;
        s.key(&space, &mut i);
        assert!(s.mouse.sizing);
        i.shortcut = false;
        s.key(&space, &mut i);
        assert!(!s.mouse.sizing && s.mouse.pending());
        assert_eq!(i.focus, Action::Control(SIZE));
    }

    #[test]
    fn pointer_keys_ignore_modified_reload_shortcuts() {
        for sizing in [true, false] {
            let mut page = Page {
                sizing,
                ..Page::default()
            };
            let mut i = Input::default();
            i.focus = Action::Control(REFRESH);
            i.shift = true;
            assert!(!page.key(NamedKey::F5, &mut i));
            i.shift = false;
            i.shortcut = true;
            assert!(!page.key(NamedKey::F5, &mut i));
            assert!(!page.pending() && page.restore.is_none());
        }
    }

    #[test]
    fn pointer_labels_and_messages_fit_each_card() {
        use crate::i18n::{lines, Language::*};
        let mut renderer = Renderer::new().unwrap();
        for (width, scale) in [(360., 1.), (360., 2.), (404., 1.25), (550., 2.)] {
            let frame = renderer
                .frame(
                    (width * scale) as u32,
                    (480. * scale) as u32,
                    scale,
                    Theme::default(),
                )
                .unwrap();
            let w = width - SP_6;
            let available = 180_f32.min(w * 0.48) - SP_3;
            let size = if w < 380. { LABEL } else { BODY };
            for labels in [English, German, Turkish] {
                for speed in Speed::ALL {
                    let text = labels.text(speed_label(speed));
                    let (a, b) = lines(&frame, text, size, available);
                    for part in [Some(a), b].into_iter().flatten() {
                        assert!(frame.measure(part, size) <= available, "{part} at {width}");
                    }
                }
                let space = w - 86.;
                let (title_size, size) = switch_sizes(&frame, labels, space);
                if width == 550. {
                    assert_eq!((title_size, size), (BODY, LABEL));
                }
                for (_, _, title, detail) in SWITCHES {
                    assert!(frame.measure(labels.text(title), title_size) <= space);
                    let text = labels.text(detail);
                    if labels != English {
                        assert_ne!(text, detail);
                    }
                    let (first, second) = lines(&frame, text, size, space);
                    assert!(frame.measure(first, size) <= space, "{first}");
                    if let Some(last) = second {
                        assert!(width < 550. && frame.measure(last, size) <= space, "{last}");
                        assert_eq!(format!("{first} {last}"), text);
                    }
                }
                for error in [
                    "Expected a regular settings file",
                    "Home directory unavailable",
                    "Invalid preference path",
                    "Invalid preference",
                    "Settings changed during save",
                    "Pointer setting changed. Refresh and try again.",
                    "Pointer setting changed during save",
                    "Missing pointer settings",
                    "Speed out of range",
                ] {
                    let text = labels.text(error);
                    if labels != English {
                        assert_ne!(text, error);
                    }
                    let (first, second) = lines(&frame, text, LABEL, w);
                    for part in [Some(first), second].into_iter().flatten() {
                        assert!(frame.measure(part, LABEL) <= w, "{part} at {width}");
                    }
                }
            }
        }
    }

    #[test]
    fn interrupted_reads_offer_only_refresh_and_handoff_after_completion() {
        let mut renderer = Renderer::new().unwrap();
        for (width, scale) in [(360., 1.), (550., 1.25)] {
            let mut f = renderer
                .frame(
                    (width * scale) as u32,
                    (480. * scale) as u32,
                    scale,
                    Theme::default(),
                )
                .unwrap();
            let (tx, rx) = mpsc::channel();
            let mut page = Page {
                pending: Some(rx),
                ..Page::default()
            };
            let mut i = Input::default();
            page.paint(
                &mut f,
                &mut i,
                0.,
                width,
                false,
                crate::i18n::Language::English,
            );
            assert_eq!(i.hit(50., 422.), Action::None);
            assert!(!page.check_preferences());
            assert!(page.pending());
            assert!(!page.poll());
            drop(tx);
            assert!(page.poll());
            assert!(!page.pending() && page.error.is_some());
            assert!(!page.check_preferences());
            assert!(page.current.is_none() && page.error.is_some());
            page.paint(
                &mut f,
                &mut i,
                0.,
                width,
                false,
                crate::i18n::Language::English,
            );
            assert_eq!(i.hit(50., 422.), Action::Control(REFRESH));
            assert_eq!(i.hit(170., 422.), Action::Control(MORE));
            assert_eq!(i.hit(width - 95., 120.), Action::None);
            assert_eq!(i.hit(width - 42., 321.), Action::None);
        }
    }

    #[test]
    fn speed_curve_matches_the_installed_extremes_center_and_trackpad_default() {
        assert_eq!([0., 0.5, 1.].map(percent), [25, 100, 300]);
        for value in Speed::MIN..=Speed::MAX {
            assert_eq!(percent(fraction(value)), value);
        }
        assert!(speed(FIRST - 1).is_none());
        assert!(speed(TAP).is_none());
        assert_eq!(speed(FIRST + 3), Some(Speed::Fingers));
    }
}
