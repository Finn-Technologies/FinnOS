//! Select a reported size and rate before explicitly requesting a change.
//! Keep this separate from the Wayland output actually showing Settings.
mod service;
use crate::{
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
const PAGE: usize = 4;

#[derive(Default)]
pub struct Panel {
    pub visible: bool,
    loading: Option<Receiver<Result<Snapshot, &'static str>>>,
    snapshot: Option<Snapshot>,
    resolution: Option<usize>,
    rate: Option<usize>,
    offset: usize,
    request: Option<(String, bool)>,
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
        self.rate
            .filter(|r| *r >= self.offset && *r < self.offset + PAGE)
    }

    pub fn key(&self, key: NamedKey, i: &Input) -> Option<usize> {
        match key {
            NamedKey::PageDown => Some(NEXT),
            NamedKey::PageUp => Some(PREV),
            NamedKey::Escape => Some(navigation::BACK),
            NamedKey::F5 => Some(REFRESH),
            NamedKey::Space => match i.focus {
                Action::Control(id) if (CLOSE..FIRST + PAGE).contains(&id) => Some(id),
                _ => None,
            },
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
                self.offset = self.resolution.take()? / PAGE * PAGE;
                self.rate = None;
                i.focus = Action::None;
            }
            CLOSE | navigation::BACK => {
                self.visible = false;
                self.refresh();
                i.focus = Action::Control(OPEN);
            }
            REFRESH => self.refresh(),
            PREV if self.offset > 0 => self.offset -= PAGE,
            NEXT if self.offset + PAGE < self.count() => self.offset += PAGE,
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
                self.offset = 0;
                i.focus = Action::None;
                let (tx, rx) = mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(snapshot.request(n, r).map_err(String::from));
                });
                return Some(rx);
            }
            _ => {
                let slot = id.checked_sub(FIRST).filter(|&n| n < PAGE)?;
                let index = self.offset + slot;
                if index < self.count() {
                    if self.resolution.is_some() {
                        self.rate = Some(index);
                    } else {
                        self.resolution = Some(index);
                        self.offset = 0;
                        i.focus = Action::None;
                    }
                }
            }
        }
        None
    }

    fn option(&self, n: usize, labels: Language) -> String {
        if let Some(choice) = self.choice() {
            match choice.rates[n] {
                0 => labels.text("Automatic").into(),
                hz => format!("{hz} Hz"),
            }
        } else {
            let size = &self.snapshot.as_ref().unwrap().catalog.choices[n];
            let mut label = format!("{} × {}", size.width, size.height);
            if size.native {
                label.push_str(" · ");
                label.push_str(labels.text("Native"));
            }
            label
        }
    }

    pub fn paint(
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
        let active = !busy && !self.pending();
        let title = labels.text("Display mode");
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
            f.label(&heading, x, 106., BODY, w - 62., WINDOW_HINT);
            let count = self.count();
            let pages = count.div_ceil(PAGE);
            if pages > 1 {
                let page = format!("{} / {pages}", self.offset / PAGE + 1);
                f.label(
                    &page,
                    x + w - f.measure(&page, LABEL),
                    106.,
                    LABEL,
                    62.,
                    WINDOW_HINT,
                );
            }
            for (slot, n) in (self.offset..count).take(PAGE).enumerate() {
                let selected = self.rate == Some(n);
                i.button_enabled(
                    f,
                    Area(x, 126. + 42. * slot as f32, w, 36.),
                    FIRST + slot,
                    &self.option(n, labels),
                    selected,
                    active && !selected,
                );
            }
            let cell = (w - 12.) / 3.;
            for (n, (id, label, show)) in [
                (PREV, "Previous page", self.offset > 0),
                (NEXT, "Next page", self.offset + PAGE < count),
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
    fn only_an_explicit_visible_rate_exposes_save() {
        let mut panel = Panel {
            visible: true,
            snapshot: Some(service::example()),
            ..Panel::default()
        };
        let mut renderer = Renderer::new().unwrap();
        let mut i = Input::default();
        let mut paint = |panel: &Panel, busy| {
            let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            let mut input = Input::default();
            panel.paint(&mut frame, &mut input, 0., 360., busy, Language::German);
            input.hit(180., 420.)
        };
        assert_eq!(paint(&panel, false), Action::None);
        panel.activate(FIRST + 2, &mut i);
        assert!(panel.resolution.is_none());
        panel.activate(FIRST, &mut i);
        assert_eq!(paint(&panel, false), Action::None);
        assert!(panel.activate(SAVE, &mut i).is_none());
        panel.activate(FIRST + 1, &mut i);
        assert_eq!(paint(&panel, false), Action::Control(SAVE));
        assert_eq!(paint(&panel, true), Action::None);
        panel.activate(NEXT, &mut i);
        assert_eq!(paint(&panel, false), Action::None);
        assert!(panel.activate(SAVE, &mut i).is_none());
        panel.activate(PREV, &mut i);
        assert_eq!(paint(&panel, false), Action::Control(SAVE));
        panel.activate(navigation::BACK, &mut i);
        assert!(panel.rate.is_none() && panel.resolution.is_none());
    }
}
