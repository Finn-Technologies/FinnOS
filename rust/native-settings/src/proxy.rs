//! Network → Proxy. The login environment changes only after Apply and
//! a new session. The running desktop's network is never reconfigured.
mod config;
use crate::{
    form::{Form, CANCEL, REFRESH},
    i18n::{self, Language},
    search::Search,
};
use config::{Config, Snapshot};
use finn_native::{
    tokens::*,
    window::{Action, Input},
    Area, Frame,
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub const OPEN: usize = 240;
const OFF: usize = OPEN + 3;
const MANUAL: usize = OPEN + 4;
const APPLY: usize = OPEN + 5;
const HTTP: usize = OPEN + 6;
const CLEAR: usize = HTTP + 3;

#[derive(Default)]
pub struct Editor {
    loading: Option<Receiver<Result<Snapshot, &'static str>>>,
    original: Option<Snapshot>,
    manual: bool,
    fields: [Search; 3],
    error: Option<String>,
    confirmed: bool,
}

impl Editor {
    pub fn open() -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(Snapshot::load());
        });
        Self {
            loading: Some(rx),
            ..Self::default()
        }
    }

    fn draft(&self) -> Result<Option<Config>, &'static str> {
        let Some(old) = &self.original else {
            return Ok(None);
        };
        let next = if self.manual {
            Config::manual(self.fields.each_ref().map(Search::text))?
        } else {
            Config::Off
        };
        Ok((old.config != next).then_some(next))
    }
}

impl Form for Editor {
    fn opener(&self) -> usize {
        OPEN
    }

    fn pending(&self) -> bool {
        self.loading.is_some()
    }

    fn poll(&mut self) -> bool {
        let Some(rx) = &self.loading else {
            return false;
        };
        let result = match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(_) => Err("Cannot read proxy settings."),
            Ok(result) => result,
        };
        self.loading = None;
        match result {
            Ok(snapshot) => {
                if let Config::Manual(values) = &snapshot.config {
                    self.manual = true;
                    for (field, value) in self.fields.iter_mut().zip(values) {
                        field.load(value);
                    }
                }
                self.original = Some(snapshot);
            }
            Err(error) => self.error = Some(error.into()),
        }
        true
    }

    fn finished(&mut self, error: Option<String>) {
        // A timeout does not tell us whether the write completed. On any
        // error wait for Refresh before allowing another edit.
        if error.is_some() {
            *self = Self {
                error,
                ..Self::default()
            };
        } else {
            *self = Self::open();
            self.confirmed = true;
        }
    }

    fn field(&mut self, id: usize) -> Option<&mut Search> {
        if !self.manual || self.original.is_none() {
            return None;
        }
        self.fields.get_mut(id.checked_sub(HTTP)?)
    }

    fn edited(&mut self) {
        self.confirmed = false;
    }

    fn activate(&mut self, id: usize, i: &mut Input) -> Option<Receiver<Result<(), String>>> {
        if self.pending() {
            return None;
        }
        if id == REFRESH {
            *self = Self::open();
            return None;
        }
        self.original.as_ref()?;
        match id {
            OFF | MANUAL => {
                self.confirmed = false;
                self.manual = id == MANUAL;
                if self.manual {
                    i.focus = Action::Control(HTTP);
                    self.fields[0].select_all();
                } else {
                    i.focus = Action::Control(OFF);
                }
            }
            APPLY => {
                let next = self.draft().ok()??;
                let before = self.original.take()?;
                self.fields = Default::default();
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(before.apply(next).map_err(String::from));
                });
                return Some(rx);
            }
            _ if id >= CLEAR && self.manual => {
                let n = id - CLEAR;
                self.fields.get_mut(n)?.clear();
                self.confirmed = false;
                i.focus = Action::Control(HTTP + n);
            }
            _ => {}
        }
        None
    }

    fn paint(
        &self,
        f: &mut Frame,
        i: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        labels: Language,
    ) {
        let x = left + SP_3;
        let w = width - SP_6;
        f.label(labels.text("Proxy"), x, 78., SECTION, w - 116., WINDOW_INK);
        i.button_enabled(
            f,
            Area(x + w - 110., 61., 110., 34.),
            REFRESH,
            labels.text("Refresh"),
            false,
            !busy && !self.pending(),
        );
        let active = !busy && self.original.is_some();
        let draft = self.draft();
        if active {
            let start = x + SP_3;
            let inner = w - SP_6;
            f.card(
                Area(x, 106., w, if self.manual { 216. } else { 76. }),
                false,
            );
            f.label(
                labels.text("Proxy mode"),
                start,
                133.,
                BODY,
                inner - 172.,
                WINDOW_INK,
            );
            i.button(
                f,
                Area(x + w - SP_3 - 164., 116., 78., 34.),
                OFF,
                labels.text("Off"),
                !self.manual,
            );
            i.button(
                f,
                Area(x + w - SP_3 - 80., 116., 80., 34.),
                MANUAL,
                labels.text("Manual"),
                self.manual,
            );
            f.label(
                labels.text("Applies to new sessions."),
                start,
                164.,
                LABEL,
                inner,
                WINDOW_CAPTION,
            );
            if self.manual {
                let label_w = (inner * 0.32).min(140.);
                for (n, (title, hint)) in [
                    ("HTTP proxy", "http://proxy.example:8080"),
                    ("HTTPS proxy", labels.text("Use HTTP proxy")),
                    ("Bypass for", "localhost, .local"),
                ]
                .into_iter()
                .enumerate()
                {
                    let y = 198. + n as f32 * 47.;
                    f.label(labels.text(title), start, y, BODY, label_w - 4., WINDOW_INK);
                    self.fields[n].field(
                        f,
                        i,
                        Area(start + label_w, y - 16., inner - label_w, 32.),
                        (HTTP + n, CLEAR + n),
                        hint,
                        false,
                    );
                }
            }
        }
        let (message, ink) = if busy {
            ("Applying…", WINDOW_HINT)
        } else if let Some(error) = self.error.as_deref() {
            (error, DANGER)
        } else if self.pending() {
            ("Reading settings…", WINDOW_HINT)
        } else if let Err(message) = draft {
            (
                message,
                if self.fields[0].text().is_empty() {
                    WINDOW_HINT
                } else {
                    DANGER
                },
            )
        } else if self.confirmed {
            (
                "Saved. Sign in again to use these settings.",
                WINDOW_CAPTION,
            )
        } else if self.manual {
            (
                "Use HTTP, HTTPS or SOCKS5 without credentials.",
                WINDOW_CAPTION,
            )
        } else if matches!(draft, Ok(Some(Config::Off))) {
            ("Apply to clear the FinnOS proxy.", WINDOW_CAPTION)
        } else {
            ("No manual proxy set here.", WINDOW_CAPTION)
        };
        i18n::wrapped(
            f,
            labels.text(message),
            x + 4.,
            if self.manual { 349. } else { 211. },
            LABEL,
            w - 8.,
            ink,
        );
        let half = (w - SP_2) * 0.5;
        i.button_enabled(
            f,
            Area(x, 410., half, 36.),
            CANCEL,
            labels.text(if draft == Ok(None) { "Done" } else { "Cancel" }),
            false,
            !busy,
        );
        let save = active && matches!(draft, Ok(Some(_)));
        i.button_enabled(
            f,
            Area(x + half + SP_2, 410., half, 36.),
            APPLY,
            labels.text("Apply"),
            save,
            save,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::window::{Key, NamedKey};
    use finn_native::{Renderer, Theme};

    const URL: &str = "http://gateway.invalid:8080";

    fn loaded(config: Config) -> Editor {
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(Snapshot::example(config))).ok().unwrap();
        let mut editor = Editor {
            loading: Some(rx),
            ..Editor::default()
        };
        assert!(editor.poll());
        assert!(!editor.pending());
        editor
    }

    #[test]
    fn repeated_editor_search_keeps_manual_proxy_fields_and_mode() {
        use finn_native::window::Client;

        let mut i = Input::default();
        let mut editor = loaded(Config::Off);
        editor.activate(MANUAL, &mut i);
        editor.paste(HTTP, URL);
        editor.paste(HTTP + 2, "localhost");
        let mut settings = crate::Settings::new();
        settings.page = crate::NETWORK;
        settings.form = Some(Box::new(editor));
        i.shortcut = true;
        settings.key(&Key::Character("f".into()), &mut i);
        i.shortcut = false;
        settings.key(&Key::Character("prox".into()), &mut i);
        settings.activate(crate::NETWORK, &mut i);
        assert!(!settings.menu && settings.search.text().is_empty());
        assert_eq!(i.focus, Action::None);
        assert!(settings.pending.is_none());
        let form = settings.form.as_mut().unwrap();
        assert!(!form.pending());
        assert_eq!(form.field(HTTP).unwrap().text(), URL);
        assert_eq!(form.field(HTTP + 2).unwrap().text(), "localhost");
        settings.activate(crate::navigation::BACK, &mut i);
        assert!(settings.form.is_none());
        assert_eq!(i.focus, Action::Control(OPEN));
    }

    #[test]
    fn drafts_stay_local_and_hidden_fields_ignore_paste_or_clear() {
        let mut editor = loaded(Config::Off);
        let mut i = Input::default();
        editor.paste(HTTP, URL);
        assert!(editor.fields[0].text().is_empty());
        editor.activate(MANUAL, &mut i);
        assert_eq!(i.focus, Action::Control(HTTP));
        assert!(editor.draft().is_err());
        assert!(editor.activate(APPLY, &mut i).is_none());
        editor.paste(HTTP, URL);
        editor.paste(HTTP + 2, "localhost");
        editor.paste(HTTP + 1, "bad");
        assert!(editor.draft().is_err());
        editor.activate(CLEAR + 1, &mut i);
        assert_eq!(i.focus, Action::Control(HTTP + 1));
        let expected = Config::manual([URL, URL, "localhost"]).unwrap();
        assert!(editor.draft().unwrap() == Some(expected.clone()));
        editor.activate(OFF, &mut i);
        editor.activate(CLEAR, &mut i);
        editor.paste(HTTP, "ignored");
        assert!(editor.draft().unwrap().is_none());
        editor.activate(MANUAL, &mut i);
        assert!(editor.draft().unwrap() == Some(expected));
        assert_eq!(
            editor.key(&Key::Named(NamedKey::Escape), &mut i),
            Some(CANCEL)
        );
    }

    #[test]
    fn loaded_values_are_not_a_change_and_failed_requests_require_refresh() {
        let mut editor = loaded(Config::manual([URL, "", ".local"]).unwrap());
        let mut i = Input::default();
        assert_eq!(editor.fields[1].text(), URL);
        assert!(editor.activate(APPLY, &mut i).is_none());
        editor.activate(OFF, &mut i);
        assert!(matches!(editor.draft(), Ok(Some(Config::Off))));
        editor.finished(Some("Cannot read proxy settings.".into()));
        assert!(editor.original.is_none() && editor.error.is_some());
        assert!(editor.fields.iter().all(|s| s.text().is_empty()));
        editor.activate(MANUAL, &mut i);
        assert!(!editor.manual && editor.activate(APPLY, &mut i).is_none());
        assert_eq!(editor.key(&Key::Named(NamedKey::F5), &mut i), Some(REFRESH));
    }

    #[test]
    fn compact_editor_has_only_visible_targets_and_labels_fit_at_each_scale() {
        let mut renderer = Renderer::new().unwrap();
        for (scale, labels) in [
            (1., Language::English),
            (1.25, Language::German),
            (2., Language::Turkish),
        ] {
            let mut f = renderer
                .frame(
                    (360. * scale) as u32,
                    (480. * scale) as u32,
                    scale,
                    Theme::default(),
                )
                .unwrap();
            let mut editor = loaded(Config::Off);
            let paint = |editor: &Editor, f: &mut Frame, busy| {
                let mut i = Input::default();
                editor.paint(f, &mut i, 0., 360., busy, labels);
                i
            };
            let mut i = paint(&editor, &mut f, false);
            assert_eq!(i.hit(280., 133.), Action::Control(MANUAL));
            assert_eq!(i.hit(160., 198.), Action::None);
            assert_eq!(i.hit(267., 428.), Action::None);
            editor.activate(MANUAL, &mut i);
            editor.paste(HTTP, URL);
            let i = paint(&editor, &mut f, false);
            for (id, name) in ["HTTP proxy", "HTTPS proxy", "Bypass for"]
                .into_iter()
                .enumerate()
            {
                assert!(f.measure(labels.text(name), BODY) <= 312. * 0.32 - 4.);
                assert_eq!(
                    i.hit(160., 198. + 47. * id as f32),
                    Action::Control(HTTP + id)
                );
            }
            assert!(f.measure(labels.text("Proxy mode"), BODY) <= 140.);
            assert_eq!(i.hit(322., 198.), Action::Control(CLEAR));
            assert_eq!(i.hit(267., 428.), Action::Control(APPLY));
            let i = paint(&editor, &mut f, true);
            for (x, y) in [
                (160., 198.),
                (18., 428.),
                (267., 428.),
                (280., 133.),
                (260., 78.),
            ] {
                assert_eq!(i.hit(x, y), Action::None);
            }
        }
    }
}
