//! The scale grid changes only the user's desktop preference. Active
//! resolution and per-output pixel density belong to the display service.
use crate::i18n::Language;
use finn_native::{
    preferences::display::Scale,
    tokens::*,
    window::{Action, Input, NamedKey},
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

fn choice(id: usize) -> Option<u16> {
    Scale::PRESETS.get(id.checked_sub(FIRST)?).copied()
}

#[derive(Default)]
pub struct Panel {
    pub visible: bool,
    current: Option<Scale>,
    pending: Option<Receiver<io::Result<Scale>>>,
    error: Option<String>,
}

impl Panel {
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    fn start(&mut self, task: impl FnOnce() -> io::Result<Scale> + Send + 'static) {
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.error = None;
        std::thread::spawn(move || {
            let _ = tx.send(task());
        });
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
        match result {
            Ok(saved) => self.current = Some(saved),
            Err(error) => {
                self.current = None;
                self.error = Some(error.to_string());
            }
        }
        true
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
        if (!self.visible && id == OPEN) || (self.visible && id == REFRESH) {
            self.current = None;
            self.visible = true;
            self.start(Scale::load);
            input.focus = Action::None;
        } else if self.visible {
            if let (Some(current), Some(p)) = (self.current, choice(id)) {
                if !current.selected(p) {
                    self.start(move || current.save(p));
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
                let Action::Control(id) = input.focus else {
                    return false;
                };
                if choice(id).is_none() {
                    return false;
                }
                self.activate(id, input);
            }
            _ => return false,
        }
        true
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
        let message = match self.current {
            Some(_) if self.pending() => labels.text("Saving scale…").to_owned(),
            Some(s) => labels
                .text("Scale preference   %1")
                .replace("%1", &labels.percent(format_args!("{:.0}", s.percent()))),
            None if self.pending() => labels.text("Reading display settings…").to_owned(),
            None => labels.text("Scale unavailable").to_owned(),
        };
        f.label(&message, x, 106., BODY, w, WINDOW_HINT);
        let inset = SP_3;
        let available = w - 2. * inset;
        let columns = (((available + 6.) / 70.).floor() as usize).clamp(1, 5);
        let cell = (available + 6.) / columns as f32 - 6.;
        let rows = Scale::PRESETS.len().div_ceil(columns);
        let height = rows as f32 * 40. - 6. + 2. * inset;
        f.card(Area(x, 130., w, height), false);
        for (n, p) in Scale::PRESETS.into_iter().enumerate() {
            let checked = self.current.is_some_and(|s| s.selected(p));
            let area = Area(
                x + inset + (n % columns) as f32 * (cell + 6.),
                130. + inset + (n / columns) as f32 * 40.,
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
        let top = 150. + height;
        if let Some(error) = &self.error {
            f.label(labels.text(error), x, top, LABEL, w, DANGER);
        } else {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn current_disabled_and_out_of_range_presets_do_not_save() {
        let mut panel = Panel {
            visible: true,
            current: Some(Scale::default()),
            ..Panel::default()
        };
        let mut renderer = Renderer::new().unwrap();
        for (width, left, second, last_x, last_y) in
            [(360., 0., 140., 140., 239.), (800., 250., 420., 720., 199.)]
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
                assert_eq!(i.hit(second, 159.), Action::None);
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
        assert_eq!(i.hit(50., 159.), Action::None);
        assert_eq!(i.hit(50., 328.), Action::None);
        drop(tx);
        assert!(panel.poll());
        assert!(panel.error.is_some());
        panel.paint(&mut frame, &mut i, 0., 360., false, Language::Turkish);
        assert_eq!(i.hit(50., 159.), Action::None);
        assert_eq!(i.hit(50., 328.), Action::Control(REFRESH));
    }
}
