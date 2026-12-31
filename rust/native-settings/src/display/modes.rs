//! Select a reported size and rate before explicitly requesting a change.
//! Keep this separate from the Wayland output actually showing Settings.
mod service;
use crate::{
    choice_list::{ChoiceList, PAGE},
    i18n::{self, Language},
    navigation,
};
use finn_native::{
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};
use service::{Resolution, Snapshot};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub const OPEN: usize = 200;
const CLOSE: usize = OPEN + 1;
const REFRESH: usize = OPEN + 2;
const PREV: usize = OPEN + 3;
const NEXT: usize = OPEN + 4;
const BACK: usize = OPEN + 5;
const SAVE: usize = OPEN + 6;
const FIRST: usize = OPEN + 7;
const LIST_TOP: f32 = 126.;

#[derive(Default)]
pub struct Panel {
    pub visible: bool,
    loading: Option<Receiver<Result<Snapshot, &'static str>>>,
    snapshot: Option<Snapshot>,
    resolution: Option<usize>,
    rate: Option<usize>,
    rows: ChoiceList<FIRST, 36, 6>,
    request: Option<(String, bool)>,
    confirm_saved: bool,
    error: Option<String>,
}

impl Panel {
    pub fn available(&self) -> bool {
        self.snapshot.is_some()
    }

    pub fn pending(&self) -> bool {
        self.loading.is_some()
    }

    pub fn refresh(&mut self) {
        if self.pending() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(Snapshot::read());
        });
        *self = Self {
            visible: self.visible,
            loading: Some(rx),
            ..Self::default()
        };
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.loading else {
            return false;
        };
        match rx.try_recv() {
            Err(TryRecvError::Empty) => return false,
            Err(_) => self.error = Some("No display modes available".into()),
            Ok(Err(error)) => self.error = Some(error.into()),
            Ok(Ok(snapshot)) => self.snapshot = Some(snapshot),
        }
        self.loading = None;
        true
    }

    pub fn finished(&mut self, error: Option<String>) {
        // The service checks both the helper reply and saved bytes.
        // A virtual output only acknowledges a request.
        self.confirm_saved =
            self.visible && error.is_none() && matches!(self.request, Some((_, false)));
        self.error = error;
        if self.error.is_some() {
            self.request = None;
        }
    }

    fn choice(&self) -> Option<&Resolution> {
        self.snapshot
            .as_ref()?
            .catalog
            .choices
            .get(self.resolution?)
    }

    fn count(&self) -> usize {
        if let Some(choice) = self.choice() {
            choice.rates.len()
        } else {
            self.snapshot
                .as_ref()
                .map_or(0, |s| s.catalog.choices.len())
        }
    }

    fn selected(&self) -> Option<usize> {
        // The full rate must be visible on the confirmation screen.
        self.rate.filter(|&n| self.rows.fully_visible(n))
    }

    pub fn scroll_by(&mut self, at: (f32, f32), distance: f32, i: &Input) -> bool {
        self.visible
            && self.snapshot.is_some()
            && self.rows.scroll_by(at, distance, self.count(), i)
    }

    pub fn navigate(&mut self, key: NamedKey, i: &mut Input) -> bool {
        let rate = self.rate;
        self.rows
            .navigate(key, i, self.count(), |n| rate != Some(n))
    }

    pub fn key(&self, key: NamedKey, i: &mut Input) -> Option<usize> {
        match key {
            NamedKey::PageDown => Some(NEXT),
            NamedKey::PageUp => Some(PREV),
            NamedKey::Escape => Some(navigation::BACK),
            NamedKey::F5 => Some(REFRESH),
            NamedKey::Space => i.choice_key(key, CLOSE..FIRST + PAGE + 1),
            _ => None,
        }
    }

    pub fn activate(&mut self, id: usize, i: &mut Input) -> Option<Receiver<Result<(), String>>> {
        if !self.visible {
            if id == OPEN && self.available() {
                self.visible = true;
                self.refresh();
                i.focus = Action::None;
            }
            return None;
        }
        match id {
            BACK | navigation::BACK if self.resolution.is_some() => {
                self.rows.return_to(self.resolution.take()?);
                self.rate = None;
                i.focus = Action::None;
            }
            CLOSE | navigation::BACK => {
                i.dismiss_toast();
                self.visible = false;
                self.refresh();
                i.focus = Action::Control(OPEN);
            }
            REFRESH => {
                i.dismiss_toast();
                self.refresh();
            }
            PREV if self.rows.previous() => self.rows.page(false),
            NEXT if self.rows.next(self.count()) => self.rows.page(true),
            SAVE => {
                let (n, r) = (self.resolution?, self.selected()?);
                let choice = self.choice()?;
                let rate = *choice.rates.get(r)?;
                let mut label = format!("{} × {}", choice.width, choice.height);
                if rate != 0 {
                    label.push_str(&format!(" · {rate} Hz"));
                }
                let snapshot = self.snapshot.take()?;
                self.request = Some((label, snapshot.catalog.connector.starts_with("Virtual-")));
                self.resolution = None;
                self.rate = None;
                self.rows.reset();
                i.focus = Action::None;
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(snapshot.request(n, r).map_err(String::from));
                });
                return Some(rx);
            }
            _ => {
                let index = self.rows.index(id).filter(|&n| n < self.count())?;
                if self.resolution.is_some() {
                    if self.rate != Some(index) {
                        i.forget_buttons(|id| id == SAVE);
                        self.rows.reveal(index);
                        self.rate = Some(index);
                    }
                } else {
                    self.resolution = Some(index);
                    self.rows.reset();
                    i.focus = Action::None;
                }
            }
        }
        None
    }

    fn option(
        choices: &[Resolution],
        resolution: Option<usize>,
        n: usize,
        labels: Language,
    ) -> String {
        if let Some(choice) = resolution.map(|i| &choices[i]) {
            match choice.rates[n] {
                0 => labels.text("Automatic").into(),
                hz => format!("{hz} Hz"),
            }
        } else {
            let size = &choices[n];
            let mut label = format!("{} × {}", size.width, size.height);
            if size.native {
                label.push_str(" · ");
                label.push_str(labels.text("Native"));
            }
            label
        }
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
        let title = labels.text("Display mode");
        if !active || self.error.is_some() {
            i.dismiss_toast();
        } else if std::mem::take(&mut self.confirm_saved) {
            i.show_toast(
                labels.text("Display mode saved.").into(),
                finn_native::window::ToastKind::Success,
            );
        }
        i.toast_below(438.);
        if !self.rows.drawn() || !active {
            // A press on Save must never follow a different set of rates.
            i.forget_buttons(|id| id == SAVE);
        }
        if let Some(snapshot) = &self.snapshot {
            let name = format!("{title} · {}", snapshot.catalog.connector);
            f.label(&name, x, 78., SECTION, w, WINDOW_INK);
            let heading = match self.choice() {
                None => labels.text("Resolution").to_owned(),
                Some(choice) => format!(
                    "{} × {} · {}",
                    choice.width,
                    choice.height,
                    labels.text("Refresh rate")
                ),
            };
            let count = self.count();
            let resolution = self.resolution;
            let rate = self.rate;
            self.rows.paint(
                f,
                i,
                (x, LIST_TOP, w),
                count,
                !active,
                |f, i, area, n, id| {
                    let selected = rate == Some(n);
                    let name = Self::option(&snapshot.catalog.choices, resolution, n, labels);
                    i.button_enabled(
                        f,
                        area,
                        id.unwrap_or(FIRST),
                        &name,
                        selected,
                        id.is_some() && !selected,
                    );
                },
            );
            let mut heading_width = w;
            if count > PAGE {
                let page = self.rows.position(count);
                let len = f.measure(&page, LABEL);
                heading_width -= (len + SP_2).max(62.);
                f.label(&page, x + w - len, 106., LABEL, len.ceil(), WINDOW_HINT);
            }
            f.label(&heading, x, 106., BODY, heading_width, WINDOW_HINT);
            let cell = (w - 12.) / 3.;
            for (n, (id, label, show)) in [
                (PREV, "Previous page", self.rows.previous()),
                (NEXT, "Next page", self.rows.next(count)),
                (REFRESH, "Refresh", true),
            ]
            .into_iter()
            .enumerate()
            {
                if show {
                    i.button_enabled(
                        f,
                        Area(x + n as f32 * (cell + 6.), 300., cell, 34.),
                        id,
                        labels.text(label),
                        false,
                        active,
                    );
                }
            }
            let virtual_display = snapshot.catalog.connector.starts_with("Virtual-");
            let hint = if virtual_display {
                "Save sends a request to the virtual display."
            } else {
                "Save for the next restart."
            };
            i18n::wrapped(f, labels.text(hint), x, 367., LABEL, w, WINDOW_HINT);
            if self.resolution.is_some() {
                i.button_enabled(
                    f,
                    Area(x, 402., cell, 36.),
                    BACK,
                    labels.text("Back"),
                    false,
                    active,
                );
                i.button_enabled(
                    f,
                    Area(x + cell + 6., 402., cell, 36.),
                    SAVE,
                    labels.text("Save"),
                    active && self.selected().is_some(),
                    active && self.selected().is_some(),
                );
            }
            i.button_enabled(
                f,
                Area(x + w - cell, 402., cell, 36.),
                CLOSE,
                labels.text("Cancel"),
                false,
                !busy,
            );
            return;
        }
        f.label(title, x, 78., SECTION, w, WINDOW_INK);
        let (message, color) = if let Some(error) = &self.error {
            (labels.text(error).to_owned(), DANGER)
        } else if busy {
            (labels.text("Requesting display mode…").into(), WINDOW_HINT)
        } else if let Some((name, virtual_display)) = &self.request {
            let format = if *virtual_display {
                "Requested %1. Check the virtual display."
            } else {
                "Restart FinnOS to use %1."
            };
            (labels.text(format).replace("%1", name), WINDOW_INK)
        } else {
            (labels.text("Reading displays…").into(), WINDOW_HINT)
        };
        f.card(Area(x, 106., w, 82.), false);
        i18n::wrapped(f, &message, x + SP_3, 147., BODY, w - SP_6, color);
        let half = (w - SP_2) / 2.;
        i.button_enabled(
            f,
            Area(x, 402., half, 36.),
            REFRESH,
            labels.text("Refresh"),
            false,
            active,
        );
        i.button_enabled(
            f,
            Area(x + half + SP_2, 402., half, 36.),
            CLOSE,
            labels.text("Done"),
            false,
            !busy,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn only_a_confirmed_physical_request_shows_the_saved_notice() {
        let mut renderer = Renderer::new().unwrap();
        for (visible, virtual_display, failed) in [
            (true, false, false),
            (false, false, false),
            (true, true, false),
            (true, false, true),
        ] {
            let mut p = Panel {
                visible,
                request: Some(("1280 × 720".into(), virtual_display)),
                ..Panel::default()
            };
            p.finished(failed.then(|| "Request failed".to_owned()));
            assert_eq!(p.confirm_saved, visible && !virtual_display && !failed);
            assert_eq!(p.request.is_none(), failed);
            if visible {
                draw(&mut p, &mut Input::default(), &mut renderer, false);
                assert!(!p.confirm_saved);
                assert_eq!(p.request.is_none(), failed);
            }
        }
        let mut p = Panel {
            visible: true,
            ..Panel::default()
        };
        p.finished(None);
        assert!(!p.confirm_saved);
    }

    fn sample() -> Panel {
        let mut snapshot = service::example();
        for width in [1280, 1024, 960, 800] {
            snapshot.catalog.choices.push(Resolution {
                width,
                height: width * 9 / 16,
                native: false,
                rates: vec![0, 60],
            });
        }
        Panel {
            visible: true,
            snapshot: Some(snapshot),
            ..Panel::default()
        }
    }

    fn draw(panel: &mut Panel, i: &mut Input, renderer: &mut Renderer, busy: bool) {
        let mut f = renderer
            .frame(
                450,
                600,
                1.25,
                Theme {
                    dark: true,
                    ..Default::default()
                },
            )
            .unwrap();
        i.chrome(&mut f, 360.);
        panel.paint(&mut f, i, 0., 360., busy, Language::German);
    }

    #[test]
    fn editor_space_checks_the_mode_catalog_and_visible_panel() {
        use crate::{Settings, DISPLAY};
        use finn_native::window::{Client, Key};

        let mut s = Settings::new();
        s.page = DISPLAY;
        let mut i = Input::default();
        i.focus = Action::Control(OPEN);
        i.register(Area(0., 0., 80., 36.), i.focus);
        let space = Key::Named(NamedKey::Space);
        s.key(&space, &mut i);
        assert!(!s.modes.visible);
        s.modes.snapshot = Some(service::example());
        s.scale.visible = true;
        s.key(&space, &mut i);
        assert!(s.scale.visible && !s.modes.visible);
        s.scale.visible = false;
        s.key(&space, &mut i);
        assert!(s.modes.visible && s.modes.pending());
        assert!(s.modes.request.is_none() && s.pending.is_none());
        assert_eq!(i.focus, Action::None);
    }

    #[test]
    fn held_size_rate_and_save_never_follow_the_buttons_to_another_page() {
        let mut panel = sample();
        let mut r = Renderer::new().unwrap();
        let mut i = Input::default();
        for rate in [false, true] {
            draw(&mut panel, &mut i, &mut r, false);
            i.pressed = i.hit(130., 142.);
            i.focus = i.pressed;
            i.hover = i.pressed;
            assert_eq!(i.pressed, Action::Control(FIRST));
            panel.activate(NEXT, &mut i);
            panel.activate(FIRST, &mut i);
            assert_eq!(panel.resolution, rate.then_some(0));
            assert_eq!(panel.rate, None);
            draw(&mut panel, &mut i, &mut r, false);
            assert_eq!(
                (i.pressed, i.hover, i.focus),
                (Action::None, Action::None, Action::None)
            );
            assert_eq!(i.hit(130., 142.), Action::Control(FIRST));
            assert_eq!(i.hit(180., 420.), Action::None);
            if !rate {
                panel.activate(PREV, &mut i);
                draw(&mut panel, &mut i, &mut r, false);
                panel.activate(FIRST, &mut i);
                panel.activate(FIRST, &mut i);
                assert_eq!(panel.rate, None);
            }
        }
        panel.activate(FIRST, &mut i);
        draw(&mut panel, &mut i, &mut r, false);
        assert_eq!(panel.selected(), Some(4));
        i.pressed = i.hit(180., 420.);
        assert_eq!(i.pressed, Action::Control(SAVE));
        panel.activate(PREV, &mut i);
        panel.activate(NEXT, &mut i);
        assert_eq!(panel.selected(), None);
        draw(&mut panel, &mut i, &mut r, false);
        assert_eq!(i.pressed, Action::None);
        assert_eq!(panel.selected(), Some(4));
        panel.activate(BACK, &mut i);
        assert_eq!(panel.rows.offset(), 0);
        assert!(panel.request.is_none());
    }

    #[test]
    fn mode_buttons_clip_in_their_own_gaps_and_reveal_focused_choices() {
        let mut panel = sample();
        let mut r = Renderer::new().unwrap();
        let mut i = Input::default();
        let point = (100., 175.);
        assert!(!panel.scroll_by(point, 24., &i));
        draw(&mut panel, &mut i, &mut r, false);
        assert_eq!(panel.rows.position(panel.count()), "1 / 2");
        assert!(!panel.scroll_by((100., 124.), 24., &i));
        assert!(!panel.scroll_by((100., 289.), 24., &i));
        assert!(panel.scroll_by(point, 6., &i));
        draw(&mut panel, &mut i, &mut r, false);
        let edge = FIRST + PAGE;
        assert_eq!(panel.rows.index(edge), None);
        assert_eq!(i.hit(120., 287.), Action::None);
        assert!(panel.scroll_by(point, 18., &i));
        draw(&mut panel, &mut i, &mut r, false);
        assert_eq!(panel.rows.position(panel.count()), "1–5 / 6");
        assert_eq!(i.hit(120., 125.), Action::None);
        assert_eq!(i.hit(120., 128.), Action::Control(FIRST));
        assert_eq!(i.hit(120., 142.), Action::None);
        assert_eq!(i.hit(120., 146.), Action::Control(FIRST + 1));
        assert_eq!(i.hit(120., 280.), Action::Control(edge));
        assert_eq!(i.hit(120., 288.), Action::None);
        i.focus = Action::Control(edge - 1);
        i.traverse(false);
        assert_eq!(panel.key(NamedKey::Space, &mut i), Some(edge));
        draw(&mut panel, &mut i, &mut r, false);
        assert_eq!(panel.rows.position(panel.count()), "2–5 / 6");
        assert_eq!(i.focus, Action::Control(edge - 1));
        panel.activate(edge - 1, &mut i);
        assert_eq!(panel.resolution, Some(4));
        draw(&mut panel, &mut i, &mut r, false);
        assert!(!panel.scroll_by(point, 24., &i));
        panel.activate(BACK, &mut i);
        draw(&mut panel, &mut i, &mut r, false);
        assert_eq!(panel.rows.offset(), 4);
        assert_eq!(panel.rows.position(panel.count()), "2 / 2");
        assert!(panel.scroll_by(point, -36., &i));
        draw(&mut panel, &mut i, &mut r, true);
        assert_eq!(i.hit(120., 152.), Action::None);
        assert!(!panel.scroll_by(point, 24., &i));
    }

    #[test]
    fn display_modifier_keeps_sizes_unselected_and_plain_space_cancels_a_press() {
        use finn_native::window::{Client, Key};
        let mut s = crate::Settings::new();
        s.page = crate::DISPLAY;
        s.modes = sample();
        let mut r = Renderer::new().unwrap();
        let mut i = Input::default();
        draw(&mut s.modes, &mut i, &mut r, false);
        i.focus = Action::Control(FIRST);
        let space = Key::Named(NamedKey::Space);
        i.shortcut = true;
        s.key(&space, &mut i);
        assert!(s.modes.resolution.is_none());
        i.shortcut = false;
        i.shift = true;
        s.key(&space, &mut i);
        assert!(s.modes.resolution.is_none());
        i.shift = false;
        i.pressed = Action::Control(NEXT);
        s.key(&space, &mut i);
        assert_eq!(s.modes.resolution, Some(0));
        assert_eq!(i.pressed, Action::None);
        assert!(s.pending.is_none());
    }

    #[test]
    fn list_navigation_sizes_and_rates_do_not_follow_sidebar_focus() {
        use finn_native::window::{Client, Key};
        use NamedKey::{ArrowDown, ArrowUp, End, Home, Space};
        let mut settings = crate::Settings::new();
        settings.page = crate::DISPLAY;
        settings.modes = sample();
        let mut renderer = Renderer::new().unwrap();
        let mut input = Input::default();
        draw(&mut settings.modes, &mut input, &mut renderer, false);
        for (key, expected) in [
            (ArrowDown, 0),
            (ArrowUp, 0),
            (End, 5),
            (ArrowDown, 5),
            (ArrowUp, 4),
            (ArrowUp, 3),
            (Home, 0),
        ] {
            settings.key(&Key::Named(key), &mut input);
            draw(&mut settings.modes, &mut input, &mut renderer, false);
            assert_eq!(settings.modes.rows.offset(), expected / PAGE * PAGE);
            assert_eq!(input.focus, Action::Control(FIRST + expected % PAGE));
            assert!(settings.modes.resolution.is_none());
        }
        settings.key(&Key::Named(Space), &mut input);
        assert_eq!(settings.modes.resolution, Some(0));
        draw(&mut settings.modes, &mut input, &mut renderer, false);
        settings.key(&Key::Named(End), &mut input);
        settings.key(&Key::Named(Space), &mut input);
        // Pending focus alone must never activate an old slot.
        assert_eq!(settings.modes.rate, None);
        draw(&mut settings.modes, &mut input, &mut renderer, false);
        settings.key(&Key::Named(Space), &mut input);
        assert_eq!(settings.modes.selected(), Some(4));
        assert!(settings.modes.request.is_none() && settings.pending.is_none());
    }

    #[test]
    fn list_navigation_skips_the_selected_rate_and_disarms_a_held_save() {
        use finn_native::window::{Client, Key};
        let mut settings = crate::Settings::new();
        settings.page = crate::DISPLAY;
        settings.modes = sample();
        let mut renderer = Renderer::new().unwrap();
        let mut input = Input::default();
        settings.modes.resolution = Some(0);
        settings.modes.rate = Some(1);
        draw(&mut settings.modes, &mut input, &mut renderer, false);
        input.focus = Action::Control(FIRST);
        input.pressed = Action::Control(SAVE);
        settings.key(&Key::Named(NamedKey::ArrowDown), &mut input);
        assert_eq!(input.focus, Action::Control(FIRST + 2));
        assert_eq!(input.pressed, Action::None);
        assert_eq!(settings.modes.selected(), Some(1));
        settings.key(&Key::Named(NamedKey::End), &mut input);
        assert!(settings.modes.activate(SAVE, &mut input).is_none());
        draw(&mut settings.modes, &mut input, &mut renderer, false);
        assert_eq!(settings.modes.selected(), None);
        settings.key(&Key::Named(NamedKey::Home), &mut input);
        draw(&mut settings.modes, &mut input, &mut renderer, false);
        assert_eq!(settings.modes.selected(), Some(1));
        assert_eq!(input.focus, Action::Control(FIRST));
        assert!(settings.modes.request.is_none() && settings.pending.is_none());
    }

    #[test]
    fn repeat_search_keeps_the_selected_size_and_unsaved_rate() {
        use finn_native::window::{Client, Key};

        let mut renderer = Renderer::new().unwrap();
        let mut settings = crate::Settings::new();
        settings.page = crate::DISPLAY;
        settings.modes = sample();
        let mut i = Input::default();
        draw(&mut settings.modes, &mut i, &mut renderer, false);
        settings.modes.activate(FIRST, &mut i);
        draw(&mut settings.modes, &mut i, &mut renderer, false);
        settings.modes.activate(FIRST + 1, &mut i);
        let choice = settings.modes.selected().unwrap();
        for query in ["Refresh rate", "Resolution", "Display mode"] {
            settings.search.load(query);
            settings.menu = true;
            i.focus = Action::Control(crate::SEARCH);
            settings.key(&Key::Named(NamedKey::Enter), &mut i);
            assert!(!settings.menu && settings.search.text().is_empty());
            assert_eq!(i.focus, Action::None);
            assert!(settings.pending_panel.is_none());
            assert!(settings.modes.visible && !settings.modes.pending());
            draw(&mut settings.modes, &mut i, &mut renderer, false);
            assert_eq!(settings.modes.selected(), Some(choice));
            assert!(settings.modes.request.is_none());
        }
    }

    #[test]
    fn saving_requires_the_entire_rate_button_to_be_visible() {
        let mut panel = sample();
        let mut r = Renderer::new().unwrap();
        let mut i = Input::default();
        let point = (100., 175.);
        draw(&mut panel, &mut i, &mut r, false);
        panel.activate(FIRST, &mut i);
        draw(&mut panel, &mut i, &mut r, false);
        assert!(panel.scroll_by(point, 24., &i));
        draw(&mut panel, &mut i, &mut r, false);
        let edge = FIRST + PAGE;
        assert_eq!(i.hit(120., 280.), Action::Control(edge));
        panel.activate(edge, &mut i);
        assert_eq!(panel.selected(), None);
        draw(&mut panel, &mut i, &mut r, false);
        assert_eq!(panel.selected(), Some(4));
        assert_eq!(i.hit(180., 420.), Action::Control(SAVE));
        assert!(panel.scroll_by(point, -1., &i));
        draw(&mut panel, &mut i, &mut r, false);
        assert_eq!(panel.selected(), None);
        assert_eq!(i.hit(180., 420.), Action::None);
        assert!(panel.scroll_by(point, 1., &i));
        draw(&mut panel, &mut i, &mut r, false);
        assert_eq!(panel.selected(), Some(4));
        assert!(panel.request.is_none());
    }

    #[test]
    fn only_an_explicit_visible_rate_exposes_save() {
        let mut panel = Panel {
            visible: true,
            snapshot: Some(service::example()),
            ..Panel::default()
        };
        let mut renderer = Renderer::new().unwrap();
        let mut i = Input::default();
        let mut paint = |panel: &mut Panel, busy| {
            let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            let mut input = Input::default();
            panel.paint(&mut frame, &mut input, 0., 360., busy, Language::German);
            input.hit(180., 420.)
        };
        assert_eq!(paint(&mut panel, false), Action::None);
        panel.activate(FIRST + 2, &mut i);
        assert!(panel.resolution.is_none());
        panel.activate(FIRST, &mut i);
        assert_eq!(paint(&mut panel, false), Action::None);
        assert!(panel.activate(SAVE, &mut i).is_none());
        panel.activate(FIRST + 1, &mut i);
        assert_eq!(paint(&mut panel, false), Action::Control(SAVE));
        assert_eq!(paint(&mut panel, true), Action::None);
        panel.activate(NEXT, &mut i);
        assert_eq!(paint(&mut panel, false), Action::None);
        assert!(panel.activate(SAVE, &mut i).is_none());
        panel.activate(PREV, &mut i);
        assert_eq!(paint(&mut panel, false), Action::Control(SAVE));
        panel.activate(navigation::BACK, &mut i);
        assert!(panel.rate.is_none() && panel.resolution.is_none());
    }
}
