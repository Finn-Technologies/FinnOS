//! Handshake preferences reported by the local Share client.
//! A saved setting alone cannot tell us whether the service is running.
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

#[derive(Debug, PartialEq)]
struct Preferences {
    name: String,
    folder: String,
    enabled: bool,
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
    setting(lock)?;
    let name = value(lines.next()?, "alias:")?;
    let folder = value(lines.next()?, "download dir:")?;
    lines.next()?.strip_prefix("prefer:")?;
    let protocols = value(lines.next()?, "protocols:")?;
    let mut fields = protocols.split_ascii_whitespace();
    let local_send = setting(fields.next()?.strip_prefix("localsend=")?)?;
    let quick_share = setting(fields.next()?.strip_prefix("quickshare=")?)?;
    let airdrop = setting(fields.next()?.strip_prefix("airdrop=")?)?;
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
        quick_share,
        airdrop,
        local_send,
    })
}

type Reading = Result<Preferences, &'static str>;

pub struct Sharing {
    query: Option<Receiver<Reading>>,
    reading: Option<Reading>,
}

impl Sharing {
    pub fn open() -> Self {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = crate::probe::run("finnshare", &["settings"], UNAVAILABLE)
                .and_then(|s| parse(&s).ok_or(INVALID));
            let _ = tx.send(result);
        });
        Self {
            query: Some(rx),
            reading: None,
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
            Ok(value) => value,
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
    fn finished(&mut self, _: Option<String>) {}

    fn activate(&mut self, id: usize, i: &mut Input) -> Option<Receiver<Result<(), String>>> {
        if id == REFRESH && !self.pending() {
            i.pressed = Action::None;
            *self = Self::open();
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
                f.label(labels.text(message), start, 143., BODY, inner, WINDOW_INK);
                return;
            }
        };

        f.card(Area(x, 106., w, 74.), false);
        f.label(&p.name, start, 129., SECTION, inner, WINDOW_INK);
        f.label(
            labels.text("Nearby sharing"),
            start,
            157.,
            BODY,
            inner - 60.,
            WINDOW_CAPTION,
        );
        let state = |f: &mut Frame, on: bool, y: f32| {
            let text = labels.text(if on { "On" } else { "Off" });
            let width = f.measure(text, BODY).ceil();
            f.label(text, start + inner - width, y, BODY, width, WINDOW_INK);
        };
        state(f, p.enabled, 157.);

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
        f.label(
            labels.text("Sharing methods"),
            x,
            266.,
            LABEL,
            w,
            WINDOW_CAPTION,
        );
        f.card(Area(x, 282., w, 114.), false);
        for (n, (label, on)) in [
            ("Quick Share", p.quick_share),
            ("AirDrop", p.airdrop),
            ("LocalSend", p.local_send),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 301. + 38. * n as f32;
            f.label(label, start, y, BODY, inner - 60., WINDOW_INK);
            state(f, on, y);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    const SAMPLE: &str="finnshare 0.1.0\nenabled:      on, visible at lock screen=off\nalias:        İzmir: Lab\ndownload dir: /home/user/My Downloads\nprefer:       quickshare > localsend\nprotocols:    localsend=on quickshare=off airdrop=on\naccept:       ask\n";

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
    fn nearby_sharing_refresh_waits_for_one_reply_and_shows_disconnection() {
        let (tx, rx) = mpsc::channel();
        let mut panel = Sharing {
            query: Some(rx),
            reading: None,
        };
        let mut input = Input::default();
        assert!(!panel.poll());
        assert!(panel.activate(REFRESH, &mut input).is_none());
        tx.send(Ok(parse(SAMPLE).unwrap())).unwrap();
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
    fn nearby_sharing_only_offers_refresh_and_back_on_a_read_only_panel() {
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
                for y in [127., 157., 228., 301., 339., 377.] {
                    assert_eq!(i.hit(end - 40., y), Action::None);
                }
            }
        }
    }
}
