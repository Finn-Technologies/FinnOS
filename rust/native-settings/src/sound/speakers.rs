//! Match the installed Settings warning on J713. This is a read of the
//! supervisor state, never a playback test or a change to the audio graph.
use crate::{
    i18n::{self, Language},
    probe,
};
use finn_native::{tokens::*, Area, Frame};
use std::{
    fs,
    process::Command,
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

const CHECK_INTERVAL: Duration = Duration::from_secs(10);
const TITLE: &str = "Internal speakers unavailable";
const ADVICE: &str = "Speaker protection could not be verified. Try headphones or USB audio.";
const QUERY: &[&str] = &[
    "--system",
    "--no-pager",
    "--auto-start=no",
    "--allow-interactive-authorization=no",
    "--timeout=2s",
    "get-property",
    "org.freedesktop.systemd1",
    "/org/freedesktop/systemd1/unit/speakerguardd_2eservice",
    "org.freedesktop.systemd1.Unit",
    "ActiveState",
];

fn required(bytes: &[u8]) -> bool {
    bytes.split(|&b| b == 0).any(|s| s == b"apple,j713")
}

fn active(output: &[u8]) -> bool {
    output.strip_suffix(b"\n").unwrap_or(output) == br#"s "active""#
}

fn read_state() -> bool {
    probe::bytes(Command::new("busctl").args(QUERY), Duration::from_secs(3))
        .is_ok_and(|output| active(&output))
}

#[derive(Default)]
pub(super) struct Guard {
    // Only probe hardware when visiting Sound. The device tree is
    // constant during a boot, unlike the supervisor's active state.
    required: Option<bool>,
    service_active: bool,
    pending: Option<Receiver<Observation>>,
    next: Option<Instant>,
}

enum Observation {
    Board(bool),
    Service(bool),
}

impl Guard {
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn warning(&self) -> bool {
        self.required == Some(true) && !self.service_active
    }

    pub fn enter(&mut self) {
        // A late reply from the previous visit must not clear a warning
        // on re-entry. Queue a fresh reading without stacking helpers.
        self.service_active = false;
        if self.required != Some(false) {
            self.next = Some(Instant::now());
        }
    }

    pub fn refresh(&mut self) {
        if self.pending() || self.required == Some(false) {
            return;
        }
        let detect = self.required.is_none();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.next = None;
        std::thread::spawn(move || {
            if detect {
                let board = fs::read(finn_system::hardware::DEVICE_TREE_COMPATIBLE)
                    .is_ok_and(|bytes| required(&bytes));
                if tx.send(Observation::Board(board)).is_err() || !board {
                    return;
                }
            }
            let _ = tx.send(Observation::Service(read_state()));
        });
    }

    pub fn poll(&mut self, visible: bool, now: Instant) -> bool {
        let previous = self.warning();
        while let Some(rx) = &self.pending {
            match rx.try_recv() {
                Ok(Observation::Board(true)) => self.required = Some(true),
                Ok(Observation::Board(false)) => {
                    self.required = Some(false);
                    self.pending = None;
                    self.next = None;
                }
                Ok(Observation::Service(value)) => {
                    self.service_active = value && visible && self.next.is_none();
                    self.pending = None;
                    self.next.get_or_insert(now + CHECK_INTERVAL);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.service_active = false;
                    self.pending = None;
                    self.next.get_or_insert(now + CHECK_INTERVAL);
                }
            }
        }
        if visible && self.next.is_some_and(|at| now >= at) {
            self.refresh();
        }
        visible && previous != self.warning()
    }

    pub fn paint(&self, f: &mut Frame, x: f32, w: f32, labels: Language, reserve_status: bool) {
        if !self.warning() {
            return;
        }
        let title = labels.text(TITLE);
        let advice = labels.text(ADVICE);
        if reserve_status {
            // Leave room below the advisory for both an audio error
            // and feedback from the full Settings handoff.
            f.label(title, x, 402., LABEL, w, INK);
            i18n::wrapped(f, advice, x, 422., LABEL, w, DIM);
            return;
        }
        // Match SettingsRow's 14 px inset, 20 px title and 16 px lines.
        let available = w - 42.;
        let (first, second) = advice_lines(f, advice, available);
        let top = 391. + SP_2;
        let h = if second.is_some() { 68. } else { 52. };
        f.rect(Area(x, top, w, h), R_MD, TILE, Some(HAIR));
        // The SDK positions capitals, while the Qt row centers the line
        // box. Use the Fixel cap centers measured at these two sizes.
        let caption = top + 35.75;
        f.label(title, x + 14., top + 15., BODY, available, INK);
        f.label(first, x + 14., caption, LABEL, available, DIM);
        if let Some(last) = second {
            f.label(last, x + 14., caption + 16., LABEL, available, DIM);
        }
    }
}

fn advice_lines<'a>(f: &Frame, text: &'a str, w: f32) -> (&'a str, Option<&'a str>) {
    if f.measure(text, LABEL) <= w {
        return (text, None);
    }
    // Keep as many words on the first line as possible, like Text.Wrap.
    for (n, _) in text.rmatch_indices(' ') {
        if f.measure(&text[..n], LABEL) <= w {
            return (&text[..n], Some(&text[n + 1..]));
        }
    }
    (text, None)
}

#[cfg(test)]
mod tests {
    use super::super::{Sink, Sound, BACK, MORE, SELECT};
    use super::*;
    use finn_native::{
        window::{Action, Input},
        Renderer, Theme,
    };

    #[test]
    fn match_the_whole_board_identifier_and_only_an_active_service() {
        assert!(required(b"apple,t8132\0apple,j713\0"));
        assert!(required(b"apple,j713"));
        for other in [
            "",
            "apple,j700\0",
            "apple,j7130\0",
            "xapple,j713",
            "apple,t8132",
            "apple,j713\n",
        ] {
            assert!(!required(other.as_bytes()));
        }
        assert!(active(b"s \"active\"\n"));
        assert!(active(b"s \"active\""));
        for other in [
            "",
            "s \"inactive\"",
            "s \"activating\"",
            "s \"failed\"",
            "active",
            "s \"active\"\ns \"active\"",
            "s \"active\" ",
        ] {
            assert!(!active(other.as_bytes()));
        }
    }

    #[test]
    fn only_known_boards_follow_the_supervisor_and_hidden_pages_stay_idle() {
        let now = Instant::now();
        let mut guard = Guard::default();
        guard.enter();
        let (tx, rx) = mpsc::channel();
        guard.pending = Some(rx);
        tx.send(Observation::Board(false)).unwrap();
        assert!(!guard.poll(true, now));
        guard.enter();
        guard.refresh();
        assert!(!guard.poll(true, now + CHECK_INTERVAL));
        assert!(!guard.pending() && !guard.warning() && guard.next.is_none());

        let (tx, rx) = mpsc::channel();
        let mut guard = Guard {
            pending: Some(rx),
            ..Guard::default()
        };
        tx.send(Observation::Board(true)).unwrap();
        assert!(guard.poll(true, now));
        assert!(guard.pending() && guard.warning());
        assert!(!guard.poll(true, now));
        tx.send(Observation::Service(true)).unwrap();
        assert!(guard.poll(true, now));
        assert!(!guard.warning() && !guard.pending());
        assert_eq!(guard.next, Some(now + CHECK_INTERVAL));
        assert!(!guard.poll(true, now + CHECK_INTERVAL - Duration::from_millis(1)));
        assert!(!guard.poll(false, now + CHECK_INTERVAL));
        assert!(!guard.pending());
        guard.enter();
        assert!(guard.warning());
    }

    #[test]
    fn a_late_answer_or_lost_worker_cannot_remove_a_warning() {
        let now = Instant::now();
        let (tx, rx) = mpsc::channel();
        let mut guard = Guard {
            required: Some(true),
            pending: Some(rx),
            ..Guard::default()
        };
        guard.enter();
        let fresh = guard.next.unwrap();
        tx.send(Observation::Service(true)).unwrap();
        assert!(!guard.poll(false, now));
        assert!(guard.warning() && !guard.pending());
        assert_eq!(guard.next, Some(fresh));
        let (tx, rx) = mpsc::channel();
        let mut guard = Guard {
            required: Some(true),
            service_active: true,
            pending: Some(rx),
            next: None,
        };
        drop(tx);
        assert!(guard.poll(true, now));
        assert!(guard.warning() && !guard.pending());
        let (tx, rx) = mpsc::channel();
        guard.pending = Some(rx);
        guard.next = None;
        tx.send(Observation::Service(false)).unwrap();
        assert!(!guard.poll(true, now));
        assert!(guard.warning());
    }

    #[test]
    fn warning_fits_below_outputs_and_has_no_hit_target() {
        let mut renderer = Renderer::new().unwrap();
        let mut sound = Sound {
            output_visible: true,
            speakers: Guard {
                required: Some(true),
                ..Guard::default()
            },
            output: Some(Ok((50., true))),
            message: Some("Output level changed. Try again."),
            devices: vec![
                Sink {
                    id: 1,
                    label: "Headphones".into(),
                    selected: true,
                },
                Sink {
                    id: 2,
                    label: "USB".into(),
                    selected: false,
                },
            ],
            ..Sound::default()
        };
        let captures = std::env::var_os("FINN_TEST_SPEAKER_CAPTURES").map(std::path::PathBuf::from);
        if let Some(dir) = &captures {
            fs::create_dir(dir).unwrap();
        }
        for (labels, scale, locale) in [
            (Language::English, 1., "en"),
            (Language::German, 1.25, "de"),
            (Language::Turkish, 2., "tr"),
        ] {
            let w = 360. - 2. * SP_3;
            for choosing in [false, true] {
                let mut f = renderer
                    .frame(
                        (360. * scale) as u32,
                        (480. * scale) as u32,
                        scale,
                        Theme {
                            dark: scale > 1.,
                            ..Theme::default()
                        },
                    )
                    .unwrap();
                assert!(f.measure(labels.text(TITLE), BODY) <= w - 42.);
                let (first, second) = advice_lines(&f, labels.text(ADVICE), w - 42.);
                assert!(f.measure(first, LABEL) <= w - 42.);
                assert!(f.measure(second.unwrap(), LABEL) <= w - 42.);
                let mut i = Input::default();
                sound.choosing = choosing;
                sound.paint(&mut f, &mut i, (0., 360.), false, false, labels);
                assert_eq!(
                    i.hit(160., 374.),
                    Action::Control(if choosing { BACK } else { MORE })
                );
                if !choosing {
                    assert_eq!(i.hit(281., 261.), Action::Control(SELECT));
                }
                for y in [402., 416., 429., 443.] {
                    assert_eq!(i.hit(104., y), Action::None);
                }
                if let Some(dir) = &captures {
                    let stage = if choosing { "chooser" } else { "conflict" };
                    f.pixels
                        .save_png(dir.join(format!("{stage}-{locale}.png")))
                        .unwrap();
                }
                // The warning may use only the space below the full
                // Settings link. Keep output targets steady on a change.
                let before = f.pixels.data().to_vec();
                let pitch = f.pixels.width() as usize * 4;
                let start = (395. * scale) as usize * pitch;
                sound.speakers.service_active = true;
                let mut f = renderer
                    .frame(
                        (360. * scale) as u32,
                        (480. * scale) as u32,
                        scale,
                        Theme {
                            dark: scale > 1.,
                            ..Theme::default()
                        },
                    )
                    .unwrap();
                sound.paint(
                    &mut f,
                    &mut Input::default(),
                    (0., 360.),
                    false,
                    false,
                    labels,
                );
                assert!(before[..start] == f.pixels.data()[..start]);
                assert!(before[start..] != f.pixels.data()[start..]);
                sound.speakers.service_active = false;
            }
        }
    }
}
