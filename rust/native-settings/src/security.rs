//! General → Security. Selecting a timeout is a draft, including Never.
//! Only an explicit Save writes the user's inactivity preference.
use crate::i18n::{self, Language};
use finn_native::{
    preferences::security::Security,
    tokens::*,
    window::{Input, NamedKey},
    Area, Frame,
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub const OPEN: usize = 220;
pub const CANCEL: usize = OPEN + 1;
pub const REFRESH: usize = OPEN + 2;
pub const WALLPAPER: usize = OPEN + 3;
const SAVE: usize = OPEN + 4;
const FIRST: usize = SAVE + 1;

fn choice(id: usize) -> Option<u8> {
    Security::PRESETS.get(id.checked_sub(FIRST)?).copied()
}

pub fn button_key(key: NamedKey, input: &mut Input) -> Option<usize> {
    // Arrow, Home and End navigation stays inside the preset row.
    let start = if key == NamedKey::Space {
        CANCEL
    } else {
        FIRST
    };
    input.choice_key(key, start..FIRST + Security::PRESETS.len())
}

fn duration(minutes: u8, labels: Language) -> String {
    if minutes == 0 {
        labels.text("Never").to_owned()
    } else {
        labels.text("%1 min").replace("%1", &minutes.to_string())
    }
}

#[derive(Default)]
pub struct Editor {
    loading: Option<Receiver<std::io::Result<Security>>>,
    saved: Option<Security>,
    draft: Option<u8>,
    error: Option<String>,
}

impl Editor {
    pub fn open() -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(Security::load());
        });
        Self {
            loading: Some(rx),
            ..Self::default()
        }
    }

    pub fn pending(&self) -> bool {
        self.loading.is_some()
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.loading else {
            return false;
        };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Ok(Ok(prefs)) => self.saved = Some(prefs),
            _ => self.error = Some("Cannot read auto-lock settings.".into()),
        }
        self.loading = None;
        true
    }

    pub fn can_open_wallpaper(&self) -> bool {
        self.saved.is_some() && self.draft.is_none()
    }

    pub fn save_failed(&mut self, error: String) {
        self.error = Some(error);
    }

    pub fn activate(&mut self, id: usize) -> Option<Receiver<Result<(), String>>> {
        if self.pending() {
            return None;
        }
        let saved = self.saved.as_ref()?;
        if let Some(minutes) = choice(id) {
            self.draft = (minutes != saved.minutes()).then_some(minutes);
        } else if id == SAVE {
            let minutes = self.draft.take()?;
            // A failed save must go through Refresh. Do not keep a stale
            // selection live, even if the write itself was successful.
            let saved = self.saved.take()?;
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let result = saved.save(minutes).map(|_| ()).map_err(|error| {
                    if error.to_string() == Security::CHANGED {
                        Security::CHANGED.into()
                    } else {
                        "Cannot confirm auto-lock. Refresh to check.".into()
                    }
                });
                let _ = tx.send(result);
            });
            return Some(rx);
        }
        None
    }

    pub fn paint(
        &self,
        f: &mut Frame,
        i: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        labels: Language,
    ) {
        let x = left + SP_3;
        let w = width - 2. * SP_3;
        let enabled = !busy && !self.pending();
        f.label(
            labels.text("Security"),
            x,
            78.,
            SECTION,
            w - 116.,
            WINDOW_INK,
        );
        i.button_enabled(
            f,
            Area(x + w - 110., 61., 110., 34.),
            REFRESH,
            labels.text("Refresh"),
            false,
            enabled,
        );
        if let Some(prefs) = &self.saved {
            let inner = w - SP_6;
            let start = x + SP_3;
            f.card(Area(x, 110., w, 145.), false);
            f.label(
                labels.text("Auto-lock after inactivity"),
                start,
                132.,
                BODY,
                inner,
                WINDOW_INK,
            );
            let now = format!(
                "{}   {}",
                labels.text("Current"),
                duration(prefs.minutes(), labels)
            );
            f.label(&now, start, 155., LABEL, inner, WINDOW_CAPTION);
            let selected = self.draft.unwrap_or_else(|| prefs.minutes());
            let step = (inner + 6.) / Security::PRESETS.len() as f32;
            for (index, minutes) in Security::PRESETS.into_iter().enumerate() {
                let checked = minutes == selected;
                i.button_enabled(
                    f,
                    Area(start + index as f32 * step, 174., step - 6., 34.),
                    FIRST + index,
                    &duration(minutes, labels),
                    checked,
                    enabled && !checked,
                );
            }
            if selected == 0 {
                i18n::wrapped(
                    f,
                    labels.text("The screen will stay unlocked when idle."),
                    start,
                    231.,
                    LABEL,
                    inner,
                    WINDOW_INK,
                );
            }
            f.card(Area(x, 267., w, 87.), false);
            f.label(
                labels.text("Lock screen wallpaper"),
                start,
                289.,
                BODY,
                inner,
                WINDOW_INK,
            );
            let picture = match prefs.lock_wallpaper() {
                None => labels.text("Default"),
                Some(path) => path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .filter(|s| !s.chars().any(char::is_control))
                    .unwrap_or_else(|| labels.text("Unavailable")),
            };
            f.label(picture, start, 326., BODY, inner - 108., WINDOW_CAPTION);
            i.button_enabled(
                f,
                Area(start + inner - 96., 309., 96., 34.),
                WALLPAPER,
                labels.text("Change"),
                false,
                enabled && self.can_open_wallpaper(),
            );
            if self.draft.is_some() {
                i18n::wrapped(
                    f,
                    labels.text("Finish this change before editing the wallpaper."),
                    x,
                    378.,
                    LABEL,
                    w,
                    WINDOW_HINT,
                );
            }
        } else {
            let inner = w - SP_6;
            f.card(Area(x, 110., w, 104.), false);
            f.label(
                labels.text("Auto-lock after inactivity"),
                x + SP_3,
                132.,
                BODY,
                inner,
                WINDOW_INK,
            );
            let (message, ink) = match self.error.as_deref() {
                Some(error) => (error, DANGER),
                None if busy => ("Saving…", WINDOW_HINT),
                None => ("Reading settings…", WINDOW_HINT),
            };
            i18n::wrapped(f, labels.text(message), x + SP_3, 173., BODY, inner, ink);
        }
        let half = (w - 8.) * 0.5;
        i.button_enabled(
            f,
            Area(x, 410., half, 36.),
            CANCEL,
            labels.text("Cancel"),
            false,
            !busy,
        );
        let save = enabled && self.draft.is_some();
        i.button_enabled(
            f,
            Area(x + half + 8., 410., half, 36.),
            SAVE,
            labels.text("Save"),
            save,
            save,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{window::Action, Renderer, Theme};

    #[test]
    fn loading_or_lost_preferences_offer_no_timeout_or_wallpaper_change() {
        let (tx, rx) = mpsc::channel();
        let mut editor = Editor {
            loading: Some(rx),
            ..Editor::default()
        };
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        assert!(!editor.poll());
        drop(tx);
        for loading in [true, false] {
            let mut input = Input::default();
            editor.paint(&mut frame, &mut input, 0., 360., false, Language::Turkish);
            assert_eq!(
                input.hit(276., 78.),
                if loading {
                    Action::None
                } else {
                    Action::Control(REFRESH)
                }
            );
            for (x, y) in [(60., 190.), (280., 325.), (260., 429.)] {
                assert_eq!(input.hit(x, y), Action::None);
            }
            assert_eq!(input.hit(78., 429.), Action::Control(CANCEL));
            assert!(editor.activate(FIRST).is_none());
            assert!(editor.activate(SAVE).is_none());
            assert!(!editor.can_open_wallpaper());
            assert_eq!(editor.poll(), loading);
        }
        assert!(editor.error.is_some());
    }

    #[test]
    fn repeat_search_keeps_the_original_auto_lock_read() {
        use finn_native::window::{Client, Key, NamedKey};

        let (tx, rx) = mpsc::channel();
        let mut settings = crate::Settings::new();
        settings.page = crate::GENERAL;
        settings.security = Some(Editor {
            loading: Some(rx),
            ..Editor::default()
        });
        let mut i = Input::default();
        settings.search.load("Auto-lock after inactivity");
        settings.menu = true;
        i.focus = Action::Control(crate::SEARCH);
        settings.key(&Key::Named(NamedKey::Enter), &mut i);
        assert!(!settings.menu && settings.search.text().is_empty());
        assert_eq!(i.focus, Action::None);
        assert!(tx.send(Err(std::io::Error::other("unavailable"))).is_ok());
        let editor = settings.security.as_mut().unwrap();
        assert!(editor.poll());
        assert!(editor.error.is_some());
        assert!(settings.pending.is_none());
    }

    #[test]
    fn editor_reload_keeps_the_auto_lock_retry_available_after_a_slow_read() {
        use finn_native::window::{Client, Key};

        let mut r = Renderer::new().unwrap();
        for key in [NamedKey::Space, NamedKey::F5] {
            let mut s = crate::Settings::new();
            s.page = crate::GENERAL;
            s.security = Some(Editor::default());
            let mut i = Input::default();
            let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
            s.paint(&mut f, &mut i, 360., 480.);
            i.focus = i.hit(276., 78.);
            assert_eq!(i.focus, Action::Control(REFRESH));
            s.key(&Key::Named(key), &mut i);
            let editor = s.security.as_mut().unwrap();
            assert!(editor.pending());
            // Hold the reply across a paint, then simulate an interrupted read.
            let (tx, rx) = mpsc::channel();
            editor.loading = Some(rx);
            i = Input::default();
            s.paint(&mut f, &mut i, 360., 480.);
            assert_eq!(i.hit(276., 78.), Action::None);
            assert_eq!(i.focus, Action::None);
            drop(tx);
            assert!(s.poll());
            s.paint(&mut f, &mut i, 360., 480.);
            assert_eq!(i.focus, Action::Control(REFRESH));
            s.key(&Key::Named(NamedKey::Space), &mut i);
            assert!(s.security.as_ref().unwrap().pending());
            assert!(s.pending.is_none());
        }
    }

    #[test]
    fn draft_space_save_returns_to_security_or_the_recovery_button() {
        use finn_native::window::Client;

        let mut r = Renderer::new().unwrap();
        for (result, target) in [(Ok(()), OPEN), (Err(Security::CHANGED.to_owned()), REFRESH)] {
            for delayed in [false, true] {
                let (tx, rx) = mpsc::channel();
                let mut s = crate::Settings::new();
                s.page = crate::GENERAL;
                s.security = Some(Editor::default());
                s.pending = Some(rx);
                s.operation = crate::Operation::SaveSecurity;
                let mut i = Input::default();
                i.focus = Action::Control(SAVE);
                s.defer_focus(SAVE, &mut i);
                assert_eq!(i.focus, Action::None);
                let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
                if delayed {
                    s.paint(&mut f, &mut i, 360., 480.);
                    assert_eq!(i.focus, Action::None);
                }
                tx.send(result.clone()).unwrap();
                assert!(s.poll());
                s.paint(&mut f, &mut i, 360., 480.);
                assert_eq!(i.focus, Action::Control(target));
                assert_eq!(s.security.is_some(), result.is_err());
                assert!(s.pending.is_none());
            }
        }
    }

    #[test]
    fn draft_space_save_does_not_reclaim_focus_from_the_sidebar() {
        use finn_native::window::Client;

        let (tx, rx) = mpsc::channel();
        let mut s = crate::Settings::new();
        s.page = crate::GENERAL;
        s.security = Some(Editor::default());
        s.pending = Some(rx);
        s.operation = crate::Operation::SaveSecurity;
        let mut i = Input::default();
        i.focus = Action::Control(SAVE);
        s.defer_focus(SAVE, &mut i);
        assert_eq!(i.focus, Action::None);
        i.focus = Action::Control(crate::SEARCH);
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(800, 500, 1., Theme::default()).unwrap();
        tx.send(Ok(())).unwrap();
        assert!(s.poll());
        s.paint(&mut f, &mut i, 800., 500.);
        assert_eq!(i.focus, Action::Control(crate::SEARCH));
        i.focus = Action::None;
        s.paint(&mut f, &mut i, 800., 500.);
        assert_eq!(i.focus, Action::None);
    }

    #[test]
    fn draft_space_refreshes_a_failed_auto_lock_read_without_writing() {
        use finn_native::window::{Client, Key};

        let mut s = crate::Settings::new();
        s.page = crate::GENERAL;
        s.security = Some(Editor {
            error: Some("Cannot read auto-lock settings.".into()),
            ..Editor::default()
        });
        let mut i = Input::default();
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
        s.paint(&mut f, &mut i, 360., 480.);
        i.focus = i.hit(276., 78.);
        assert_eq!(i.focus, Action::Control(REFRESH));
        let space = Key::Named(NamedKey::Space);
        i.shift = true;
        s.key(&space, &mut i);
        assert!(!s.security.as_ref().unwrap().pending());
        i.shift = false;
        i.pressed = Action::Control(CANCEL);
        s.key(&space, &mut i);
        assert!(s.security.as_ref().unwrap().pending());
        assert_eq!(i.pressed, Action::None);
        assert!(s.pending.is_none());
    }

    #[test]
    fn draft_space_never_cancels_auto_lock_from_a_hidden_or_missing_target() {
        use finn_native::window::{Client, Key};

        let mut s = crate::Settings::new();
        s.page = crate::GENERAL;
        s.security = Some(Editor::default());
        let mut i = Input::default();
        i.focus = Action::Control(CANCEL);
        let space = Key::Named(NamedKey::Space);
        s.key(&space, &mut i);
        assert!(s.security.is_some());
        i.register(Area(0., 0., 100., 32.), i.focus);
        s.menu = true;
        s.key(&space, &mut i);
        assert!(s.security.is_some());
        s.menu = false;
        i.pressed = Action::Control(SAVE);
        s.key(&space, &mut i);
        assert!(s.security.is_none());
        assert_eq!((i.focus, i.pressed), (Action::Control(OPEN), Action::None));
        assert!(s.pending.is_none());
    }

    #[test]
    fn preset_keys_skip_the_current_interval_and_leave_actions_alone() {
        use finn_native::window::{Client, Key, NamedKey};

        let mut settings = crate::Settings::new();
        settings.page = crate::GENERAL;
        settings.security = Some(Editor::default());
        let mut input = Input::default();
        for id in [REFRESH, FIRST, FIRST + 2, FIRST + 3, CANCEL, SAVE] {
            input.register(Area(id as f32, 0., 1., 1.), Action::Control(id));
        }
        input.focus = Action::Control(FIRST + 3);
        input.pressed = Action::Control(CANCEL);
        for (key, index) in [
            (NamedKey::Home, 0),
            (NamedKey::ArrowRight, 2),
            (NamedKey::End, 3),
            (NamedKey::ArrowLeft, 2),
        ] {
            settings.key(&Key::Named(key), &mut input);
            assert_eq!(input.focus, Action::Control(FIRST + index));
            assert_eq!(input.pressed, Action::None);
        }
        for id in [CANCEL, REFRESH, SAVE, FIRST + 1] {
            input.focus = Action::Control(id);
            settings.key(&Key::Named(NamedKey::Home), &mut input);
            assert_eq!(input.focus, Action::Control(id));
        }
        assert!(settings.security.unwrap().draft.is_none());
        assert!(settings.pending.is_none());
    }

    #[test]
    fn intervals_and_shortcuts_do_not_alias_other_controls() {
        assert_eq!(choice(FIRST), Some(0));
        assert_eq!(choice(FIRST + 3), Some(15));
        for id in [OPEN, SAVE, CANCEL, WALLPAPER, FIRST + 4, usize::MAX] {
            assert!(choice(id).is_none());
        }
        assert_eq!(duration(7, Language::German), "7 Min.");
        assert_eq!(duration(0, Language::Turkish), "Asla");
    }
}
