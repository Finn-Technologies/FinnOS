//! Keep device I/O off the Wayland thread and confirm every write with a fresh query.
use finn_native::{tokens::*, window::Input, Area, Frame};
use std::{
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, TryRecvError},
    time::{Duration, Instant},
};

const SINK: &str = "@DEFAULT_AUDIO_SINK@";
const LOWER: usize = 11;
const RAISE: usize = 12;
const MUTE: usize = 13;
pub const MORE: usize = 14;
const REFRESH: usize = 15;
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
    let mut child = Command::new("wpctl")
        .env("LC_ALL", "C")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Cannot run wpctl")?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err("Cannot access audio output"),
            Ok(None) if start.elapsed() < Duration::from_secs(3) => {
                std::thread::sleep(Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Audio request timed out");
            }
        }
    }
    let result = child
        .wait_with_output()
        .map_err(|_| "Cannot read audio output")?;
    String::from_utf8(result.stdout).map_err(|_| "Invalid audio response")
}

fn request(id: usize) -> Output {
    match id {
        LOWER => {
            command(&["set-volume", SINK, "5%-"])?;
        }
        RAISE => {
            command(&["set-volume", "--limit", "1.0", SINK, "5%+"])?;
        }
        MUTE => {
            command(&["set-mute", SINK, "toggle"])?;
        }
        REFRESH => {}
        _ => return Err("Unknown audio control"),
    }
    parse(&command(&["get-volume", SINK])?)
}

#[derive(Default)]
pub struct Sound {
    output: Option<Output>,
    pending: Option<Receiver<Output>>,
}
impl Sound {
    pub fn refresh(&mut self) {
        self.activate(REFRESH)
    }
    fn enabled(&self, id: usize) -> bool {
        if self.pending.is_some() {
            return false;
        }
        if id == REFRESH {
            return true;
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
    pub fn activate(&mut self, id: usize) {
        if !self.enabled(id) {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(request(id));
        });
    }
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        self.output = Some(match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(_) => Err("Audio request interrupted"),
            Ok(result) => result,
        });
        self.pending = None;
        true
    }
    pub fn paint(&self, f: &mut Frame, i: &mut Input, left: f32, width: f32, broker_busy: bool) {
        let x = left + SP_3;
        let w = width - 2. * SP_3;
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
        f.label(&text, x + 12., 261., BODY, w - 24., WINDOW_INK);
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
            if self.enabled(id) {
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
            pending: None,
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
