//! Scale and screen zoom shortcuts are independent user preferences.
//! Output density and live magnification belong to the compositor.
use crate::i18n::Language;
use finn_native::{
    preferences::display::Scale,
    tokens::*,
    window::{Action, Input, NamedKey, OutputMode},
    Area, Frame,
};
use std::{
    io,
    sync::mpsc::{self, Receiver, TryRecvError},
};

pub const OPEN: usize = 170;
pub const CLOSE: usize = OPEN + 1;
const REFRESH: usize = CLOSE + 1;
const FIRST: usize = REFRESH + 1;
const ZOOM: usize = 184;

const SCREEN_WIDTH: f32 = 112.;
const SCREEN_HEIGHT: f32 = 76.;

struct Preview {
    workspace: (u32, u32),
    screen: (f32, f32),
    window: (f32, f32),
}

impl Preview {
    // Match the desktop and 800 × 540 reference window in SettingsApp.qml.
    // Use the requested zoom once, independent of the client's buffer scale.
    fn new(mode: OutputMode, percent: f64) -> Self {
        let zoom = percent / 100.;
        let (width, height) = (f64::from(mode.width), f64::from(mode.height));
        let fit = (f64::from(SCREEN_WIDTH) / width).min(f64::from(SCREEN_HEIGHT) / height);
        Self {
            workspace: (
                (width / zoom).round() as u32,
                (height / zoom).round() as u32,
            ),
            screen: ((width * fit) as f32, (height * fit) as f32),
            window: (
                (fit * (width * 0.84).min(800. * zoom)) as f32,
                (fit * (height * 0.76).min(540. * zoom)) as f32,
            ),
        }
    }

    fn draw(&self, f: &mut Frame, x: f32, y: f32) {
        let center = x + SCREEN_WIDTH / 2.;
        let rect = |(w, h)| Area(center - w / 2., y - h / 2., w, h);
        let accent = f.theme.focus();
        f.rect(
            rect(self.screen),
            R_SM,
            accent.scale_alpha(0.16),
            Some(HAIR_SOFT),
        );
        f.rect(rect(self.window), R_XS, TILE, Some(accent));
        let (w, h) = self.window;
        let size = 20_f32.min(w * 0.5).min(h * 0.6);
        if size >= 1. {
            f.label(
                "Aa",
                center - f.measure("Aa", size) / 2.,
                y,
                size,
                w,
                WINDOW_INK,
            );
        }
    }

    fn caption(&self, labels: Language) -> String {
        labels
            .text("Workspace  %1 × %2")
            .replace("%1", &self.workspace.0.to_string())
            .replace("%2", &self.workspace.1.to_string())
    }
}

fn choice(id: usize) -> Option<u16> {
    Scale::PRESETS.get(id.checked_sub(FIRST)?).copied()
}

#[derive(Default)]
pub struct Panel {
    pub visible: bool,
    current: Option<Scale>,
    pending: Option<Receiver<io::Result<Scale>>>,
    saving_zoom: bool,
    requested_scale: Option<u16>,
    restore_zoom: bool,
    error: Option<String>,
}

impl Panel {
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    fn start(&mut self, task: impl FnOnce() -> io::Result<Scale> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.requested_scale = None;
        self.saving_zoom = false;
        self.restore_zoom = false;
        self.error = None;
        std::thread::spawn(move || {
            let _ = tx.send(task());
        });
    }

    // Scale::save reads back the preference. Loading the page and
    // toggling screen zoom also return a Scale without saving a preset.
    fn confirmation(&mut self, labels: Language) -> Option<String> {
        if self.pending() {
            return None;
        }
        let percent = self.requested_scale.take()?;
        if !self.visible || !self.current?.selected(percent) || self.error.is_some() {
            return None;
        }
        Some(
            labels
                .text("Display scale set to %1%")
                .replace("%1%", &labels.percent(percent)),
        )
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => Err(io::Error::other("Scale change interrupted")),
        };
        self.pending = None;
        self.saving_zoom = false;
        match result {
            Ok(saved) => self.current = Some(saved),
            Err(error) => {
                self.current = None;
                self.requested_scale = None;
                self.error = Some(error.to_string());
            }
        }
        true
    }

    pub fn activate(&mut self, id: usize, input: &mut Input) {
        if id == CLOSE && self.visible {
            self.restore_zoom = false;
            self.requested_scale = None;
            self.visible = false;
            input.dismiss_toast();
            input.focus = Action::Control(OPEN);
            return;
        }
        if self.pending() {
            return;
        }
        if (!self.visible && id == OPEN) || (self.visible && id == REFRESH) {
            self.current = None;
            self.visible = true;
            input.dismiss_toast();
            self.start(Scale::load);
            input.focus = Action::None;
        } else if self.visible && id == ZOOM {
            if let Some(current) = self.current {
                input.dismiss_toast();
                self.start(move || current.toggle_zoom());
                self.saving_zoom = true;
                self.restore_zoom = input.focus == Action::Control(ZOOM);
            }
        } else if self.visible {
            if let (Some(current), Some(p)) = (self.current, choice(id)) {
                if !current.selected(p) {
                    self.start(move || current.save(p));
                    self.requested_scale = Some(p);
                }
            }
        }
    }

    pub fn key(&mut self, key: NamedKey, input: &mut Input) -> bool {
        if !self.visible {
            return false;
        }
        match key {
            NamedKey::Escape => self.activate(CLOSE, input),
            NamedKey::F5 => self.activate(REFRESH, input),
            NamedKey::PageUp | NamedKey::PageDown => {}
            NamedKey::Space => {
                let ids = match input.focus {
                    Action::Control(CLOSE | REFRESH) => CLOSE..FIRST,
                    Action::Control(ZOOM) => ZOOM..ZOOM + 1,
                    _ => FIRST..FIRST + Scale::PRESETS.len(),
                };
                let Some(id) = input.choice_key(key, ids) else {
                    return false;
                };
                self.activate(id, input);
            }
            _ => return input.navigate_grid(key, FIRST..FIRST + Scale::PRESETS.len()),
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
        let w = width - 2. * SP_3;
        let active = !busy && !self.pending();
        if !self.visible {
            i.button_enabled(
                f,
                Area(x, 402., w, 36.),
                OPEN,
                labels.text("Size of text and apps"),
                false,
                active,
            );
            return;
        }
        f.label(
            labels.text("Size of text and apps"),
            x,
            78.,
            SECTION,
            w,
            WINDOW_INK,
        );
        if self.pending() || self.error.is_some() {
            i.dismiss_toast();
        } else if let Some(message) = self.confirmation(labels) {
            i.show_toast(message, finn_native::window::ToastKind::Success);
        }
        let inset = SP_3;
        let available = w - 2. * inset;
        let columns = (((available + 6.) / 70.).floor() as usize).clamp(1, 5);
        let cell = (available + 6.) / columns as f32 - 6.;
        let rows = Scale::PRESETS.len().div_ceil(columns);
        // Keep the grid stationary during reads, output changes and saves.
        let card_y = 98.;
        let grid_y = card_y + inset + SCREEN_HEIGHT + inset;
        let bottom = grid_y + rows as f32 * 40. - 6. + inset;
        f.card(Area(x, card_y, w, bottom - card_y), false);
        let center = card_y + inset + SCREEN_HEIGHT / 2.;
        let start = x + inset;
        if let (Some(scale), Some(mode)) = (self.current, i.output_mode()) {
            let preview = Preview::new(mode, scale.percent());
            let offset = if available >= 320. {
                preview.draw(f, start, center);
                SCREEN_WIDTH + SP_4
            } else {
                0.
            };
            let text_x = start + offset;
            let max = available - offset;
            f.label(
                &labels.percent(scale.percent().round()),
                text_x,
                center - 9.,
                24.,
                max,
                WINDOW_INK,
            );
            f.label(
                &preview.caption(labels),
                text_x,
                center + 15.,
                LABEL,
                max,
                WINDOW_HINT,
            );
        } else {
            let message = match self.current {
                Some(s) => labels
                    .text("Scale preference   %1")
                    .replace("%1", &labels.percent(s.percent().round())),
                None if self.pending() => labels.text("Reading display settings…").to_owned(),
                None => labels.text("Scale unavailable").to_owned(),
            };
            f.label(&message, start, center, BODY, available, WINDOW_HINT);
        }
        for (n, p) in Scale::PRESETS.into_iter().enumerate() {
            let checked = self.current.is_some_and(|s| s.selected(p));
            let area = Area(
                x + inset + (n % columns) as f32 * (cell + 6.),
                grid_y + (n / columns) as f32 * 40.,
                cell,
                34.,
            );
            i.button_enabled(
                f,
                area,
                FIRST + n,
                &labels.percent(p),
                checked,
                active && self.current.is_some() && !checked,
            );
        }
        let top = bottom + SP_5;
        if let Some(error) = &self.error {
            f.label(labels.text(error), x, top, LABEL, w, DANGER);
        } else if self.saving_zoom {
            f.label(
                labels.text("Saving screen zoom…"),
                x,
                top,
                LABEL,
                w,
                WINDOW_HINT,
            );
        } else if self.pending() && self.current.is_some() {
            f.label(labels.text("Saving scale…"), x, top, LABEL, w, WINDOW_HINT);
        } else if rows <= 2 || !i.toast_in(f, Area(x, top - 22., w, 44.)) {
            f.label(
                labels.text("Changes apply immediately on supported desktops."),
                x,
                top,
                LABEL,
                w,
                WINDOW_HINT,
            );
        }
        let half = (w - 8.) / 2.;
        i.button_enabled(
            f,
            Area(x, top + 22., half, 36.),
            REFRESH,
            labels.text("Refresh"),
            false,
            active,
        );
        i.button_enabled(
            f,
            Area(x + half + 8., top + 22., half, 36.),
            CLOSE,
            labels.text("Done"),
            false,
            !busy,
        );
        // Keep the existing scale controls stationary, including while
        // loading and on the four-column layout at minimum width.
        if let Some(scale) = self.current {
            let y = top + 70.;
            // Three rows of presets leave no space below Screen zoom.
            // In that case temporarily use the hint above the buttons.
            i.toast_below(y + 54.);
            let switch_width = 140.;
            let title_width = w - switch_width - SP_4;
            f.card(Area(x, y, w, 54.), false);
            f.label(
                labels.text("Screen zoom"),
                x + SP_3,
                y + 17.,
                BODY,
                title_width,
                WINDOW_INK,
            );
            f.label(
                labels.text("Ctrl+Alt with +, − or 0"),
                x + SP_3,
                y + 38.,
                LABEL,
                title_width,
                WINDOW_CAPTION,
            );
            let on = scale.zoom_enabled();
            if active && std::mem::take(&mut self.restore_zoom) && i.focus == Action::None {
                i.focus = Action::Control(ZOOM);
            }
            i.switch(
                f,
                Area(x + w - switch_width, y + 7., switch_width, 40.),
                ZOOM,
                labels.text(if on { "On" } else { "Off" }),
                on,
                active,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn effective_workspace_uses_output_pixels_and_unrounded_preference() {
        let mode = OutputMode {
            width: 1280,
            height: 832,
            refresh_millihertz: None,
        };
        let small = Preview::new(mode, 75.);
        assert_eq!(small.workspace, (1707, 1109));
        assert_eq!(
            small.caption(Language::German),
            "Arbeitsfläche  1707 × 1109"
        );
        assert_eq!(Preview::new(mode, 130.).workspace, (985, 640));
        assert_eq!(Preview::new(mode, 132.5).workspace, (966, 628));
        let normal = Preview::new(mode, 100.);
        assert_eq!(normal.screen, small.screen);
        assert!(normal.window.0 > small.window.0 && normal.window.1 > small.window.1);
        assert_eq!(
            normal.caption(Language::Turkish),
            "Çalışma alanı  1280 × 832"
        );
    }

    #[test]
    fn portrait_and_wide_previews_fit_even_at_maximum_zoom() {
        for (width, height) in [(1080, 1920), (3440, 1440), (600, 600), (3840, 2160)] {
            for zoom in [50., 100., 300., 400.] {
                let preview = Preview::new(
                    OutputMode {
                        width,
                        height,
                        refresh_millihertz: Some(60000),
                    },
                    zoom,
                );
                let (sw, sh) = preview.screen;
                assert!(sw <= SCREEN_WIDTH && sh <= SCREEN_HEIGHT);
                assert!((sw / sh - width as f32 / height as f32).abs() < 0.001);
                assert!(preview.window.0 <= sw * 0.84 + 0.001);
                assert!(preview.window.1 <= sh * 0.76 + 0.001);
            }
        }
    }

    #[test]
    fn scale_grid_moves_by_row_and_column_without_saving() {
        let mut panel = Panel {
            visible: true,
            current: Some(Scale::default()),
            ..Panel::default()
        };
        let mut renderer = Renderer::new().unwrap();
        for (width, left, above, below) in [(800., 250., 175, 250), (360., 0., 200, 225)] {
            let mut frame = renderer
                .frame(width as u32, 480, 1., Theme::default())
                .unwrap();
            let mut input = Input::default();
            panel.paint(
                &mut frame,
                &mut input,
                left,
                width - left,
                false,
                Language::German,
            );
            let button = |percent: usize| Action::Control(FIRST + (percent - 75) / 25);
            input.focus = button(300);
            input.pressed = button(150);
            for (key, percent) in [
                (NamedKey::ArrowUp, above),
                (NamedKey::ArrowDown, 300),
                (NamedKey::ArrowRight, 300),
                (NamedKey::Home, 75),
                (NamedKey::ArrowRight, 125),
                (NamedKey::ArrowDown, below),
                (NamedKey::ArrowUp, 125),
                (NamedKey::ArrowLeft, 75),
                (NamedKey::End, 300),
            ] {
                assert!(panel.key(key, &mut input));
                assert_eq!(input.focus, button(percent));
                assert_eq!(input.pressed, Action::None);
                assert!(!panel.pending());
            }
            assert!(panel.current.unwrap().selected(100));
        }
    }

    #[test]
    fn editor_space_refreshes_and_closes_scale_without_saving() {
        let mut panel = Panel {
            visible: true,
            current: Some(Scale::default()),
            ..Panel::default()
        };
        let mut r = Renderer::new().unwrap();
        let mut frame = r.frame(360, 480, 1., Theme::default()).unwrap();
        for id in [REFRESH, CLOSE] {
            let mut input = Input::default();
            panel.paint(&mut frame, &mut input, 0., 360., false, Language::English);
            input.focus = Action::Control(id);
            input.pressed = Action::Control(FIRST);
            assert!(panel.key(NamedKey::Space, &mut input));
            assert_eq!(input.pressed, Action::None);
            assert_eq!(panel.visible, id == REFRESH);
            assert!(panel.pending() && panel.current.is_none());
            assert!(panel.requested_scale.is_none() && !panel.saving_zoom);
        }
    }

    #[test]
    fn scale_grid_leaves_missing_targets_and_shortcuts_alone() {
        let mut panel = Panel {
            visible: true,
            current: Some(Scale::default()),
            ..Panel::default()
        };
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        for (busy, id, shortcut, shift) in [
            (true, FIRST, false, false),
            (false, FIRST + 1, false, false),
            (false, REFRESH, false, false),
            (false, ZOOM, false, false),
            (false, FIRST, true, false),
            (false, FIRST, false, true),
        ] {
            let mut i = Input::default();
            panel.paint(&mut frame, &mut i, 0., 360., busy, Language::English);
            i.focus = Action::Control(id);
            i.pressed = Action::Control(FIRST + 2);
            i.shortcut = shortcut;
            i.shift = shift;
            for key in [NamedKey::ArrowRight, NamedKey::ArrowDown, NamedKey::End] {
                assert!(!panel.key(key, &mut i));
                assert_eq!(i.focus, Action::Control(id));
                assert_eq!(i.pressed, Action::Control(FIRST + 2));
            }
            assert!(!panel.pending());
        }
    }

    #[test]
    fn current_disabled_and_out_of_range_presets_do_not_save() {
        let mut panel = Panel {
            visible: true,
            current: Some(Scale::default()),
            ..Panel::default()
        };
        let mut renderer = Renderer::new().unwrap();
        for (width, left, second, last_x, last_y) in
            [(360., 0., 140., 140., 295.), (800., 250., 420., 720., 255.)]
        {
            let mut frame = renderer
                .frame(width as u32, 480, 1., Theme::default())
                .unwrap();
            for busy in [false, true] {
                let mut i = Input::default();
                panel.paint(
                    &mut frame,
                    &mut i,
                    left,
                    width - left,
                    busy,
                    Language::German,
                );
                assert_eq!(i.hit(second, 215.), Action::None);
                let y = if width == 360. { 441. } else { 401. };
                assert_eq!(
                    i.hit(width - 48., y),
                    if busy {
                        Action::None
                    } else {
                        Action::Control(ZOOM)
                    }
                );
                assert_eq!(
                    i.hit(last_x, last_y),
                    if busy {
                        Action::None
                    } else {
                        Action::Control(FIRST + 9)
                    }
                );
            }
        }
        let mut i = Input::default();
        for id in [FIRST + 1, FIRST + 10, usize::MAX, OPEN] {
            panel.activate(id, &mut i);
            assert!(!panel.pending());
        }
        assert!(panel.key(NamedKey::Escape, &mut i));
        assert_eq!(i.focus, Action::Control(OPEN));
        panel.activate(FIRST, &mut i);
        assert!(!panel.visible && !panel.pending());
    }

    #[test]
    fn only_a_preset_read_back_while_visible_confirms_once() {
        for (labels, text) in [
            (Language::English, "Display scale set to 100%"),
            (
                Language::German,
                "Anzeigeskalierung auf 100\u{a0}% eingestellt",
            ),
            (Language::Turkish, "Ekran ölçeği %100 olarak ayarlandı"),
        ] {
            let (tx, rx) = mpsc::channel();
            let mut p = Panel {
                visible: true,
                requested_scale: Some(100),
                pending: Some(rx),
                ..Panel::default()
            };
            assert!(p.confirmation(labels).is_none());
            tx.send(Ok(Scale::default())).unwrap();
            assert!(p.poll());
            assert_eq!(p.confirmation(labels).as_deref(), Some(text));
            assert!(p.confirmation(labels).is_none());
            p.requested_scale = Some(125);
            assert!(p.confirmation(labels).is_none());
            p.requested_scale = Some(100);
            p.visible = false;
            assert!(p.confirmation(labels).is_none());
            p.visible = true;
            assert!(p.confirmation(labels).is_none());
        }
    }

    #[test]
    fn failed_or_cancelled_changes_never_leave_a_scale_confirmation() {
        for cancel in [true, false] {
            let (tx, rx) = mpsc::channel();
            let mut p = Panel {
                visible: true,
                current: Some(Scale::default()),
                pending: Some(rx),
                requested_scale: Some(100),
                ..Panel::default()
            };
            if cancel {
                p.activate(CLOSE, &mut Input::default());
                tx.send(Ok(Scale::default())).unwrap();
            } else {
                tx.send(Err(io::Error::other("Scale changed during save.")))
                    .unwrap();
            }
            assert!(p.poll());
            assert_eq!(p.error.is_some(), !cancel);
            assert!(p.requested_scale.is_none());
            assert!(p.confirmation(Language::English).is_none());
        }
    }

    #[test]
    fn zoom_save_disables_repeat_then_returns_focus_to_the_switch() {
        let (tx, rx) = mpsc::channel();
        let mut panel = Panel {
            visible: true,
            current: Some(Scale::default()),
            pending: Some(rx),
            saving_zoom: true,
            restore_zoom: true,
            ..Panel::default()
        };
        let mut input = Input::default();
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        panel.activate(ZOOM, &mut input);
        panel.paint(&mut f, &mut input, 0., 360., false, Language::German);
        assert_eq!(input.hit(313., 440.), Action::None);
        assert_eq!(input.focus, Action::None);
        tx.send(Ok(Scale::default())).unwrap();
        assert!(panel.poll());
        assert!(panel.confirmation(Language::German).is_none());
        panel.paint(&mut f, &mut input, 0., 360., false, Language::German);
        assert_eq!(input.hit(313., 440.), Action::Control(ZOOM));
        assert_eq!(input.focus, Action::Control(ZOOM));
        panel.activate(CLOSE, &mut input);
        assert_eq!(input.focus, Action::Control(OPEN));
        panel.activate(ZOOM, &mut input);
        assert!(!panel.pending());
    }

    #[test]
    fn failed_or_unfinished_reads_never_expose_a_scale_target() {
        let (tx, rx) = mpsc::channel();
        let mut panel = Panel {
            visible: true,
            pending: Some(rx),
            ..Panel::default()
        };
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        panel.paint(&mut frame, &mut i, 0., 360., false, Language::English);
        assert_eq!(i.hit(50., 215.), Action::None);
        assert_eq!(i.hit(50., 384.), Action::None);
        drop(tx);
        assert!(panel.poll());
        assert!(panel.error.is_some());
        panel.paint(&mut frame, &mut i, 0., 360., false, Language::Turkish);
        assert_eq!(i.hit(50., 215.), Action::None);
        assert_eq!(i.hit(50., 384.), Action::Control(REFRESH));
    }
}
