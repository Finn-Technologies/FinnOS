//! An explicit Save lets both ends of a daily interval change together.
use crate::i18n::{self, Language};
use finn_native::{
    preferences::display::{Daily, Schedules},
    tokens::*,
    window::{Action, Input, Key, NamedKey},
    Area, Frame,
};
use std::{
    io,
    sync::mpsc::{self, Receiver, TryRecvError},
};

pub const OPEN: usize = 80;
pub const CANCEL: usize = 81;
pub const SAVE: usize = 82;
const REFRESH: usize = 83;
const EYE: usize = 84;
const EYE_TIMER: usize = 85;
const DARK_TIMER: usize = 86;
const FIRST_TIME: usize = 87;

fn digits(minute: u16) -> String {
    format!("{:02}{:02}", minute / 60, minute % 60)
}

fn parse(text: &str) -> Option<u16> {
    if text.len() != 4 || !text.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let hour: u16 = text[..2].parse().ok()?;
    let minute: u16 = text[2..].parse().ok()?;
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

fn edit(text: &mut String, key: &Key, shift: bool) -> bool {
    match key {
        Key::Character(s) => {
            for c in s.chars().filter(char::is_ascii_digit) {
                if text.len() == 4 {
                    text.clear();
                }
                text.push(c);
            }
        }
        Key::Named(NamedKey::Backspace) => {
            text.pop();
        }
        Key::Named(NamedKey::Delete) => text.clear(),
        Key::Named(key @ (NamedKey::ArrowUp | NamedKey::ArrowDown)) => {
            if let Some(time) = parse(text) {
                let step = if shift { 60 } else { 1 };
                let delta = if *key == NamedKey::ArrowUp {
                    step
                } else {
                    1440 - step
                };
                *text = digits((time + delta) % 1440);
            }
        }
        _ => return false,
    }
    true
}

struct Draft {
    saved: Schedules,
    next: Schedules,
    times: [String; 4],
}

impl Draft {
    fn new(saved: Schedules) -> Self {
        let Schedules { eye, dark } = saved;
        Self {
            saved,
            next: saved,
            times: [eye.start, eye.end, dark.start, dark.end].map(digits),
        }
    }

    fn values(&self) -> Option<Schedules> {
        let mut next = self.next;
        for (row, fields) in [&mut next.eye, &mut next.dark]
            .into_iter()
            .zip(self.times.as_chunks::<2>().0)
        {
            row.start = parse(&fields[0])?;
            row.end = parse(&fields[1])?;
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
        if id == REFRESH {
            *self = Self::open();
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

    pub fn key(&mut self, key: &Key, i: &Input) -> bool {
        let (Action::Control(id), Some(draft)) = (i.focus, &mut self.draft) else {
            return false;
        };
        if let Some(text) = id
            .checked_sub(FIRST_TIME)
            .and_then(|n| draft.times.get_mut(n))
        {
            return edit(text, key, i.shift);
        }
        if matches!(key, Key::Named(NamedKey::Space)) && matches!(id, EYE | EYE_TIMER | DARK_TIMER)
        {
            draft.toggle(id);
            return true;
        }
        false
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
                    let mut text = draft.times[n].clone();
                    text.push_str(&"----"[text.len()..]);
                    text.insert(2, ':');
                    if busy {
                        f.label(&text, field.0 + SP_3, y + 64., BODY, 66., WINDOW_CAPTION);
                    } else {
                        i.button(f, field, FIRST_TIME + n, &text, false);
                    }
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
    use finn_native::{Renderer, Theme};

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
            editor.draft.as_mut().unwrap().times[0] = "0700".into();
            assert_eq!(paint(&mut editor, false), Action::None);
            assert_eq!(editor.activate(SAVE), None);
            assert!(!editor.poll());
        }
    }

    #[test]
    fn clock_accepts_only_complete_times_and_wraps_at_midnight() {
        for t in 0..1440 {
            assert_eq!(parse(&digits(t)), Some(t));
        }
        for invalid in ["0", "19:12", "2460", "210", "2400", "1260", "１２", "1٢3"] {
            assert_eq!(parse(invalid), None);
        }
        let mut text = "2359".to_string();
        edit(&mut text, &Key::Named(NamedKey::ArrowUp), false);
        assert_eq!(text, "0000");
        edit(&mut text, &Key::Named(NamedKey::ArrowDown), true);
        assert_eq!(text, "2300");
        edit(&mut text, &Key::Character("12:34".into()), false);
        assert_eq!(text, "1234");
        edit(&mut text, &Key::Named(NamedKey::Backspace), false);
        assert_eq!(parse(&text), None);
    }
}
