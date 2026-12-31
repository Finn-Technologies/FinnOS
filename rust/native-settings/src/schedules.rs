//! An explicit Save lets both ends of a daily interval change together.
use crate::{
    i18n::{self, Language},
    search::Clock,
};
use finn_native::{
    preferences::display::{Daily, Schedules},
    tokens::*,
    window::{Input, NamedKey},
    Area, Frame,
};
use std::{
    io,
    sync::mpsc::{self, Receiver, TryRecvError},
};

pub const OPEN: usize = 80;
pub const CANCEL: usize = 81;
pub const SAVE: usize = 82;
pub const REFRESH: usize = 83;
const EYE: usize = 84;
const EYE_TIMER: usize = 85;
const DARK_TIMER: usize = 86;
const FIRST_TIME: usize = 87;

struct Draft {
    saved: Schedules,
    next: Schedules,
    times: [Clock; 4],
}

impl Draft {
    fn new(saved: Schedules) -> Self {
        let Schedules { eye, dark } = saved;
        Self {
            saved,
            next: saved,
            times: [eye.start, eye.end, dark.start, dark.end].map(Clock::new),
        }
    }

    fn values(&self) -> Option<Schedules> {
        let mut next = self.next;
        for (row, fields) in [&mut next.eye, &mut next.dark]
            .into_iter()
            .zip(self.times.as_chunks::<2>().0)
        {
            row.start = fields[0].value()?;
            row.end = fields[1].value()?;
            if !row.valid() {
                return None;
            }
        }
        Some(next)
    }

    fn toggle(&mut self, id: usize) {
        if let Some(values) = self.values() {
            self.next = values;
        }
        fn schedule(row: &mut Daily) {
            // Turning a schedule off retains the mode that was active.
            row.manual = row.active();
            row.enabled = !row.enabled;
        }
        match id {
            EYE => {
                self.next.eye.manual = !self.next.eye.active();
                self.next.eye.enabled = false;
            }
            EYE_TIMER => schedule(&mut self.next.eye),
            DARK_TIMER => schedule(&mut self.next.dark),
            _ => {}
        }
    }
}

pub struct Editor {
    loading: Option<Receiver<io::Result<Schedules>>>,
    draft: Option<Draft>,
    error: Option<String>,
    last_eye: Option<bool>,
}

impl Editor {
    pub fn open() -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(Schedules::load());
        });
        Self {
            loading: Some(rx),
            draft: None,
            error: None,
            last_eye: None,
        }
    }

    pub fn pending(&self) -> bool {
        self.loading.is_some()
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.loading else {
            // Eye Care can cross a boundary without changing the dark theme.
            let Some(draft) = &self.draft else {
                return false;
            };
            let active = draft.values().unwrap_or(draft.next).eye.active();
            return self.last_eye.replace(active) != Some(active);
        };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(_) => self.error = Some("Schedule read interrupted".into()),
            Ok(Err(e)) => self.error = Some(format!("Cannot read schedules — {e}")),
            Ok(Ok(saved)) => self.draft = Some(Draft::new(saved)),
        }
        self.loading = None;
        true
    }

    pub fn activate(&mut self, id: usize) -> Option<(Schedules, Schedules)> {
        if self.pending() {
            return None;
        }
        let draft = self.draft.as_mut()?;
        if id == SAVE {
            let next = draft.values()?;
            return (next != draft.saved).then_some((draft.saved, next));
        }
        draft.toggle(id);
        None
    }

    pub fn field(&mut self, id: usize) -> Option<&mut Clock> {
        self.draft
            .as_mut()?
            .times
            .get_mut(id.checked_sub(FIRST_TIME)?)
    }

    pub fn space_button(input: &mut Input) -> Option<usize> {
        // The four clock fields handle their own input.
        input.choice_key(NamedKey::Space, CANCEL..FIRST_TIME)
    }

    pub fn paint(
        &mut self,
        f: &mut Frame,
        i: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        labels: Language,
    ) {
        let x = left + SP_3;
        let w = width - SP_6;
        let info = if self.pending() {
            "Reading schedules…"
        } else {
            "Daily, local time (24-hour)"
        };
        f.label(labels.text(info), x, 76., LABEL, w, WINDOW_CAPTION);
        let mut can_save = false;
        if let Some(draft) = &self.draft {
            let values = draft.values();
            let active = values.unwrap_or(draft.next).eye.active();
            self.last_eye = Some(active);
            f.card(Area(x, 92., w, 74.), false);
            let row = Area(x, 94., w, 42.);
            let title = labels.text("Eye Care");
            let detail = labels.text("Give the screen a warmer tint.");
            let sizes = i18n::switch_sizes(f, w - 86., &[(title, detail)]);
            i.switch(f, row, EYE, "", active, !busy);
            i18n::switch_labels(f, row, title, detail, sizes);
            i18n::wrapped(
                f,
                labels.text("Manual selection turns off its schedule."),
                x + SP_3,
                147.,
                LABEL,
                w - SP_6,
                WINDOW_CAPTION,
            );
            for (row, (id, title, on)) in [
                (EYE_TIMER, "Schedule Eye Care", draft.next.eye.enabled),
                (DARK_TIMER, "Schedule Dark Mode", draft.next.dark.enabled),
            ]
            .into_iter()
            .enumerate()
            {
                let y = 176. + row as f32 * 101.;
                f.card(Area(x, y, w, 92.), false);
                i.switch(
                    f,
                    Area(x, y + 2., w, 40.),
                    id,
                    labels.text(title),
                    on,
                    !busy,
                );
                for (j, label) in ["From", "To"].into_iter().enumerate() {
                    let n = row * 2 + j;
                    let start = x + j as f32 * w / 2.;
                    let field = Area(start + w / 2. - 90., y + 48., 78., 32.);
                    let label = labels.text(label);
                    let space = w / 2. - 108.;
                    let size = if f.measure(label, BODY) <= space {
                        BODY
                    } else {
                        LABEL
                    };
                    f.label(label, start + SP_3, y + 64., size, space, WINDOW_INK);
                    draft.times[n].paint(f, i, field, FIRST_TIME + n, busy);
                }
            }
            can_save = values.is_some_and(|v| v != draft.saved);
            let (help, color) = if values.is_none() {
                (
                    "Enter two valid, different times for each schedule.",
                    DANGER,
                )
            } else {
                (
                    "Type four digits or use ↑ and ↓ to adjust the time.",
                    WINDOW_CAPTION,
                )
            };
            i18n::wrapped(f, labels.text(help), x, 387., LABEL, w, color);
        } else if let Some(error) = &self.error {
            i18n::wrapped(f, &labels.failure(error), x, 119., BODY, w, DANGER);
        }
        if !busy {
            let cell = (w - SP_3) / 3.;
            for (n, (id, label, enabled)) in [
                (CANCEL, "Cancel", true),
                (REFRESH, "Refresh", !self.pending()),
                (SAVE, "Save", can_save),
            ]
            .into_iter()
            .enumerate()
            {
                let area = Area(x + (cell + 6.) * n as f32, 408., cell, 36.);
                let label = labels.text(label);
                if enabled {
                    i.button(f, area, id, label, id == SAVE);
                } else {
                    f.rect(area, R_SM, TILE, Some(HAIR_SOFT));
                    let tw = f.measure(label, BODY);
                    f.label(
                        label,
                        area.0 + (cell - tw) * 0.5,
                        426.,
                        BODY,
                        cell,
                        WINDOW_HINT,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{
        window::{Action, Key},
        Renderer, Theme,
    };

    #[test]
    fn busy_unchanged_and_invalid_forms_do_not_register_save() {
        let day = Daily {
            manual: false,
            enabled: false,
            start: 1200,
            end: 420,
        };
        let saved = Schedules {
            eye: day,
            dark: day,
        };
        let mut renderer = Renderer::new().unwrap();
        for (w, scale) in [(360., 1.), (550., 1.25)] {
            let mut editor = Editor {
                loading: None,
                draft: Some(Draft::new(saved)),
                error: None,
                last_eye: None,
            };
            let mut f = renderer
                .frame(
                    (w * scale) as u32,
                    (480. * scale) as u32,
                    scale,
                    Theme::default(),
                )
                .unwrap();
            let mut i = Input::default();
            let mut paint = |editor: &mut Editor, busy| {
                i.chrome(&mut f, w);
                editor.paint(&mut f, &mut i, 0., w, busy, Language::English);
                if busy {
                    assert_eq!(i.hit(w - 48., 115.), Action::None);
                } else {
                    assert_eq!(i.hit(w - 48., 115.), Action::Control(EYE));
                    assert_eq!(i.hit(w - 65., 240.), Action::Control(FIRST_TIME + 1));
                    assert_eq!(i.hit(w / 2. - 65., 341.), Action::Control(FIRST_TIME + 2));
                }
                i.hit(w - 60., 425.)
            };
            assert_eq!(paint(&mut editor, false), Action::None);
            editor.activate(EYE_TIMER);
            assert_eq!(paint(&mut editor, true), Action::None);
            assert_eq!(paint(&mut editor, false), Action::Control(SAVE));
            let (before, after) = editor.activate(SAVE).unwrap();
            assert_eq!(before, saved);
            assert!(after.eye.enabled && !after.dark.enabled);
            editor.field(FIRST_TIME).unwrap().type_text("0700");
            assert_eq!(paint(&mut editor, false), Action::None);
            assert_eq!(editor.activate(SAVE), None);
            assert!(!editor.poll());
        }
    }

    #[test]
    fn editor_reload_keeps_schedule_refresh_after_an_intervening_paint() {
        use finn_native::window::Client;

        let mut r = Renderer::new().unwrap();
        for key in [NamedKey::Space, NamedKey::F5] {
            for moved in [false, true] {
                let mut s = crate::Settings::new();
                s.page = crate::APPEARANCE;
                s.schedules = Some(Editor {
                    loading: None,
                    draft: None,
                    error: Some("Read failed".into()),
                    last_eye: None,
                });
                let mut f = r.frame(800, 500, 1., Theme::default()).unwrap();
                let mut i = Input::default();
                s.paint(&mut f, &mut i, 800., 500.);
                i.focus = i.hit(525., 425.);
                assert_eq!(i.focus, Action::Control(REFRESH));
                s.key(&Key::Named(key), &mut i);
                let editor = s.schedules.as_mut().unwrap();
                assert!(editor.pending());
                let (tx, rx) = mpsc::channel();
                editor.loading = Some(rx);
                i = Input::default();
                if moved {
                    i.focus = Action::Control(crate::SEARCH);
                }
                s.paint(&mut f, &mut i, 800., 500.);
                assert_eq!(i.hit(525., 425.), Action::None);
                assert_ne!(i.focus, Action::Control(REFRESH));
                drop(tx);
                assert!(s.poll());
                s.paint(&mut f, &mut i, 800., 500.);
                assert_eq!(
                    i.focus,
                    Action::Control(if moved { crate::SEARCH } else { REFRESH })
                );
                i.focus = Action::None;
                s.paint(&mut f, &mut i, 800., 500.);
                assert_eq!(i.focus, Action::None);
                assert!(s.pending.is_none());
            }
        }
    }

    #[test]
    fn draft_space_requires_an_enabled_switch_and_no_modifiers() {
        use finn_native::window::Client;

        let day = Daily {
            manual: false,
            enabled: false,
            start: 1200,
            end: 420,
        };
        let mut s = crate::Settings::new();
        s.page = crate::APPEARANCE;
        s.schedules = Some(Editor {
            loading: None,
            draft: Some(Draft::new(Schedules {
                eye: day,
                dark: day,
            })),
            error: None,
            last_eye: None,
        });
        let space = Key::Named(NamedKey::Space);
        let enabled = |s: &crate::Settings| {
            s.schedules
                .as_ref()
                .unwrap()
                .draft
                .as_ref()
                .unwrap()
                .next
                .eye
                .enabled
        };
        let mut i = Input::default();
        i.focus = Action::Control(EYE_TIMER);
        s.key(&space, &mut i);
        assert!(!enabled(&s));
        i.register(Area(0., 0., 120., 30.), i.focus);
        i.pressed = Action::Control(CANCEL);
        i.shift = true;
        s.key(&space, &mut i);
        assert!(!enabled(&s));
        i.shift = false;
        i.shortcut = true;
        s.key(&space, &mut i);
        assert!(!enabled(&s));
        i.shortcut = false;
        s.key(&space, &mut i);
        assert!(enabled(&s));
        assert_eq!(i.pressed, Action::None);
        assert!(s.pending.is_none());
    }

    #[test]
    fn draft_space_on_cancel_while_loading_restores_the_schedule_button() {
        use finn_native::window::Client;

        let (_tx, rx) = mpsc::channel();
        let mut s = crate::Settings::new();
        s.page = crate::APPEARANCE;
        s.schedules = Some(Editor {
            draft: None,
            loading: Some(rx),
            error: None,
            last_eye: None,
        });
        let mut i = Input::default();
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
        s.paint(&mut f, &mut i, 360., 480.);
        i.focus = i.hit(60., 425.);
        assert_eq!(i.focus, Action::Control(CANCEL));
        i.pressed = Action::Control(REFRESH);
        s.key(&Key::Named(NamedKey::Space), &mut i);
        assert!(s.schedules.is_none());
        assert_eq!((i.focus, i.pressed), (Action::Control(OPEN), Action::None));
        assert!(s.pending.is_none());
    }

    #[test]
    fn repeat_search_preserves_clock_edits_across_schedule_captions() {
        use finn_native::window::Client;

        let day = Daily {
            manual: false,
            enabled: false,
            start: 1200,
            end: 420,
        };
        let mut draft = Draft::new(Schedules {
            eye: day,
            dark: day,
        });
        draft.toggle(EYE_TIMER);
        draft.times[0] = Clock::new(1181);
        let mut settings = crate::Settings::new();
        settings.page = crate::APPEARANCE;
        settings.schedules = Some(Editor {
            draft: Some(draft),
            loading: None,
            error: None,
            last_eye: None,
        });
        let mut i = Input::default();
        settings.search.load("Schedule Dark Mode");
        settings.menu = true;
        settings.activate(crate::APPEARANCE, &mut i);
        assert!(!settings.menu && settings.search.text().is_empty());
        let editor = settings.schedules.as_mut().unwrap();
        let draft = editor.draft.as_ref().unwrap();
        assert_eq!(draft.times[0].value(), Some(1181));
        assert!(draft.next.eye.enabled);
        assert!(!draft.saved.eye.enabled);
        assert_eq!(draft.saved.eye.start, 1200);
        assert!(settings.pending.is_none());
    }

    #[test]
    fn clock_accepts_only_complete_times_and_wraps_at_midnight() {
        for t in 0..1440 {
            assert_eq!(Clock::new(t).value(), Some(t));
        }
        let mut field = Clock::new(1439);
        let mut i = Input::default();
        field.key(&Key::Named(NamedKey::ArrowUp), &mut i);
        assert_eq!(field.value(), Some(0));
        i.shift = true;
        field.key(&Key::Named(NamedKey::ArrowDown), &mut i);
        assert_eq!(field.value(), Some(1380));
        field.key(&Key::Character("12:34".into()), &mut i);
        assert_eq!(field.value(), Some(754));
        field.key(&Key::Named(NamedKey::Backspace), &mut i);
        assert_eq!(field.value(), None);
    }
}
