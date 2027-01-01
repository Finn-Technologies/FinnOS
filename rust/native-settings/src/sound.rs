//! Keep device I/O off the Wayland thread and confirm every write with a fresh query.
mod interface;
mod outputs;
mod picker;
mod speakers;
use crate::i18n::Language;
use finn_native::{
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};
use interface::Interface;
use outputs::{Change, Reading, Sink};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

const SINK: &str = "@DEFAULT_AUDIO_SINK@";
const LOWER: usize = 50;
const RAISE: usize = 51;
const MUTE: usize = 52;
pub const MORE: usize = 53;
const REFRESH: usize = 54;
pub(super) const SELECT: usize = 55;
const BACK: usize = 56;
const PREVIOUS: usize = 57;
const NEXT: usize = 58;
#[cfg(feature = "sdk-preferences")]
pub(super) const LEVEL: usize = 59;
const FIRST_OUTPUT: usize = 100;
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

// Without a slider, keep the actual level and mute state visible
// even when the full title and device picker cannot fit together.
fn caption(f: &Frame, labels: Language, level: f32, silent: bool, width: f32) -> String {
    let gain = labels.percent(level.round());
    let status = if silent {
        format!("{gain}   {}", labels.text("Muted"))
    } else {
        gain
    };
    let full = format!("{}   {status}", labels.text("Output volume"));
    if f.measure(&full, BODY) <= width {
        full
    } else {
        status
    }
}

fn interrupted() -> Reading {
    Reading {
        volume: Err("Audio request interrupted"),
        sinks: Vec::new(),
        message: None,
    }
}

#[derive(Clone, Copy)]
enum Request {
    Refresh,
    Change,
}

type Reply = (Reading, Interface);

enum Restore {
    Refresh,
    Output(usize, Sink),
}

#[derive(Default)]
pub struct Sound {
    pub(super) output_visible: bool,
    interface: Interface,
    speakers: speakers::Guard,
    samples: crate::sampling::Sampler<Reading>,
    incoming: Option<Reading>,
    output: Option<Output>,
    devices: Vec<Sink>,
    pending: Option<(Request, Receiver<Reply>)>,
    message: Option<&'static str>,
    choosing: bool,
    picker: picker::Picker,
    restore: Option<Restore>,
}
impl Sound {
    // Use the same rounded percentage as the caption. A failed or
    // pending read has no known mute state.
    #[cfg(feature = "sdk-preferences")]
    pub fn icon(&self) -> Option<&'static str> {
        let Some(Ok((level, muted))) = self.output else {
            return None;
        };
        if self.pending.is_some() {
            return None;
        }
        Some(match level.round() as u32 {
            _ if muted => "volume-mute",
            0 => "volume-mute",
            1..=33 => "volume-min",
            34..=66 => "volume-02",
            _ => "volume-max",
        })
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn pending(&self) -> bool {
        self.pending.is_some() || self.speakers.pending() || self.samples.pending()
    }

    pub(super) fn choosing(&self) -> bool {
        self.choosing
    }

    #[cfg(feature = "sdk-preferences")]
    pub(super) fn reading_outputs(&self) -> bool {
        matches!(self.pending, Some((Request::Refresh, _)))
    }

    #[cfg(feature = "sdk-preferences")]
    pub(super) fn open_result(&mut self, id: usize, input: &mut Input) {
        self.output_visible = matches!(id, SELECT | LEVEL);
        match id {
            SELECT => self.activate(SELECT),
            // Focus only. Slider activation would consume a pointer position.
            LEVEL if self.enabled(LEVEL) => input.focus = Action::Control(LEVEL),
            _ => {}
        }
    }

    pub fn refresh(&mut self) {
        self.speakers.enter();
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
        // The last paint still represents the old output. A release can
        // arrive before the redraw that retires its targets.
        if self.incoming.is_some() {
            return false;
        }
        if self.choosing {
            return match id {
                BACK => true,
                PREVIOUS => self.picker.previous(),
                NEXT => self.picker.next(self.devices.len()),
                _ => self.picker.output(id, &self.devices).is_some(),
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
            #[cfg(feature = "sdk-preferences")]
            LEVEL => self.devices.iter().any(|sink| sink.selected),
            _ => false,
        }
    }

    #[cfg(feature = "sdk-preferences")]
    fn set_level(&mut self, percent: u8) {
        if !self.enabled(LEVEL) {
            return;
        }
        let Some(Ok(previous)) = self.output else {
            return;
        };
        if (previous.1 && percent == 0) || (!previous.1 && previous.0.round() == f32::from(percent))
        {
            return;
        }
        if let Some(sink) = self.devices.iter().find(|sink| sink.selected).cloned() {
            self.restore = Some(Restore::Output(LEVEL, sink.clone()));
            self.start(Request::Change, move || {
                Change::Level(percent).apply(Some(sink), previous)
            });
        }
    }

    #[cfg(feature = "sdk-preferences")]
    fn adjust(&mut self, key: NamedKey) -> bool {
        let Some(Ok((gain, muted))) = self.output else {
            return false;
        };
        let level = if muted {
            0
        } else {
            gain.round().min(100.) as u8
        };
        let percent = match key {
            NamedKey::Home => 0,
            NamedKey::End => 100,
            NamedKey::ArrowLeft => level.saturating_sub(5),
            NamedKey::ArrowRight => (level + 5).min(100),
            _ => return false,
        };
        self.set_level(percent);
        true
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn scroll_by(&mut self, at: (f32, f32), distance: f32, i: &Input) -> bool {
        self.choosing
            && self.pending.is_none()
            && self.picker.scroll_by(at, distance, self.devices.len(), i)
    }

    pub fn key(&mut self, key: NamedKey, input: &mut Input) -> bool {
        if input.shortcut || (input.shift && key != NamedKey::Escape) {
            return false;
        }
        if self.choosing
            && self.enabled(BACK)
            && self.picker.navigate(key, input, self.devices.len(), |n| {
                !self.devices[n].selected
            })
        {
            return true;
        }
        #[cfg(feature = "sdk-preferences")]
        if input.focus == Action::Control(LEVEL)
            && self.enabled(LEVEL)
            && input.slider_fraction(LEVEL).is_none()
            && self.adjust(key)
        {
            return true;
        }
        let action = match key {
            NamedKey::F5 => REFRESH,
            NamedKey::Space => match input.focus {
                Action::Control(id)
                    if (matches!(id, LOWER | RAISE | MUTE | REFRESH | SELECT) || self.choosing)
                        && self.enabled(id) =>
                {
                    #[cfg(feature = "sdk-preferences")]
                    if input.choice_key(key, id..id + 1).is_none() {
                        return false;
                    }
                    #[cfg(not(feature = "sdk-preferences"))]
                    {
                        input.pressed = Action::None;
                    }
                    id
                }
                _ => return false,
            },
            NamedKey::Escape if self.choosing => BACK,
            NamedKey::PageUp if self.choosing => PREVIOUS,
            NamedKey::PageDown if self.choosing => NEXT,
            _ => return false,
        };
        self.control(action, input);
        true
    }

    pub fn control(&mut self, id: usize, input: &mut Input) {
        #[cfg(feature = "sdk-preferences")]
        if id == LEVEL {
            if let Some(position) = input.slider_fraction(id) {
                self.set_level((position * 100.).round() as u8);
            }
            return;
        }
        if !self.enabled(id) {
            return;
        }
        self.activate(id);
        if id == BACK && self.enabled(SELECT) {
            input.focus = Action::Control(SELECT);
        } else if input.focus == Action::Control(id) {
            self.restore = match id {
                REFRESH => Some(Restore::Refresh),
                LOWER | RAISE | MUTE => self
                    .devices
                    .iter()
                    .find(|s| s.selected)
                    .cloned()
                    .map(|sink| Restore::Output(id, sink)),
                _ => None,
            };
        }
    }

    fn activate(&mut self, id: usize) {
        if !self.enabled(id) {
            return;
        }
        self.restore = None;
        match id {
            SELECT | BACK => {
                // Keep the picker stable. Selection checks the original
                // device against a fresh inventory before switching.
                self.samples = Default::default();
                self.choosing = id == SELECT;
                self.picker.reset();
            }
            PREVIOUS | NEXT => self.picker.page(id == NEXT),
            REFRESH => {
                self.speakers.refresh();
                self.start(Request::Refresh, outputs::read);
            }
            LOWER | RAISE | MUTE => {
                let Some(Ok(previous)) = self.output else {
                    return;
                };
                let sink = self.devices.iter().find(|sink| sink.selected).cloned();
                let change = match id {
                    LOWER => Change::Lower,
                    RAISE => Change::Raise,
                    _ => Change::Mute,
                };
                self.start(Request::Change, move || change.apply(sink, previous));
            }
            FIRST_OUTPUT.. => {
                if let Some(sink) = self.picker.output(id, &self.devices).cloned() {
                    self.choosing = false;
                    self.start(Request::Change, move || outputs::select(sink));
                }
            }
            _ => {}
        }
    }

    fn start(&mut self, request: Request, operation: impl FnOnce() -> Reading + Send + 'static) {
        self.samples = Default::default();
        self.incoming = None;
        self.picker = picker::Picker::default();
        self.message = None;
        let (tx, rx) = mpsc::channel();
        self.pending = Some((request, rx));
        std::thread::spawn(move || {
            // Reload saved sounds on entry and manual refresh. Passive device
            // probes and volume changes must not replace this snapshot.
            let saved = match request {
                Request::Refresh => Interface::load(),
                Request::Change => Interface::default(),
            };
            let _ = tx.send((operation(), saved));
        });
    }

    // A background read leaves the current controls usable. A foreground
    // operation takes precedence even if both replies are already queued.
    fn watch(&mut self, visible: bool, now: Instant) -> bool {
        let active = visible && !self.choosing && self.output.is_some() && self.pending.is_none();
        if !active {
            self.incoming = None;
        }
        let Some(result) = self.samples.poll(active.then_some(outputs::read), now) else {
            return false;
        };
        self.stage(result.unwrap_or_else(|_| interrupted()))
    }

    fn stage(&mut self, reading: Reading) -> bool {
        let changed = self.output != Some(reading.volume) || self.devices != reading.sinks;
        self.incoming = changed.then_some(reading);
        changed
    }

    pub fn present(&mut self, input: &mut Input) {
        let Some(reading) = self.incoming.take() else {
            return;
        };
        let current = self.devices.iter().find(|s| s.selected);
        let same_device = current.is_some() && current == reading.sinks.iter().find(|s| s.selected);
        self.output = Some(reading.volume);
        self.devices = reading.sinks;
        self.message = reading.message;
        let replaced = |id| {
            #[cfg(feature = "sdk-preferences")]
            if id == LEVEL {
                return true;
            }
            matches!(id, LOWER | RAISE | MUTE | SELECT)
        };
        // A press or drag started against the previous level, mute
        // state or track width. A hardware key shouldn't move focus
        // away from a still-available control on the same device.
        let focus = input.focus;
        if !same_device || matches!(input.pressed, Action::Control(id) if replaced(id)) {
            #[cfg(feature = "sdk-preferences")]
            input.forget_buttons(replaced);
            #[cfg(not(feature = "sdk-preferences"))]
            for action in [&mut input.hover, &mut input.pressed, &mut input.focus] {
                if matches!(*action, Action::Control(id) if replaced(id)) {
                    *action = Action::None;
                }
            }
            if same_device
                && matches!(focus, Action::Control(id) if replaced(id) && self.enabled(id))
            {
                input.focus = focus;
            }
        }
        if !same_device && matches!(self.restore, Some(Restore::Output(..))) {
            self.restore = None;
        }
    }

    pub fn poll(&mut self, visible: bool) -> bool {
        let now = Instant::now();
        let mut changed = self.speakers.poll(visible, now);
        changed |= self.watch(visible, now);
        let Some((request, rx)) = &self.pending else {
            return changed;
        };
        let (reading, saved) = match rx.try_recv() {
            Err(TryRecvError::Empty) => return changed,
            Err(_) => (interrupted(), Interface::default()),
            Ok(result) => result,
        };
        if matches!(request, Request::Refresh) {
            self.interface = saved;
        }
        self.output = Some(reading.volume);
        self.devices = reading.sinks;
        self.message = reading.message;
        self.choosing &= !self.devices.is_empty();
        self.pending = None;
        true
    }

    fn chooser(
        &mut self,
        f: &mut Frame,
        i: &mut Input,
        x: f32,
        w: f32,
        busy: bool,
        labels: Language,
    ) {
        f.label(labels.text("Output device"), x, 78., BODY, w, WINDOW_INK);
        if self.pending.is_some() {
            f.label(
                labels.text("Checking outputs…"),
                x,
                122.,
                LABEL,
                w,
                WINDOW_HINT,
            );
            return;
        }
        self.picker
            .paint_outputs(f, i, &self.devices, (x, w), busy, labels);
        if busy {
            return;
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
                    labels.text(label),
                    false,
                );
            }
        }
        i.button(
            f,
            Area(x, 355., w, 36.),
            BACK,
            labels.text("Back to Sound"),
            false,
        );
    }
    #[cfg(feature = "sdk-preferences")]
    fn mute_button(&self, f: &mut Frame, i: &mut Input, area: Area, caption: &str) {
        let Area(x, y, w, h) = area;
        let width = f.measure(caption, BODY);
        let icon_width = 16.;
        let extra = icon_width + 6.;
        // Retain the localized action and its size even when the speaker
        // would crowd it. The symbol shows the current output state.
        let Some(name) = self.icon().filter(|_| width + extra + 8. <= w) else {
            i.button(f, area, MUTE, caption, false);
            return;
        };
        let ink = i.button_surface(f, area, MUTE, false, true);
        // Zero gain uses the same artwork as mute, but only an explicit
        // mute should use the warning color.
        let tint = if matches!(self.output, Some(Ok((_, true)))) {
            DANGER
        } else {
            ink
        };
        let left = x + (w - width) * 0.5;
        let center = y + h * 0.5;
        let offset = if f.status_icon(
            name,
            left - extra * 0.5,
            center - icon_width * 0.5,
            icon_width,
            tint,
        ) {
            extra * 0.5
        } else {
            0.
        };
        f.label(caption, left + offset, center, BODY, width, ink);
    }

    fn output_card(
        &mut self,
        f: &mut Frame,
        _i: &mut Input,
        (x, w): (f32, f32),
        _busy: bool,
        labels: Language,
    ) {
        let sink = self
            .devices
            .iter()
            .find(|s| s.selected && self.pending.is_none());
        #[cfg(feature = "sdk-preferences")]
        if let (Some(device), Some(Ok((level, silent)))) = (sink, self.output) {
            let title = labels.text("Output volume");
            let muted = labels.text("Muted");
            let enabled = !_busy && self.enabled(LEVEL);
            let position = _i.slider(
                f,
                Area(x, 260., w, 26.),
                LEVEL,
                if silent { 0. } else { level / 100. },
                enabled,
            );
            let value = if enabled && _i.slider_fraction(LEVEL).is_some() {
                labels.percent((position * 100.).round())
            } else if silent {
                muted.to_string()
            } else {
                labels.percent(level.round())
            };
            let tw = f.measure(&value, LABEL).ceil();
            let space = w - tw - SP_2;
            let full = format!("{title} · {}", device.label);
            let name = if f.measure(&full, LABEL) <= space {
                &full
            } else {
                &device.label
            };
            f.label(name, x, 250., LABEL, space, WINDOW_HINT);
            f.label(&value, x + w - tw, 250., LABEL, tw, WINDOW_INK);
            return;
        }
        let text = match self.output {
            _ if self.pending.is_some() => labels.text("Checking output…").into(),
            Some(Ok((level, silent))) => caption(f, labels, level, silent, w),
            Some(Err(e)) => labels.text(e).into(),
            None => labels.text("Output unavailable").into(),
        };
        let size = if f.measure(&text, BODY) <= w {
            BODY
        } else {
            LABEL
        };
        if let Some(sink) = sink {
            f.label(&sink.label, x, 251., LABEL, w, WINDOW_HINT);
            f.label(&text, x, 272., size, w, WINDOW_INK);
        } else {
            f.label(&text, x, 261., size, w, WINDOW_INK);
        }
    }

    // Controls disappear during a foreground request. Reconcile the
    // focus even when a quick reply skipped the pending frame.
    fn restore_focus(&mut self, i: &mut Input) {
        let id = match self.restore.take() {
            None => return,
            Some(Restore::Refresh) => REFRESH,
            Some(Restore::Output(id, sink)) => {
                if !self.enabled(id) || !self.devices.contains(&sink) {
                    if i.focus == Action::Control(id) {
                        i.focus = Action::None;
                    }
                    return;
                }
                id
            }
        };
        if i.focus == Action::None {
            i.focus = Action::Control(id);
        }
    }

    pub fn paint(
        &mut self,
        f: &mut Frame,
        i: &mut Input,
        (left, width): (f32, f32),
        broker_busy: bool,
        broker_error: bool,
        labels: Language,
    ) {
        let x = left + SP_3;
        let w = width - 2. * SP_3;
        if self.output_visible && !broker_busy && self.pending.is_none() {
            self.restore_focus(i);
        }
        self.speakers.paint(
            f,
            x,
            w,
            labels,
            broker_busy || broker_error || (!self.choosing && self.message.is_some()),
        );
        if self.choosing {
            self.chooser(f, i, x, w, broker_busy, labels);
            return;
        }
        #[cfg(feature = "sdk-preferences")]
        if !broker_busy && self.pending.is_none() {
            self.picker.set_bounds(x, picker::TOP, w);
        }
        self.interface.paint(f, x, w, labels);
        if !self.output_visible {
            return;
        }
        f.card(Area(x, 236., w, 105.), false);
        let change = !broker_busy && self.enabled(SELECT);
        let available = w - 24. - if change { 92. } else { 0. };
        self.output_card(f, i, (x + SP_3, available), broker_busy, labels);
        if change {
            i.button(
                f,
                Area(x + w - 96., 246., 84., 32.),
                SELECT,
                labels.text("Change"),
                false,
            );
        }
        if let Some(message) = self.message {
            let y = if self.speakers.warning() { 443. } else { 415. };
            f.label(labels.text(message), x, y, LABEL, w, DANGER);
        }
        let mute = if matches!(self.output, Some(Ok((_, true)))) {
            "Unmute"
        } else {
            "Mute"
        };
        let cell = (w - 42.) / 4.;
        let refresh = if f.measure(labels.text("Refresh"), LABEL) <= cell - 8. {
            "Refresh"
        } else {
            "Reload"
        };
        for (n, (id, label)) in [(LOWER, "−"), (RAISE, "+"), (MUTE, mute), (REFRESH, refresh)]
            .into_iter()
            .enumerate()
        {
            let a = Area(x + 12. + n as f32 * (cell + 6.), 289., cell, 36.);
            let label = labels.text(label);
            if !broker_busy && self.enabled(id) {
                #[cfg(feature = "sdk-preferences")]
                if id == MUTE {
                    self.mute_button(f, i, a, label);
                    continue;
                }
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
                labels.text("Open full sound settings"),
                false,
            )
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    fn device(name: &str) -> Sink {
        Sink {
            id: 11,
            label: name.into(),
            selected: true,
        }
    }

    fn sample(name: &str, level: f32, muted: bool) -> Reading {
        Reading {
            volume: Ok((level, muted)),
            sinks: vec![device(name)],
            message: None,
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn output_picker_keeps_page_history() {
        let mut s = crate::Settings::new();
        s.page = crate::SOUND;
        s.audio.devices = vec![
            device("Headphones"),
            Sink {
                id: 22,
                label: "Display".into(),
                selected: false,
            },
        ];
        s.audio.activate(SELECT);
        crate::tests::check_detail_history(&mut s, &mut Input::default(), SELECT);
        assert!(!s.audio.choosing && s.audio.pending.is_none());
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn search_waits_only_for_output_reads_and_never_sends_an_audio_change() {
        use crate::{Settings, SEARCH, SOUND};
        use finn_native::window::{Client, Key};

        let mut renderer = Renderer::new().unwrap();
        for (query, target) in [("Output volume", LEVEL), ("Output device", SELECT)] {
            for case in ["ready", "one", "none", "cancel", "focus", "changing"] {
                let mut s = Settings::new();
                let mut input = Input::default();
                let (sender, reply) = mpsc::channel();
                let request = if case == "changing" {
                    Request::Change
                } else {
                    Request::Refresh
                };
                s.audio.pending = Some((request, reply));
                s.key(&Key::Character(query.into()), &mut input);
                s.key(&Key::Named(NamedKey::Enter), &mut input);
                assert_eq!(s.page, SOUND);
                assert_eq!(s.pending_panel, (case != "changing").then_some(target));
                let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
                s.paint(&mut frame, &mut input, 360., 480.);
                assert_eq!(s.pending_panel, (case != "changing").then_some(target));
                assert!(!s.audio.choosing);
                assert_eq!(input.focus, Action::None);

                if case == "cancel" {
                    s.key(&Key::Named(NamedKey::Escape), &mut input);
                } else if case == "focus" {
                    input.focus = Action::Control(SEARCH);
                }
                let mut reading = sample("Headphones", 59., false);
                if case == "none" {
                    reading = interrupted();
                } else if case != "one" {
                    reading.sinks.push(Sink {
                        id: 22,
                        label: "Display".into(),
                        selected: false,
                    });
                }
                sender.send((reading, Interface::default())).unwrap();
                assert!(s.audio.poll(true));
                s.paint(&mut frame, &mut input, 360., 480.);
                assert!(s.pending_panel.is_none());
                assert_eq!(
                    s.audio.choosing,
                    target == SELECT && case == "ready",
                    "{case}"
                );
                let expected = if target == LEVEL && matches!(case, "ready" | "one") {
                    Action::Control(LEVEL)
                } else if case == "focus" {
                    Action::Control(SEARCH)
                } else {
                    Action::None
                };
                assert_eq!(input.focus, expected, "{case}");
                assert!(s.audio.pending.is_none());
                if case != "none" {
                    assert_eq!(s.audio.output, Some(Ok((59., false))));
                }
            }
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn speaker_keeps_one_mute_target_and_the_localized_caption() {
        let captures = std::env::var_os("FINN_TEST_VOLUME_CAPTURES").map(std::path::PathBuf::from);
        let mut renderer = Renderer::new().unwrap();
        let mut sound = Sound::default();
        for (scale, dark) in [(1., false), (1.25, true), (2., true)] {
            let theme = Theme {
                dark,
                ..Theme::default()
            };
            for (step, (gain, muted)) in [
                (0., false),
                (22., false),
                (50., false),
                (93., false),
                (50., true),
            ]
            .into_iter()
            .enumerate()
            {
                sound.output = Some(Ok((gain, muted)));
                let caption = if muted { "Unmute" } else { "Mute" };
                for (width, lang) in [
                    (126., Language::English),
                    (68., Language::German),
                    (68., Language::Turkish),
                ] {
                    let label = lang.text(caption);
                    let a = Area(6., 6., width, 36.);
                    let mut i = Input::default();
                    let mut f = renderer.frame(288, 96, scale, theme).unwrap();
                    sound.mute_button(&mut f, &mut i, a, label);
                    for x in [7., 26., width, width + 5.] {
                        assert_eq!(i.hit(x, 24.), Action::Control(MUTE));
                    }
                    assert_eq!(i.hit(width + 7., 24.), Action::None);
                    if width > 100. {
                        if let Some(path) = &captures {
                            f.pixels
                                .save_png(path.join(format!("{step}-{scale}.png")))
                                .unwrap();
                        }
                    }
                    let pixels = f.pixels;
                    let mut f = renderer.frame(288, 96, scale, theme).unwrap();
                    Input::default().button(&mut f, a, MUTE, label, false);
                    let plain = f.pixels;
                    let mut f = renderer.frame(64, 64, scale, theme).unwrap();
                    let available = f.status_icon(sound.icon().unwrap(), 0., 0., 16., WINDOW_INK);
                    if width > 100. && available {
                        assert!(pixels != plain);
                        let warning = pixels
                            .pixels()
                            .iter()
                            .any(|p| p.red().saturating_sub(p.green()) > 110);
                        assert_eq!(warning, muted);
                    } else if !available || f.measure(label, BODY) + 30. > width {
                        assert!(pixels == plain);
                    }
                }
            }
        }
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn disabled_output_never_exposes_a_speaker_target() {
        let mut renderer = Renderer::new().unwrap();
        for mode in 0..4 {
            let mut sound = Sound::default();
            if mode != 0 {
                sound.output = Some(Ok((22., false)));
            }
            if mode == 1 {
                sound.pending = Some((Request::Refresh, mpsc::channel().1));
            }
            if mode == 2 {
                assert!(sound.stage(sample("Display", 22., true)));
            }
            let mut i = Input::default();
            let mut f = renderer.frame(600, 480, 1., Theme::default()).unwrap();
            sound.paint(
                &mut f,
                &mut i,
                (0., 600.),
                mode == 3,
                false,
                Language::English,
            );
            for x in [306., 344., 410.] {
                assert_eq!(i.hit(x, 307.), Action::None);
            }
        }
    }

    #[test]
    fn passive_volume_changes_preserve_focus_but_never_a_held_action() {
        let mut sound = Sound {
            devices: vec![device("Display")],
            output: Some(Ok((70., false))),
            ..Default::default()
        };
        let mut input = Input::default();
        let mute = Action::Control(MUTE);
        input.focus = mute;
        input.pressed = mute;
        assert!(!sound.stage(sample("Display", 70., false)));
        sound.present(&mut input);
        assert_eq!(input.pressed, mute);
        assert!(sound.stage(sample("Display", 30., true)));
        assert!(sound.enabled(REFRESH));
        assert!(!sound.enabled(MUTE));
        sound.control(MUTE, &mut input);
        assert!(sound.pending.is_none());
        assert_eq!(sound.output, Some(Ok((70., false))));
        sound.present(&mut input);
        assert_eq!(sound.output, Some(Ok((30., true))));
        assert_eq!(input.pressed, Action::None);
        assert_eq!(input.focus, mute);
        assert!(sound.enabled(MUTE));

        input.pressed = mute;
        assert!(sound.stage(sample("Headphones", 30., true)));
        sound.present(&mut input);
        assert_eq!(input.pressed, Action::None);
        assert_eq!(input.focus, Action::None);
        assert_eq!(sound.devices, [device("Headphones")]);
        input.focus = Action::Control(REFRESH);
        assert!(sound.stage(interrupted()));
        sound.present(&mut input);
        assert_eq!(input.focus, Action::Control(REFRESH));
        assert!(!sound.enabled(MUTE));
        assert!(sound.devices.is_empty());
    }

    #[test]
    fn foreground_reads_and_the_picker_discard_queued_output_changes() {
        let mut sound = Sound {
            devices: vec![device("Display")],
            output: Some(Ok((70., false))),
            ..Default::default()
        };
        let mut input = Input::default();
        let now = Instant::now();
        for (visible, choosing) in [(false, false), (true, true)] {
            sound.choosing = choosing;
            assert!(sound.stage(sample("Retired", 10., true)));
            assert!(!sound.watch(visible, now));
            sound.present(&mut input);
            assert_eq!(sound.devices, [device("Display")]);
        }
        sound.choosing = false;
        assert!(sound.stage(sample("Retired", 10., true)));
        let (tx, rx) = mpsc::channel();
        sound.pending = Some((Request::Refresh, rx));
        tx.send((sample("New device", 90., false), Interface::default()))
            .unwrap();
        assert!(sound.poll(true));
        sound.present(&mut input);
        assert_eq!(sound.devices, [device("New device")]);
        assert_eq!(sound.output, Some(Ok((90., false))));
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn status_uses_the_rounded_level_and_never_reuses_a_pending_reading() {
        let mut s = Sound::default();
        assert_eq!(s.icon(), None);
        for (percent, expected) in [
            (0., "volume-mute"),
            (0.49, "volume-mute"),
            (0.50, "volume-min"),
            (33.49, "volume-min"),
            (33.50, "volume-02"),
            (66.49, "volume-02"),
            (66.50, "volume-max"),
            (130., "volume-max"),
        ] {
            s.output = Some(Ok((percent, false)));
            assert_eq!(s.icon(), Some(expected));
            s.output = Some(Ok((percent, true)));
            assert_eq!(s.icon(), Some("volume-mute"));
        }
        let (_tx, rx) = mpsc::channel();
        s.pending = Some((Request::Refresh, rx));
        assert_eq!(s.icon(), None);
        s.pending = None;
        s.output = Some(Err("Reading failed"));
        assert_eq!(s.icon(), None);
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn only_the_open_page_shows_its_last_confirmed_status() {
        let mut renderer = Renderer::new().unwrap();
        let mut app = crate::Settings::new();
        for scale in [1., 1.25, 2.] {
            let mut draw = |s: &crate::Settings| {
                let mut frame = renderer.frame(96, 96, scale, Theme::default()).unwrap();
                s.badge(&mut frame, crate::SOUND, 0.);
                frame.pixels
            };
            app.page = crate::GENERAL;
            app.audio.output = Some(Ok((50., true)));
            let generic = draw(&app);
            app.page = crate::SOUND;
            let active = draw(&app);
            app.audio.output = Some(Err("No default device"));
            assert_eq!(draw(&app).data(), generic.data());
            let mut expected = renderer.frame(96, 96, scale, Theme::default()).unwrap();
            expected.rect(Area(17., 5., 26., 26.), R_PILL, SOUND_BADGE, None);
            if expected.status_icon("volume-mute", 19., 7., 21., FILL) {
                assert_eq!(active.data(), expected.pixels.data());
                assert_ne!(active.data(), generic.data());
            } else {
                assert_eq!(active.data(), generic.data());
            }
        }
    }

    #[test]
    fn compact_caption_never_truncates_mute_or_level_in_the_pinned_client() {
        let mut r = Renderer::new().unwrap();
        let f = r.frame(360, 480, 1., Theme::default()).unwrap();
        for labels in [Language::English, Language::German, Language::Turkish] {
            let text = caption(&f, labels, 100., true, 220.);
            assert!(text.contains(&labels.percent(100)));
            assert!(text.ends_with(labels.text("Muted")));
            assert!(f.measure(&text, BODY) <= 220.);
            assert!(caption(&f, labels, 100., true, 410.).starts_with(labels.text("Output volume")));
        }
    }

    #[test]
    fn output_buttons_restore_only_on_the_same_device_and_within_limits() {
        let mut s = Sound {
            devices: vec![device("Display")],
            output: Some(Ok((65., false))),
            ..Default::default()
        };
        let mut i = Input::default();
        for id in [LOWER, RAISE, MUTE] {
            for focus in [Action::Control(id), Action::None, Action::Control(MORE)] {
                let control = Action::Control(id);
                i.focus = focus;
                s.restore = Some(Restore::Output(id, device("Display")));
                s.restore_focus(&mut i);
                let expected = if focus == Action::None {
                    control
                } else {
                    focus
                };
                assert_eq!(i.focus, expected);
                assert!(s.restore.is_none());

                i.focus = focus;
                s.restore = Some(Restore::Output(id, device("Previous")));
                s.restore_focus(&mut i);
                let expected = if focus == control {
                    Action::None
                } else {
                    focus
                };
                assert_eq!(i.focus, expected);
                assert!(s.restore.is_none());
            }
        }
        for (id, percent) in [(LOWER, 0.), (RAISE, 100.)] {
            s.output = Some(Ok((percent, false)));
            s.restore = Some(Restore::Output(id, device("Display")));
            i.focus = Action::Control(id);
            s.restore_focus(&mut i);
            assert_eq!(i.focus, Action::None);
        }
    }

    #[test]
    fn refresh_waits_for_the_reply_and_respects_new_focus() {
        let mut renderer = Renderer::new().unwrap();
        for picker in [false, true] {
            let mut s = Sound {
                output_visible: true,
                choosing: picker,
                ..Default::default()
            };
            let (tx, rx) = mpsc::channel();
            s.pending = Some((Request::Refresh, rx));
            s.restore = Some(Restore::Refresh);
            let mut i = Input::default();
            let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            let mut paint = |s: &mut Sound, i: &mut Input| {
                s.paint(&mut frame, i, (0., 360.), false, false, Language::English);
            };
            paint(&mut s, &mut i);
            assert_eq!(i.focus, Action::None);
            tx.send((sample("Display", 65., false), Interface::default()))
                .unwrap();
            assert!(s.poll(false));
            paint(&mut s, &mut i);
            assert_eq!(i.focus, Action::Control(REFRESH));
            assert!(s.restore.is_none());
            s.restore = Some(Restore::Refresh);
            i.focus = Action::Control(crate::SEARCH);
            paint(&mut s, &mut i);
            assert_eq!(i.focus, Action::Control(crate::SEARCH));
            assert!(s.restore.is_none());
        }
    }

    #[test]
    fn change_output_ignores_modified_space() {
        let mut s = Sound {
            devices: vec![Sink {
                id: 22,
                label: "Display".into(),
                selected: false,
            }],
            ..Default::default()
        };
        let mut i = Input::default();
        i.register(Area(0., 0., 10., 10.), Action::Control(SELECT));
        i.focus = Action::Control(SELECT);
        i.shift = true;
        assert!(!s.key(NamedKey::Space, &mut i));
        i.shift = false;
        i.shortcut = true;
        assert!(!s.key(NamedKey::Space, &mut i));
        assert!(!s.choosing && s.pending.is_none());
    }

    #[test]
    #[cfg(feature = "sdk-preferences")]
    fn space_requires_the_change_button_in_the_presented_frame() {
        let mut s = Sound {
            devices: vec![Sink {
                id: 22,
                label: "Display".into(),
                selected: false,
            }],
            ..Default::default()
        };
        let mut i = Input::default();
        i.focus = Action::Control(SELECT);
        assert!(!s.key(NamedKey::Space, &mut i));
        assert!(!s.choosing);
        i.register(Area(0., 0., 10., 10.), Action::Control(SELECT));
        i.pressed = Action::Control(MUTE);
        assert!(s.key(NamedKey::Space, &mut i));
        assert!(s.choosing && s.pending.is_none());
        assert_eq!(i.pressed, Action::None);
    }

    #[test]
    fn space_follows_picker_focus_and_respects_unavailable_controls() {
        let mut s = Sound {
            devices: (1..=5)
                .map(|id| Sink {
                    id,
                    label: format!("Device {id}"),
                    selected: id == 1,
                })
                .collect(),
            ..Default::default()
        };
        let mut i = Input::default();
        for id in [SELECT, NEXT, BACK] {
            i.register(Area(0., 0., 10., 10.), Action::Control(id));
        }
        i.focus = Action::Control(SELECT);
        i.shortcut = true;
        assert!(!s.key(NamedKey::Space, &mut i));
        assert!(!s.choosing);
        i.shortcut = false;
        assert!(s.key(NamedKey::Space, &mut i));
        assert!(s.choosing);
        i.focus = Action::Control(FIRST_OUTPUT + 1);
        assert!(!s.key(NamedKey::Space, &mut i));
        i.focus = Action::Control(NEXT);
        assert!(s.key(NamedKey::Space, &mut i));
        assert!(s.enabled(PREVIOUS));
        assert!(!s.key(NamedKey::Space, &mut i));
        i.focus = Action::Control(BACK);
        assert!(s.key(NamedKey::Space, &mut i));
        assert!(!s.choosing && s.pending.is_none());
        assert_eq!(i.focus, Action::Control(SELECT));
    }

    #[test]
    fn chooser_pages_only_offer_visible_noncurrent_devices() {
        let mut s = Sound {
            output_visible: true,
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
            s.paint(
                &mut f,
                &mut input,
                (left, width - left),
                false,
                false,
                Language::English,
            );
            assert_eq!(input.hit(width - 56., 260.), Action::Control(SELECT));
            #[cfg(feature = "sdk-preferences")]
            assert_eq!(input.hit(left + 48., 273.), Action::Control(LEVEL));
            s.activate(SELECT);
            assert!(!s.enabled(LOWER));
            assert!(!s.enabled(FIRST_OUTPUT + 1));
            s.paint(
                &mut f,
                &mut input,
                (left, width - left),
                false,
                false,
                Language::English,
            );
            assert_eq!(input.hit(left + 60., 120.), Action::None);
            assert!(!s.enabled(FIRST_OUTPUT));
            assert!(s.enabled(FIRST_OUTPUT + 1));
            assert!(!s.enabled(FIRST_OUTPUT + 4));
            assert_eq!(
                input.hit(left + 60., 168.),
                Action::Control(FIRST_OUTPUT + 1)
            );
            s.key(NamedKey::PageDown, &mut input);
            assert!(!s.enabled(FIRST_OUTPUT) && !s.enabled(FIRST_OUTPUT + 1));
            let mut input = Input::default();
            s.paint(
                &mut f,
                &mut input,
                (left, width - left),
                false,
                false,
                Language::English,
            );
            assert!(s.enabled(FIRST_OUTPUT) && !s.enabled(FIRST_OUTPUT + 1));
            assert_eq!(s.picker.output(FIRST_OUTPUT, &s.devices).unwrap().id, 5);
            s.key(NamedKey::PageUp, &mut input);
            assert!(!s.enabled(PREVIOUS) && !s.enabled(FIRST_OUTPUT));
            assert!(s.key(NamedKey::Escape, &mut input));
            assert!(!s.choosing);
            assert_eq!(input.focus, Action::Control(SELECT));
            let mut busy = Input::default();
            s.paint(
                &mut f,
                &mut busy,
                (left, width - left),
                true,
                false,
                Language::English,
            );
            assert_eq!(busy.hit(width - 56., 260.), Action::None);
            assert_eq!(busy.hit(left + 48., 307.), Action::None);
            assert_eq!(busy.hit(left + 48., 273.), Action::None);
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
        s.pending = Some((Request::Refresh, rx));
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
    #[cfg(feature = "sdk-preferences")]
    fn slider_needs_a_named_default_and_a_real_change() {
        let mut s = Sound {
            output: Some(Ok((52., false))),
            ..Default::default()
        };
        assert!(!s.enabled(LEVEL));
        s.devices.push(Sink {
            id: 6,
            label: "Display".into(),
            selected: true,
        });
        assert!(s.enabled(LEVEL));
        let mut i = Input::default();
        assert!(!s.key(NamedKey::Home, &mut i));
        s.set_level(52);
        s.control(LEVEL, &mut i);
        assert!(s.pending.is_none());
        i.focus = Action::Control(LEVEL);
        s.output = Some(Ok((98., true)));
        assert!(s.key(NamedKey::Home, &mut i));
        assert!(s.key(NamedKey::ArrowLeft, &mut i));
        assert!(s.pending.is_none());
        s.choosing = true;
        assert!(!s.key(NamedKey::ArrowRight, &mut i));
        assert!(s.pending.is_none());
    }

    #[test]
    fn absent_audio_has_no_mutating_targets() {
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
        let mut s = Sound {
            output_visible: true,
            output: Some(Err("Offline")),
            ..Default::default()
        };
        let mut i = Input::default();
        s.paint(&mut f, &mut i, (0., 360.), false, false, Language::English);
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
