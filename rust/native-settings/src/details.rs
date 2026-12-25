//! Paginated lists. Each page owns its worker and snapshot.
mod cell;
use crate::i18n::Language;
use crate::radio::{Kind, Power, Reading};
pub use cell::Cell;
use finn_native::{
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};
use std::borrow::Cow;
use std::sync::mpsc::{self, Receiver, TryRecvError};

const PREVIOUS: usize = 30;
const NEXT: usize = 31;
pub const REFRESH: usize = 32;
pub const MORE: usize = 33;
const TURN_ON: usize = 36;
const TURN_OFF: usize = 37;
const PAGE: usize = 4;
pub type Snapshot = Result<Vec<Row>, &'static str>;

#[derive(Debug, PartialEq)]
pub struct Row<T = Cell> {
    pub title: T,
    pub state: T,
    pub detail: T,
}

pub type Visible<'a> = Row<Cow<'a, str>>;

impl Row {
    pub fn visible(&self, labels: Language) -> Visible<'_> {
        Row {
            title: self.title.render(labels),
            state: self.state.render(labels),
            detail: self.detail.render(labels),
        }
    }

    #[cfg(test)]
    pub fn english(&self) -> Visible<'_> {
        self.visible(Language::English)
    }
}

pub fn is_radio_target(id: usize) -> bool {
    matches!(id, TURN_ON | TURN_OFF)
}

#[derive(Clone, Copy)]
pub enum Reader {
    Rows(fn() -> Snapshot),
    Radio(Kind),
}

pub struct Source {
    pub read: Reader,
    pub loading: &'static str,
    pub empty: &'static str,
    pub more: &'static str,
}

pub struct List {
    source: Source,
    data: Option<Snapshot>,
    pending: Option<Receiver<Reading>>,
    power: Option<Power>,
    warning: Option<&'static str>,
    restore_switch: bool,
    offset: usize,
}

impl List {
    #[cfg(feature = "sdk-preferences")]
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn new(source: Source) -> Self {
        Self {
            source,
            data: None,
            pending: None,
            power: None,
            warning: None,
            restore_switch: false,
            offset: 0,
        }
    }
    pub fn key(&mut self, key: NamedKey) {
        match key {
            NamedKey::PageUp => self.activate(PREVIOUS),
            NamedKey::PageDown => self.activate(NEXT),
            NamedKey::F5 => self.refresh(),
            _ => {}
        }
    }

    pub fn refresh(&mut self) {
        self.start(None);
    }

    fn start(&mut self, request: Option<Power>) {
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.data = None;
        self.power = None;
        self.warning = None;
        self.restore_switch = request.is_some();
        self.offset = 0;
        let read = self.source.read;
        std::thread::spawn(move || {
            let result = match read {
                Reader::Rows(rows) => Reading {
                    scan: rows().map(|rows| (rows, None)),
                    warning: None,
                },
                Reader::Radio(kind) => kind.read(request),
            };
            let _ = tx.send(result);
        });
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        self.data = Some(match rx.try_recv() {
            Ok(result) => {
                self.warning = result.warning;
                result.scan.map(|(rows, power)| {
                    self.power = power;
                    rows
                })
            }
            Err(TryRecvError::Empty) => return false,
            Err(_) => Err("Could not finish reading this list"),
        });
        self.pending = None;
        true
    }

    fn has_next(&self) -> bool {
        matches!(&self.data, Some(Ok(rows)) if self.offset + PAGE < rows.len())
    }

    pub fn activate(&mut self, id: usize) {
        match id {
            REFRESH => self.refresh(),
            PREVIOUS => self.offset = self.offset.saturating_sub(PAGE),
            NEXT if self.has_next() => self.offset += PAGE,
            TURN_ON | TURN_OFF if self.offset == 0 => {
                if let Some(power) = &self.power {
                    if power.on == (id == TURN_OFF) {
                        self.start(self.power.clone());
                    }
                }
            }
            _ => {}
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
        self.paint_with(
            f,
            i,
            (left, width),
            busy,
            labels,
            |f, row, Area(x, y, w, _)| {
                let status = f.measure(&row.state, LABEL).min(w * 0.45);
                f.label(
                    &row.title,
                    x + 10.,
                    y + 15.,
                    BODY,
                    w - status - 30.,
                    WINDOW_INK,
                );
                f.label(
                    &row.state,
                    x + w - status - 10.,
                    y + 15.,
                    LABEL,
                    status.ceil(),
                    WINDOW_CAPTION,
                );
                f.label(&row.detail, x + 10., y + 38., LABEL, w - 20., WINDOW_HINT);
            },
        );
    }

    pub fn paint_with(
        &mut self,
        f: &mut Frame,
        i: &mut Input,
        (left, width): (f32, f32),
        busy: bool,
        labels: Language,
        draw: fn(&mut Frame, &Visible, Area),
    ) {
        let x = left + SP_3;
        let w = width - 2. * SP_3;
        let message = match &self.data {
            None if self.restore_switch => "Checking radio power…",
            None => self.source.loading,
            Some(Err(message)) => message,
            Some(Ok(rows)) if rows.is_empty() => self.source.empty,
            Some(Ok(rows)) => {
                for (n, row) in rows.iter().skip(self.offset).take(PAGE).enumerate() {
                    let row = &row.visible(labels);
                    let y = 64. + 60. * n as f32;
                    let area = Area(x, y, w, 54.);
                    f.card(area, false);
                    if n + self.offset == 0 {
                        if let Some(power) = self.power.as_ref().filter(|_| !busy) {
                            let id = if power.on { TURN_OFF } else { TURN_ON };
                            if self.restore_switch
                                && matches!(
                                    i.focus,
                                    Action::None | Action::Control(TURN_ON | TURN_OFF)
                                )
                            {
                                i.focus = Action::Control(id);
                            }
                            #[cfg(feature = "sdk-preferences")]
                            {
                                f.label(&row.title, x + 10., y + 15., BODY, w - 134., WINDOW_INK);
                                f.label(
                                    &row.detail,
                                    x + 10.,
                                    y + 38.,
                                    LABEL,
                                    w - 134.,
                                    WINDOW_HINT,
                                );
                                i.switch(
                                    f,
                                    Area(x + w - 116., y + 7., 116., 40.),
                                    id,
                                    &row.state,
                                    power.on,
                                    true,
                                );
                            }
                            #[cfg(not(feature = "sdk-preferences"))]
                            {
                                draw(f, row, Area(x, y, w - 100., 54.));
                                i.button(
                                    f,
                                    Area(x + w - 96., y + 10., 86., 34.),
                                    id,
                                    labels.text(if power.on { "Turn off" } else { "Turn on" }),
                                    false,
                                );
                            }
                            continue;
                        }
                    }
                    draw(f, row, area);
                }
                ""
            }
        };
        if !message.is_empty() {
            f.card(Area(x, 64., w, 54.), false);
            let (first, second) = crate::i18n::lines(f, labels.text(message), BODY, w - 20.);
            let y = if second.is_some() { 81. } else { 91. };
            f.label(first, x + 10., y, BODY, w - 20., WINDOW_HINT);
            if let Some(second) = second {
                f.label(second, x + 10., y + 20., BODY, w - 20., WINDOW_HINT);
            }
        }
        if self.pending.is_none() {
            self.restore_switch = false;
        }
        if let Some(warning) = self.warning {
            f.label(labels.text(warning), x + 4., 414., LABEL, w - 8., DANGER);
        }
        let cell = (w - 12.) / 3.;
        for (index, (id, label, enabled)) in [
            (PREVIOUS, "Previous", self.offset > 0),
            (NEXT, "Next", self.has_next()),
            (REFRESH, "Refresh", self.pending.is_none()),
        ]
        .into_iter()
        .enumerate()
        {
            if enabled && !busy {
                i.button(
                    f,
                    Area(x + index as f32 * (cell + 6.), 310., cell, 34.),
                    id,
                    labels.text(label),
                    false,
                );
            }
        }
        if !busy {
            i.button(
                f,
                Area(x, 355., w, 36.),
                MORE,
                labels.text(self.source.more),
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{window::Action, Renderer, Theme};

    #[test]
    fn radio_commands_are_confined_to_the_first_visible_known_controller() {
        let mut renderer = Renderer::new().unwrap();
        for (width, left) in [(360., 0.), (800., 250.)] {
            let mut frame = renderer
                .frame(width as u32, 480, 1., Theme::default())
                .unwrap();
            let mut list = List::new(crate::wifi::SOURCE);
            list.data = Some(Ok((0..5)
                .map(|_| Row {
                    title: "Wi-Fi".into(),
                    state: "On".into(),
                    detail: "Radio".into(),
                })
                .collect()));
            let mut input = Input::default();
            let mut paint = |list: &mut List, busy| {
                input.chrome(&mut frame, width);
                list.paint(
                    &mut frame,
                    &mut input,
                    left,
                    width - left,
                    busy,
                    Language::German,
                );
                input.hit(width - 50., 92.)
            };
            assert_eq!(paint(&mut list, false), Action::None);
            for on in [true, false] {
                list.power = Some(Power {
                    adapters: vec!["wlan0".into()],
                    on,
                });
                assert_eq!(paint(&mut list, true), Action::None);
                let target = if on { TURN_OFF } else { TURN_ON };
                assert_eq!(paint(&mut list, false), Action::Control(target));
                list.activate(if on { TURN_ON } else { TURN_OFF });
                assert!(list.pending.is_none());
                list.key(NamedKey::PageDown);
                assert_eq!(paint(&mut list, false), Action::None);
                list.activate(target);
                assert!(list.pending.is_none());
                list.key(NamedKey::PageUp);
            }
        }
    }

    #[test]
    fn paging_and_refresh_never_expose_inactive_targets() {
        let mut net = List::new(crate::network::SOURCE);
        net.data = Some(Ok((0..5)
            .map(|id| Row {
                title: format!("eth{id}").into(),
                state: "UP".into(),
                detail: "192.0.2.1/24".into(),
            })
            .collect()));
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        net.paint(&mut f, &mut i, 0., 360., false, Language::German);
        assert_eq!(i.hit(40., 325.), Action::None);
        assert_eq!(i.hit(180., 325.), Action::Control(NEXT));
        net.key(NamedKey::PageDown);
        net.key(NamedKey::PageDown);
        assert_eq!(net.offset, 4);
        net.key(NamedKey::PageUp);
        assert_eq!(net.offset, 0);
        let (tx, rx) = mpsc::channel();
        net.pending = Some(rx);
        net.data = None;
        let mut i = Input::default();
        net.paint(&mut f, &mut i, 0., 360., true, Language::Turkish);
        assert_eq!(i.hit(300., 325.), Action::None);
        assert_eq!(i.hit(180., 370.), Action::None);
        drop(tx);
        assert!(net.poll());
        assert!(matches!(net.data, Some(Err(_))));
    }
}
