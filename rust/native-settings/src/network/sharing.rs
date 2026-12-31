//! Handshake preferences reported by the local Share client.
//! A saved setting alone cannot tell us whether the service is running.
mod change;
mod handoff;
use crate::{
    form::{Form, CANCEL, REFRESH},
    i18n::Language,
    search::Search,
};
use finn_native::{
    tokens::*,
    window::{Action, Input},
    Area, Frame,
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub const OPEN: usize = 450;
const INVALID: &str = "Invalid device response";
const UNAVAILABLE: &str = "Handshake settings are unavailable.";

#[derive(Clone, Debug, PartialEq)]
struct Preferences {
    name: String,
    folder: String,
    enabled: bool,
    lock: bool,
    receive: change::Receive,
    quick_share: bool,
    airdrop: bool,
    local_send: bool,
}

fn setting(value: &str) -> Option<bool> {
    match value {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

fn value<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    let text = line.strip_prefix(label)?.trim_start_matches(' ');
    if text.trim().is_empty()
        || text.len() > 4096
        || text.chars().any(|c| {
            c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
    {
        return None;
    }
    Some(text)
}

fn parse(output: &str) -> Option<Preferences> {
    // Only read the public summary printed by "finnshare settings".
    // Require the expected line order. Never reinterpret device names
    // or paths as options, or guess values when the format changes.
    let mut lines = output.lines();
    value(lines.next()?, "finnshare ")?;
    let flags = value(lines.next()?, "enabled:")?;
    let (state, lock) = flags.split_once(", visible at lock screen=")?;
    let enabled = setting(state)?;
    let lock = setting(lock)?;
    let name = value(lines.next()?, "alias:")?;
    let folder = value(lines.next()?, "download dir:")?;
    lines.next()?.strip_prefix("prefer:")?;
    let protocols = value(lines.next()?, "protocols:")?;
    let mut fields = protocols.split_ascii_whitespace();
    let local_send = setting(fields.next()?.strip_prefix("localsend=")?)?;
    let quick_share = setting(fields.next()?.strip_prefix("quickshare=")?)?;
    let airdrop = setting(fields.next()?.strip_prefix("airdrop=")?)?;
    let receive = change::Receive::read(lines.clone())?;
    if fields.next().is_some()
        || lines.any(|line| {
            ["enabled:", "alias:", "download dir:", "protocols:"]
                .iter()
                .any(|key| line.starts_with(key))
        })
    {
        return None;
    }
    Some(Preferences {
        name: name.into(),
        folder: folder.into(),
        enabled,
        lock,
        receive,
        quick_share,
        airdrop,
        local_send,
    })
}

type Reading = Result<Preferences, &'static str>;

type Reply = (Reading, Option<std::path::PathBuf>);

pub struct Sharing {
    query: Option<Receiver<Reply>>,
    reading: Option<Reading>,
    app: handoff::App,
    draft: Option<change::Change>,
}

impl Sharing {
    pub fn open() -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = change::read();
            let app = std::env::var_os("PATH")
                .as_deref()
                .and_then(handoff::installed);
            let _ = tx.send((result, app));
        });
        Self {
            query: Some(rx),
            reading: None,
            app: handoff::App::default(),
            draft: None,
        }
    }
}

impl Form for Sharing {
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
        self.reading = Some(match rx.try_recv() {
            Ok((value, app)) => {
                self.app.binary = app;
                value
            }
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(UNAVAILABLE),
        });
        self.query = None;
        true
    }

    fn field(&mut self, _: usize) -> Option<&mut Search> {
        None
    }
    fn edited(&mut self) {}
    fn finished(&mut self, error: Option<String>) {
        let Some(field) = self.draft.take() else {
            self.app.failed = error.is_some();
            return;
        };
        if let Some(message) = error {
            self.reading = Some(Err(if message == change::STALE {
                change::STALE
            } else {
                change::UNCERTAIN
            }));
        } else if let Some(Ok(p)) = self.reading.as_mut() {
            // The helper confirmed this exact new snapshot twice.
            field.toggle(p);
        }
    }

    fn activate(&mut self, id: usize, i: &mut Input) -> Option<Receiver<Result<(), String>>> {
        if id == REFRESH && !self.pending() {
            i.pressed = Action::None;
            *self = Self::open();
        } else if !self.pending() && matches!(self.reading, Some(Ok(_))) {
            i.pressed = Action::None;
            if let Some(field) = self.draft {
                if id == change::DISCARD {
                    self.draft = None;
                    i.focus = Action::Control(field as usize);
                } else if id == change::APPLY {
                    let before = self.reading.as_ref()?.as_ref().ok()?;
                    i.focus = Action::Control(field as usize);
                    return Some(field.save(before.clone()));
                }
                return None;
            }
            if let Some(field) = change::Change::for_button(id, self.app.actions) {
                self.draft = Some(field);
                self.app.failed = false;
                i.focus = Action::Control(change::DISCARD);
                return None;
            }
            return self.app.activate(id);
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
        f.label("Handshake", x, 78., SECTION, w - 116., WINDOW_INK);
        i.button_enabled(
            f,
            Area(x + w - 110., 61., 110., 34.),
            REFRESH,
            labels.text("Refresh"),
            false,
            !busy && !self.pending(),
        );
        i.button_enabled(
            f,
            Area(x, 408., w, 36.),
            CANCEL,
            labels.text("Back"),
            false,
            !busy,
        );
        let p = match &self.reading {
            Some(Ok(p)) => p,
            _ => {
                let message = self
                    .reading
                    .as_ref()
                    .and_then(|v| v.as_ref().err())
                    .copied()
                    .unwrap_or("Reading settings…");
                f.card(Area(x, 106., w, 74.), false);
                let (first, second) = crate::i18n::lines(f, labels.text(message), BODY, inner);
                f.label(
                    first,
                    start,
                    if second.is_some() { 132. } else { 143. },
                    BODY,
                    inner,
                    WINDOW_INK,
                );
                if let Some(last) = second {
                    f.label(last, start, 154., BODY, inner, WINDOW_INK);
                }
                return;
            }
        };

        if let Some(change) = self.draft {
            change.review(f, i, p, labels, Area(x, 106., w, 290.), busy);
            return;
        }
        f.card(Area(x, 106., w, 74.), false);
        let installed = self.app.binary.is_some();
        let active = installed && !busy;
        f.label(&p.name, start, 129., SECTION, inner - 140., WINDOW_INK);
        i.button_enabled(
            f,
            Area(start + inner - 132., 111., 132., 34.),
            handoff::SHARE,
            labels.text("Share files"),
            active,
            active,
        );
        i.switch(
            f,
            Area(x, 146., w, 34.),
            change::Change::Nearby as usize,
            labels.text(change::NAME),
            p.enabled,
            !busy,
        );

        f.card(Area(x, 190., w, 55.), false);
        f.label(
            labels.text("Download folder"),
            start,
            205.,
            LABEL,
            inner,
            WINDOW_CAPTION,
        );
        f.label(&p.folder, start, 228., BODY, inner, WINDOW_INK);
        let title = if self.app.failed {
            handoff::FAILED
        } else if !installed {
            handoff::MISSING
        } else if self.app.actions {
            "Actions"
        } else {
            "Sharing methods"
        };
        f.label(labels.text(title), x, 264., LABEL, w - 120., WINDOW_CAPTION);
        i.button_enabled(
            f,
            Area(x + w - 112., 248., 112., 30.),
            handoff::SWITCH,
            labels.text(if self.app.actions {
                "Methods"
            } else {
                "Actions"
            }),
            false,
            active,
        );
        if self.app.actions {
            for (n, (label, _)) in handoff::ACTIONS.iter().enumerate() {
                i.button_enabled(
                    f,
                    Area(x, 282. + 40. * n as f32, w, 34.),
                    handoff::FIRST + n,
                    labels.text(label),
                    false,
                    active,
                );
            }
            return;
        }
        f.card(Area(x, 282., w, 114.), false);
        for (n, field) in change::METHODS.into_iter().enumerate() {
            i.switch(
                f,
                Area(x, 282. + 38. * n as f32, w, 38.),
                field as usize,
                field.label(),
                field.current(p),
                !busy,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    pub(super) const SAMPLE: &str="finnshare 0.1.0\nenabled:      on, visible at lock screen=off\nalias:        İzmir: Lab\ndownload dir: /home/user/My Downloads\nprefer:       quickshare > localsend\nprotocols:    localsend=on quickshare=off airdrop=on\naccept:       ask\n";

    #[test]
    fn share_preference_confirmation_is_localized() {
        let mut renderer = Renderer::new().unwrap();
        let f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        for lang in [Language::German, Language::Turkish] {
            for text in [
                "Review sharing change",
                "Your receive rules will still apply.",
                "Visibility on the lock screen is enabled.",
                "Nearby sharing is off.",
                "Sharing settings changed. Refresh to check.",
                "Ask before receiving files.",
                "Paired devices can send without asking.",
                "All files can be accepted automatically.",
                "Check receive rules in Handshake.",
                "Sharing change unconfirmed. Refresh to check.",
            ] {
                let caption = lang.text(text);
                assert_ne!(caption, text);
                assert!(
                    crate::i18n::try_lines(&f, caption, BODY, 312.).is_some(),
                    "{caption}"
                );
            }
        }
    }

    #[test]
    fn share_handoff_controls_use_the_selected_language() {
        let mut renderer = Renderer::new().unwrap();
        let f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        for lang in [Language::German, Language::Turkish] {
            for (text, width) in [
                ("Share files", 124.),
                ("Actions", 104.),
                ("Methods", 104.),
                ("Open AirPlay", 328.),
                ("Show pairing code", 328.),
                ("Enter pairing code", 328.),
                ("Share app unavailable", 216.),
                ("Could not open Handshake", 216.),
            ] {
                let caption = lang.text(text);
                assert_ne!(caption, text);
                assert!(f.measure(caption, LABEL) <= width, "{caption}");
            }
        }
    }

    #[test]
    fn nearby_sharing_reads_the_saved_protocols_and_preserves_path_text() {
        let s = parse(SAMPLE).unwrap();
        assert!(s.enabled && s.local_send && !s.quick_share && s.airdrop);
        assert_eq!(s.name, "İzmir: Lab");
        assert_eq!(s.folder, "/home/user/My Downloads");
        let disabled = SAMPLE
            .replace("on, visible", "off, visible")
            .replace("quickshare > localsend", "");
        let v = parse(&disabled).unwrap();
        assert!(!v.enabled && v.airdrop);
        assert!(parse(&SAMPLE.replace("İzmir: Lab", "A=on : enabled: off")).is_some());
    }

    #[test]
    fn nearby_sharing_leaves_unknown_or_ambiguous_replies_unavailable() {
        assert!(parse("").is_none());
        for (before, after) in [
            ("finnshare", "other"),
            ("lock screen=off", "lock screen=maybe"),
            ("enabled:      on", "enabled:      1"),
            ("İzmir: Lab", ""),
            ("İzmir: Lab", "Lab\nalias: Example"),
            ("My Downloads", "Test\u{202e}Folder"),
            ("My Downloads", "Test\0Folder"),
            ("localsend=on", "local=on"),
            ("quickshare=off", "airdrop=off"),
            ("airdrop=on", "airdrop=on quickshare=on"),
            ("airdrop=on", "airdrop=1"),
            ("accept:", "enabled:"),
        ] {
            assert!(parse(&SAMPLE.replace(before, after)).is_none(), "{before}");
        }
        assert!(parse(&SAMPLE.replace("İzmir: Lab", &"a".repeat(4097))).is_none());
    }

    #[test]
    fn share_handoff_buttons_follow_the_visible_view_and_availability() {
        let mut renderer = Renderer::new().unwrap();
        for (width, left, labels) in [
            (360, 0., Language::German),
            (620, 194., Language::Turkish),
            (800, 250., Language::English),
        ] {
            let mut panel = Sharing {
                query: None,
                reading: Some(Ok(parse(SAMPLE).unwrap())),
                app: handoff::App::default(),
                draft: None,
            };
            let end = width as f32;
            for (installed, busy, actions) in [
                (false, false, false),
                (true, false, false),
                (true, false, true),
                (true, true, true),
            ] {
                panel.app.binary = installed.then(|| "unused".into());
                panel.app.actions = actions;
                let mut f = renderer.frame(width, 480, 1., Theme::default()).unwrap();
                let mut i = Input::default();
                panel.paint(&mut f, &mut i, left, end - left, busy, labels);
                let expected = |id: usize| {
                    if installed && !busy {
                        Action::Control(id)
                    } else {
                        Action::None
                    }
                };
                assert_eq!(i.hit(end - 80., 128.), expected(handoff::SHARE));
                assert_eq!(i.hit(end - 80., 263.), expected(handoff::SWITCH));
                for n in 0..3 {
                    assert_eq!(
                        i.hit(end - 80., 299. + 40. * n as f32),
                        if actions {
                            expected(handoff::FIRST + n)
                        } else if !busy {
                            Action::Control(change::METHODS[n] as usize)
                        } else {
                            Action::None
                        }
                    );
                }
            }
        }
    }

    #[test]
    fn share_handoff_needs_a_reading_and_clears_the_held_press() {
        let mut panel = Sharing {
            query: None,
            reading: Some(Err(INVALID)),
            draft: None,
            app: handoff::App {
                binary: Some("unused".into()),
                ..Default::default()
            },
        };
        let mut i = Input::default();
        assert!(panel.activate(handoff::SWITCH, &mut i).is_none());
        assert!(!panel.app.actions);
        i.pressed = Action::Control(handoff::SHARE);
        panel.reading = Some(Ok(parse(SAMPLE).unwrap()));
        panel.activate(handoff::SWITCH, &mut i);
        assert!(panel.app.actions);
        assert_eq!(i.pressed, Action::None);
        panel.finished(Some("private failure".into()));
        assert!(panel.app.failed);
        panel.activate(handoff::SWITCH, &mut i);
        assert!(!panel.app.actions && !panel.app.failed);
    }

    #[test]
    fn share_handoff_restores_focus_unless_the_user_moved_away() {
        use finn_native::window::Client;
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer.frame(800, 500, 1., Theme::default()).unwrap();
        for moved in [false, true] {
            let mut settings = crate::Settings::new();
            settings.page = crate::NETWORK;
            settings.form = Some(Box::new(Sharing {
                query: None,
                reading: Some(Ok(parse(SAMPLE).unwrap())),
                draft: None,
                app: handoff::App {
                    binary: Some("/dev/null/finn-share-ui".into()),
                    ..Default::default()
                },
            }));
            let mut i = Input::default();
            i.focus = Action::Control(handoff::SHARE);
            settings.activate(handoff::SHARE, &mut i);
            assert_eq!(i.focus, Action::None);
            assert_eq!(settings.deferred_focus, Some(handoff::SHARE));
            if moved {
                i.focus = Action::Control(crate::SEARCH);
            }
            settings.paint(&mut f, &mut i, 800., 500.);
            let receiver = settings.pending.take().unwrap();
            assert!(receiver
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
                .is_err());
            settings.paint(&mut f, &mut i, 800., 500.);
            assert_eq!(
                i.focus,
                Action::Control(if moved { crate::SEARCH } else { handoff::SHARE })
            );
            assert!(settings.deferred_focus.is_none());
        }
    }

    #[test]
    fn share_preference_discards_a_confirmation_without_contacting_the_helper() {
        let mut panel = Sharing {
            query: None,
            reading: Some(Ok(parse(SAMPLE).unwrap())),
            app: handoff::App::default(),
            draft: None,
        };
        let mut i = Input::default();
        assert!(panel.activate(change::APPLY, &mut i).is_none());
        for field in [
            change::Change::Nearby,
            change::Change::QuickShare,
            change::Change::AirDrop,
            change::Change::LocalSend,
        ] {
            i.pressed = Action::Control(handoff::SHARE);
            assert!(panel.activate(field as usize, &mut i).is_none());
            assert_eq!(panel.draft, Some(field));
            assert_eq!(i.pressed, Action::None);
            assert_eq!(i.focus, Action::Control(change::DISCARD));
            assert!(panel.activate(handoff::SHARE, &mut i).is_none());
            assert!(panel.activate(change::DISCARD, &mut i).is_none());
            assert_eq!(i.focus, Action::Control(field as usize));
            assert_eq!(panel.draft, None);
            assert_eq!(panel.reading, Some(Ok(parse(SAMPLE).unwrap())));
        }
        panel.app.actions = true;
        panel.activate(change::Change::QuickShare as usize, &mut i);
        assert!(panel.draft.is_none());
    }

    #[test]
    fn share_preference_only_displays_confirmed_changes() {
        let mut panel = Sharing {
            query: None,
            reading: Some(Ok(parse(SAMPLE).unwrap())),
            app: handoff::App::default(),
            draft: Some(change::Change::QuickShare),
        };
        panel.finished(None);
        let mut expected = parse(SAMPLE).unwrap();
        expected.quick_share = true;
        assert_eq!(panel.reading, Some(Ok(expected)));
        assert!(panel.draft.is_none());
        panel.draft = Some(change::Change::Nearby);
        panel.finished(Some("private response".into()));
        assert_eq!(panel.reading, Some(Err(change::UNCERTAIN)));
        assert!(panel.draft.is_none());
        assert!(panel
            .activate(change::Change::Nearby as usize, &mut Input::default())
            .is_none());
        assert!(panel.draft.is_none());
    }

    #[test]
    fn nearby_sharing_refresh_waits_for_one_reply_and_shows_disconnection() {
        let (tx, rx) = mpsc::channel();
        let mut panel = Sharing {
            query: Some(rx),
            reading: None,
            draft: None,
            app: handoff::App::default(),
        };
        let mut input = Input::default();
        assert!(!panel.poll());
        assert!(panel.activate(REFRESH, &mut input).is_none());
        tx.send((Ok(parse(SAMPLE).unwrap()), None)).unwrap();
        assert!(panel.poll() && !panel.poll());
        assert!(!panel.pending() && matches!(&panel.reading, Some(Ok(_))));
        assert!(panel.field(CANCEL).is_none());
        let (tx, rx) = mpsc::channel();
        panel.query = Some(rx);
        drop(tx);
        assert!(panel.poll());
        assert_eq!(panel.reading, Some(Err(UNAVAILABLE)));
        assert!(!panel.pending());
    }

    #[test]
    fn nearby_sharing_only_offers_refresh_and_back_while_values_are_missing() {
        let mut renderer = Renderer::new().unwrap();
        for (width, left, labels) in [
            (360, 0., Language::German),
            (620, 194., Language::Turkish),
            (800, 250., Language::English),
        ] {
            for loading in [true, false] {
                let (_tx, rx) = mpsc::channel();
                let mut f = renderer.frame(width, 480, 1., Theme::default()).unwrap();
                let panel = Sharing {
                    query: loading.then_some(rx),
                    reading: (!loading).then(|| Ok(parse(SAMPLE).unwrap())),
                    draft: None,
                    app: handoff::App::default(),
                };
                let mut i = Input::default();
                let end = width as f32;
                panel.paint(&mut f, &mut i, left, end - left, false, labels);
                assert_eq!(
                    i.hit(end - 70., 78.),
                    if loading {
                        Action::None
                    } else {
                        Action::Control(REFRESH)
                    }
                );
                assert_eq!(i.hit(end - 70., 426.), Action::Control(CANCEL));
                for y in [127., 228.] {
                    assert_eq!(i.hit(end - 40., y), Action::None);
                }
                for (n, y) in [163., 301., 339., 377.].into_iter().enumerate() {
                    assert_eq!(
                        i.hit(end - 40., y),
                        if loading {
                            Action::None
                        } else {
                            Action::Control(change::Change::Nearby as usize + n)
                        }
                    );
                }
            }
        }
    }
}
