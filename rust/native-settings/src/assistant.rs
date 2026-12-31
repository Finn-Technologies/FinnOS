//! Match the installed Settings links without starting a model, submitting a
//! prompt or reading the user's profile when the page is visited.
use crate::i18n::{self, Language};
use finn_native::{tokens::*, window::Input, Area, Frame, ASSISTANT_BINARY};
use rustix::fs::{access, Access};
use std::{
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver},
};

const FIRST: usize = 160;
const PANELS: [(&str, &str, &str); 3] = [
    ("Profile", "profile", "user"),
    ("On-device models", "models", "cpu"),
    ("API providers", "providers", "globe"),
];
const REFRESH: usize = FIRST + PANELS.len();
pub const MORE: usize = REFRESH + 1;

pub struct Page {
    binary: PathBuf,
    available: bool,
}

impl Default for Page {
    fn default() -> Self {
        Self {
            binary: ASSISTANT_BINARY.into(),
            available: false,
        }
    }
}

impl Page {
    pub fn refresh(&mut self) {
        self.available = self.binary.is_absolute()
            && self.binary.is_file()
            && access(&self.binary, Access::EXEC_OK).is_ok();
    }

    pub fn space_button(&self, id: usize) -> bool {
        matches!(id, REFRESH | MORE) || (self.available && (FIRST..REFRESH).contains(&id))
    }

    pub fn activate(&mut self, id: usize) -> Option<Receiver<Result<(), String>>> {
        if id == REFRESH {
            self.refresh();
            return None;
        }
        let &(_, panel, _) = PANELS.get(id.checked_sub(FIRST)?)?;
        if !self.available {
            return None;
        }
        // A package may have been removed since the last paint.
        self.refresh();
        if !self.available {
            return None;
        }
        Some(self.launch(panel, None))
    }

    pub fn draft(&mut self, labels: Language, page: usize) -> Option<Receiver<Result<(), String>>> {
        let id = crate::PAGES.get(page)?.1;
        self.refresh();
        if !self.available {
            return None;
        }
        // Mirror the Qt shortcut. The only draft inputs are the app
        // title and a fixed navigation ID, even while editing a field.
        let draft = format!("{} · {id}\n", labels.text("Settings"));
        Some(self.launch("chat", Some(draft)))
    }

    fn launch(&self, panel: &'static str, draft: Option<String>) -> Receiver<Result<(), String>> {
        // The session broker only carries one argument. Pass a draft to
        // the installed app over stdin without a send or model action.
        let binary = self.binary.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut command = Command::new(binary);
            command.args(["--open", panel]);
            if draft.is_some() {
                command.arg("--draft-stdin").stdin(Stdio::piped());
            } else {
                command.stdin(Stdio::null());
            }
            match command
                .env_remove("FINN_DEEPSYSTEM_INSTRUCTION")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                Ok(mut child) => {
                    let sent = match (draft, child.stdin.take()) {
                        (Some(body), Some(mut input)) => input.write_all(body.as_bytes()),
                        (None, None) => Ok(()),
                        _ => Err(std::io::ErrorKind::BrokenPipe.into()),
                    };
                    // Some launchers report a missing interpreter or library
                    // through an immediate exit even when spawn succeeds.
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    let result = match child.try_wait() {
                        Ok(Some(status)) if !status.success() => {
                            Err(format!("Cannot open FinnIntelligence — {status}"))
                        }
                        Err(e) => Err(format!("Cannot check FinnIntelligence — {e}")),
                        _ => Ok(()),
                    };
                    let _ = tx.send(
                        result.and(sent.map_err(|e| format!("Cannot open FinnIntelligence — {e}"))),
                    );
                    // Reap the app independently of the Settings window.
                    let _ = child.wait();
                }
                Err(e) => {
                    let _ = tx.send(Err(format!("Cannot open FinnIntelligence — {e}")));
                }
            }
        });
        rx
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
        f.label(labels.text("Assistant"), x, 72., BODY, w, WINDOW_INK);
        let open = labels.text("Open");
        f.card(Area(x, 88., w, 126.), false);
        for (n, (title, _, symbol)) in PANELS.iter().enumerate() {
            let y = 109. + 42. * n as f32;
            if n != 0 {
                f.rect(
                    Area(x + SP_3, y - 21., w - 2. * SP_3, 1.),
                    0.,
                    HAIR_SOFT,
                    None,
                );
            }
            // SettingsRow reserves 14 px before the glyph and 10 after.
            // Preserve the existing label and Open target if space is tight
            // or the SDK export lacks this symbol.
            let title = labels.text(title);
            let space = w - 106.;
            let extra = 40. - SP_3;
            let inset = if f.measure(title, BODY) <= space - extra
                && f.status_icon(symbol, x + 14., y - 8., 16., DIM)
            {
                extra
            } else {
                0.
            };
            i18n::wrapped(
                f,
                title,
                x + SP_3 + inset,
                y,
                BODY,
                space - inset,
                WINDOW_INK,
            );
            let area = Area(x + w - SP_3 - 72., y - 15., 72., 30.);
            if self.available && !busy {
                i.button(f, area, FIRST + n, open, false);
            } else {
                f.label(
                    open,
                    area.0 + (72. - f.measure(open, BODY)) / 2.,
                    y,
                    BODY,
                    68.,
                    WINDOW_CAPTION,
                );
            }
        }
        f.label(labels.text("Shortcuts"), x, 231., BODY, w, WINDOW_INK);
        f.card(Area(x, 246., w, 60.), false);
        for (n, (title, hint)) in [
            ("Ask from an app", "Ctrl + Shift + Space"),
            ("Ask from Search", "Start with ?"),
        ]
        .iter()
        .enumerate()
        {
            let y = 261. + n as f32 * 30.;
            let title = labels.text(title);
            let hint = labels.text(hint);
            let key_width = f.measure(hint, LABEL).ceil();
            let space = w - key_width - 3. * SP_3;
            let size = if f.measure(title, BODY) <= space {
                BODY
            } else {
                LABEL
            };
            i18n::wrapped(f, title, x + SP_3, y, size, space, WINDOW_INK);
            f.label(
                hint,
                x + w - SP_3 - key_width,
                y,
                LABEL,
                key_width,
                WINDOW_CAPTION,
            );
        }
        let cell = (w - 12.) / 3.;
        if !self.available {
            i18n::wrapped(
                f,
                labels.text("FinnIntelligence unavailable"),
                x,
                327.,
                LABEL,
                w - cell - 6.,
                WINDOW_HINT,
            );
        }
        if !busy {
            i.button(
                f,
                Area(x + w - cell, 310., cell, 34.),
                REFRESH,
                labels.text("Refresh"),
                false,
            );
            i.button(
                f,
                Area(x, 355., w, 36.),
                MORE,
                labels.text("Open full FinnIntelligence settings"),
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Settings, INTELLIGENCE};
    use finn_native::{
        window::{Action, Client, Key, NamedKey},
        Renderer, Theme,
    };
    use std::{
        fs,
        os::unix::fs::{DirBuilderExt, PermissionsExt},
        time::{Duration, Instant},
    };

    fn fixture(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("finn-{}-{name}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        dir
    }

    #[test]
    fn symbols_stay_inside_the_label_gutter_and_leave_open_as_the_only_target() {
        let mut renderer = Renderer::new().unwrap();
        let page = Page {
            available: true,
            ..Page::default()
        };
        for (width, scale, labels) in [
            (360., 1., Language::English),
            (360., 1.25, Language::German),
            (550., 2., Language::Turkish),
        ] {
            let mut f = renderer
                .frame(
                    (width * scale) as u32,
                    (480. * scale) as u32,
                    scale,
                    Theme {
                        dark: scale > 1.,
                        high_contrast: scale == 2.,
                        ..Theme::default()
                    },
                )
                .unwrap();
            let mut input = Input::default();
            page.paint(&mut f, &mut input, 0., width, false, labels);
            for (n, (title, _, icon)) in PANELS.iter().enumerate() {
                let y = 109. + n as f32 * 42.;
                assert_eq!(input.hit(34., y), Action::None);
                assert_eq!(input.hit(55., y), Action::None);
                assert_eq!(input.hit(width - 56., y), Action::Control(FIRST + n));
                assert!(f.measure(labels.text(title), BODY) <= width - 158.);
                // Standalone SDK exports may not have all three icons.
                if !f.has_icon(icon) {
                    assert!(!f.status_icon(icon, 0., 0., 16., DIM));
                    continue;
                }
                let center = (y * scale).round() as u32;
                let left = (26. * scale).round() as u32;
                let right = left + (16. * scale) as u32;
                let pixel = |x: u32, y: u32| f.pixels.pixel(x, y).unwrap();
                let tile = pixel(right + 3, center);
                let painted = ((center - 6)..(center + 6))
                    .any(|line| (left..right).any(|x| pixel(x, line) != tile));
                assert!(painted, "{icon}");
            }
        }
    }

    #[test]
    fn disabled_and_pending_controls_have_no_targets() {
        let mut renderer = Renderer::new().unwrap();
        for (left, width) in [(0., 360.), (250., 550.)] {
            let mut frame = renderer
                .frame((left + width) as u32, 480, 1., Theme::default())
                .unwrap();
            for (available, busy) in [(true, true), (false, false), (true, false)] {
                let mut i = Input::default();
                let page = Page {
                    available,
                    ..Page::default()
                };
                page.paint(&mut frame, &mut i, left, width, busy, Language::English);
                for n in 0..3 {
                    let target = i.hit(left + width - 60., 109. + n as f32 * 42.);
                    assert_eq!(
                        target,
                        if available && !busy {
                            Action::Control(FIRST + n)
                        } else {
                            Action::None
                        }
                    );
                }
                assert_eq!(i.hit(left + 90., 259.), Action::None);
                assert_eq!(
                    i.hit(left + width - 60., 327.),
                    if busy {
                        Action::None
                    } else {
                        Action::Control(REFRESH)
                    }
                );
                assert_eq!(
                    i.hit(left + 90., 374.),
                    if busy {
                        Action::None
                    } else {
                        Action::Control(MORE)
                    }
                );
            }
        }
    }

    #[test]
    fn full_link_space_requires_a_visible_assistant_button() {
        let dir = fixture("assistant-space");
        let binary = dir.join("test assistant");
        let mut s = Settings::new();
        s.assistant.binary = binary.clone();
        s.open(INTELLIGENCE);
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        s.paint(&mut frame, &mut i, 360., 480.);
        assert!(!s.assistant.available);
        fs::write(&binary, "#!/bin/sh\nexit 1\n").unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
        let space = Key::Named(NamedKey::Space);
        i.focus = Action::Control(REFRESH);
        i.shift = true;
        s.key(&space, &mut i);
        i.shift = false;
        i.shortcut = true;
        s.key(&space, &mut i);
        i.shortcut = false;
        assert!(!s.assistant.available);
        i.pressed = Action::Control(MORE);
        s.key(&space, &mut i);
        assert!(s.assistant.available);
        assert_eq!(i.pressed, Action::None);
        i.focus = Action::Control(FIRST);
        s.key(&space, &mut i);
        assert!(s.pending.is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_deliberate_opens_dispatch_two_fixed_arguments() {
        let dir = fixture("assistant-links");
        let binary = dir.join("test assistant");
        let output = dir.join("test assistant.out");
        fs::write(
            &binary,
            r#"#!/bin/sh
test -z "$FINN_DEEPSYSTEM_INSTRUCTION" || exit 1
if read -r line; then exit 2; fi
printf '%s\n' "$#" "$@" >> "$0.out"
"#,
        )
        .unwrap();
        let mut s = Settings::new();
        let mut i = Input::default();
        s.assistant.binary = binary.clone();
        s.open(INTELLIGENCE);
        assert!(!s.assistant.available);
        s.activate(FIRST, &mut i);
        assert!(s.pending.is_none());
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
        s.key(&Key::Named(NamedKey::F5), &mut i);
        assert!(s.assistant.available);
        s.activate(REFRESH, &mut i);
        s.activate(usize::MAX, &mut i);
        assert!(s.pending.is_none());
        assert!(!output.exists());

        let mut renderer = Renderer::new().unwrap();
        let mut expected = String::new();
        for (n, panel) in ["profile", "models", "providers"].iter().enumerate() {
            let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            let mut input = Input::default();
            s.paint(&mut frame, &mut input, 360., 480.);
            let Action::Control(id) = input.hit(301., 109. + 42. * n as f32) else {
                panic!("Missing Open")
            };
            input.focus = Action::Control(id);
            if n == 1 {
                s.activate(id, &mut input);
            } else {
                s.key(&Key::Named(NamedKey::Space), &mut input);
            }
            assert!(s.pending.is_some());
            s.activate(id, &mut input);
            expected.push_str(&format!("2\n--open\n{panel}\n"));
            let deadline = Instant::now() + Duration::from_secs(8);
            while s.pending.is_some() || fs::read_to_string(&output).unwrap_or_default() != expected
            {
                s.poll();
                assert!(s.error.is_none(), "{:?}", s.error);
                assert!(
                    Instant::now() < deadline,
                    "Missing or unexpected panel request"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        fs::remove_file(&binary).unwrap();
        s.activate(FIRST, &mut i);
        assert!(!s.assistant.available);
        assert!(s.pending.is_none());
        assert_eq!(fs::read_to_string(output).unwrap(), expected);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn shortcut_passes_only_the_title_and_page_over_stdin() {
        let dir = fixture("assistant-draft");
        let mut s = Settings::new();
        let binary = dir.join("test assistant");
        let output = dir.join("test assistant.out");
        let received = dir.join("test assistant.received");
        s.assistant.binary = binary.clone();
        s.labels = Language::German;
        assert!(s.open_assistant());
        assert!(s.pending.is_none() && s.draft.is_none());
        assert_eq!(
            s.labels.failure(s.error.as_deref().unwrap()),
            "FinnIntelligence nicht verfügbar"
        );
        fs::write(
            &binary,
            r#"#!/bin/sh
test -z "$FINN_DEEPSYSTEM_INSTRUCTION" || exit 1
printf '%s\n' "$#" "$@" >> "$0.out"
cat >> "$0.out" || exit 1
: > "$0.received"
"#,
        )
        .unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();

        let mut expected = String::new();
        for (labels, page, title) in [
            (Language::English, crate::ABOUT, "Settings · about"),
            (Language::German, crate::DISPLAY, "Einstellungen · displays"),
            (Language::Turkish, INTELLIGENCE, "Ayarlar · deepsystem"),
        ] {
            s.labels = labels;
            s.page = page;
            s.search.load("private search");
            s.search.select_all();
            assert!(s.open_assistant());
            assert!(s.open_assistant());
            assert!(s.pending.is_none() && s.draft.is_some());
            assert!(s.error.is_none());
            let deadline = Instant::now() + Duration::from_secs(8);
            // The launch reply confirms that Settings wrote the pipe.
            // Wait separately for the helper to finish recording stdin.
            while s.draft.is_some() || !received.exists() {
                s.poll();
                assert!(s.error.is_none(), "{:?}", s.error);
                assert!(Instant::now() < deadline, "Missing draft receipt");
                std::thread::sleep(Duration::from_millis(10));
            }
            fs::remove_file(&received).unwrap();
            assert_eq!(s.page, page);
            assert_eq!(s.search.text(), "private search");
            assert_eq!(
                s.search.edit_state(),
                finn_native::window::EditState::Selected
            );
            expected.push_str(&format!("3\n--open\nchat\n--draft-stdin\n{title}\n"));
            assert_eq!(fs::read_to_string(&output).unwrap(), expected);
        }
        assert!(s.assistant.draft(s.labels, usize::MAX).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn shortcut_does_not_replace_a_pending_request() {
        let mut s = Settings::new();
        s.assistant.binary = PathBuf::new();
        s.assistant.available = true;
        let (tx, rx) = mpsc::channel();
        s.pending = Some(rx);
        s.operation = crate::Operation::OpenSettings;
        assert!(s.open_assistant());
        assert!(s.operation == crate::Operation::OpenSettings);
        assert!(s.assistant.available);
        assert!(s.draft.is_none());
        tx.send(Err("previous request".into())).unwrap();
        assert!(s.poll());
        assert_eq!(s.error.as_deref(), Some("previous request"));
    }

    #[test]
    fn a_late_draft_failure_does_not_hide_another_request() {
        let mut s = Settings::new();
        s.assistant.binary = PathBuf::new();
        let (draft, rx) = mpsc::channel();
        s.draft = Some(rx);
        let (request, rx) = mpsc::channel();
        s.pending = Some(rx);
        s.operation = crate::Operation::OpenSettings;
        draft.send(Err("late failure".into())).unwrap();
        s.poll();
        assert!(s.draft.is_none() && s.pending.is_some());
        assert!(s.error.is_none());
        request.send(Err("new request".into())).unwrap();
        assert!(s.poll());
        assert_eq!(s.error.as_deref(), Some("new request"));
    }

    #[test]
    fn bad_interpreter_and_early_exit_report_launch_errors() {
        let dir = fixture("assistant-error");
        let mut page = Page {
            binary: dir.clone(),
            available: false,
        };
        page.refresh();
        assert!(!page.available);
        page.binary = dir.join("broken");
        for contents in ["#!/missing/finn/interpreter\n", "#!/bin/sh\nexit 17\n"] {
            fs::write(&page.binary, contents).unwrap();
            fs::set_permissions(&page.binary, fs::Permissions::from_mode(0o700)).unwrap();
            page.refresh();
            let err = page
                .activate(FIRST)
                .unwrap()
                .recv_timeout(Duration::from_secs(8))
                .unwrap()
                .unwrap_err();
            assert!(err.contains("Cannot open FinnIntelligence"));
            let err = page
                .draft(Language::English, INTELLIGENCE)
                .unwrap()
                .recv_timeout(Duration::from_secs(8))
                .unwrap()
                .unwrap_err();
            assert!(err.contains("Cannot open FinnIntelligence"));
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
