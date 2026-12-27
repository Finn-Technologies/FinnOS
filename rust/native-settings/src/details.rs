//! Paginated lists. Each page owns its worker and snapshot.
mod cell;
use crate::i18n::Language;
use crate::radio::{Kind, Power, Reading, Request};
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
const CONNECT: usize = 300;
const DISCONNECT: usize = CONNECT + PAGE;
const END_DEVICE: usize = DISCONNECT + PAGE;
const SCAN: usize = 370;
const END_SCAN: usize = SCAN + PAGE;
const BLUETOOTH_SCAN: usize = END_SCAN;
pub type Snapshot = Result<Vec<Row>, &'static str>;

pub struct Stat {
    pub label: &'static str,
    pub value: Cell,
    pub alert: bool,
}

pub type Summary = [Stat; 2];
pub type Overview = (Option<Summary>, Snapshot);

// Allow two full device rows below the cards even when stacked on a phone.
fn paint_summary(f: &mut Frame, summary: &Summary, x: f32, w: f32, labels: Language) -> f32 {
    let single = w < 440.;
    let col = if single { w } else { (w - SP_3) / 2. };
    let height = if single { 52. } else { 72. };
    for (n, stat) in summary.iter().enumerate() {
        let x = if single {
            x
        } else {
            x + n as f32 * (col + SP_3)
        };
        let y = if single {
            64. + n as f32 * (height + 6.)
        } else {
            64.
        };
        f.card(Area(x, y, col, height), false);
        let center = y + height * 0.5;
        f.label(
            labels.text(stat.label),
            x + SP_3,
            center - 11.,
            LABEL,
            col - 2. * SP_3,
            WINDOW_CAPTION,
        );
        f.label(
            &stat.value.render(labels),
            x + SP_3,
            center + 10.,
            BODY,
            col - 2. * SP_3,
            if stat.alert { DANGER } else { WINDOW_INK },
        );
    }
    if single {
        180.
    } else {
        148.
    }
}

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

pub fn is_connection_target(id: usize) -> bool {
    (CONNECT..END_DEVICE).contains(&id)
}

pub fn is_radio_target(id: usize) -> bool {
    matches!(id, TURN_ON | TURN_OFF | BLUETOOTH_SCAN)
        || is_connection_target(id)
        || (SCAN..END_SCAN).contains(&id)
}

#[cfg(feature = "sdk-preferences")]
const FIRST_ITEM: usize = 270;

// These controls identify a slot on the current page, not a device or
// account. Other controls (including the filter and footer) have fixed IDs.
fn row_slot(id: usize) -> bool {
    #[cfg(feature = "sdk-preferences")]
    if (FIRST_ITEM..FIRST_ITEM + PAGE).contains(&id) || crate::users::directory::row_slot(id) {
        return true;
    }
    is_connection_target(id) || (SCAN..END_SCAN).contains(&id)
}

#[cfg(feature = "sdk-preferences")]
pub type Query = std::sync::Arc<dyn Fn() -> Snapshot + Send + Sync>;
#[cfg(feature = "sdk-preferences")]
pub type Links = Result<Vec<(Row, Query)>, &'static str>;

#[derive(Clone)]
pub enum Reader {
    Rows(fn() -> Snapshot),
    Accounts(fn() -> Snapshot),
    Summary(fn() -> Overview),
    Radio(Kind),
    #[cfg(feature = "sdk-preferences")]
    Links(fn() -> Links),
    #[cfg(feature = "sdk-preferences")]
    Item(Query),
}

enum ResultSet {
    Rows(Reading),
    Summary(Overview),
    #[cfg(feature = "sdk-preferences")]
    Links(Links),
}

pub struct Source {
    pub read: Reader,
    pub loading: &'static str,
    pub empty: &'static str,
    pub more: &'static str,
}

pub struct List {
    #[cfg(feature = "sdk-preferences")]
    directory: Option<Box<crate::users::directory::Directory>>,
    source: Source,
    data: Option<Snapshot>,
    summary: Option<Summary>,
    extra: Option<(usize, &'static str, bool)>,
    pending: Option<Receiver<ResultSet>>,
    #[cfg(feature = "sdk-preferences")]
    items: Vec<Query>,
    power: Option<Power>,
    warning: Option<&'static str>,
    restore_switch: bool,
    restore_scan: bool,
    restore_device: Option<String>,
    restore_refresh: bool,
    offset: usize,
    painted_offset: Option<usize>,
}

impl List {
    #[cfg(feature = "sdk-preferences")]
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn footer_available(&self) -> bool {
        self.warning.is_none() && !self.pending()
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn loaded(&self) -> bool {
        self.footer_available() && matches!(self.data, Some(Ok(_)))
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn item(&self, id: usize) -> Option<Query> {
        // Only expose the four links currently displayed. Refresh drops
        // both the rows and their queries before the worker is started.
        let n = id.checked_sub(FIRST_ITEM).filter(|n| *n < PAGE)?;
        self.items.get(self.offset + n).cloned()
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn interface(&self, id: usize) -> Option<&crate::network::Interface> {
        let n = id.checked_sub(FIRST_ITEM).filter(|n| *n < PAGE)?;
        let rows = self.data.as_ref()?.as_ref().ok()?;
        match &rows.get(self.offset + n)?.detail {
            Cell::Interface(device) => Some(device),
            _ => None,
        }
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn first_detail(&self) -> Option<&Cell> {
        Some(&self.data.as_ref()?.as_ref().ok()?.first()?.detail)
    }

    #[cfg(feature = "sdk-preferences")]
    fn edit_page(&self, id: usize) -> Option<usize> {
        let rows = self.data.as_ref()?.as_ref().ok()?;
        let n = rows
            .iter()
            .position(|row| matches!(row.title,Cell::Button(_,item,_) if item==id))?;
        Some(n / self.page_size() * self.page_size())
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn editable(&self, id: usize) -> bool {
        self.edit_page(id) == Some(self.offset)
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn reveal_edit(&mut self, id: usize) -> bool {
        if let Some(page) = self.edit_page(id) {
            self.offset = page;
            return true;
        }
        false
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn update_item(&mut self, id: usize, detail: Cell) {
        if self.item(id).is_some() {
            if let Some(Ok(rows)) = &mut self.data {
                if let Some(row) = rows.get_mut(self.offset + (id - FIRST_ITEM)) {
                    row.detail = detail;
                }
            }
        }
    }

    pub fn new(source: Source) -> Self {
        Self {
            #[cfg(feature = "sdk-preferences")]
            directory: matches!(source.read, Reader::Accounts(_)).then(Box::default),
            source,
            data: None,
            summary: None,
            extra: None,
            pending: None,
            #[cfg(feature = "sdk-preferences")]
            items: Vec::new(),
            power: None,
            warning: None,
            restore_switch: false,
            restore_scan: false,
            restore_device: None,
            restore_refresh: false,
            offset: 0,
            painted_offset: None,
        }
    }

    pub fn stale_action(&self, id: usize) -> bool {
        self.painted_offset != Some(self.offset) && row_slot(id)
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

    #[cfg(feature = "sdk-preferences")]
    pub fn connection(&self, id: usize) -> Option<&Cell> {
        if !is_connection_target(id) {
            return None;
        }
        let index = self.offset + (id - CONNECT) % PAGE;
        let row = self.data.as_ref()?.as_ref().ok()?.get(index)?;
        let (_, connected) = row.detail.connection(None)?;
        (connected == (id >= DISCONNECT)).then_some(&row.detail)
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn refresh_connection(&mut self, key: String) {
        self.refresh();
        self.restore_device = Some(key);
    }

    fn start(&mut self, request: Option<Request>) {
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        self.painted_offset = None;
        self.data = None;
        self.summary = None;
        self.power = None;
        self.warning = None;
        self.restore_switch = matches!(request, Some(Request::Power(_)));
        self.restore_scan = matches!(request, Some(Request::BluetoothScan(_)));
        self.restore_device = match &request {
            Some(Request::Device(_, peer)) => Some(peer.address.clone()),
            Some(Request::WifiScan(_, name)) => Some(name.clone()),
            _ => None,
        };
        self.restore_refresh = false;
        self.offset = 0;
        #[cfg(feature = "sdk-preferences")]
        if let Some(directory) = &mut self.directory {
            directory.invalidate();
        }
        #[cfg(feature = "sdk-preferences")]
        self.items.clear();
        let read = self.source.read.clone();
        std::thread::spawn(move || {
            let snapshot = |rows: Snapshot| {
                ResultSet::Rows(Reading {
                    scan: rows.map(|rows| (rows, None)),
                    warning: None,
                })
            };
            let result = match read {
                Reader::Rows(rows) | Reader::Accounts(rows) => snapshot(rows()),
                Reader::Summary(read) => ResultSet::Summary(read()),
                Reader::Radio(kind) => ResultSet::Rows(kind.read(request)),
                #[cfg(feature = "sdk-preferences")]
                Reader::Links(list) => ResultSet::Links(list()),
                #[cfg(feature = "sdk-preferences")]
                Reader::Item(query) => snapshot(query()),
            };
            let _ = tx.send(result);
        });
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.pending else {
            return false;
        };
        self.data = Some(match rx.try_recv() {
            Ok(ResultSet::Summary((summary, rows))) => {
                self.summary = summary;
                rows
            }
            #[cfg(feature = "sdk-preferences")]
            Ok(ResultSet::Links(entries)) => entries.map(|entries| {
                let (rows, items) = entries.into_iter().unzip();
                self.items = items;
                rows
            }),
            Ok(ResultSet::Rows(result)) => {
                self.warning = result.warning;
                result.scan.map(|(rows, power)| {
                    self.power = power;
                    rows
                })
            }
            Err(TryRecvError::Empty) => return false,
            Err(_) => Err("Could not finish reading this list"),
        });
        #[cfg(feature = "sdk-preferences")]
        if let Some(directory) = &mut self.directory {
            directory.refresh(
                self.data
                    .as_ref()
                    .and_then(|r| r.as_deref().ok())
                    .unwrap_or_default(),
            );
        }
        if let (Some(address), Some(Ok(rows))) = (&self.restore_device, &self.data) {
            // A changed connection or adapter may move to another page.
            if let Some(index) = rows.iter().position(|row| {
                #[cfg(feature = "sdk-preferences")]
                if let Cell::SavedStatus(id, _) = &row.state {
                    return id == address;
                }
                #[cfg(feature = "sdk-preferences")]
                if let Cell::Interface(device) = &row.detail {
                    return device.key() == *address;
                }
                self.device_action(row)
                    .is_some_and(|(key, _, _)| key == address)
            }) {
                self.offset = index / PAGE * PAGE;
            }
        }
        self.pending = None;
        true
    }

    fn account_palette(&self) -> bool {
        cfg!(feature = "sdk-preferences")
            && matches!(self.source.read, Reader::Accounts(_))
            && matches!(&self.data, Some(Ok(rows)) if rows.first().is_some_and(|row| row.state == Cell::CurrentUser))
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn edit_accounts(&mut self, edit: impl FnOnce(&mut crate::search::Search)) -> bool {
        let (Some(directory), Some(Ok(rows)), None) =
            (&mut self.directory, &self.data, &self.pending)
        else {
            return false;
        };
        let accepted = directory.edit(rows, &mut self.offset, edit);
        // The text input protocol also queries this editor without
        // changing its filter. Only a new result set invalidates rows.
        if accepted && !directory.has_row_targets() {
            self.painted_offset = None;
        }
        accepted
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn account_action(&mut self, id: usize, i: &mut Input) -> bool {
        let (Some(directory), Some(Ok(rows)), None) =
            (&mut self.directory, &self.data, &self.pending)
        else {
            return false;
        };
        directory.activate(id, rows, i)
    }

    fn account_detail(&self) -> bool {
        #[cfg(feature = "sdk-preferences")]
        if let Some(directory) = &self.directory {
            return directory.detail_open();
        }
        false
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn avatar_visible(&self) -> bool {
        self.offset == 0 && !self.pending() && self.account_palette() && !self.account_detail()
    }

    fn page_size(&self) -> usize {
        if self.summary.is_some() {
            2
        } else if self.account_palette() {
            PAGE - 1
        } else {
            PAGE
        }
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn set_extra(&mut self, extra: Option<(usize, &'static str, bool)>) {
        self.extra = extra;
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn summary(&self) -> Option<&Summary> {
        self.summary.as_ref()
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn set_summary(&mut self, summary: Option<Summary>) {
        self.summary = summary;
        // If the window leaves its output the two cards disappear.
        // Keep the old first item on the newly expanded page.
        self.offset -= self.offset % self.page_size();
    }

    fn has_next(&self) -> bool {
        let Some(Ok(rows)) = &self.data else {
            return false;
        };
        let count = rows.len();
        #[cfg(feature = "sdk-preferences")]
        let count = self.directory.as_ref().map_or(count, |d| d.count(rows));
        self.offset + self.page_size() < count
    }

    fn device_action<'a>(&self, row: &'a Row) -> Option<(&'a str, usize, &'static str)> {
        let power = self.power.as_ref();
        if matches!(self.source.read, Reader::Radio(Kind::Wifi)) {
            let device = crate::wifi::scan_target(row, power)?;
            return Some((device, SCAN, "Scan"));
        }
        let (key, connected) = row.detail.connection(power)?;
        Some(if connected {
            (key, DISCONNECT, "Disconnect")
        } else {
            (key, CONNECT, "Connect")
        })
    }

    fn scan_controller(&self) -> Option<&Power> {
        if !matches!(self.source.read, Reader::Radio(Kind::Bluetooth)) || self.pending.is_some() {
            return None;
        }
        let adapter = self.data.as_ref()?.as_ref().ok()?.first()?;
        self.power.as_ref().filter(|power| {
            power.on && matches!(adapter.title, Cell::BluetoothDiscovery { active: false })
        })
    }

    pub fn activate(&mut self, id: usize) {
        // A selection must always belong to the last painted page. A key
        // repeat can arrive before a paging or refresh redraw.
        #[cfg(feature = "sdk-preferences")]
        if matches!(id, PREVIOUS | NEXT) {
            if self.account_detail() {
                return;
            }
            if (id == PREVIOUS && self.offset > 0) || (id == NEXT && self.has_next()) {
                if let Some(directory) = &mut self.directory {
                    directory.invalidate();
                }
            }
        }
        match id {
            REFRESH => self.refresh(),
            PREVIOUS => self.offset = self.offset.saturating_sub(self.page_size()),
            NEXT if self.has_next() => self.offset += self.page_size(),
            TURN_ON | TURN_OFF if self.offset == 0 => {
                if let Some(power) = &self.power {
                    if power.on == (id == TURN_OFF) {
                        self.start(Some(Request::Power(power.clone())));
                    }
                }
            }
            BLUETOOTH_SCAN => {
                if let Some(power) = self.scan_controller() {
                    self.start(Some(Request::BluetoothScan(power.clone())));
                }
            }
            _ if (SCAN..END_SCAN).contains(&id) => {
                let Some(Ok(rows)) = &self.data else { return };
                let Some(row) = rows.get(self.offset + (id - SCAN)) else {
                    return;
                };
                if let (Some((device, SCAN, _)), Some(power)) =
                    (self.device_action(row), &self.power)
                {
                    self.start(Some(Request::WifiScan(power.clone(), device.to_owned())));
                }
            }
            _ if (CONNECT..END_DEVICE).contains(&id) => {
                let index = self.offset + (id - CONNECT) % PAGE;
                let Some(Ok(rows)) = &self.data else { return };
                let Some(Cell::Bluetooth(peer)) = rows.get(index).map(|row| &row.detail) else {
                    return;
                };
                if let Some(power) = &self.power {
                    if peer.paired && peer.connected == (id >= DISCONNECT) && power.on {
                        self.start(Some(Request::Device(power.clone(), peer.clone())));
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
        // A release can arrive after the redraw, when the same button ID
        // already refers to a different row. Clear old input before restoring
        // any focus by stable device identity below.
        for action in [&mut i.pressed, &mut i.hover, &mut i.focus] {
            if matches!(*action, Action::Control(id) if self.stale_action(id)) {
                *action = Action::None;
            }
        }
        self.painted_offset = (!busy && self.pending.is_none()).then_some(self.offset);
        let x = left + SP_3;
        let w = width - 2. * SP_3;
        let top = self
            .summary
            .as_ref()
            .map_or(64., |summary| paint_summary(f, summary, x, w, labels));
        let message = match &self.data {
            None if self.restore_switch => "Checking radio power…",
            None if self.restore_scan => "Scanning for Bluetooth devices…",
            None if self.restore_device.is_some()
                && matches!(self.source.read, Reader::Radio(Kind::Wifi)) =>
            {
                "Scanning for Wi-Fi networks…"
            }
            None if self.restore_device.is_some()
                && matches!(self.source.read, Reader::Radio(_)) =>
            {
                "Checking Bluetooth connection…"
            }
            None => self.source.loading,
            Some(Err(message)) => message,
            Some(Ok(rows)) if rows.is_empty() => self.source.empty,
            #[cfg(feature = "sdk-preferences")]
            Some(Ok(rows)) if self.directory.is_some() => {
                let end = self.offset + self.page_size();
                if let Some(directory) = &mut self.directory {
                    directory.paint(
                        f,
                        i,
                        (rows, self.offset..end),
                        Area(x, top, w, 278.),
                        busy,
                        labels,
                    );
                }
                ""
            }
            Some(Ok(rows)) => {
                for (n, row) in rows
                    .iter()
                    .skip(self.offset)
                    .take(self.page_size())
                    .enumerate()
                {
                    let y = top + 60. * n as f32;
                    let area = Area(x, y, w, 54.);
                    f.card(area, false);
                    #[cfg(feature = "sdk-preferences")]
                    if let Cell::Interface(device) = &row.detail {
                        let id = FIRST_ITEM + n;
                        if !busy
                            && i.focus == Action::None
                            && self
                                .restore_device
                                .as_ref()
                                .is_some_and(|key| *key == device.key())
                        {
                            i.focus = Action::Control(id);
                        }
                        i.switch(f, area, id, "", device.managed, !busy);
                        draw(f, &row.visible(labels), Area(x, y, w - 62., 54.));
                        continue;
                    }
                    if matches!(self.source.read, Reader::Radio(Kind::Wifi))
                        && row.state == Cell::Label("Connected")
                    {
                        crate::wifi::paint_connected(f, &row.visible(labels), area);
                        continue;
                    }
                    if !busy {
                        #[cfg(feature = "sdk-preferences")]
                        if let Cell::Button(_, id, caption) = row.title {
                            let mut cell = row.visible(labels);
                            let width = w - 100.;
                            // Keep the source of an address visible on
                            // narrow screens with long translated labels.
                            if f.measure(&cell.title, BODY) + f.measure(&cell.state, LABEL)
                                > width - 30.
                                && !cell.state.is_empty()
                            {
                                let second = format!("{}  ·  {}", cell.detail, cell.state);
                                if f.measure(&second, LABEL) <= width - 20. {
                                    cell.detail = second.into();
                                    cell.state = "".into();
                                }
                            }
                            draw(f, &cell, Area(x, y, width, 54.));
                            i.button(
                                f,
                                Area(x + w - 100., y + 10., 90., 34.),
                                id,
                                labels.text(caption),
                                false,
                            );
                            continue;
                        }
                        if let Some((key, start, caption)) = self.device_action(row) {
                            let id = start + n;
                            if self.restore_device.as_deref() == Some(key)
                                && i.focus == Action::None
                            {
                                i.focus = Action::Control(id);
                            }
                            draw(f, &row.visible(labels), Area(x, y, w - 114., 54.));
                            i.button(
                                f,
                                Area(x + w - 114., y + 10., 104., 34.),
                                id,
                                labels.text(caption),
                                false,
                            );
                            continue;
                        }
                    }
                    #[cfg(feature = "sdk-preferences")]
                    if let Cell::SavedStatus(id, _) = &row.state {
                        if !busy
                            && self.restore_device.as_ref() == Some(id)
                            && i.focus == Action::None
                        {
                            i.focus = Action::Control(FIRST_ITEM + n);
                        }
                    }
                    let row = &row.visible(labels);
                    #[cfg(feature = "sdk-preferences")]
                    if !busy && !self.items.is_empty() {
                        draw(f, row, Area(x, y, w - 98., 54.));
                        i.button(
                            f,
                            Area(x + w - 94., y + 10., 84., 34.),
                            FIRST_ITEM + n,
                            labels.text("Open"),
                            false,
                        );
                        continue;
                    }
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
            f.card(Area(x, top, w, 54.), false);
            let (first, second) = crate::i18n::lines(f, labels.text(message), BODY, w - 20.);
            let y = top + if second.is_some() { 17. } else { 27. };
            f.label(first, x + 10., y, BODY, w - 20., WINDOW_HINT);
            if let Some(second) = second {
                f.label(second, x + 10., y + 20., BODY, w - 20., WINDOW_HINT);
            }
        }
        // Refresh has no hit target while the worker is reading. The SDK
        // clears focus on a missing target after paint. Restore it once
        // the button returns, unless focus moved elsewhere in the meantime.
        if busy || !matches!(i.focus, Action::None | Action::Control(REFRESH)) {
            self.restore_refresh = false;
        } else if self.pending.is_some() {
            self.restore_refresh |= i.focus == Action::Control(REFRESH);
        } else if std::mem::take(&mut self.restore_refresh) {
            i.focus = Action::Control(REFRESH);
        }
        let scan = self.scan_controller().is_some();
        if self.pending.is_none() {
            if self.restore_scan && scan && !busy && i.focus == Action::None {
                i.focus = Action::Control(BLUETOOTH_SCAN);
            }
            self.restore_scan = false;
            self.restore_switch = false;
            self.restore_device = None;
        }
        if let Some(warning) = self.warning {
            f.label(labels.text(warning), x + 4., 414., LABEL, w - 8., DANGER);
        }
        // Leave room for the account count and optional filter above the list.
        let actions = if cfg!(feature = "sdk-preferences")
            && matches!(self.source.read, Reader::Accounts(_))
        {
            354.
        } else {
            310.
        };
        let cell = (w - 12.) / 3.;
        for (index, (id, label, enabled)) in [
            (
                PREVIOUS,
                "Previous",
                self.offset > 0 && !self.account_detail(),
            ),
            (NEXT, "Next", self.has_next() && !self.account_detail()),
            (REFRESH, "Refresh", self.pending.is_none()),
        ]
        .into_iter()
        .enumerate()
        {
            if enabled && !busy {
                i.button(
                    f,
                    Area(x + index as f32 * (cell + 6.), actions, cell, 34.),
                    id,
                    labels.text(label),
                    false,
                );
            }
        }
        if !busy {
            // Reserve the secondary action's area even when disabled.
            // Repeated clicks must never open full Settings.
            let extra = matches!(self.source.read, Reader::Radio(Kind::Bluetooth))
                .then_some((BLUETOOTH_SCAN, "Scan", scan))
                .or(self.extra);
            let width = if extra.is_some() { w - 144. } else { w };
            let mut more = labels.text(self.source.more);
            if extra.is_some() && f.measure(more, BODY) > width - SP_6 {
                more = labels.text("Open Settings");
            }
            i.button(f, Area(x, actions + 45., width, 36.), MORE, more, false);
            if let Some((id, label, enabled)) = extra {
                let area = Area(x + width + SP_2, 355., 136., 36.);
                #[cfg(feature = "sdk-preferences")]
                i.button_enabled(f, area, id, labels.text(label), false, enabled);
                #[cfg(not(feature = "sdk-preferences"))]
                if enabled {
                    i.button(f, area, id, labels.text(label), false);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{window::Action, Renderer, Theme};

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn only_the_signed_in_row_gets_avatar_controls() {
        use crate::users;
        let mut list = List::new(users::SOURCE);
        let mut renderer = Renderer::new().unwrap();
        let mut rows = (0..7)
            .map(|n| Row {
                title: format!("Review User {n}").into(),
                state: "".into(),
                detail: format!("user{n}").into(),
            })
            .collect::<Vec<_>>();
        // Even a row displaying the identical label is not a current UID.
        rows[0].state = "You".into();
        list.data = Some(Ok(rows));
        assert!(!list.avatar_visible());
        assert_eq!(list.page_size(), 4);
        list.data.as_mut().unwrap().as_mut().unwrap()[0].state = Cell::CurrentUser;
        assert!(list.avatar_visible());
        assert_eq!(list.page_size(), 3);
        for (width, first, step, center) in [(360., 43.5, 39., 158.), (550., 286., 32., 148.)] {
            for (scale, dark, language) in [
                (1., false, Language::English),
                (1.5, true, Language::German),
                (2., false, Language::Turkish),
            ] {
                let mut paint = |list: &mut List, busy| {
                    let mut f = renderer
                        .frame(
                            (width * scale) as u32,
                            (480. * scale) as u32,
                            scale,
                            Theme {
                                dark,
                                ..Default::default()
                            },
                        )
                        .unwrap();
                    let mut i = Input::default();
                    list.paint_with(&mut f, &mut i, (0., width), busy, language, users::paint);
                    i
                };
                let active = paint(&mut list, false);
                let pending = paint(&mut list, true);
                list.key(NamedKey::PageDown);
                assert!(!list.avatar_visible());
                assert_eq!(list.offset, 3);
                let next = paint(&mut list, false);
                for (n, expected) in finn_native::Avatar::CHOICES.iter().enumerate() {
                    let x = first + step * n as f32;
                    let Action::Control(id) = active.hit(x, center) else {
                        panic!("Missing avatar {n}")
                    };
                    assert_eq!(users::avatar::choice(id), Some(*expected));
                    assert_eq!(next.hit(x, center), Action::None);
                    assert_eq!(pending.hit(x, center), Action::None);
                }
                assert_eq!(active.hit(width - 50., 370.), Action::Control(REFRESH));
                list.activate(NEXT);
                assert_eq!(list.offset, 6);
                list.key(NamedKey::PageUp);
                list.key(NamedKey::PageUp);
                assert!(list.avatar_visible());
            }
        }
        let (_tx, rx) = mpsc::channel();
        list.pending = Some(rx);
        assert!(!list.avatar_visible());
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn changing_output_availability_keeps_rows_reachable() {
        let mut list = List::new(crate::display::SOURCE);
        list.data = Some(Ok((0..7)
            .map(|n| Row {
                title: n.to_string().into(),
                detail: "".into(),
                state: "".into(),
            })
            .collect()));
        let cards = || {
            crate::display::summary(
                finn_native::window::OutputMode {
                    width: 800,
                    height: 600,
                    refresh_millihertz: None,
                },
                Language::English,
            )
        };
        list.set_summary(Some(cards()));
        for _ in 0..3 {
            list.activate(NEXT);
        }
        assert_eq!(list.offset, 6);
        list.set_summary(None);
        assert_eq!(list.offset, 4);
        assert!(!list.has_next());
        list.set_summary(Some(cards()));
        assert_eq!(list.offset, 4);
        assert!(list.has_next());
        list.activate(PREVIOUS);
        assert_eq!(list.offset, 2);
    }

    #[test]
    fn refresh_keeps_focus_across_slow_reads_without_stealing_it() {
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut list = List::new(crate::power::SOURCE);
        let mut input = Input::default();
        let mut paint = |list: &mut List, input: &mut Input| {
            input.chrome(&mut frame, 360.);
            list.paint(&mut frame, input, 0., 360., false, Language::English);
            input.hit(290., 327.)
        };
        let refresh = Action::Control(REFRESH);
        for moved in [false, true] {
            let (_tx, rx) = mpsc::channel();
            list.pending = Some(rx);
            input.focus = refresh;
            assert_eq!(paint(&mut list, &mut input), Action::None);
            input.focus = Action::None;
            assert_eq!(paint(&mut list, &mut input), Action::None);
            if moved {
                input.focus = Action::Control(MORE);
            }
            list.pending = None;
            assert_eq!(paint(&mut list, &mut input), refresh);
            assert_eq!(
                input.focus,
                if moved {
                    Action::Control(MORE)
                } else {
                    refresh
                }
            );
            input.focus = Action::None;
            paint(&mut list, &mut input);
            assert_eq!(input.focus, Action::None);
        }
    }

    #[test]
    fn paging_cancels_input_for_reused_rows_before_and_after_redraw() {
        let mut list = List::new(crate::wifi::SOURCE);
        let names: Vec<_> = (0..8).map(|n| format!("wlan{n}")).collect();
        list.data = Some(Ok(names
            .iter()
            .map(|name| Row {
                title: name.clone().into(),
                state: "disconnected".into(),
                detail: "Wi-Fi adapter".into(),
            })
            .collect()));
        list.power = Some(Power {
            adapters: names,
            on: true,
        });
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut paint = |list: &mut List, input: &mut Input| {
            input.chrome(&mut frame, 360.);
            list.paint(&mut frame, input, 0., 360., false, Language::English);
            input.hit(290., 151.)
        };
        let mut input = Input::default();
        let slot = SCAN + 1;
        let action = Action::Control(slot);
        assert_eq!(paint(&mut list, &mut input), action);
        for key in [NamedKey::PageDown, NamedKey::PageUp] {
            input.hover = action;
            input.focus = action;
            input.pressed = action;
            list.key(key);
            assert!(list.stale_action(slot));
            assert!(list.stale_action(CONNECT));
            assert!(list.stale_action(END_DEVICE - 1));
            assert!(!list.stale_action(REFRESH));
            assert_eq!(paint(&mut list, &mut input), action);
            assert_eq!([input.hover, input.focus, input.pressed], [Action::None; 3]);
            assert!(!list.stale_action(slot));
        }
        // A no-op at the top leaves both the mapping and focus alone.
        input.focus = action;
        list.key(NamedKey::PageUp);
        paint(&mut list, &mut input);
        assert_eq!(input.focus, action);
        input.focus = Action::Control(NEXT);
        list.key(NamedKey::PageDown);
        paint(&mut list, &mut input);
        assert_eq!(input.focus, Action::Control(NEXT));
    }

    #[test]
    fn refresh_replaces_row_identity_even_on_the_same_page() {
        let mut list = List::new(Source {
            read: Reader::Rows(|| Ok(Vec::new())),
            loading: "",
            empty: "",
            more: "",
        });
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut input = Input::default();
        list.paint(&mut frame, &mut input, 0., 360., false, Language::English);
        input.pressed = Action::Control(CONNECT);
        input.focus = Action::Control(REFRESH);
        list.key(NamedKey::F5);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !list.poll() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(list.stale_action(CONNECT));
        list.paint(&mut frame, &mut input, 0., 360., false, Language::English);
        assert_eq!(input.pressed, Action::None);
        assert_eq!(input.focus, Action::Control(REFRESH));
    }

    #[test]
    fn scan_follows_the_adapter_when_it_moves_and_never_targets_a_cached_name() {
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut list = List::new(crate::wifi::SOURCE);
        let mut rows = (0..4)
            .map(|_| Row {
                title: String::from("wlan0").into(),
                state: "Cached".into(),
                detail: Cell::Format("%1% signal", "80".into()),
            })
            .collect::<Vec<_>>();
        rows[0] = Row {
            title: "Wi-Fi".into(),
            state: "On".into(),
            detail: "NetworkManager radio".into(),
        };
        rows.push(Row {
            title: String::from("wlan0").into(),
            state: "connected".into(),
            detail: "Wi-Fi adapter".into(),
        });
        let power = Power {
            adapters: vec!["wlan0".into()],
            on: true,
        };
        let (tx, rx) = mpsc::channel();
        list.pending = Some(rx);
        list.restore_device = Some("wlan0".into());
        list.activate(SCAN);
        assert!(!list.poll());
        tx.send(ResultSet::Rows(Reading {
            scan: Ok((rows, Some(power))),
            warning: None,
        }))
        .ok()
        .unwrap();
        assert!(list.poll());
        assert_eq!(list.offset, 4);
        let mut paint = |list: &mut List, busy, y| {
            let mut i = Input::default();
            list.paint(&mut frame, &mut i, 0., 360., busy, Language::Turkish);
            (i.focus, i.hit(290., y))
        };
        assert_eq!(
            paint(&mut list, false, 91.),
            (Action::Control(SCAN), Action::Control(SCAN))
        );
        assert_eq!(paint(&mut list, true, 91.).1, Action::None);
        list.key(NamedKey::PageUp);
        assert_eq!(paint(&mut list, false, 151.).1, Action::None);
        list.activate(SCAN + 1);
        assert!(list.pending.is_none());
    }

    #[test]
    fn only_an_idle_powered_bluetooth_controller_offers_discovery() {
        let mut list = List::new(crate::bluetooth::SOURCE);
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut target = |list: &mut List, busy| {
            let mut input = Input::default();
            input.chrome(&mut frame, 360.);
            list.paint(&mut frame, &mut input, 0., 360., busy, Language::German);
            input.hit(280., 373.)
        };
        for (active, on) in [(true, true), (false, false), (false, true)] {
            let row = Row {
                title: Cell::BluetoothDiscovery { active },
                state: (if on { "On" } else { "Off" }).into(),
                detail: "Test adapter".into(),
            };
            list.power = Some(Power {
                adapters: vec!["02:00:00:00:00:01".into()],
                on,
            });
            list.data = Some(Ok(vec![row]));
            assert_eq!(target(&mut list, true), Action::None);
            if on && !active {
                assert_eq!(target(&mut list, false), Action::Control(BLUETOOTH_SCAN));
            } else {
                assert_eq!(target(&mut list, false), Action::None);
                list.activate(BLUETOOTH_SCAN);
                assert!(list.pending.is_none());
            }
            list.data.as_mut().unwrap().as_mut().unwrap()[0].title = "Bluetooth".into();
            assert_eq!(target(&mut list, false), Action::None);
            list.activate(BLUETOOTH_SCAN);
            assert!(list.pending.is_none());
        }
    }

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

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn selection_and_focus_targets_follow_only_the_visible_snapshot() {
        let mut list = List::new(Source {
            read: Reader::Links(|| Ok(vec![])),
            loading: "",
            empty: "",
            more: "",
        });
        let row = |n: usize| Row {
            title: n.to_string().into(),
            state: "".into(),
            detail: "".into(),
        };
        list.data = Some(Ok((0..5).map(row).collect()));
        list.items = (0..5)
            .map(|n| std::sync::Arc::new(move || Ok(vec![row(n)])) as Query)
            .collect();
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut input = Input::default();
        let mut paint = |list: &mut List, busy| {
            input.chrome(&mut frame, 360.);
            list.paint(&mut frame, &mut input, 0., 360., busy, Language::German);
            [input.hit(304., 90.), input.hit(304., 150.)]
        };
        assert_eq!(
            paint(&mut list, false),
            [Action::Control(FIRST_ITEM), Action::Control(FIRST_ITEM + 1)]
        );
        assert!(list.item(FIRST_ITEM + 4).is_none());
        assert!(list.item(FIRST_ITEM - 1).is_none());
        list.key(NamedKey::PageDown);
        assert!(list.stale_action(FIRST_ITEM));
        assert_eq!(
            paint(&mut list, false),
            [Action::Control(FIRST_ITEM), Action::None]
        );
        assert!(!list.stale_action(FIRST_ITEM));
        assert!(list.item(FIRST_ITEM + 1).is_none());
        assert_eq!(list.item(FIRST_ITEM).unwrap()().unwrap(), [row(4)]);
        assert_eq!(paint(&mut list, true), [Action::None; 2]);
        list.refresh();
        assert!(list.item(FIRST_ITEM).is_none());
        assert_eq!(paint(&mut list, false), [Action::None; 2]);
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn profile_edits_follow_the_visible_row_across_pages() {
        use finn_native::{Renderer, Theme};
        let mut list = List::new(crate::network::SOURCE);
        let edit = 341;
        list.data = Some(Ok((0..6)
            .map(|n| Row {
                title: if n == 5 {
                    Cell::Button("DNS", edit, "Edit")
                } else {
                    "IPv4".into()
                },
                state: "Manual".into(),
                detail: "192.0.2.51".into(),
            })
            .collect()));
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut input = Input::default();
        let mut paint = |list: &mut List, busy| {
            input.chrome(&mut frame, 360.);
            list.paint(&mut frame, &mut input, 0., 360., busy, Language::Turkish);
            input.hit(295., 149.)
        };
        assert!(!list.editable(edit));
        assert_eq!(paint(&mut list, false), Action::None);
        assert!(!list.reveal_edit(edit + 1));
        assert!(list.reveal_edit(edit));
        assert!(list.editable(edit));
        assert_eq!(paint(&mut list, false), Action::Control(edit));
        assert_eq!(paint(&mut list, true), Action::None);
        list.key(NamedKey::PageUp);
        assert!(!list.editable(edit));
        list.data = None;
        assert!(!list.reveal_edit(edit));
        assert!(!list.editable(edit));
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
