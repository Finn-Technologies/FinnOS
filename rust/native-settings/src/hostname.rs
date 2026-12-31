//! General → Hostname. Ask the system service as the signed-in
//! user. Leave the display name and transient hostname to the OS.
use crate::{
    form::{Form, CANCEL, REFRESH},
    general,
    i18n::{self, Language},
    probe,
    search::Search,
};
use finn_native::{
    tokens::*,
    window::{Action, Input},
    Area, Frame,
};
use std::{
    process::Command,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::Duration,
};

pub const OPEN: usize = 360;
const NAME: usize = OPEN + 1;
const CLEAR: usize = NAME + 1;
const APPLY: usize = CLEAR + 1;
const SERVICE: &str = "org.freedesktop.hostname1";
const OBJECT: &str = "/org/freedesktop/hostname1";
const UNAVAILABLE: &str = "The hostname service is unavailable.";
const INVALID: &str = "Use 1–63 letters or digits with hyphens only between them.";
const FAILED: &str = "Could not change the hostname.";
const STALE: &str = "The saved hostname changed. Refresh to check.";
const UNCONFIRMED: &str = "Change unconfirmed. Refresh to check.";

fn valid(text: &str) -> bool {
    (1..=63).contains(&text.len())
        && !text.starts_with('-')
        && !text.ends_with('-')
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

fn command(args: &[&str]) -> Result<String, &'static str> {
    if rustix::process::geteuid().is_root() {
        return Err(UNAVAILABLE);
    }
    let bytes = probe::bytes(
        Command::new("busctl")
            .args([
                "--system",
                "--no-pager",
                "--allow-interactive-authorization=no",
                "--timeout=5s",
            ])
            .args(args),
        Duration::from_secs(7),
    )
    .map_err(|_| UNAVAILABLE)?;
    String::from_utf8(bytes).map_err(|_| UNAVAILABLE)
}

fn parse(output: &str) -> Result<String, &'static str> {
    // busctl prints the type tag followed by one quoted string.
    // A supported single label never needs D-Bus string escapes.
    let value = output
        .strip_suffix('\n')
        .unwrap_or(output)
        .strip_prefix("s \"")
        .and_then(|v| v.strip_suffix('"'))
        .ok_or(UNAVAILABLE)?;
    if !value.is_empty() && !valid(value) {
        return Err("Use full Settings for this hostname.");
    }
    Ok(value.to_owned())
}

fn read() -> Result<String, &'static str> {
    parse(&command(&[
        "get-property",
        SERVICE,
        OBJECT,
        SERVICE,
        "StaticHostname",
    ])?)
}

fn save(before: &str, next: &str) -> Result<(), &'static str> {
    if !valid(next) || next == before {
        return Err(INVALID);
    }
    if read()? != before {
        return Err(STALE);
    }
    let request = command(&[
        "call",
        SERVICE,
        OBJECT,
        SERVICE,
        "SetStaticHostname",
        "sb",
        next,
        "false",
    ]);
    match (request, read()) {
        (Ok(reply), Ok(actual)) if reply.trim().is_empty() && actual == next => Ok(()),
        (Err(_), Ok(actual)) if actual == before => Err(FAILED),
        _ => Err(UNCONFIRMED),
    }
}

#[derive(Default)]
pub struct Editor {
    query: Option<Receiver<Result<String, &'static str>>>,
    live: Option<String>,
    original: Option<String>,
    name: Search,
    error: Option<String>,
    confirmed: bool,
}

impl Editor {
    pub fn open() -> Self {
        let (tx, query) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(read());
        });
        Self {
            live: general::hostname(),
            query: Some(query),
            ..Self::default()
        }
    }

    fn draft(&self) -> Result<Option<&str>, &'static str> {
        let Some(old) = &self.original else {
            return Ok(None);
        };
        let value = self.name.text().trim();
        if value == old {
            return Ok(None);
        }
        if !valid(value) {
            return Err(INVALID);
        }
        Ok(Some(value))
    }
}

impl Form for Editor {
    fn opener(&self) -> usize {
        OPEN
    }

    fn pending(&self) -> bool {
        self.query.is_some()
    }
    fn poll(&mut self) -> bool {
        let Some(rx) = self.query.as_ref() else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(UNAVAILABLE),
        };
        self.query = None;
        match result {
            Ok(saved) => {
                self.name.load(&saved);
                self.original = Some(saved);
            }
            Err(error) => self.error = Some(error.into()),
        }
        true
    }

    fn finished(&mut self, error: Option<String>) {
        if error.is_some() {
            *self = Self {
                live: general::hostname(),
                error,
                ..Self::default()
            };
        } else {
            let saved = self.name.text().trim().to_owned();
            self.name.load(&saved);
            self.original = Some(saved);
            self.live = general::hostname();
            self.confirmed = true;
        }
    }

    fn field(&mut self, id: usize) -> Option<&mut Search> {
        (id == NAME && self.original.is_some()).then_some(&mut self.name)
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
        } else if id == CLEAR && self.original.is_some() {
            self.name.clear();
            i.focus = Action::Control(NAME);
            self.edited();
        } else if id == APPLY {
            let next = self.draft().ok()??.to_owned();
            let before = self.original.clone()?;
            let (tx, rx) = mpsc::channel();
            std::thread::spawn(move || {
                let _ = tx.send(save(&before, &next).map_err(str::to_owned));
            });
            return Some(rx);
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
        let start = x + SP_3;
        let inner = w - SP_6;
        f.label(
            labels.text("Hostname"),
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
            !busy && !self.pending(),
        );
        f.card(Area(x, 106., w, 63.), false);
        f.label(
            labels.text("Current hostname"),
            start,
            122.,
            LABEL,
            inner,
            WINDOW_CAPTION,
        );
        f.label(
            self.live
                .as_deref()
                .unwrap_or_else(|| labels.text("Unavailable")),
            start,
            147.,
            BODY,
            inner,
            WINDOW_INK,
        );
        f.card(Area(x, 179., w, 90.), false);
        f.label(
            labels.text("Static hostname"),
            start,
            198.,
            BODY,
            inner,
            WINDOW_INK,
        );
        if self.original.is_some() && !busy {
            self.name.field(
                f,
                i,
                Area(start, 218., inner, 36.),
                (NAME, CLEAR),
                labels.text("Not set"),
                false,
            );
        } else {
            let shown = if self.pending() {
                labels.text("Reading settings…")
            } else if busy {
                self.name.text()
            } else {
                labels.text("Unavailable")
            };
            f.label(shown, start, 237., LABEL, inner, WINDOW_CAPTION);
        }
        let draft = self.draft();
        let (message, color) = if busy {
            ("Saving…", WINDOW_HINT)
        } else if let Some(error) = self.error.as_deref() {
            (error, DANGER)
        } else if self.pending() {
            ("", WINDOW_HINT)
        } else if let Err(error) = draft {
            (error, DANGER)
        } else if self.confirmed {
            (
                "Hostname changed. Sign in again to see it everywhere.",
                WINDOW_CAPTION,
            )
        } else {
            ("Sets the saved name for this computer.", WINDOW_CAPTION)
        };
        i18n::wrapped(f, labels.text(message), start, 298., LABEL, inner, color);
        if self.error.is_some() {
            i18n::wrapped(
                f,
                labels.text("Use full Settings if administrator approval is needed."),
                start,
                346.,
                LABEL,
                inner,
                WINDOW_CAPTION,
            );
        }
        let cell = (w - SP_2) / 2.;
        i.button_enabled(
            f,
            Area(x, 395., cell, 36.),
            CANCEL,
            labels.text("Back"),
            false,
            !busy,
        );
        let enable = !busy && matches!(draft, Ok(Some(_)));
        i.button_enabled(
            f,
            Area(x + cell + SP_2, 395., cell, 36.),
            APPLY,
            labels.text("Apply"),
            enable,
            enable,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn only_accept_unescaped_single_labels_or_an_unset_saved_name() {
        assert_eq!(parse("s \"\"\n"), Ok(String::new()));
        for value in ["a", "0", "Desk--Top-4", &"x".repeat(63)] {
            assert_eq!(parse(&format!("s \"{value}\"\n")).as_deref(), Ok(value));
        }
        for value in [
            "-a",
            "a-",
            "a.b",
            "a b",
            "host 東京",
            "a\nb",
            "a\\t",
            "a\"b",
            &"a".repeat(64),
        ] {
            assert!(parse(&format!("s \"{value}\"\n")).is_err());
        }
        for output in [
            "",
            "s host",
            "i \"4\"",
            "s \"host\"\ns \"other\"\n",
            "s \"a\"\n\n",
        ] {
            assert!(parse(output).is_err());
        }
    }

    #[test]
    fn only_changed_valid_labels_can_be_submitted_after_loading() {
        let (tx, query) = mpsc::channel();
        let mut editor = Editor {
            query: Some(query),
            ..Editor::default()
        };
        let mut i = Input::default();
        editor.paste(NAME, "loading");
        assert!(!editor.poll());
        assert!(editor.activate(APPLY, &mut i).is_none());
        tx.send(Ok("review-10".into())).unwrap();
        assert!(editor.poll());
        assert_eq!(editor.name.text(), "review-10");
        assert!(editor.activate(APPLY, &mut i).is_none());
        editor.activate(CLEAR, &mut i);
        assert_eq!(i.focus, Action::Control(NAME));
        assert_eq!(editor.draft(), Err(INVALID));
        editor.paste(NAME, "review-");
        assert!(editor.activate(APPLY, &mut i).is_none());
        editor.paste(NAME, "11 ");
        assert_eq!(editor.draft(), Ok(Some("review-11")));
        editor.finished(None);
        assert!(editor.confirmed);
        assert_eq!(editor.name.text(), "review-11");
        assert!(editor.activate(APPLY, &mut i).is_none());
        editor.activate(CLEAR, &mut i);
        assert!(!editor.confirmed);
        editor.finished(Some(UNCONFIRMED.into()));
        editor.paste(NAME, "ignored");
        assert!(editor.original.is_none() && editor.name.text().is_empty());
        assert!(editor.activate(APPLY, &mut i).is_none());
    }

    #[test]
    fn repeated_editor_search_preserves_an_unfinished_name() {
        use finn_native::window::{Client, Key, NamedKey};

        let mut editor = Editor {
            original: Some("review".into()),
            ..Editor::default()
        };
        editor.paste(NAME, "review-");
        assert_eq!(editor.draft(), Err(INVALID));
        let mut settings = crate::Settings::new();
        settings.page = crate::GENERAL;
        settings.form = Some(Box::new(editor));
        let mut i = Input::default();
        for label in ["Hostname", "Static hostname", "Current hostname"] {
            i.focus = Action::Control(NAME);
            i.shortcut = true;
            settings.key(&Key::Character("f".into()), &mut i);
            i.shortcut = false;
            settings.key(&Key::Character(label.into()), &mut i);
            settings.key(&Key::Named(NamedKey::Enter), &mut i);
            assert!(!settings.menu && settings.search.text().is_empty());
            assert_eq!(i.focus, Action::None);
            assert!(settings.pending.is_none());
            let form = settings.form.as_mut().unwrap();
            assert!(!form.pending(), "{label}");
            assert_eq!(form.field(NAME).unwrap().text(), "review-");
        }
        settings.key(&Key::Named(NamedKey::Escape), &mut i);
        assert!(settings.form.is_none());
        assert_eq!(i.focus, Action::Control(OPEN));
    }

    #[test]
    fn form_return_requires_a_visible_enabled_control() {
        use finn_native::window::{Key, NamedKey};
        let mut editor = Editor {
            original: Some("review-10".into()),
            ..Editor::default()
        };
        editor.paste(NAME, "review-11");
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        for busy in [false, true] {
            let mut i = Input::default();
            editor.paint(&mut frame, &mut i, 0., 360., busy, Language::English);
            for id in [NAME, CLEAR, REFRESH, CANCEL, APPLY] {
                for (shift, shortcut) in
                    [(false, true), (true, false), (true, true), (false, false)]
                {
                    i.focus = Action::Control(id);
                    i.pressed = Action::Control(CLEAR);
                    i.shift = shift;
                    i.shortcut = shortcut;
                    let accept = !busy && !shift && !shortcut;
                    assert_eq!(
                        editor.key(&Key::Named(NamedKey::Enter), &mut i),
                        accept.then_some(id)
                    );
                    assert_eq!(
                        i.pressed,
                        if accept {
                            Action::None
                        } else {
                            Action::Control(CLEAR)
                        }
                    );
                    assert_eq!(editor.name.text(), "review-11");
                }
            }
        }
    }

    #[test]
    fn form_return_keeps_a_draft_on_modified_refresh() {
        use finn_native::window::{Key, NamedKey};
        let mut editor = Editor {
            original: Some("review-10".into()),
            ..Editor::default()
        };
        editor.paste(NAME, "review-11");
        let mut i = Input::default();
        i.focus = Action::Control(NAME);
        for (shift, shortcut) in [(true, false), (false, true), (true, true), (false, false)] {
            i.shift = shift;
            i.shortcut = shortcut;
            assert_eq!(
                editor.key(&Key::Named(NamedKey::F5), &mut i),
                (!shift && !shortcut).then_some(REFRESH)
            );
            assert_eq!(editor.name.text(), "review-11");
        }
    }

    #[test]
    fn form_space_ignores_shortcuts_and_requires_a_visible_button() {
        use finn_native::window::{Key, NamedKey};

        let mut editor = Editor {
            original: Some("review-10".into()),
            ..Editor::default()
        };
        editor.paste(NAME, "review-11");
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let space = Key::Named(NamedKey::Space);
        for busy in [false, true] {
            let mut i = Input::default();
            editor.paint(&mut frame, &mut i, 0., 360., busy, Language::English);
            for id in [REFRESH, CLEAR, CANCEL, APPLY] {
                i.focus = Action::Control(id);
                i.pressed = Action::Control(CLEAR);
                for (shift, shortcut) in [(false, true), (true, false), (true, true)] {
                    i.shift = shift;
                    i.shortcut = shortcut;
                    assert_eq!(editor.key(&space, &mut i), None);
                    assert_eq!(i.pressed, Action::Control(CLEAR));
                }
                i.shift = false;
                i.shortcut = false;
                assert_eq!(editor.key(&space, &mut i), (!busy).then_some(id));
                assert_eq!(
                    i.pressed,
                    if busy {
                        Action::Control(CLEAR)
                    } else {
                        Action::None
                    }
                );
                assert_eq!(editor.name.text(), "review-11");
            }
        }
    }

    #[test]
    fn form_space_shortcut_does_not_discard_a_name_in_progress() {
        use finn_native::window::{Client, Key, NamedKey};

        let mut settings = crate::Settings::new();
        settings.page = crate::GENERAL;
        let mut editor = Editor {
            original: Some("review-10".into()),
            ..Editor::default()
        };
        editor.paste(NAME, "review-11");
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        editor.paint(&mut frame, &mut i, 0., 360., false, Language::English);
        settings.form = Some(Box::new(editor));
        let space = Key::Named(NamedKey::Space);
        for id in [CLEAR, CANCEL] {
            i.focus = Action::Control(id);
            i.shortcut = true;
            settings.key(&space, &mut i);
            assert_eq!(i.focus, Action::Control(id));
            let form = settings.form.as_mut().unwrap();
            assert_eq!(form.field(NAME).unwrap().text(), "review-11");
            assert!(settings.pending.is_none());
        }
        i.shortcut = false;
        settings.key(&space, &mut i);
        assert!(settings.form.is_none());
        assert_eq!(i.focus, Action::Control(OPEN));
    }

    #[test]
    fn compact_editor_disables_hidden_or_busy_controls() {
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
            let mut editor = Editor::default();
            let paint = |editor: &Editor, f: &mut Frame, busy| {
                let mut i = Input::default();
                editor.paint(f, &mut i, 0., 360., busy, labels);
                i
            };
            let i = paint(&editor, &mut f, false);
            assert_eq!(i.hit(288., 78.), Action::Control(REFRESH));
            assert_eq!(i.hit(80., 413.), Action::Control(CANCEL));
            assert_eq!(i.hit(100., 236.), Action::None);
            assert_eq!(i.hit(250., 413.), Action::None);
            editor.original = Some(String::new());
            editor.paste(NAME, "review-12");
            let i = paint(&editor, &mut f, false);
            assert_eq!(i.hit(100., 236.), Action::Control(NAME));
            assert_eq!(i.hit(320., 236.), Action::Control(CLEAR));
            assert_eq!(i.hit(250., 413.), Action::Control(APPLY));
            let i = paint(&editor, &mut f, true);
            for (x, y) in [
                (288., 78.),
                (80., 413.),
                (250., 413.),
                (100., 236.),
                (320., 236.),
            ] {
                assert_eq!(i.hit(x, y), Action::None);
            }
        }
    }
}
