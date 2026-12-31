//! Adjust only named backlights. Keep the kernel inventory available even
//! when the unprivileged brightness helper cannot report a usable level.
use crate::{choice_list::ChoiceList, i18n::Language, probe};
use finn_native::{
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

pub const OPEN: usize = 190;
pub const CLOSE: usize = OPEN + 1;
const REFRESH: usize = OPEN + 2;
const PREV: usize = OPEN + 3;
const NEXT: usize = OPEN + 4;
const FIRST: usize = OPEN + 5;
const LIMIT: usize = 32;
const BAD: &str = "Invalid backlight response";
const ABSENT: &str = "Brightness unavailable";
const INTERRUPTED: &str = "Backlight request interrupted";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    #[default]
    Display,
    Keyboard,
}

impl Kind {
    fn class(self) -> &'static str {
        match self {
            Self::Display => "backlight",
            Self::Keyboard => "leds",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Light {
    kind: Kind,
    name: String,
    value: u32,
    max: u32,
}

impl Light {
    fn adjustable(&self) -> bool {
        self.kind == Kind::Keyboard || self.max > 1
    }

    fn onboard(&self) -> bool {
        matches!(
            self.name.as_str(),
            "kbd_backlight" | "apple::kbd_backlight" | "white:kbd_backlight"
        )
    }

    fn percent(&self, level: u32) -> u32 {
        ((u64::from(level) * 100 + u64::from(self.max) / 2) / u64::from(self.max)) as u32
    }

    fn level(&self, pos: f32) -> u32 {
        // A keyboard can turn off. Always keep a display visible.
        let floor = u32::from(self.kind == Kind::Display);
        let percent = (pos * 100.).round().clamp(floor as f32, 100.) as u64;
        (((percent * u64::from(self.max) + 50) / 100) as u32).max(floor)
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

fn parse(kind: Kind, text: &str) -> Lights {
    let mut lights = Vec::new();
    for line in text.lines().filter(|line| !line.is_empty()) {
        let mut columns = line.split(',');
        let name = columns.next().ok_or(BAD)?;
        // Match the system library's keyboard LEDs only. Caps Lock,
        // radio indicators and other lights must never become targets.
        if kind == Kind::Keyboard && name != "kbd_backlight" && !name.ends_with(":kbd_backlight") {
            continue;
        }
        // The helper interprets its device argument as a glob. Accept only
        // literal identifiers, even when the output came from a local tool.
        if name.is_empty()
            || name.len() > 255
            || matches!(name, "." | "..")
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"-._:".contains(&c))
            || columns.next() != Some(kind.class())
            || lights.len() == LIMIT
        {
            return Err(BAD);
        }
        let number = |s: Option<&str>| s.and_then(|s| s.parse::<u32>().ok()).ok_or(BAD);
        let value = number(columns.next())?;
        let percent = number(columns.next().and_then(|s| s.strip_suffix('%')))?;
        let max = number(columns.next())?;
        let light = Light {
            kind,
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
    if kind == Kind::Keyboard {
        // As in read_keyboard_light, show the onboard device before
        // higher-resolution USB keyboards. Keep the name tie-break.
        lights.sort_by_key(|l| std::cmp::Reverse((l.onboard(), l.max)));
    }
    Ok(lights)
}

fn read(kind: Kind) -> Lights {
    parse(
        kind,
        &probe::run(
            "brightnessctl",
            &[
                &format!("--class={}", kind.class()),
                "--machine-readable",
                "--list",
            ],
            ABSENT,
        )?,
    )
}

fn save(light: Light, level: u32) -> Lights {
    if !light.adjustable()
        || !(light.level(0.)..=light.max).contains(&level)
        || !read(light.kind)?.contains(&light)
    {
        return Err("Backlight changed. Refresh and try again.");
    }
    probe::run(
        "brightnessctl",
        &[
            &format!("--class={}", light.kind.class()),
            &format!("--device={}", light.name),
            "--quiet",
            "set",
            &level.to_string(),
        ],
        "Cannot change brightness. Refresh to retry.",
    )?;
    let after = read(light.kind)?;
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
    kind: Kind,
    lights: Vec<Light>,
    pending: Option<Receiver<Lights>>,
    samples: crate::sampling::Sampler<Lights>,
    incoming: Option<Lights>,
    retry_required: bool,
    error: Option<&'static str>,
    restore: Option<String>,
    rows: ChoiceList<FIRST, 60, 5>,
}

impl Panel {
    pub fn keyboard() -> Self {
        Self {
            kind: Kind::Keyboard,
            ..Self::default()
        }
    }

    #[cfg(test)]
    pub fn lit_keyboard() -> Self {
        Self {
            lights: parse(Kind::Keyboard, "kbd_backlight,leds,1,33%,3").unwrap(),
            ..Self::keyboard()
        }
    }

    #[cfg(test)]
    pub fn waiting_keyboard() -> Self {
        Self {
            pending: Some(mpsc::channel().1),
            ..Self::keyboard()
        }
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn saving(&self) -> bool {
        self.pending() && self.restore.is_some()
    }

    pub fn work_pending(&self) -> bool {
        self.pending() || self.samples.pending()
    }

    pub fn available(&self) -> bool {
        self.lights.iter().any(Light::adjustable)
    }

    pub fn refresh(&mut self) {
        if !self.pending() {
            self.lights.clear();
            self.restore = None;
            self.rows.reset();
            let kind = self.kind;
            self.start(move || read(kind));
        }
    }

    fn start(&mut self, action: impl FnOnce() -> Lights + Send + 'static) {
        self.samples = Default::default();
        self.incoming = None;
        self.retry_required = false;
        // A fast reply can arrive before the disabled frame was drawn.
        self.rows.invalidate();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.error = None;
        std::thread::spawn(move || {
            let _ = tx.send(action());
        });
    }

    fn watch(&mut self, visible: bool, now: Instant) -> bool {
        let query: fn() -> Lights = match self.kind {
            Kind::Display => || read(Kind::Display),
            Kind::Keyboard => || read(Kind::Keyboard),
        };
        let active = visible && self.visible && !self.pending() && !self.retry_required;
        if !active {
            self.incoming = None;
        }
        let Some(result) = self.samples.poll(active.then_some(query), now) else {
            return false;
        };
        self.stage(result.unwrap_or(Err(INTERRUPTED)))
    }

    fn stage(&mut self, result: Lights) -> bool {
        let changed = match &result {
            Ok(lights) => self.error.is_some() || *lights != self.lights,
            Err(message) => self.error != Some(*message),
        };
        self.incoming = changed.then_some(result);
        changed
    }

    pub fn poll(&mut self, visible: bool) -> bool {
        let changed = self.watch(visible, Instant::now());
        let Some(rx) = &self.pending else {
            return changed;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Empty) => return false,
            Err(_) => Err(INTERRUPTED),
        };
        self.pending = None;
        // Do not let a periodic read erase a failed or unconfirmed edit.
        self.retry_required = self.restore.is_some() && result.is_err();
        self.install(result);
        true
    }

    fn present(&mut self, input: &mut Input) {
        let Some(result) = self.incoming.take() else {
            return;
        };
        // Resolve focus against the old list before reusing its row IDs.
        // An unrelated change need not interrupt another device's drag.
        let next = result.as_deref().unwrap_or_default();
        let collapsed = next.len() <= crate::choice_list::PAGE && self.rows.previous();
        let replaced = |id| {
            (matches!(id, PREV | NEXT) && next.len() != self.lights.len())
                || self
                    .rows
                    .index(id)
                    .is_some_and(|n| collapsed || next.get(n) != self.lights.get(n))
        };
        let focus = match input.focus {
            Action::Control(id) if replaced(id) => self.slider(id).map(|l| l.name.clone()),
            _ => None,
        };
        input.forget_buttons(replaced);
        if collapsed {
            self.rows.reset();
        }
        self.restore = focus;
        self.install(result);
    }

    fn install(&mut self, result: Lights) {
        match result {
            Ok(lights) => {
                self.error = None;
                self.lights = lights;
                // When hot-unplug removes the current page, return to
                // the last available device instead of showing a blank list.
                if self.rows.whole_rows().start >= self.lights.len() {
                    self.rows.return_to(self.lights.len().saturating_sub(1));
                }
                if let Some(n) = self
                    .restore
                    .as_ref()
                    .and_then(|name| self.lights.iter().position(|l| l.name == *name))
                {
                    if !self.rows.whole_rows().contains(&n) {
                        self.rows.return_to(n);
                    }
                }
            }
            Err(error) => {
                self.error = Some(error);
                self.lights.clear();
                self.restore = None;
                self.rows.reset();
            }
        }
    }

    pub fn scroll_by(&mut self, at: (f32, f32), distance: f32, i: &Input) -> bool {
        self.visible && !self.pending() && self.rows.scroll_by(at, distance, self.lights.len(), i)
    }

    fn slider(&self, id: usize) -> Option<&Light> {
        let n = self.rows.index(id)?;
        if !self.visible || self.pending() || !self.rows.fully_visible(n) {
            return None;
        }
        let light = self.lights.get(n).filter(|light| light.adjustable())?;
        // A pointer release may arrive between the query and the paint.
        if let Some(next) = &self.incoming {
            if next.as_ref().ok().and_then(|lights| lights.get(n)) != Some(light) {
                return None;
            }
        }
        Some(light)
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
                PREV if self.rows.previous() => self.rows.page(false),
                NEXT if self.rows.next(self.lights.len()) => self.rows.page(true),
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
            NamedKey::Space => {
                // Footer buttons only. Space must never move a slider.
                let Some(id) = i.choice_key(key, CLOSE..FIRST) else {
                    return false;
                };
                self.activate(id, i);
            }
            _ => {
                if i.shift || i.shortcut {
                    return false;
                }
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
        self.present(i);
        let x = left + SP_3;
        let w = width - SP_6;
        let active = !busy && !self.pending();
        if !self.visible {
            if self.available() && self.kind == Kind::Display {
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
        let heading = match self.kind {
            Kind::Display => "Brightness",
            Kind::Keyboard => "Keyboard brightness",
        };
        f.label(labels.text(heading), x, 78., SECTION, w, WINDOW_INK);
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
        // Never adjust hardware from a cropped row. In particular, the
        // entire track can be visible after its device name scrolls away.
        let full = self.rows.whole_rows();
        self.rows.paint(
            f,
            i,
            (x, 122., w),
            self.lights.len(),
            !active,
            |f, i, area @ Area(x, y, w, _), n, control| {
                let light = &self.lights[n];
                let id = control.unwrap_or(FIRST);
                let enabled = control.is_some() && full.contains(&n) && light.adjustable();
                if enabled && self.restore.as_ref() == Some(&light.name) && i.focus == Action::None
                {
                    i.focus = Action::Control(id);
                }
                f.card(area, false);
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
            },
        );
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
            (PREV, "Previous", active && self.rows.previous()),
            (NEXT, "Next", active && self.rows.next(self.lights.len())),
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
    use crate::choice_list::PAGE;
    use finn_native::{Renderer, Theme};

    #[test]
    fn editor_space_rechecks_the_backlight_after_paint() {
        use crate::{Settings, DISPLAY};
        use finn_native::window::{Client, Key};

        let mut s = Settings::new();
        s.page = DISPLAY;
        s.brightness = sample(Kind::Display);
        s.brightness.visible = false;
        let mut i = Input::default();
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
        s.paint(&mut f, &mut i, 360., 480.);
        i.focus = i.hit(300., 422.);
        assert_eq!(i.focus, Action::Control(OPEN));
        let lights = std::mem::take(&mut s.brightness.lights);
        let space = Key::Named(NamedKey::Space);
        s.key(&space, &mut i);
        assert!(!s.brightness.visible);
        s.brightness.lights = lights;
        s.key(&space, &mut i);
        assert!(s.brightness.visible && s.brightness.pending());
        assert!(!s.brightness.saving());
        assert_eq!(i.focus, Action::None);
    }

    #[test]
    fn display_search_cancels_a_late_backlight_and_ignores_pending_writes() {
        use crate::{navigation, Settings, DISPLAY, SEARCH};
        use finn_native::window::{Client, Key};

        let mut renderer = Renderer::new().unwrap();
        for case in ["absent", "escape", "back", "focus", "write", "other"] {
            let mut settings = Settings::new();
            let (tx, rx) = mpsc::channel();
            settings.brightness.pending = Some(rx);
            if case == "write" {
                settings.brightness.restore = Some("panel".into());
            }
            let mut input = Input::default();
            settings.key(&Key::Character("Brightness".into()), &mut input);
            settings.key(&Key::Named(NamedKey::Enter), &mut input);
            assert_eq!(settings.page, DISPLAY);
            assert_eq!(settings.pending_panel.is_some(), case != "write");
            let mut frame = renderer.frame(800, 500, 1., Theme::default()).unwrap();
            settings.paint(&mut frame, &mut input, 800., 500.);
            assert!(!settings.brightness.visible);
            match case {
                "escape" => settings.key(&Key::Named(NamedKey::Escape), &mut input),
                "back" => settings.activate(navigation::BACK, &mut input),
                "focus" => input.focus = Action::Control(SEARCH),
                "other" => settings.activate(crate::scale::OPEN, &mut input),
                _ => {}
            }
            let lights = if case == "absent" {
                Err(ABSENT)
            } else {
                parse(Kind::Display, "panel,backlight,40,40%,100")
            };
            assert!(tx.send(lights).is_ok());
            assert!(settings.brightness.poll(true));
            settings.paint(&mut frame, &mut input, 800., 500.);
            assert!(settings.pending_panel.is_none(), "{case}");
            assert!(!settings.brightness.visible, "{case}");
            assert_eq!(settings.page, DISPLAY);
            assert_eq!(settings.scale.visible, case == "other");
            assert_eq!(settings.brightness.available(), case != "absent");
            if case == "focus" {
                assert_eq!(input.focus, Action::Control(SEARCH));
            }
        }
    }

    #[test]
    fn only_literal_unique_backlight_names_and_consistent_levels_are_accepted() {
        let parse = |text: &str| super::parse(Kind::Display, text);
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
    fn keyboard_inventory_excludes_indicators_and_orders_onboard_lights_first() {
        let leds = |text: &str| parse(Kind::Keyboard, text);
        let indicators =
            "input1::capslock,leds,1,100%,1\nwlan0,leds,1,100%,1\nnotkbd_backlight,leds,2,50%,4\n";
        assert_eq!(leds(indicators), Err(ABSENT));
        let rows = "usb::kbd_backlight,leds,10,10%,100\napple::kbd_backlight,leds,0,0%,1\nkbd_backlight,leds,1,33%,3\n";
        let devices = leds(&format!("{indicators}{rows}")).unwrap();
        assert_eq!(devices.len(), 3);
        assert_eq!(devices[0].name, "kbd_backlight");
        assert_eq!(devices[1].name, "apple::kbd_backlight");
        assert_eq!(devices[2].name, "usb::kbd_backlight");
        assert_eq!(leds(&rows.repeat(2)), Err(BAD));
        assert_eq!(leds("kbd_backlight,backlight,0,0%,1"), Err(BAD));
        for name in [
            "../x:kbd_backlight",
            "*:kbd_backlight",
            "?:kbd_backlight",
            "[0]:kbd_backlight",
        ] {
            assert_eq!(leds(&format!("{name},leds,1,100%,1")), Err(BAD));
        }
        assert!(leds("white:kbd_backlight,leds,0,0%,10").unwrap()[0].onboard());
    }

    #[test]
    fn only_keyboards_allow_zero_and_a_single_on_step() {
        let mut light = parse(Kind::Keyboard, "kbd_backlight,leds,1,100%,1")
            .unwrap()
            .remove(0);
        assert!(light.adjustable());
        assert_eq!(light.adjust(NamedKey::ArrowLeft), Some(0));
        assert_eq!(light.adjust(NamedKey::Home), Some(0));
        assert_eq!(light.level(0.49), 0);
        assert_eq!(light.level(0.5), 1);
        light.value = 0;
        assert_eq!(light.adjust(NamedKey::ArrowRight), Some(1));
        light.max = 3;
        assert_eq!(light.level(0.5), 2);
        assert_eq!(light.adjust(NamedKey::End), Some(3));
        light.kind = Kind::Display;
        light.max = 1;
        assert!(!light.adjustable());
        assert_eq!(light.level(0.), 1);
    }

    #[test]
    fn keyboard_and_pointer_round_to_hardware_steps_and_preserve_a_nonzero_floor() {
        for max in [2, 3, 98, 100, 1200, 65535, i32::MAX as u32] {
            let mut light = Light {
                kind: Kind::Display,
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

    fn sample(kind: Kind) -> Panel {
        Panel {
            visible: true,
            kind,
            lights: (0..7)
                .map(|n| Light {
                    kind,
                    name: format!("Device {n}"),
                    value: n * 10,
                    max: 100,
                })
                .collect(),
            ..Panel::default()
        }
    }

    fn draw(panel: &mut Panel, input: &mut Input, r: &mut Renderer, busy: bool) {
        let mut f = r.frame(450, 600, 1.25, Theme::default()).unwrap();
        input.chrome(&mut f, 360.);
        panel.paint(&mut f, input, 0., 360., busy, Language::German);
    }

    #[test]
    fn display_modifier_leaves_both_kinds_of_backlight_alone() {
        use NamedKey::{ArrowLeft, ArrowRight, End, Home};
        let mut r = Renderer::new().unwrap();
        for kind in [Kind::Display, Kind::Keyboard] {
            let mut panel = sample(kind);
            let mut i = Input::default();
            for key in [End, ArrowRight, Home, ArrowLeft] {
                // Test at the matching endpoint. An accidental adjustment
                // here must never issue a real brightness request.
                let light = &mut panel.lights[0];
                light.value = if matches!(key, End | ArrowRight) {
                    light.max
                } else {
                    light.level(0.)
                };
                draw(&mut panel, &mut i, &mut r, false);
                i.focus = Action::Control(FIRST);
                for (shift, shortcut) in [(true, false), (false, true), (true, true)] {
                    i.shift = shift;
                    i.shortcut = shortcut;
                    assert!(!panel.key(key, &mut i));
                }
                i.shift = false;
                i.shortcut = false;
                assert!(panel.key(key, &mut i));
                assert_eq!(i.focus, Action::Control(FIRST));
                assert!(!panel.pending());
            }
        }
    }

    #[test]
    fn editor_space_pages_and_reloads_both_light_lists_without_setting_levels() {
        let mut r = Renderer::new().unwrap();
        for kind in [Kind::Display, Kind::Keyboard] {
            let mut panel = sample(kind);
            for id in [NEXT, PREV, REFRESH, CLOSE] {
                let mut i = Input::default();
                draw(&mut panel, &mut i, &mut r, false);
                i.focus = Action::Control(FIRST);
                assert!(!panel.key(NamedKey::Space, &mut i));
                i.focus = Action::Control(id);
                i.pressed = Action::Control(FIRST);
                assert!(panel.key(NamedKey::Space, &mut i));
                assert_eq!(i.pressed, Action::None);
                assert_eq!(panel.rows.offset(), if id == NEXT { PAGE } else { 0 });
                assert_eq!(panel.visible, id != CLOSE);
                assert_eq!(panel.pending(), matches!(id, REFRESH | CLOSE));
                assert!(!panel.saving());
            }
        }
    }

    #[test]
    fn external_updates_keep_unchanged_tracks_and_disarm_replaced_ones() {
        let mut r = Renderer::new().unwrap();
        for kind in [Kind::Display, Kind::Keyboard] {
            let mut panel = sample(kind);
            let mut i = Input::default();
            draw(&mut panel, &mut i, &mut r, false);
            assert!(panel.scroll_by((180., 205.), 24., &i));
            draw(&mut panel, &mut i, &mut r, false);
            let id = FIRST + 1;
            let held = Action::Control(id);
            i.pressed = held;
            i.focus = held;
            let mut lights = panel.lights.clone();
            assert!(!panel.stage(Ok(lights.clone())));
            lights[2].value = 45;
            assert!(panel.stage(Ok(lights.clone())));
            assert!(panel.slider(id).is_some());
            draw(&mut panel, &mut i, &mut r, false);
            assert_eq!(i.pressed, held);
            assert_eq!(i.focus, held);
            lights[1].value = 87;
            assert!(panel.stage(Ok(lights.clone())));
            // A release before repaint still refers to the previous value.
            panel.set(id, 100);
            assert!(!panel.work_pending());
            assert!(panel.slider(id).is_none());
            draw(&mut panel, &mut i, &mut r, false);
            assert_eq!(i.pressed, Action::None);
            assert_eq!(i.focus, held);
            assert_eq!(panel.slider(id).unwrap().value, 87);
            assert_eq!(i.hit(180., 205.), held);
            assert_eq!(i.hit(180., 140.), Action::None);
            i.pressed = held;
            lights.swap(1, 5);
            assert!(panel.stage(Ok(lights.clone())));
            draw(&mut panel, &mut i, &mut r, false);
            assert_eq!(i.pressed, Action::None);
            assert_eq!(panel.rows.offset(), PAGE);
            assert_eq!(panel.slider(id).unwrap().name, "Device 1");
            assert_eq!(i.focus, held);
            lights.truncate(3);
            assert!(panel.stage(Ok(lights)));
            draw(&mut panel, &mut i, &mut r, false);
            assert_eq!(panel.rows.offset(), 0);
            assert_eq!(i.focus, Action::None);
            assert_eq!(panel.slider(id).unwrap().name, "Device 5");
        }
    }

    #[test]
    fn passive_recovery_never_hides_a_write_failure_or_overrides_explicit_work() {
        let mut panel = sample(Kind::Keyboard);
        let mut i = Input::default();
        let old = panel.lights.clone();
        assert!(panel.stage(Err(ABSENT)));
        assert!(!panel.poll(false));
        panel.present(&mut i);
        assert_eq!(panel.lights, old);
        assert!(panel.stage(Err(ABSENT)));
        panel.present(&mut i);
        assert!(!panel.available());
        assert!(!panel.stage(Err(ABSENT)));
        assert!(panel.stage(Ok(old.clone())));
        panel.present(&mut i);
        assert!(panel.available() && panel.error.is_none());
        assert!(panel.stage(Err(ABSENT)));
        panel.restore = Some(old[0].name.clone());
        let (tx, rx) = mpsc::channel();
        panel.pending = Some(rx);
        tx.send(Err("Level unconfirmed. Refresh to check."))
            .unwrap();
        assert!(panel.poll(true));
        panel.present(&mut i);
        let now = Instant::now();
        assert!(!panel.watch(true, now));
        assert!(!panel.watch(true, now + std::time::Duration::from_secs(10)));
        assert!(!panel.work_pending());
        assert_eq!(panel.error, Some("Level unconfirmed. Refresh to check."));
        panel.start(move || Ok(old));
        assert!(panel.work_pending() && !panel.retry_required);
        let deadline = now + std::time::Duration::from_secs(5);
        while !panel.poll(true) {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(panel.available() && panel.error.is_none());
    }

    #[test]
    fn a_visible_track_without_its_device_label_cannot_adjust_a_light() {
        let mut r = Renderer::new().unwrap();
        for kind in [Kind::Display, Kind::Keyboard] {
            let mut panel = sample(kind);
            let mut i = Input::default();
            let point = (95., 205.);
            assert!(!panel.scroll_by(point, 24., &i));
            draw(&mut panel, &mut i, &mut r, false);
            i.focus = i.hit(180., 164.);
            assert_eq!(i.focus, Action::Control(FIRST));
            assert!(!panel.scroll_by((50., 120.), 24., &i));
            assert!(!panel.scroll_by((50., 378.), 24., &i));
            assert!(!panel.scroll_by(point, f32::NAN, &i));
            assert!(panel.scroll_by(point, 24., &i));
            assert!(panel.slider(FIRST).is_none());
            assert!(panel.slider(FIRST + 1).is_none());
            draw(&mut panel, &mut i, &mut r, false);
            assert_eq!(i.focus, Action::None);
            assert_eq!(i.hit(180., 140.), Action::None);
            assert!(panel.slider(FIRST).is_none());
            assert_eq!(i.hit(180., 205.), Action::Control(FIRST + 1));
            assert_eq!(panel.slider(FIRST + 1).unwrap().name, "Device 1");
            assert!(panel.scroll_by(point, 24., &i));
            draw(&mut panel, &mut i, &mut r, false);
            assert_eq!(i.hit(180., 371.), Action::None);
            assert!(panel.slider(FIRST + PAGE).is_none());
            assert!(panel.scroll_by(point, 24., &i));
            draw(&mut panel, &mut i, &mut r, false);
            assert_eq!(i.hit(180., 352.), Action::Control(FIRST + 3));
            assert_eq!(panel.slider(FIRST + 3).unwrap().name, "Device 4");
            i.focus = Action::Control(FIRST + 3);
            panel.key(NamedKey::PageDown, &mut i);
            assert!(panel.slider(FIRST).is_none());
            draw(&mut panel, &mut i, &mut r, false);
            assert_eq!(i.focus, Action::None);
            assert_eq!(panel.slider(FIRST).unwrap().name, "Device 4");
            draw(&mut panel, &mut i, &mut r, true);
            assert_eq!(i.hit(180., 164.), Action::None);
            assert!(panel.slider(FIRST).is_none());
            assert!(!panel.scroll_by(point, -24., &i));
            assert!(!panel.pending());
        }
    }

    #[test]
    fn readback_follows_the_device_through_reordering_and_keeps_a_visible_row_in_place() {
        let mut r = Renderer::new().unwrap();
        let mut panel = sample(Kind::Display);
        let mut i = Input::default();
        draw(&mut panel, &mut i, &mut r, false);
        assert!(panel.scroll_by((180., 205.), 24., &i));
        draw(&mut panel, &mut i, &mut r, false);
        for position in [1, 2, 5] {
            let mut lights = panel.lights.clone();
            let previous = lights.iter().position(|l| l.name == "Device 1").unwrap();
            lights.swap(previous, position);
            let name = lights[position].name.clone();
            panel.restore = Some(name.clone());
            i.focus = Action::Control(FIRST + previous);
            panel.start(move || Ok(lights));
            assert!(panel.slider(FIRST + 1).is_none());
            // Simulate readback before the next paint.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !panel.poll(true) {
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
            draw(&mut panel, &mut i, &mut r, false);
            let Action::Control(id) = i.focus else {
                panic!("lost the selected light")
            };
            assert_eq!(panel.slider(id).unwrap().name, name);
            let y = if position < PAGE {
                140. + position as f32 * 65.
            } else {
                229.
            };
            assert_eq!(i.hit(180., y), i.focus);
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
                kind: Kind::Display,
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
        assert_eq!(panel.rows.offset(), PAGE);
        assert!(panel.slider(FIRST).is_none());
        input.chrome(&mut f, 360.);
        panel.paint(&mut f, &mut input, 0., 360., false, Language::German);
        assert_eq!(panel.slider(FIRST).unwrap().name, "Device 4");
        assert!(panel.slider(FIRST + PAGE).is_none());
        panel.set(FIRST, 1);
        assert!(panel.pending.is_none());
        let (tx, rx) = mpsc::channel();
        panel.pending = Some(rx);
        input.chrome(&mut f, 360.);
        panel.paint(&mut f, &mut input, 0., 360., false, Language::Turkish);
        assert_eq!(input.hit(180., 164.), Action::None);
        assert!(panel.slider(FIRST + PAGE).is_none());
        drop(tx);
        assert!(panel.poll(true));
        assert!(!panel.available() && panel.error.is_some());
    }
}
