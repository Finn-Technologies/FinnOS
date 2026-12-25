//! Adjust only named backlights. Keep the kernel inventory available even
//! when the unprivileged brightness helper cannot report a usable level.
use crate::{i18n::Language, probe};
use finn_native::{
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub const OPEN: usize = 190;
pub const CLOSE: usize = OPEN + 1;
const REFRESH: usize = OPEN + 2;
const PREV: usize = OPEN + 3;
const NEXT: usize = OPEN + 4;
const FIRST: usize = OPEN + 5;
const PAGE: usize = 4;
const LIMIT: usize = 32;
const BAD: &str = "Invalid backlight response";
const ABSENT: &str = "Brightness unavailable";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Light {
    name: String,
    value: u32,
    max: u32,
}

impl Light {
    fn percent(&self, level: u32) -> u32 {
        ((u64::from(level) * 100 + u64::from(self.max) / 2) / u64::from(self.max)) as u32
    }

    fn level(&self, pos: f32) -> u32 {
        // Never turn the backlight off. Quantize to actual hardware steps.
        let percent = (pos * 100.).round().clamp(1., 100.) as u64;
        (((percent * u64::from(self.max) + 50) / 100) as u32).max(1)
    }

    fn adjust(&self, key: NamedKey) -> Option<u32> {
        let step = self.max.div_ceil(20);
        Some(match key {
            NamedKey::ArrowLeft => self
                .value
                .saturating_sub(step)
                .max(self.level(0.))
                .min(self.value),
            NamedKey::ArrowRight => self
                .value
                .saturating_add(step)
                .clamp(self.level(0.), self.max),
            NamedKey::Home => self.level(0.),
            NamedKey::End => self.max,
            _ => return None,
        })
    }
}

type Lights = Result<Vec<Light>, &'static str>;

fn parse(text: &str) -> Lights {
    let mut lights = Vec::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let mut columns = line.split(',');
        let name = columns.next().ok_or(BAD)?;
        // The helper interprets its device argument as a glob. Accept only
        // literal identifiers, even when the output came from a local tool.
        if name.is_empty()
            || name.len() > 255
            || matches!(name, "." | "..")
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-._:".contains(&c))
            || columns.next() != Some("backlight")
            || lights.len() == LIMIT
        {
            return Err(BAD);
        }
        let number = |s: Option<&str>| s.and_then(|s| s.parse::<u32>().ok()).ok_or(BAD);
        let value = number(columns.next())?;
        let percent = number(columns.next().and_then(|s| s.strip_suffix('%')))?;
        let max = number(columns.next())?;
        let light = Light {
            name: name.to_owned(),
            value,
            max,
        };
        if columns.next().is_some()
            || max == 0
            || max > i32::MAX as u32
            || value > max
            || percent > 100
            || percent.abs_diff(light.percent(value)) > 1
        {
            return Err(BAD);
        }
        lights.push(light);
    }
    lights.sort_by(|a, b| a.name.cmp(&b.name));
    if lights.windows(2).any(|w| w[0].name == w[1].name) {
        return Err(BAD);
    }
    if lights.is_empty() {
        return Err(ABSENT);
    }
    Ok(lights)
}

fn read() -> Lights {
    parse(&probe::run(
        "brightnessctl",
        &["--class=backlight", "--machine-readable", "--list"],
        ABSENT,
    )?)
}

fn save(light: Light, level: u32) -> Lights {
    if !(light.level(0.)..=light.max).contains(&level) || !read()?.contains(&light) {
        return Err("Backlight changed. Refresh and try again.");
    }
    probe::run(
        "brightnessctl",
        &[
            "--class=backlight",
            &format!("--device={}", light.name),
            "--quiet",
            "set",
            &level.to_string(),
        ],
        "Cannot change brightness. Refresh to retry.",
    )?;
    let after = read()?;
    if !after.contains(&Light {
        value: level,
        ..light
    }) {
        return Err("Level unconfirmed. Refresh to check.");
    }
    Ok(after)
}

#[derive(Default)]
pub struct Panel {
    pub visible: bool,
    lights: Vec<Light>,
    pending: Option<Receiver<Lights>>,
    error: Option<&'static str>,
    restore: Option<String>,
    offset: usize,
}

impl Panel {
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn available(&self) -> bool {
        self.lights.iter().any(|l| l.max > 1)
    }

    pub fn refresh(&mut self) {
        if !self.pending() {
            self.lights.clear();
            self.restore = None;
            self.offset = 0;
            self.start(read);
        }
    }

    fn start(&mut self, action: impl FnOnce() -> Lights + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.error = None;
        std::thread::spawn(move || {
            let _ = tx.send(action());
        });
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return false,
            Err(_) => Err("Backlight request interrupted"),
        };
        self.pending = None;
        match result {
            Ok(lights) => {
                self.lights = lights;
                if let Some(n) = self
                    .restore
                    .as_ref()
                    .and_then(|name| self.lights.iter().position(|l| l.name == *name))
                {
                    self.offset = n / PAGE * PAGE;
                }
            }
            Err(error) => {
                self.error = Some(error);
                self.lights.clear();
                self.restore = None;
                self.offset = 0;
            }
        }
        true
    }

    fn slider(&self, id: usize) -> Option<&Light> {
        let n = id.checked_sub(FIRST)?;
        if !self.visible || self.pending() || !(self.offset..self.offset + PAGE).contains(&n) {
            return None;
        }
        self.lights.get(n).filter(|light| light.max > 1)
    }

    fn set(&mut self, id: usize, level: u32) {
        let Some(light) = self.slider(id).cloned() else {
            return;
        };
        if level != light.value {
            self.restore = Some(light.name.clone());
            self.start(move || save(light, level));
        }
    }

    pub fn activate(&mut self, id: usize, input: &mut Input) {
        if id == CLOSE && self.visible {
            self.visible = false;
            input.focus = Action::Control(OPEN);
            return;
        }
        if self.pending() {
            return;
        }
        if !self.visible {
            if id == OPEN && self.available() {
                self.visible = true;
                input.focus = Action::None;
                self.refresh();
            }
        } else {
            match id {
                REFRESH => self.refresh(),
                PREV => self.offset = self.offset.saturating_sub(PAGE),
                NEXT if self.offset + PAGE < self.lights.len() => self.offset += PAGE,
                _ => {
                    if let (Some(light), Some(pos)) = (self.slider(id), input.slider_fraction(id)) {
                        self.set(id, light.level(pos));
                    }
                }
            }
        }
    }

    pub fn key(&mut self, key: NamedKey, i: &mut Input) -> bool {
        if !self.visible {
            return false;
        }
        match key {
            NamedKey::Escape => self.activate(CLOSE, i),
            NamedKey::F5 => self.activate(REFRESH, i),
            NamedKey::PageUp => self.activate(PREV, i),
            NamedKey::PageDown => self.activate(NEXT, i),
            _ => {
                let Action::Control(id) = i.focus else {
                    return false;
                };
                let Some(level) = self.slider(id).and_then(|l| l.adjust(key)) else {
                    return false;
                };
                self.set(id, level);
            }
        }
        true
    }

    pub fn paint(
        &mut self,
        f: &mut Frame,
        i: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        labels: Language,
    ) {
        let x = left + SP_3;
        let w = width - SP_6;
        let active = !busy && !self.pending();
        if !self.visible {
            if self.available() {
                i.button_enabled(
                    f,
                    Area(x + w - 121., 402., 121., 36.),
                    OPEN,
                    labels.text("Brightness…"),
                    false,
                    active,
                );
            }
            return;
        }
        f.label(labels.text("Brightness"), x, 78., SECTION, w, WINDOW_INK);
        let status = if self.pending() {
            if self.restore.is_some() {
                "Setting brightness…"
            } else {
                "Reading backlights…"
            }
        } else {
            self.error
                .unwrap_or("Adjust the backlight for each device.")
        };
        f.label(
            labels.text(status),
            x,
            106.,
            LABEL,
            w,
            if self.error.is_some() {
                DANGER
            } else {
                WINDOW_CAPTION
            },
        );
        for (n, light) in self.lights.iter().enumerate().skip(self.offset).take(PAGE) {
            let y = 122. + (n - self.offset) as f32 * 65.;
            let id = FIRST + n;
            let enabled = active && light.max > 1;
            if enabled && self.restore.as_ref() == Some(&light.name) && i.focus == Action::None {
                i.focus = Action::Control(id);
            }
            f.card(Area(x, y, w, 60.), false);
            f.label(&light.name, x + SP_3, y + 16., BODY, w - 94., WINDOW_INK);
            let pos = i.slider(
                f,
                Area(x + SP_2, y + 26., w - 2. * SP_2, 32.),
                id,
                light.value as f32 / light.max as f32,
                enabled,
            );
            let level = if enabled && i.slider_fraction(id).is_some() {
                light.level(pos)
            } else {
                light.value
            };
            let label = labels.percent(light.percent(level));
            let tw = f.measure(&label, LABEL);
            f.label(
                &label,
                x + w - SP_3 - tw,
                y + 16.,
                LABEL,
                tw.ceil(),
                WINDOW_CAPTION,
            );
        }
        if active {
            self.restore = None;
        }
        let cell = (w - 18.) / 4.;
        let reload = if f.measure(labels.text("Refresh"), LABEL) <= cell - 8. {
            "Refresh"
        } else {
            "Reload"
        };
        for (n, (id, title, enabled)) in [
            (CLOSE, "Done", !busy),
            (PREV, "Previous", active && self.offset > 0),
            (
                NEXT,
                "Next",
                active && self.offset + PAGE < self.lights.len(),
            ),
            (REFRESH, reload, active),
        ]
        .into_iter()
        .enumerate()
        {
            if enabled {
                i.button(
                    f,
                    Area(x + (cell + 6.) * n as f32, 397., cell, 36.),
                    id,
                    labels.text(title),
                    false,
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn only_literal_unique_backlight_names_and_consistent_levels_are_accepted() {
        let sample = "amdgpu_bl1,backlight,630,52%,1200\nacpi_video0,backlight,1,50%,2\n";
        let lights = parse(sample).unwrap();
        assert_eq!(lights[0].name, "acpi_video0");
        assert_eq!(lights[1].value, 630);
        assert_eq!(lights[1].percent(630), 53);
        assert!(parse(&sample.repeat(2)).is_err());
        for invalid in [
            "", ".", "..", "x*", "[0-9]", "a?", "../gpu", "x\\0", "x,y", "a\tb",
        ] {
            assert!(parse(&format!("{invalid},backlight,40,40%,100")).is_err());
        }
        for row in [
            "",
            "a,leds,40,40%,100",
            "b,backlight,40,40,100",
            "b,backlight,40,40%,100,extra",
            "c,backlight,35,9%,100",
            "d,backlight,200,100%,100",
            "e,backlight,0,0%,0",
            "f,backlight,0,0%,4294967295",
        ] {
            assert!(parse(row).is_err());
        }
        let many = (0..=LIMIT)
            .map(|n| format!("dev{n},backlight,0,0%,1\n"))
            .collect::<String>();
        assert!(parse(&many).is_err());
    }

    #[test]
    fn keyboard_and_pointer_round_to_hardware_steps_and_preserve_a_nonzero_floor() {
        for max in [2, 3, 98, 100, 1200, 65535, i32::MAX as u32] {
            let mut light = Light {
                name: "Panel".into(),
                value: 0,
                max,
            };
            assert_eq!(light.adjust(NamedKey::ArrowLeft), Some(0));
            assert_eq!(light.adjust(NamedKey::Home), Some(light.level(0.)));
            assert_eq!(light.adjust(NamedKey::End), Some(max));
            let mut last = 0;
            for n in 0..=100 {
                light.value = light.level(n as f32 / 100.);
                assert!((1..=max).contains(&light.value) && light.value >= last);
                assert!(light.adjust(NamedKey::ArrowLeft).unwrap() <= light.value);
                assert!(light.adjust(NamedKey::ArrowRight).unwrap() >= light.value);
                last = light.value;
            }
            assert_eq!(last, max);
        }
    }

    #[test]
    fn offscreen_unavailable_and_pending_controls_cannot_be_activated() {
        let mut panel = Panel::default();
        let mut r = Renderer::new().unwrap();
        let mut input = Input::default();
        let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
        panel.paint(&mut f, &mut input, 0., 360., false, Language::English);
        assert_eq!(input.hit(290., 420.), Action::None);
        panel.lights = (0..6)
            .map(|n| Light {
                name: format!("Device {n}"),
                value: 1,
                max: if n == 1 { 1 } else { 2 },
            })
            .collect();
        panel.paint(&mut f, &mut input, 0., 360., false, Language::German);
        assert_eq!(input.hit(290., 420.), Action::Control(OPEN));
        assert!(panel.slider(FIRST).is_none());
        panel.visible = true;
        input.chrome(&mut f, 360.);
        panel.paint(&mut f, &mut input, 0., 360., false, Language::German);
        assert_eq!(input.hit(180., 164.), Action::Control(FIRST));
        assert_eq!(input.hit(180., 229.), Action::None);
        assert!(panel.slider(FIRST + PAGE).is_none());
        panel.key(NamedKey::PageDown, &mut input);
        panel.key(NamedKey::PageDown, &mut input);
        assert_eq!(panel.offset, PAGE);
        assert!(panel.slider(FIRST).is_none());
        assert!(panel.slider(FIRST + PAGE).is_some());
        panel.set(FIRST + PAGE, 1);
        assert!(panel.pending.is_none());
        let (tx, rx) = mpsc::channel();
        panel.pending = Some(rx);
        input.chrome(&mut f, 360.);
        panel.paint(&mut f, &mut input, 0., 360., false, Language::Turkish);
        assert_eq!(input.hit(180., 164.), Action::None);
        assert!(panel.slider(FIRST + PAGE).is_none());
        drop(tx);
        assert!(panel.poll());
        assert!(!panel.available() && panel.error.is_some());
    }
}
