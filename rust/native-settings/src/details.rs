//! Paginated read-only lists. Each page owns its worker and snapshot.
use finn_native::{
    tokens::*,
    window::{Input, NamedKey},
    Area, Frame,
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

const PREVIOUS: usize = 30;
const NEXT: usize = 31;
const REFRESH: usize = 32;
pub const MORE: usize = 33;
const PAGE: usize = 4;
pub type Snapshot = Result<Vec<Row>, &'static str>;

#[derive(Debug, PartialEq)]
pub struct Row {
    pub title: String,
    pub state: String,
    pub detail: String,
}

pub struct Source {
    pub read: fn() -> Snapshot,
    pub loading: &'static str,
    pub empty: &'static str,
    pub more: &'static str,
}

pub struct List {
    source: Source,
    data: Option<Snapshot>,
    pending: Option<Receiver<Snapshot>>,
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
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.data = None;
        self.offset = 0;
        let read = self.source.read;
        std::thread::spawn(move || {
            let _ = tx.send(read());
        });
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        self.data = Some(match rx.try_recv() {
            Ok(data) => data,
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
            _ => {}
        }
    }

    pub fn paint(&self, f: &mut Frame, i: &mut Input, left: f32, width: f32, busy: bool) {
        self.paint_with(f, i, left, width, busy, |f, row, Area(x, y, w, _)| {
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
        });
    }

    pub fn paint_with(
        &self,
        f: &mut Frame,
        i: &mut Input,
        left: f32,
        width: f32,
        busy: bool,
        draw: fn(&mut Frame, &Row, Area),
    ) {
        let x = left + SP_3;
        let w = width - 2. * SP_3;
        let message = match &self.data {
            None => self.source.loading,
            Some(Err(message)) => message,
            Some(Ok(rows)) if rows.is_empty() => self.source.empty,
            Some(Ok(rows)) => {
                for (n, row) in rows.iter().skip(self.offset).take(PAGE).enumerate() {
                    let y = 64. + 60. * n as f32;
                    let area = Area(x, y, w, 54.);
                    f.card(area, false);
                    draw(f, row, area);
                }
                ""
            }
        };
        if !message.is_empty() {
            f.card(Area(x, 64., w, 54.), false);
            f.label(message, x + 10., 91., BODY, w - 20., WINDOW_HINT);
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
                    label,
                    false,
                );
            }
        }
        if !busy {
            i.button(f, Area(x, 355., w, 36.), MORE, self.source.more, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{window::Action, Renderer, Theme};

    #[test]
    fn paging_and_refresh_never_expose_inactive_targets() {
        let mut net = List::new(crate::network::SOURCE);
        net.data = Some(Ok((0..5)
            .map(|id| Row {
                title: format!("eth{id}"),
                state: "UP".into(),
                detail: "192.0.2.1/24".into(),
            })
            .collect()));
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        net.paint(&mut f, &mut i, 0., 360., false);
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
        net.paint(&mut f, &mut i, 0., 360., true);
        assert_eq!(i.hit(300., 325.), Action::None);
        assert_eq!(i.hit(180., 370.), Action::None);
        drop(tx);
        assert!(net.poll());
        assert!(matches!(net.data, Some(Err(_))));
    }
}
