//! Keep device I/O off the Wayland thread and confirm every write with a fresh query.
mod outputs;
use finn_native::{
    tokens::*,
    window::{Input, NamedKey},
    Area, Frame,
};
use outputs::{Reading, Sink};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const SINK: &str = "@DEFAULT_AUDIO_SINK@";
const LOWER: usize = 50;
const RAISE: usize = 51;
const MUTE: usize = 52;
pub const MORE: usize = 53;
const REFRESH: usize = 54;
const SELECT: usize = 55;
const BACK: usize = 56;
const PREVIOUS: usize = 57;
const NEXT: usize = 58;
const FIRST_OUTPUT: usize = 100;
const PAGE: usize = 4;
type Output = Result<(f32, bool), &'static str>;

fn parse(text: &str) -> Output {
    let bad = "Unknown output level";
    let mut fields = text.split_whitespace();
    if fields.next() != Some("Volume:") {
        return Err(bad);
    }
    let level = fields
        .next()
        .and_then(|s| s.parse::<f32>().ok())
        .filter(|v| *v >= 0. && (v * 100.).is_finite())
        .ok_or(bad)?;
    let muted = match fields.next() {
        Some("[MUTED]") => true,
        None => false,
        _ => return Err(bad),
    };
    if fields.next().is_some() {
        return Err(bad);
    }
    Ok((level * 100., muted))
}

fn command(args: &[&str]) -> Result<String, &'static str> {
    crate::probe::run("wpctl", args, "Cannot access audio output")
}

#[derive(Default)]
pub struct Sound {
    output: Option<Output>,
    devices: Vec<Sink>,
    pending: Option<Receiver<Reading>>,
    message: Option<&'static str>,
    choosing: bool,
    offset: usize,
}
impl Sound {
    #[cfg(feature = "sdk-preferences")]
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn refresh(&mut self) {
        self.choosing = false;
        self.activate(REFRESH);
    }

    fn enabled(&self, id: usize) -> bool {
        if self.pending.is_some() {
            return false;
        }
        if id == REFRESH {
            return true;
        }
        if self.choosing {
            return match id {
                BACK => true,
                PREVIOUS => self.offset > 0,
                NEXT => self.offset + PAGE < self.devices.len(),
                _ => id.checked_sub(FIRST_OUTPUT).is_some_and(|n| {
                    (self.offset..self.offset + PAGE).contains(&n)
                        && self.devices.get(n).is_some_and(|s| !s.selected)
                }),
            };
        }
        if id == SELECT {
            return self.devices.iter().any(|sink| !sink.selected);
        }
        let Some(Ok((level, _))) = self.output else {
            return false;
        };
        match id {
            LOWER => level > 0.,
            RAISE => level < 100.,
            MUTE => true,
            _ => false,
        }
    }

    pub fn key(&mut self, key: NamedKey) -> bool {
        let action = match key {
            NamedKey::F5 => REFRESH,
            NamedKey::Escape if self.choosing => BACK,
            NamedKey::PageUp if self.choosing => PREVIOUS,
            NamedKey::PageDown if self.choosing => NEXT,
            _ => return false,
        };
        self.activate(action);
        true
    }

    pub fn activate(&mut self, id: usize) {
        if !self.enabled(id) {
            return;
        }
        match id {
            SELECT | BACK => {
                self.choosing = id == SELECT;
                self.offset = 0;
                return;
            }
            PREVIOUS => {
                self.offset -= PAGE;
                return;
            }
            NEXT => {
                self.offset += PAGE;
                return;
            }
            _ => {}
        }
        let target = if let Some(index) = id.checked_sub(FIRST_OUTPUT) {
            self.choosing = false;
            self.devices.get(index).cloned()
        } else {
            self.devices.iter().find(|sink| sink.selected).cloned()
        };
        self.message = None;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(outputs::request(id, target));
        });
    }
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        let reading = match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(_) => Reading {
                volume: Err("Audio request interrupted"),
                sinks: Vec::new(),
                message: None,
            },
            Ok(result) => result,
        };
        self.output = Some(reading.volume);
        self.devices = reading.sinks;
        self.message = reading.message;
        self.offset = 0;
        self.choosing &= !self.devices.is_empty();
        self.pending = None;
        true
    }

    fn chooser(&self, f: &mut Frame, i: &mut Input, x: f32, w: f32) {
        f.label("Output device", x, 78., BODY, w, WINDOW_INK);
        if self.pending.is_some() {
            f.label("Checking outputs…", x, 122., LABEL, w, WINDOW_HINT);
            return;
        }
        for (n, sink) in self.devices.iter().enumerate().skip(self.offset).take(PAGE) {
            let area = Area(x, 100. + (n - self.offset) as f32 * 48., w, 40.);
            if sink.selected {
                f.card(area, false);
                f.label(
                    &sink.label,
                    x + SP_3,
                    area.1 + 20.,
                    BODY,
                    w - 104.,
                    WINDOW_INK,
                );
                f.label(
                    "Current",
                    x + w - 70.,
                    area.1 + 20.,
                    LABEL,
                    64.,
                    WINDOW_HINT,
                );
            } else {
                i.button(f, area, FIRST_OUTPUT + n, &sink.label, false);
            }
        }
        let cell = (w - 12.) / 3.;
        for (n, (id, label)) in [(PREVIOUS, "Previous"), (NEXT, "Next"), (REFRESH, "Refresh")]
            .into_iter()
            .enumerate()
        {
            if self.enabled(id) {
                i.button(
                    f,
                    Area(x + n as f32 * (cell + 6.), 310., cell, 34.),
                    id,
                    label,
                    false,
                );
            }
        }
        i.button(f, Area(x, 355., w, 36.), BACK, "Back to Sound", false);
    }
    pub fn paint(&self, f: &mut Frame, i: &mut Input, left: f32, width: f32, broker_busy: bool) {
        let x = left + SP_3;
        let w = width - 2. * SP_3;
        if self.choosing {
            self.chooser(f, i, x, w);
            return;
        }
        let row_height = 32.;
        f.card(Area(x, 64., w, row_height * 5.), false);
        let status = "Unavailable";
        let status_width = f.measure(status, LABEL).ceil();
        let status_x = x + w - 10. - status_width;
        // No interface sound service or packaged alerts exist. Disabled rows have no input targets.
        for (n, title) in [
            "Alert sound",
            "Alert volume",
            "Play sound on startup",
            "Play UI sound effects",
            "Play feedback when volume is changed",
        ]
        .iter()
        .enumerate()
        {
            let y = 64. + row_height * (n as f32 + 0.5);
            f.label(title, x + 10., y, LABEL, status_x - x - 20., WINDOW_HINT);
            f.label(status, status_x, y, LABEL, status_width, WINDOW_CAPTION);
            if n < 4 {
                f.rect(
                    Area(x + 1., y + row_height * 0.5, w - 2., 0.5),
                    0.,
                    WINDOW_DIVIDER,
                    None,
                )
            }
        }
        f.card(Area(x, 236., w, 105.), false);
        let text = match self.output {
            _ if self.pending.is_some() => "Checking output…".into(),
            Some(Ok((level, muted))) => format!(
                "Output volume   {level:.0}%{}",
                if muted { "   Muted" } else { "" }
            ),
            Some(Err(e)) => e.into(),
            None => "Output unavailable".into(),
        };
        let change = !broker_busy && self.enabled(SELECT);
        let available = w - 24. - if change { 92. } else { 0. };
        if let Some(sink) = self
            .devices
            .iter()
            .find(|s| s.selected && self.pending.is_none())
        {
            f.label(&sink.label, x + SP_3, 251., LABEL, available, WINDOW_HINT);
            f.label(&text, x + SP_3, 272., BODY, available, WINDOW_INK);
        } else {
            f.label(&text, x + SP_3, 261., BODY, available, WINDOW_INK);
        }
        if change {
            i.button(
                f,
                Area(x + w - 96., 246., 84., 32.),
                SELECT,
                "Change",
                false,
            );
        }
        if let Some(message) = self.message {
            f.label(message, x, 415., LABEL, w, DANGER);
        }
        let mute = if matches!(self.output, Some(Ok((_, true)))) {
            "Unmute"
        } else {
            "Mute"
        };
        let cell = (w - 42.) / 4.;
        for (n, (id, label)) in [
            (LOWER, "−"),
            (RAISE, "+"),
            (MUTE, mute),
            (REFRESH, "Refresh"),
        ]
        .into_iter()
        .enumerate()
        {
            let a = Area(x + 12. + n as f32 * (cell + 6.), 289., cell, 36.);
            if !broker_busy && self.enabled(id) {
                i.button(f, a, id, label, false)
            } else {
                f.rect(a, R_SM, WINDOW_DIVIDER, None);
                let len = f.measure(label, LABEL);
                f.label(
                    label,
                    a.0 + (cell - len) * 0.5,
                    307.,
                    LABEL,
                    cell,
                    WINDOW_CAPTION,
                );
            }
        }
        if !broker_busy {
            i.button(
                f,
                Area(x, 355., w, 36.),
                MORE,
                "Open full sound settings",
                false,
            )
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{window::Action, Renderer, Theme};
    #[test]
    fn chooser_pages_only_offer_visible_noncurrent_devices() {
        let mut s = Sound {
            output: Some(Ok((50., false))),
            devices: (1..=5)
                .map(|id| Sink {
                    id,
                    label: format!("Device {id}"),
                    selected: id == 1,
                })
                .collect(),
            ..Default::default()
        };
        let mut r = Renderer::new().unwrap();
        for (width, left) in [(360., 0.), (800., 250.)] {
            let mut f = r.frame(width as u32, 480, 1., Theme::default()).unwrap();
            let mut input = Input::default();
            s.paint(&mut f, &mut input, left, width - left, false);
            assert_eq!(input.hit(width - 56., 260.), Action::Control(SELECT));
            s.activate(SELECT);
            assert!(!s.enabled(LOWER));
            assert!(!s.enabled(FIRST_OUTPUT));
            assert!(s.enabled(FIRST_OUTPUT + 1));
            assert!(!s.enabled(FIRST_OUTPUT + 4));
            s.paint(&mut f, &mut input, left, width - left, false);
            assert_eq!(input.hit(left + 60., 120.), Action::None);
            assert_eq!(
                input.hit(left + 60., 168.),
                Action::Control(FIRST_OUTPUT + 1)
            );
            s.key(NamedKey::PageDown);
            assert!(s.enabled(FIRST_OUTPUT + 4) && !s.enabled(FIRST_OUTPUT + 1));
            s.key(NamedKey::PageUp);
            assert_eq!(s.offset, 0);
            assert!(s.key(NamedKey::Escape));
            assert!(!s.choosing);
            let mut busy = Input::default();
            s.paint(&mut f, &mut busy, left, width - left, true);
            assert_eq!(busy.hit(width - 56., 260.), Action::None);
            assert_eq!(busy.hit(left + 48., 307.), Action::None);
        }
    }
    #[test]
    fn a_reported_device_without_a_default_can_be_selected_but_not_adjusted() {
        let mut s = Sound {
            output: Some(Err("No default output")),
            devices: vec![Sink {
                id: 1,
                label: "Speakers".into(),
                selected: false,
            }],
            ..Default::default()
        };
        assert!(s.enabled(SELECT));
        assert!(!s.enabled(MUTE));
        let (_tx, rx) = mpsc::channel();
        s.pending = Some(rx);
        assert!(!s.enabled(SELECT) && !s.enabled(REFRESH));
    }
    #[test]
    fn rejects_unknown_volume_and_trailing_tokens() {
        assert_eq!(parse("Volume: 0.37 [MUTED]\n"), Ok((37., true)));
        assert_eq!(parse("Volume: 1.25"), Ok((125., false)));
        for s in [
            "",
            "Volume: NaN",
            "Volume: inf",
            "Volume: -1",
            "Volume: 0.1 yes",
            "Volume: 0.1 [MUTED] extra",
        ] {
            assert!(parse(s).is_err())
        }
    }
    #[test]
    fn absent_audio_has_no_mutating_targets() {
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
        let mut s = Sound {
            output: Some(Err("Offline")),
            ..Default::default()
        };
        let mut i = Input::default();
        s.paint(&mut f, &mut i, 0., 360., false);
        for id in [LOWER, RAISE, MUTE] {
            s.activate(id);
            assert!(s.pending.is_none())
        }
        assert_eq!(i.hit(40., 307.), Action::None);
        assert_eq!(i.hit(312., 307.), Action::Control(REFRESH));
        assert_eq!(i.hit(290., 166.), Action::None);
        s.output = Some(Ok((100., true)));
        assert!(!s.enabled(RAISE) && s.enabled(LOWER) && s.enabled(MUTE));
    }
}
