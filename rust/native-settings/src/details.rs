//! Paginated lists. Each page owns its worker and snapshot.
mod cell;
mod live_radio;
#[cfg(feature = "sdk-preferences")]
use crate::choice_list::{card_pane, paint_thumb, thumb_track};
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

pub(super) const PREVIOUS: usize = 30;
pub(super) const NEXT: usize = 31;
pub const REFRESH: usize = 32;
pub const MORE: usize = 33;
const TURN_ON: usize = 36;
const TURN_OFF: usize = 37;
const PAGE: usize = 4;
const STRIDE: f32 = 60.;
const ROW_HEIGHT: f32 = 54.;
const BUTTON_HEIGHT: f32 = 34.;
const BUTTON_INSET: f32 = (ROW_HEIGHT - BUTTON_HEIGHT) * 0.5;
// A continuous viewport can show parts of two edge rows at once.
const SLOTS: usize = PAGE + 1;
const CONNECT: usize = 300;
const DISCONNECT: usize = CONNECT + SLOTS;
const END_DEVICE: usize = DISCONNECT + SLOTS;
const SCAN: usize = 370;
const END_SCAN: usize = SCAN + SLOTS;
const BLUETOOTH_SCAN: usize = END_SCAN;
pub type Snapshot = Result<Vec<Row>, &'static str>;

#[derive(Debug, PartialEq)]
pub struct Stat {
    pub label: &'static str,
    pub value: Cell,
    pub alert: bool,
}

pub type Summary = [Stat; 2];
pub type Overview = (Option<Summary>, Snapshot);

// Each visible overview owns a sampler. A delayed Power reply must
// never replace a Network reading when the user switches pages.
#[derive(Default)]
pub struct OverviewUpdates(crate::sampling::Sampler<Overview>);

impl OverviewUpdates {
    #[cfg(any(feature = "sdk-preferences", test))]
    pub fn pending(&self) -> bool {
        self.0.pending()
    }

    pub fn poll(&mut self, active: Option<&mut List>, now: std::time::Instant) -> bool {
        // A manual refresh owns the next snapshot, even if its reply
        // arrives during the same turn of the event loop.
        let read = active.as_deref().and_then(List::summary_reader);
        let Some(result) = self.0.poll(read, now) else {
            return false;
        };
        let overview = result.unwrap_or((None, Err("Could not finish reading this list")));
        active.is_some_and(|list| list.replace_overview(overview))
    }
}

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

#[cfg(feature = "sdk-preferences")]
fn icon_text_area(f: &mut Frame, row: &Visible, area: Area, icon: &str, ink: Pair) -> Area {
    let Area(x, y, w, h) = area;
    // SettingsRow places the 16 px symbol at x=14 and starts text
    // 10 px after it. The existing text inset is 10 px. Prefer full
    // device names, status and addresses if the symbol would cost text.
    let available = w - 30.;
    let status = f.measure(&row.state, LABEL);
    if status > available * 0.45
        || f.measure(&row.title, BODY) + status + 30. > available
        || f.measure(&row.detail, LABEL) + 20. > available
        || !f.status_icon(icon, x + 14., y + (h - 16.) * 0.5, 16., ink)
    {
        return area;
    }
    Area(x + 30., y, available, h)
}

#[cfg(feature = "sdk-preferences")]
fn paint_state_badge(f: &mut Frame, row: &Visible, Area(x, y, w, h): Area, positive: bool) -> bool {
    let text = f.measure(&row.state, LABEL_SM).ceil();
    let badge = text + 18.;
    let title_width = w - badge - 30.;
    // Preserve the original text layout for long translations. Addresses
    // and runtime descriptions can use the whole line below a raised badge.
    if row.state.is_empty() || f.measure(&row.title, BODY) > title_width || badge > w * 0.45 {
        return false;
    }
    let detail_width = f.measure(&row.detail, LABEL);
    let compact = detail_width > title_width;
    let center = y + if compact { 15. } else { h * 0.5 };
    let left = x + w - 10. - badge;
    // High contrast uses the opaque SDK input surface and its outline.
    let (fill, border, ink) = if !positive || f.theme.high_contrast {
        (SURFACE_INPUT, Some(HAIR_SOFT), DIM)
    } else if f.theme.dark {
        (SUCCESS.scale_alpha(0.20), None, SUCCESS)
    } else {
        // Keep the FinnBadge tint. On a light card the unmodified green
        // reads at 4.32:1. A little window ink brings small text above 4.5:1.
        (
            SUCCESS.scale_alpha(0.11),
            None,
            SUCCESS.lerp(WINDOW_INK, 0.03),
        )
    };
    f.rect(Area(left, center - 11., badge, 22.), R_PILL, fill, border);
    f.label(&row.state, left + 9., center, LABEL_SM, text, ink);
    f.label(&row.title, x + 10., y + 15., BODY, title_width, WINDOW_INK);
    // A narrow Windows row can include three separate checks. Keep the
    // first phrase clear of the badge and give the rest the full width.
    if let Some((first, rest)) = row.detail.split_once(" · ").filter(|(first, rest)| {
        detail_width > w - 20.
            && f.measure(first, LABEL) <= title_width
            && f.measure(rest, LABEL) <= w - 20.
    }) {
        f.label(first, x + 10., y + 29., LABEL, title_width, WINDOW_HINT);
        f.label(rest, x + 10., y + 44., LABEL, w - 20., WINDOW_HINT);
    } else if detail_width > w - 20. {
        crate::i18n::wrapped(
            f,
            &row.detail,
            x + 10.,
            y + 38.,
            LABEL,
            w - 20.,
            WINDOW_HINT,
        );
    } else {
        f.label(
            &row.detail,
            x + 10.,
            y + 38.,
            LABEL,
            if compact { w - 20. } else { title_width },
            WINDOW_HINT,
        );
    }
    true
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
    if (FIRST_ITEM..FIRST_ITEM + SLOTS).contains(&id) || crate::users::directory::row_slot(id) {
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
    radio_samples: crate::sampling::Sampler<crate::radio::Scan>,
    changed_controls: Vec<usize>,
    warning: Option<&'static str>,
    restore_switch: bool,
    restore_scan: bool,
    restore_device: Option<String>,
    restore_refresh: bool,
    offset: usize,
    shift: f32,
    #[cfg(feature = "sdk-preferences")]
    scroll_bounds: Option<Area>,
    painted_position: Option<(usize, f32)>,
}

impl List {
    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    // Power and scan requests also refresh the inventory. Their restore
    // targets stay set until the result is ready for the original control.
    #[cfg(feature = "sdk-preferences")]
    pub(super) fn reading_wifi_inventory(&self) -> bool {
        matches!(self.source.read, Reader::Radio(Kind::Wifi))
            && self.pending()
            && !self.restore_switch
            && !self.restore_scan
            && self.restore_device.is_none()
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
        let n = id.checked_sub(FIRST_ITEM).filter(|n| *n < SLOTS)?;
        self.button_row(n)?;
        self.items.get(self.offset + n).cloned()
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn interface(&self, id: usize) -> Option<&crate::network::Interface> {
        let n = id.checked_sub(FIRST_ITEM).filter(|n| *n < SLOTS)?;
        // A management switch uses the entire row, including the margins.
        if !self.slot_visible(n, 0.) {
            return None;
        }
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

    fn edit_row(&self, id: usize) -> Option<usize> {
        let rows = self.data.as_ref()?.as_ref().ok()?;
        rows.iter()
            .position(|row| matches!(row.title,Cell::Button(_,item,_) if item==id))
    }

    pub fn editable(&self, id: usize) -> bool {
        self.edit_row(id)
            .and_then(|row| row.checked_sub(self.offset))
            .is_some_and(|slot| self.slot_visible(slot, BUTTON_INSET))
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn reveal_edit(&mut self, id: usize) -> bool {
        if let Some(row) = self.edit_row(id) {
            self.offset = row / self.page_size() * self.page_size();
            self.shift = 0.;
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
            radio_samples: Default::default(),
            changed_controls: Vec::new(),
            warning: None,
            restore_switch: false,
            restore_scan: false,
            restore_device: None,
            restore_refresh: false,
            offset: 0,
            shift: 0.,
            #[cfg(feature = "sdk-preferences")]
            scroll_bounds: None,
            painted_position: None,
        }
    }

    pub fn stale_action(&self, id: usize) -> bool {
        // The footer keeps its ID across refreshes. A press on the old
        // reading must never offer the replacement report, even if it
        // loaded before the next paint.
        #[cfg(feature = "sdk-preferences")]
        if id == crate::network::COPY_REPORT && self.painted_position.is_none() {
            return true;
        }
        if id == crate::wifi::OPEN_NETWORK && self.painted_position.is_none() {
            return true;
        }
        if self.changed_controls.contains(&id)
            || (id == BLUETOOTH_SCAN && self.painted_position.is_none())
        {
            return true;
        }
        if self.painted_position == Some((self.offset, self.shift)) {
            return false;
        }
        // Saved-profile and address buttons have stable IDs, but a press
        // still belongs to its original position. A fresh read can request
        // focus on a specific edit button before the first paint.
        if self.painted_position.is_some() && self.edit_row(id).is_some() {
            return true;
        }
        row_slot(id) || matches!(id, TURN_ON | TURN_OFF)
    }

    #[cfg(all(test, feature = "sdk-preferences"))]
    pub fn scroll_by(&mut self, at: (f32, f32), distance: f32) -> bool {
        self.scroll_pixels(at, distance, &Input::default())
    }

    #[cfg(feature = "sdk-preferences")]
    pub(super) fn scroll_pixels(&mut self, at: (f32, f32), distance: f32, i: &Input) -> bool {
        let Some(Ok(rows)) = &self.data else {
            return false;
        };
        let (area, pane, stride, count) = if let Some(directory) = &self.directory {
            let Some((card, stride)) = directory.viewport() else {
                return false;
            };
            (card, card_pane(card), stride, directory.count(rows))
        } else if let Some(area) = self.scroll_bounds {
            (area, area, STRIDE, rows.len())
        } else {
            return false;
        };
        let size = self.page_size();
        if count <= size || !distance.is_finite() {
            return false;
        }
        let current = self.offset as f32 * stride + self.shift;
        let next = if let Some((position, _)) = i.scroll_thumb_drag(thumb_track(pane)) {
            // A grabbed thumb can return to the original short page.
            position
        } else {
            if !area.contains(at.0, at.1) {
                return false;
            }
            // Page Down can land beyond the last full page. Do not
            // jump backward on downward input from there.
            let limit = (count - size) as f32 * stride;
            (current + distance).clamp(0., limit.max(current))
        };
        if next != current {
            self.offset = (next / stride).floor() as usize;
            self.shift = next % stride;
            let first = self.offset == 0 && self.account_palette();
            if let Some(directory) = &mut self.directory {
                directory.clear_targets();
                if first && !directory.pinned() {
                    // Coming back from a full page also restores the avatar
                    // and moves the filter. Wait for its new hit region.
                    self.shift = 0.;
                    directory.invalidate();
                }
            }
        }
        true
    }

    fn slot_visible(&self, slot: usize, inset: f32) -> bool {
        let top = slot as f32 * STRIDE - self.shift;
        top + ROW_HEIGHT - inset > 0. && top + inset < self.list_height()
    }

    fn button_row(&self, slot: usize) -> Option<&Row> {
        if !self.slot_visible(slot, BUTTON_INSET) {
            return None;
        }
        self.data.as_ref()?.as_ref().ok()?.get(self.offset + slot)
    }

    #[cfg(feature = "sdk-preferences")]
    fn reveal_row_focus(&mut self, input: &mut Input) {
        if self.shift == 0. || input.pressed != Action::None {
            return;
        }
        let Action::Control(id) = input.focus else {
            return;
        };
        // Tab can reach a sliver of a control before its label is visible.
        // A slot follows the same entry up one row, fixed IDs stay put.
        let edit = self
            .edit_row(id)
            .and_then(|index| index.checked_sub(self.offset));
        let end = self.page_size() - usize::from(self.pinned_account());
        let last = [
            FIRST_ITEM,
            SCAN,
            CONNECT,
            DISCONNECT,
            crate::users::directory::FIRST,
        ]
        .iter()
        .any(|base| id == base + end);
        if last || edit == Some(end) {
            self.offset += 1;
        } else if edit != Some(0)
            && !matches!(
                id,
                FIRST_ITEM
                    | TURN_ON
                    | TURN_OFF
                    | SCAN
                    | CONNECT
                    | DISCONNECT
                    | crate::users::directory::FIRST
            )
        {
            return;
        }
        self.shift = 0.;
        input.forget_buttons(|control| self.stale_action(control));
        input.focus = Action::Control(if last { id - 1 } else { id });
    }

    pub fn key(&mut self, key: NamedKey) {
        match key {
            NamedKey::PageUp => self.activate(PREVIOUS),
            NamedKey::PageDown => self.activate(NEXT),
            NamedKey::F5 => self.refresh(),
            _ => {}
        }
    }

    pub(super) fn page_button_enabled(&self, id: usize) -> bool {
        match id {
            PREVIOUS => (self.offset > 0 || self.shift > 0.) && !self.account_detail(),
            NEXT => self.has_next() && !self.account_detail(),
            REFRESH => !self.pending(),
            // The full Settings link also works during a read or after
            // an error. Unlike a row, it does not depend on a snapshot.
            MORE => true,
            _ => false,
        }
    }

    pub fn refresh(&mut self) {
        self.start(None);
    }

    // An explicit refresh owns the next result. Never let a background
    // sample replace the loading state or a newer foreground reading.
    pub fn summary_reader(&self) -> Option<fn() -> Overview> {
        match self.source.read {
            Reader::Summary(read) if self.pending.is_none() && self.data.is_some() => Some(read),
            _ => None,
        }
    }

    pub fn replace_overview(&mut self, (summary, rows): Overview) -> bool {
        if self.summary_reader().is_none()
            || (self.summary == summary && self.data.as_ref() == Some(&rows))
        {
            return false;
        }
        self.retire_overview_buttons();
        self.replace_rows(summary, rows);
        self.painted_position = None;
        true
    }

    // Even an unchanged sign-in caption can now refer to another link.
    // A held button belongs to the snapshot shown at press time.
    fn retire_overview_buttons(&mut self) {
        if let Some(Ok(rows)) = &self.data {
            self.changed_controls
                .extend(rows.iter().filter_map(|row| match row.title {
                    Cell::Button(_, id, _) => Some(id),
                    _ => None,
                }));
        }
    }

    fn replace_rows(&mut self, summary: Option<Summary>, rows: Snapshot) {
        let count = rows.as_ref().map_or(0, Vec::len);
        let previous = self
            .data
            .as_ref()
            .and_then(|v| v.as_ref().ok())
            .map_or(0, Vec::len);
        let size = self.page_size();
        self.summary = summary;
        self.data = Some(rows);
        // Keep partial scroll positions, even on the way back from a
        // short final page. Only retreat if the available space changed.
        if count < previous || self.page_size() != size {
            let size = self.page_size();
            self.offset = self.offset.min(count.saturating_sub(1) / size * size);
            if self.offset + size >= count {
                self.shift = 0.;
            }
        }
        #[cfg(feature = "sdk-preferences")]
        {
            self.scroll_bounds = None;
        }
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn connection(&self, id: usize) -> Option<&Cell> {
        if !is_connection_target(id) {
            return None;
        }
        let row = self.button_row((id - CONNECT) % SLOTS)?;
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
        self.radio_samples = Default::default();
        if matches!(self.source.read, Reader::Summary(_)) {
            self.retire_overview_buttons();
        }
        self.painted_position = None;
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
        self.shift = 0.;
        #[cfg(feature = "sdk-preferences")]
        {
            self.scroll_bounds = None;
            if let Some(directory) = &mut self.directory {
                directory.invalidate();
            }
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
        if accepted && directory.viewport().is_none() {
            self.shift = 0.;
            self.painted_position = None;
        }
        accepted
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn navigate_accounts(&mut self, key: NamedKey, i: &mut Input) -> bool {
        let size = self.page_size();
        let (Some(directory), Some(Ok(rows)), None) =
            (&mut self.directory, &self.data, &self.pending)
        else {
            return false;
        };
        directory.navigate(key, i, rows, size, &mut self.offset, &mut self.shift)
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

    pub(super) fn account_detail(&self) -> bool {
        #[cfg(feature = "sdk-preferences")]
        if let Some(directory) = &self.directory {
            return directory.detail_open();
        }
        false
    }

    #[cfg(feature = "sdk-preferences")]
    fn pinned_account(&self) -> bool {
        self.directory
            .as_ref()
            .is_some_and(|directory| directory.pinned())
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn avatar_visible(&self) -> bool {
        (self.offset == 0 || self.pinned_account())
            && !self.pending()
            && self.account_palette()
            && !self.account_detail()
    }

    fn list_height(&self) -> f32 {
        STRIDE * (self.page_size() - 1) as f32 + ROW_HEIGHT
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
        let resized = self.summary.is_some() != summary.is_some();
        self.summary = summary;
        // The display refreshes its mode cards on every paint. Only a change
        // in available row count should interrupt a continuous scroll.
        if resized {
            self.offset -= self.offset % self.page_size();
            self.shift = 0.;
            self.scroll_bounds = None;
            self.painted_position = None;
        }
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
            if (id == PREVIOUS && (self.offset > 0 || self.shift > 0.))
                || (id == NEXT && self.has_next())
            {
                if let Some(directory) = &mut self.directory {
                    // The signed-in account occupies the leading slot only
                    // when the palette is present. Page relative to the
                    // first other account so a backwards jump skips none.
                    if id == PREVIOUS && directory.pinned() {
                        self.offset += 1;
                    }
                    directory.invalidate();
                    self.painted_position = None;
                }
            }
        }
        match id {
            REFRESH => self.refresh(),
            PREVIOUS => {
                let size = self.page_size();
                let row = self.offset.saturating_sub(usize::from(self.shift == 0.));
                self.offset = row / size * size;
                self.shift = 0.;
            }
            NEXT if self.has_next() => {
                let size = self.page_size();
                self.offset += size - self.offset % size;
                self.shift = 0.;
            }
            TURN_ON | TURN_OFF if self.offset == 0 && self.shift < 47. => {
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
                let Some(row) = self.button_row(id - SCAN) else {
                    return;
                };
                if let (Some((device, SCAN, _)), Some(power)) =
                    (self.device_action(row), &self.power)
                {
                    self.start(Some(Request::WifiScan(power.clone(), device.to_owned())));
                }
            }
            _ if (CONNECT..END_DEVICE).contains(&id) => {
                let row = self.button_row((id - CONNECT) % SLOTS);
                let Some(Cell::Bluetooth(peer)) = row.map(|row| &row.detail) else {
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
        draw_text: fn(&mut Frame, &Visible, Area),
    ) {
        // A release can arrive after the redraw, when the same button ID
        // already refers to a different row. Clear old input before restoring
        // any focus by stable device identity below.
        #[cfg(feature = "sdk-preferences")]
        if !self.changed_controls.is_empty()
            || self.painted_position != Some((self.offset, self.shift))
        {
            let requested = self.directory.as_ref().and_then(|d| d.requested_focus(i));
            i.forget_buttons(|id| self.stale_action(id));
            if let Some(id) = requested.filter(|_| !busy && self.pending.is_none()) {
                i.focus = Action::Control(id);
            }
        }
        #[cfg(not(feature = "sdk-preferences"))]
        for action in [&mut i.pressed, &mut i.hover, &mut i.focus] {
            if matches!(*action, Action::Control(id) if self.stale_action(id)) {
                *action = Action::None;
            }
        }
        self.changed_controls.clear();
        #[cfg(feature = "sdk-preferences")]
        if !busy && self.pending.is_none() {
            self.reveal_row_focus(i);
        }
        self.painted_position =
            (!busy && self.pending.is_none()).then_some((self.offset, self.shift));
        let x = left + SP_3;
        let w = width - 2. * SP_3;
        let top = self
            .summary
            .as_ref()
            .map_or(64., |summary| paint_summary(f, summary, x, w, labels));
        #[cfg(feature = "sdk-preferences")]
        let list_height = self.list_height();
        #[cfg(feature = "sdk-preferences")]
        {
            // A new inventory invalidates the old range even when the
            // number of rows is large enough to clamp both thumb lengths.
            let previous = self.scroll_bounds.take();
            if let Some(Ok(rows)) = &self.data {
                let size = self.page_size();
                if !busy && self.pending.is_none() && self.directory.is_none() && rows.len() > size
                {
                    let area = Area(left, top, width, list_height);
                    self.scroll_bounds = Some(area);
                    i.drag_scroll_area(Area(x, top, w, list_height));
                    let offset = self.offset as f32 * STRIDE + self.shift;
                    let limit = (rows.len() - size) as f32 * STRIDE;
                    paint_thumb(f, i, area, offset, limit, previous == Some(area));
                }
            }
        }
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
                        (rows, self.offset..end, self.shift),
                        Area(x, top, w, 278.),
                        busy,
                        labels,
                    );
                }
                ""
            }
            Some(Ok(rows)) => {
                let count = self.page_size() + usize::from(self.shift > 0.);
                for (n, row) in rows.iter().skip(self.offset).take(count).enumerate() {
                    let y = top + STRIDE * n as f32 - self.shift;
                    let paint = |f: &mut Frame, i: &mut Input, area: Area| {
                        let Area(x, y, w, _) = area;
                        f.card(area, false);
                        let draw =
                            |f: &mut Frame, text: &Visible, area| {
                                // Keep controls and their targets fixed. Never
                                // infer the link type from a profile or device name.
                                #[cfg(feature = "sdk-preferences")]
                                let area = match &row.title {
                                    Cell::Icon { name, alert, .. } => icon_text_area(
                                        f,
                                        text,
                                        area,
                                        name,
                                        if *alert { DANGER } else { DIM },
                                    ),
                                    _ => area,
                                };
                                #[cfg(feature = "sdk-preferences")]
                                if row.state.badge().is_some_and(|positive| {
                                    paint_state_badge(f, text, area, positive)
                                }) {
                                    return;
                                }
                                draw_text(f, text, area);
                            };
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
                            return;
                        }
                        if matches!(self.source.read, Reader::Radio(Kind::Wifi))
                            && row.state == Cell::Label("Connected")
                        {
                            crate::wifi::paint_connected(f, &row.visible(labels), area);
                            return;
                        }
                        if !busy {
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
                                    Area(x + w - 100., y + BUTTON_INSET, 90., BUTTON_HEIGHT),
                                    id,
                                    labels.text(caption),
                                    false,
                                );
                                return;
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
                                    Area(x + w - 114., y + BUTTON_INSET, 104., BUTTON_HEIGHT),
                                    id,
                                    labels.text(caption),
                                    false,
                                );
                                return;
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
                                Area(x + w - 94., y + BUTTON_INSET, 84., BUTTON_HEIGHT),
                                FIRST_ITEM + n,
                                labels.text("Open"),
                                false,
                            );
                            return;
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
                                    f.label(
                                        &row.title,
                                        x + 10.,
                                        y + 15.,
                                        BODY,
                                        w - 134.,
                                        WINDOW_INK,
                                    );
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
                                        Area(x + w - 96., y + BUTTON_INSET, 86., BUTTON_HEIGHT),
                                        id,
                                        labels.text(if power.on { "Turn off" } else { "Turn on" }),
                                        false,
                                    );
                                }
                                return;
                            }
                        }
                        draw(f, row, area);
                    };
                    #[cfg(feature = "sdk-preferences")]
                    if y < top || y + ROW_HEIGHT > top + list_height {
                        // The card border straddles its path. Include the outside
                        // half where the edge faces the gap between two cards.
                        let pad = SP_1;
                        let start = (y - pad).max(top);
                        let end = (y + ROW_HEIGHT + pad).min(top + list_height);
                        if start < end {
                            let clip = Area(x - pad, start, w + 2. * pad, end - start);
                            i.button_viewport(f, clip, |layer, i| {
                                paint(layer, i, Area(pad, y - start, w, ROW_HEIGHT));
                            });
                        }
                        continue;
                    }
                    paint(f, i, Area(x, y, w, ROW_HEIGHT));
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
        for (index, (id, label)) in [(PREVIOUS, "Previous"), (NEXT, "Next"), (REFRESH, "Refresh")]
            .into_iter()
            .enumerate()
        {
            if !busy && self.page_button_enabled(id) {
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
    fn saved_network_search_waits_for_inventory_but_not_a_power_or_scan_request() {
        use crate::{navigation, network, Settings, SEARCH, WIFI};
        use finn_native::window::{Client, Key};

        let mut renderer = Renderer::new().unwrap();
        for case in ["warning", "power", "scan", "escape", "back", "focus"] {
            let mut s = Settings::new();
            let mut input = Input::default();
            let (tx, rx) = mpsc::channel();
            let list = s.lists[WIFI].as_mut().unwrap();
            list.pending = Some(rx);
            list.restore_switch = case == "power";
            list.restore_device = (case == "scan").then(|| "wlan0".into());
            s.key(&Key::Character("Saved networks".into()), &mut input);
            assert!(s.network.is_none() && s.pending_panel.is_none());
            s.key(&Key::Named(NamedKey::Enter), &mut input);
            assert_eq!(s.page, WIFI);
            let target = (!matches!(case, "power" | "scan")).then_some(network::SAVED);
            assert_eq!(s.pending_panel, target, "{case}");
            let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            s.paint(&mut f, &mut input, 360., 480.);
            assert_eq!(s.pending_panel, target);
            assert!(s.network.is_none());
            match case {
                "escape" => s.key(&Key::Named(NamedKey::Escape), &mut input),
                "back" => s.activate(navigation::BACK, &mut input),
                "focus" => input.focus = Action::Control(SEARCH),
                _ => {}
            }
            assert!(tx
                .send(ResultSet::Rows(Reading {
                    scan: Ok((Vec::new(), None)),
                    warning: (case == "warning").then_some("Device query timed out"),
                }))
                .is_ok());
            assert!(s.lists[WIFI].as_mut().unwrap().poll());
            s.paint(&mut f, &mut input, 360., 480.);
            assert_eq!(s.page, WIFI);
            assert!(s.pending_panel.is_none() && s.network.is_none(), "{case}");
            assert_eq!(
                input.hit(186., 418.) == Action::Control(network::SAVED),
                case != "warning"
            );
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn status_badges_require_a_structured_source() {
        assert_eq!(Cell::Label("Ready").badge(), None);
        assert_eq!(Cell::Literal("connected".into()).badge(), None);
        assert_eq!(Cell::InterfaceState("connected").badge(), Some(true));
        assert_eq!(Cell::InterfaceState("disconnected").badge(), Some(false));
        for confirmed in [false, true] {
            let state = Cell::RuntimeState {
                label: "Engine found",
                confirmed,
            };
            assert_eq!(state.badge(), Some(confirmed));
            for lang in [Language::English, Language::German, Language::Turkish] {
                assert_eq!(state.render(lang), lang.text("Engine found"));
            }
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn success_badge_text_contrasts_with_the_composited_card() {
        let mut renderer = Renderer::new().unwrap();
        let row = Visible {
            title: "Flatpak".into(),
            detail: "".into(),
            state: "Installed".into(),
        };
        let linear = |channel: u8| {
            let v = f32::from(channel) / 255.;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        // Sample the actual fill, including the translucent green over TILE.
        // At 2× the vertical stems have fully covered pixels.
        for dark in [false, true] {
            let theme = Theme {
                dark,
                ..Theme::default()
            };
            let mut f = renderer.frame(640, 108, 2., theme).unwrap();
            let area = Area(0., 0., 320., 54.);
            f.card(area, false);
            assert!(paint_state_badge(&mut f, &row, area, true));
            let luminance = |x, y| {
                let p = f.pixels.pixel(x, y).unwrap();
                assert_eq!(p.alpha(), 255);
                0.2126 * linear(p.red()) + 0.7152 * linear(p.green()) + 0.0722 * linear(p.blue())
            };
            let fill = luminance(610, 54);
            let mut ratio = 1.0_f32;
            for y in 38..70 {
                for x in 440..602 {
                    let ink = luminance(x, y);
                    ratio = ratio.max((ink.max(fill) + 0.05) / (ink.min(fill) + 0.05));
                }
            }
            assert!(ratio >= 4.5, "dark={dark}, contrast={ratio}");
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn compact_windows_row_keeps_the_prefix_result() {
        let mut renderer = Renderer::new().unwrap();
        let german = Language::German;
        for scale in [1., 1.25, 2.] {
            let width = (360. * scale) as u32;
            let height = (ROW_HEIGHT * scale).ceil() as u32;
            let area = Area(12., 0., 336., ROW_HEIGHT);
            let row = Row {
                title: Cell::Label("Windows"),
                state: Cell::RuntimeState {
                    label: "Engine found",
                    confirmed: false,
                },
                detail: Cell::Joined(
                    " · ",
                    vec![
                        Cell::Label("Wine or Proton"),
                        Cell::Label("Runner found"),
                        Cell::Label("Prefix not ready"),
                    ],
                ),
            };
            let text = row.visible(german);
            let mut f = renderer
                .frame(width, height, scale, Theme::default())
                .unwrap();
            assert!(f.measure(&text.detail, LABEL) > 316.);
            assert!(paint_state_badge(&mut f, &text, area, false));
            let actual = f.pixels;
            let mut expected = renderer
                .frame(width, height, scale, Theme::default())
                .unwrap();
            let trailing = format!(
                "{} · {}",
                german.text("Runner found"),
                german.text("Prefix not ready")
            );
            assert!(expected.measure(&trailing, LABEL) <= 316.);
            expected.label(&trailing, 22., 44., LABEL, 316., WINDOW_HINT);
            let start = (37. * scale) as usize * width as usize;
            assert_eq!(
                &actual.pixels()[start..],
                &expected.pixels.pixels()[start..]
            );
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn adapter_state_uses_the_reported_connection_and_fits_the_row() {
        let mut r = Renderer::new().unwrap();
        let row = Visible {
            title: "wifi1".into(),
            detail: "02:00:00:00:00:01".into(),
            state: "Bağlı".into(),
        };
        let area = Area(6., 4., 244., ROW_HEIGHT);
        for (scale, dark, high_contrast) in [
            (1., false, false),
            (1.25, true, false),
            (2., true, true),
            (1., false, true),
        ] {
            let theme = Theme {
                dark,
                high_contrast,
                ..Theme::default()
            };
            let mut draw = |connected| {
                let mut f = r.frame(540, 136, scale, theme).unwrap();
                let narrow = Area(6., 4., 52., ROW_HEIGHT);
                assert!(!paint_state_badge(&mut f, &row, narrow, connected));
                let long = Visible {
                    title: "W".repeat(36).into(),
                    detail: row.detail.clone(),
                    state: row.state.clone(),
                };
                assert!(!paint_state_badge(&mut f, &long, area, connected));
                let long = Visible {
                    state: "W".repeat(32).into(),
                    title: row.title.clone(),
                    detail: row.detail.clone(),
                };
                assert!(!paint_state_badge(&mut f, &long, area, connected));
                assert!(f.pixels.pixels().iter().all(|p| p.alpha() == 0));
                assert!(paint_state_badge(&mut f, &row, area, connected));
                assert!(f.pixels.pixels().iter().any(|p| p.alpha() != 0));
                f.pixels
            };
            assert_eq!(draw(true) == draw(false), high_contrast);
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn row_symbols_leave_room_for_both_lines_and_the_trailing_status() {
        let mut r = Renderer::new().unwrap();
        for scale in [1., 1.25, 2.] {
            let mut f = r.frame(1024, 180, scale, Theme::default()).unwrap();
            let full = Area(12., 10., 362., ROW_HEIGHT);
            let row = Visible {
                title: "wifi0".into(),
                detail: "02:00:00:00:00:02".into(),
                state: "Connected".into(),
            };
            assert_eq!(icon_text_area(&mut f, &row, full, "missing", DIM), full);
            for name in ["wifi", "ethernet"] {
                let narrow = Area(12., 10., 120., ROW_HEIGHT);
                assert_eq!(icon_text_area(&mut f, &row, narrow, name, DIM), narrow);
                // Some standalone exports have no shell artwork.
                if !f.status_icon(name, 0., 0., 16., DIM) {
                    assert_eq!(icon_text_area(&mut f, &row, full, name, DIM), full);
                    continue;
                }
                assert_eq!(
                    icon_text_area(&mut f, &row, full, name, DIM),
                    Area(42., 10., 332., ROW_HEIGHT)
                );
                for field in [0, 1, 2] {
                    let mut long = Visible {
                        title: "wifi0".into(),
                        detail: "".into(),
                        state: "".into(),
                    };
                    let value = "W".repeat(44).into();
                    match field {
                        0 => long.title = value,
                        1 => long.detail = value,
                        _ => long.state = value,
                    }
                    assert_eq!(icon_text_area(&mut f, &long, full, name, DIM), full);
                }
            }
        }
    }

    #[test]
    fn overview_actions_cannot_follow_a_new_interface_or_a_pending_refresh() {
        const NOTICE: usize = 990;
        let readings = |name: &str| {
            (
                None,
                Ok(vec![
                    Row {
                        title: Cell::Button("Sign in to the network", NOTICE, "Open"),
                        state: "".into(),
                        detail: "Browser".into(),
                    },
                    Row {
                        title: name.to_owned().into(),
                        state: "UP".into(),
                        detail: "IPv4 address".into(),
                    },
                ]),
            )
        };
        let mut list = List::new(Source {
            read: Reader::Summary(|| (None, Ok(Vec::new()))),
            ..crate::network::SOURCE
        });
        list.data = Some(readings("lan0").1);
        let mut renderer = Renderer::new().unwrap();
        let mut input = Input::default();
        let mut paint = |list: &mut List, i: &mut Input| {
            let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            i.chrome(&mut f, 360.);
            list.paint(&mut f, i, 0., 360., false, Language::English);
        };
        paint(&mut list, &mut input);
        let action = Action::Control(NOTICE);
        assert_eq!(input.hit(285., 91.), action);
        input.pressed = action;
        input.focus = action;
        assert!(!list.replace_overview(readings("lan0")));
        assert!(!list.stale_action(NOTICE));
        assert!(list.replace_overview(readings("lan1")));
        assert!(list.replace_overview(readings("lan0")));
        assert!(list.stale_action(NOTICE));
        assert!(!list.stale_action(REFRESH));
        paint(&mut list, &mut input);
        assert_eq!((input.pressed, input.focus), (Action::None, Action::None));
        assert_eq!(input.hit(285., 91.), action);
        assert!(!list.stale_action(NOTICE));
        list.refresh();
        assert!(list.stale_action(NOTICE));
        assert!(!list.replace_overview(readings("late")));
    }

    #[test]
    fn hidden_network_or_busy_session_discards_pending_overview() {
        use finn_native::window::Client;
        use std::time::{Duration, Instant};
        for situation in ["other page", "menu", "request"] {
            let mut app = crate::Settings::new();
            let mut list = List::new(Source {
                read: Reader::Summary(|| (None, Ok(Vec::new()))),
                ..crate::network::SOURCE
            });
            list.data = Some(Err("Previous reading"));
            let start = Instant::now();
            app.network_updates.poll(Some(&mut list), start);
            app.network_updates
                .poll(Some(&mut list), start + Duration::from_secs(3));
            assert!(app.network_updates.pending());
            let (_tx, rx) = mpsc::channel();
            app.lists[crate::NETWORK] = Some(list);
            app.page = if situation == "other page" {
                crate::GENERAL
            } else {
                crate::NETWORK
            };
            app.menu = situation == "menu";
            if situation == "request" {
                app.pending = Some(rx);
            }
            app.poll();
            assert!(!app.network_updates.pending());
            assert_eq!(
                app.lists[crate::NETWORK].as_ref().unwrap().data,
                Some(Err("Previous reading"))
            );
        }
    }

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

    fn sample_list(source: Source) -> List {
        let mut list = List::new(source);
        list.data = Some(Ok((0..7)
            .map(|n| Row {
                title: n.to_string().into(),
                detail: format!("Detail {n}").into(),
                state: "".into(),
            })
            .collect()));
        list
    }

    #[test]
    fn full_link_space_allows_loading_but_requires_the_current_page() {
        use crate::{Settings, ABOUT, POWER};
        let mut s = Settings::new();
        let mut list = sample_list(Source {
            read: Reader::Summary(|| (None, Ok(Vec::new()))),
            ..crate::power::SOURCE
        });
        assert!(list.page_button_enabled(MORE));
        list.refresh();
        assert!(!list.page_button_enabled(REFRESH));
        assert!(list.page_button_enabled(MORE));
        s.lists[POWER] = Some(list);
        s.page = POWER;
        assert!(s.list_button_enabled(MORE));
        s.page = ABOUT;
        assert!(!s.list_button_enabled(MORE));
    }

    #[test]
    fn list_space_pages_and_refreshes_the_focused_power_reading() {
        use crate::{Settings, POWER};
        use finn_native::window::{Client, Key};

        let mut s = Settings::new();
        s.page = POWER;
        let mut list = sample_list(Source {
            read: Reader::Summary(|| (None, Ok(Vec::new()))),
            ..crate::power::SOURCE
        });
        list.summary = Some(["Battery", "Status"].map(|label| Stat {
            label,
            value: "Unknown".into(),
            alert: false,
        }));
        s.lists[POWER] = Some(list);
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        for (button, x, offset) in [
            (NEXT, 180., 2),
            (PREVIOUS, 60., 0),
            (NEXT, 180., 2),
            (REFRESH, 290., 0),
        ] {
            let mut i = Input::default();
            s.paint(&mut frame, &mut i, 360., 480.);
            i.focus = i.hit(x, 327.);
            assert_eq!(i.focus, Action::Control(button));
            i.pressed = Action::Control(MORE);
            s.key(&Key::Named(NamedKey::Space), &mut i);
            let list = s.list().unwrap();
            assert_eq!(list.offset, offset);
            assert_eq!(list.pending(), button == REFRESH);
            assert_eq!(i.pressed, Action::None);
            assert_eq!(i.focus, Action::Control(button));
        }
    }

    #[test]
    fn list_space_requires_an_available_button_and_an_unmodified_press() {
        use crate::{Settings, POWER};
        use finn_native::window::{Client, Key};

        let mut s = Settings::new();
        s.page = POWER;
        s.lists[POWER] = Some(sample_list(crate::power::SOURCE));
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        s.paint(&mut frame, &mut i, 360., 480.);
        let space = Key::Named(NamedKey::Space);
        i.focus = Action::Control(NEXT);
        i.shift = true;
        s.key(&space, &mut i);
        i.shift = false;
        i.shortcut = true;
        s.key(&space, &mut i);
        i.shortcut = false;
        s.menu = true;
        s.key(&space, &mut i);
        s.menu = false;
        assert_eq!(s.list().unwrap().offset, 0);
        s.key(&space, &mut i);
        assert_eq!(s.list().unwrap().offset, 4);
        // Next disappeared on the last page, even before repaint.
        i.pressed = Action::Control(MORE);
        s.key(&space, &mut i);
        assert_eq!(i.pressed, Action::Control(MORE));
        assert_eq!(s.list().unwrap().offset, 4);
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn list_space_ignores_an_old_display_button_after_opening_scale() {
        use crate::{Settings, DISPLAY};
        use finn_native::window::{Client, Key};

        let mut s = Settings::new();
        s.page = DISPLAY;
        s.lists[DISPLAY] = Some(sample_list(crate::display::SOURCE));
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        s.paint(&mut frame, &mut i, 360., 480.);
        i.focus = i.hit(290., 327.);
        assert_eq!(i.focus, Action::Control(REFRESH));
        s.scale.visible = true;
        i.pressed = Action::Control(MORE);
        s.key(&Key::Named(NamedKey::Space), &mut i);
        assert!(s.scale.visible);
        assert_eq!(i.pressed, Action::Control(MORE));
        assert!(!s.list().unwrap().pending());
    }

    #[cfg(feature = "sdk-preferences")]
    fn cards() -> Summary {
        crate::display::summary(
            finn_native::window::OutputMode {
                width: 800,
                height: 600,
                refresh_millihertz: None,
            },
            Language::English,
        )
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn changing_power_readings_keep_the_view_until_the_page_disappears() {
        let mut list = sample_list(crate::power::SOURCE);
        list.set_summary(Some(cards()));
        for _ in 0..3 {
            list.key(NamedKey::PageDown);
        }
        assert_eq!(list.offset, 6);
        let readings = |count: usize, alert| {
            let mut summary = cards();
            summary[0].alert = alert;
            let mut rows = sample_list(crate::power::SOURCE).data.unwrap().unwrap();
            rows.truncate(count);
            (Some(summary), Ok(rows))
        };
        list.painted_position = Some((6, 0.));
        assert!(!list.replace_overview(readings(7, false)));
        assert_eq!(list.painted_position, Some((6, 0.)));
        assert!(list.replace_overview(readings(7, true)));
        assert_eq!(list.painted_position, None);
        assert_eq!(list.offset, 6);

        // Return partway from the short last page with a touchpad.
        list.scroll_bounds = Some(Area(0., 0., 200., 120.));
        assert!(list.scroll_by((50., 50.), -24.));
        assert_eq!((list.offset, list.shift), (5, 36.));
        assert!(list.replace_overview(readings(7, false)));
        assert_eq!((list.offset, list.shift), (5, 36.));
        assert!(!list.scroll_by((50., 50.), -24.));
        assert!(list.replace_overview(readings(5, false)));
        assert_eq!((list.offset, list.shift), (4, 0.));
        assert!(list.replace_overview(readings(1, false)));
        assert_eq!((list.offset, list.shift), (0, 0.));
        assert!(list.replace_overview(readings(0, false)));
        assert!(!list.has_next());
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn changing_output_availability_keeps_rows_reachable() {
        let mut list = sample_list(crate::display::SOURCE);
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

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn detail_thumb_follows_the_cards_without_covering_the_resize_border() {
        let mut renderer = Renderer::new().unwrap();
        for (left, width, top, scale) in [
            (250., 550., 148., 1.),
            (0., 360., 180., 2.),
            (250., 370., 180., 1.25),
        ] {
            let mut list = sample_list(crate::network::SOURCE);
            list.set_summary(Some(cards()));
            let right = left + width;
            let mut read = |list: &mut List, busy: bool| {
                let mut frame = renderer
                    .frame(
                        (right * scale) as u32,
                        (480. * scale) as u32,
                        scale,
                        Theme::default(),
                    )
                    .unwrap();
                list.paint(
                    &mut frame,
                    &mut Input::default(),
                    left,
                    width,
                    busy,
                    Language::English,
                );
                let column = ((right - 8.5) * scale) as usize;
                let cols = frame.pixels.width() as usize;
                let y = (top * scale) as usize;
                let end = ((top + 114.) * scale) as usize;
                let values = frame.pixels.pixels();
                let background = values[((y + end) / 2) * cols + column];
                (y + 1..end)
                    .filter(|row| values[row * cols + column] != background)
                    .map(|row| row - y)
                    .collect::<Vec<_>>()
            };
            let track = thumb_track(Area(left, top, width, 114.));
            assert!(track.contains(right - 8.5, top + 12.));
            assert!(!track.contains(right - SP_3, top + 12.));
            assert!(!track.contains(right, top + 12.));
            let first = read(&mut list, false);
            assert!(!first.is_empty());
            assert!(*first.last().unwrap() < (40. * scale) as usize);
            assert!(list.scroll_pixels((right - 14., top + 12.), 1000., &Input::default()));
            let bottom = read(&mut list, false);
            assert!(!bottom.is_empty());
            assert!(bottom[0] > (74. * scale) as usize);
            assert_eq!(list.offset, 5);
            list.activate(PREVIOUS);
            assert_eq!(list.offset, 4);
            list.activate(NEXT);
            assert_eq!(list.offset, 6);
            assert_eq!(read(&mut list, false), bottom);
            assert!(read(&mut list, true).is_empty());
            assert!(list.scroll_bounds.is_none());
            list.offset = 0;
            list.data.as_mut().unwrap().as_mut().unwrap().truncate(2);
            assert!(read(&mut list, false).is_empty());
            assert!(list.scroll_bounds.is_none());
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn finger_scroll_stays_below_the_summary_and_above_the_footer() {
        let mut renderer = Renderer::new().unwrap();
        for (source, left, width, top, scale) in [
            (crate::network::SOURCE, 250., 550., 148., 1.),
            (crate::power::SOURCE, 0., 360., 180., 2.),
            (crate::display::SOURCE, 250., 370., 180., 1.25),
        ] {
            let mut list = sample_list(source);
            list.set_summary(Some(cards()));
            let mut paint = |list: &mut List, busy| {
                let mut frame = renderer
                    .frame(
                        ((left + width) * scale) as u32,
                        (480. * scale) as u32,
                        scale,
                        Theme::default(),
                    )
                    .unwrap();
                list.paint(
                    &mut frame,
                    &mut Input::default(),
                    left,
                    width,
                    busy,
                    Language::English,
                );
                frame.pixels
            };
            let before = paint(&mut list, false);
            let x = left + 70.;
            let end = top + 114.;
            let at = (x, top + 60.);
            assert!(!list.scroll_by((left - 1., top), 24.));
            assert!(!list.scroll_by((x, top - 1.), 24.));
            assert!(!list.scroll_by((x, end), 24.));
            assert!(list.scroll_by((x, top), 24.));
            let after = paint(&mut list, false);
            let mut changed = false;
            for (n, (a, b)) in before.pixels().iter().zip(after.pixels()).enumerate() {
                let y = (n / before.width() as usize) as f32 / scale;
                // Allow for the half-pixel stroke of the original full cards.
                if y < top - 2. || (end + 2. ..308.).contains(&y) {
                    assert_eq!(a, b);
                } else if y < end && a != b {
                    changed = true;
                }
            }
            assert!(changed);
            assert!(list.scroll_by((x, end - 1.), 72.));
            // Display supplies the current mode on every paint.
            list.set_summary(Some(cards()));
            paint(&mut list, false);
            assert_eq!((list.offset, list.shift), (1, 36.));
            list.key(NamedKey::PageDown);
            assert_eq!((list.offset, list.shift), (2, 0.));
            assert!(list.scroll_by(at, 900.));
            assert_eq!((list.offset, list.shift), (5, 0.));
            list.key(NamedKey::PageUp);
            assert_eq!((list.offset, list.shift), (4, 0.));
            paint(&mut list, true);
            assert!(!list.scroll_by(at, -24.));
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn lost_output_resets_scroll_bounds_and_full_lists_use_the_whole_viewport() {
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(800, 500, 1., Theme::default()).unwrap();
        let mut paint = |list: &mut List| {
            list.paint(
                &mut frame,
                &mut Input::default(),
                250.,
                550.,
                false,
                Language::English,
            );
        };
        let at = (300., 178.);
        let mut display = sample_list(crate::display::SOURCE);
        display.set_summary(Some(cards()));
        paint(&mut display);
        assert!(display.scroll_by(at, 96.));
        display.set_summary(None);
        assert_eq!((display.offset, display.shift), (0, 0.));
        assert!(!display.scroll_by(at, 24.));
        for mut list in [display, sample_list(crate::compatibility::SOURCE)] {
            paint(&mut list);
            assert!(list.scroll_by((300., 70.), 600.));
            assert_eq!((list.offset, list.shift), (3, 0.));
        }
        let mut network = sample_list(crate::network::SOURCE);
        paint(&mut network);
        assert!(network.scroll_by(at, 24.));
        assert_eq!((network.offset, network.shift), (0, 24.));
        network.key(NamedKey::PageDown);
        assert_eq!((network.offset, network.shift), (4, 0.));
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

    fn adapters(count: usize) -> List {
        let mut list = List::new(crate::wifi::SOURCE);
        let names: Vec<_> = (0..count).map(|n| format!("wlan{n}")).collect();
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
        list
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn finger_scroll_clips_both_edges_and_rejects_unpainted_device_actions() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [0.75, 1., 1.25, 2.] {
            let mut list = adapters(8);
            let mut input = Input::default();
            let mut frame = renderer
                .frame(
                    (360. * scale) as u32,
                    (480. * scale) as u32,
                    scale,
                    Theme::default(),
                )
                .unwrap();
            let mut paint = |list: &mut List, i: &mut Input, busy| {
                i.chrome(&mut frame, 360.);
                list.paint(&mut frame, i, 0., 360., busy, Language::English);
            };
            let at = (290., 180.);
            assert!(!list.scroll_by(at, 24.));
            paint(&mut list, &mut input, true);
            assert!(!list.scroll_by(at, 24.));
            paint(&mut list, &mut input, false);
            assert!(!list.scroll_by((290., 63.), 24.));
            assert!(!list.scroll_by((290., 298.), 24.));
            assert!(!list.scroll_by(at, f32::NAN));
            assert!(list.button_row(PAGE).is_none());
            input.focus = Action::Control(SCAN);
            assert!(list.scroll_by(at, 24.));
            assert!(list.stale_action(SCAN));
            paint(&mut list, &mut input, false);
            assert_eq!(input.focus, Action::None);
            assert_eq!(input.hit(290., 63.), Action::None);
            assert_eq!(input.hit(290., 64.), Action::Control(SCAN));
            assert_eq!(input.hit(290., 84.), Action::None);
            assert_eq!(input.hit(290., 289.), Action::None);
            assert_eq!(input.hit(290., 290.), Action::Control(SCAN + PAGE));
            assert_eq!(input.hit(290., 298.), Action::None);
            assert_eq!(list.button_row(PAGE).unwrap().english().title, "wlan4");
            assert!(list.scroll_by(at, 20.));
            assert!(list.button_row(0).is_none());
            paint(&mut list, &mut input, false);
            assert_eq!(input.hit(290., 64.), Action::None);
            assert!(list.scroll_by(at, 21.));
            assert!(list.stale_action(SCAN + PAGE));
            paint(&mut list, &mut input, false);
            assert_eq!(list.button_row(0).unwrap().english().title, "wlan1");
            assert!(list.button_row(PAGE).is_none());
            assert_eq!(input.hit(290., 72.), Action::Control(SCAN));
        }
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn tab_reveals_the_device_name_and_keeps_the_same_adapter() {
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut list = adapters(7);
        let mut i = Input::default();
        let mut paint = |list: &mut List, i: &mut Input| {
            i.chrome(&mut frame, 360.);
            list.paint(&mut frame, i, 0., 360., false, Language::English);
        };
        paint(&mut list, &mut i);
        assert!(list.scroll_by((270., 100.), 24.));
        paint(&mut list, &mut i);
        i.focus = Action::Control(SCAN + PAGE - 1);
        i.traverse(false);
        assert_eq!(i.focus, Action::Control(SCAN + PAGE));
        i.hover = Action::Control(SCAN + 1);
        paint(&mut list, &mut i);
        assert_eq!(i.focus, Action::Control(SCAN + PAGE - 1));
        assert_eq!(i.hover, Action::None);
        assert_eq!(i.hit(290., 271.), i.focus);
        assert_eq!(list.button_row(PAGE - 1).unwrap().english().title, "wlan4");
        assert_eq!((list.offset, list.shift), (1, 0.));
        assert!(list.scroll_by((270., 100.), 16.));
        paint(&mut list, &mut i);
        i.focus = Action::Control(SCAN + 1);
        i.traverse(true);
        assert_eq!(i.focus, Action::Control(SCAN));
        paint(&mut list, &mut i);
        assert_eq!((list.offset, list.shift), (1, 0.));
        assert_eq!(list.button_row(0).unwrap().english().title, "wlan1");
        assert_eq!(i.hit(290., 91.), i.focus);
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn touchpad_and_keyboard_share_a_list_without_skipping_rows() {
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(800, 500, 1., Theme::default()).unwrap();
        let mut paint = |list: &mut List| {
            let mut input = Input::default();
            list.paint(&mut frame, &mut input, 250., 550., false, Language::English);
            input.hit(315., 325.)
        };
        let at = (390., 200.);
        let mut short = adapters(PAGE);
        paint(&mut short);
        assert!(!short.scroll_by(at, 24.));
        let mut list = adapters(10);
        assert_eq!(paint(&mut list), Action::None);
        assert!(!list.scroll_by((245., 150.), 24.));
        assert!(list.scroll_by(at, 0.5));
        assert!(list.scroll_by(at, 1.75));
        assert_eq!(list.shift, 2.25);
        assert_eq!(paint(&mut list), Action::Control(PREVIOUS));
        list.key(NamedKey::PageUp);
        assert_eq!((list.offset, list.shift), (0, 0.));
        assert!(list.scroll_by(at, 145.));
        list.key(NamedKey::PageDown);
        assert_eq!((list.offset, list.shift), (4, 0.));
        list.key(NamedKey::PageDown);
        assert_eq!((list.offset, list.shift), (8, 0.));
        assert!(list.scroll_by(at, 24.));
        assert_eq!((list.offset, list.shift), (8, 0.));
        assert!(list.scroll_by(at, -24.));
        assert_eq!((list.offset, list.shift), (7, 36.));
        list.key(NamedKey::PageUp);
        assert_eq!((list.offset, list.shift), (4, 0.));
        assert!(list.scroll_by(at, 900.));
        assert_eq!((list.offset, list.shift), (6, 0.));
        assert!(list.scroll_by(at, -900.));
        assert_eq!((list.offset, list.shift), (0, 0.));
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn paging_does_not_fade_the_old_focus_ring_over_a_different_adapter() {
        use std::time::{Duration, Instant};

        let mut list = adapters(8);
        let mut renderer = Renderer::new().unwrap();
        let theme = Theme::default();
        let mut input = Input::default();
        let mut paint = |list: &mut List, input: &mut Input| {
            let mut frame = renderer.frame(360, 480, 1., theme).unwrap();
            input.chrome(&mut frame, 360.);
            list.paint(&mut frame, input, 0., 360., false, Language::English);
            frame.pixels
        };
        let start = Instant::now();
        paint(&mut list, &mut input);
        input.focus = Action::Control(SCAN + 1);
        input.sync_transitions(start, theme);
        let next = start + Duration::from_secs(1);
        input.step_transitions(next, theme);
        paint(&mut list, &mut input);
        list.key(NamedKey::PageDown);
        let page = paint(&mut list, &mut input);
        assert_eq!(input.focus, Action::None);
        // The next input event synchronizes focus against the new targets.
        input.sync_transitions(next, theme);
        let after = paint(&mut list, &mut input);
        assert!(page.data() == after.data());
        assert!(!input.has_active_transitions());
    }

    #[test]
    fn paging_cancels_input_for_reused_rows_before_and_after_redraw() {
        let mut list = adapters(8);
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
    fn saved_link_follows_the_visible_button_through_scroll_tab_and_back() {
        let mut list = sample_list(Source {
            read: Reader::Links(|| Ok(vec![])),
            loading: "",
            empty: "",
            more: "",
        });
        list.items = (0..7)
            .map(|n| {
                std::sync::Arc::new(move || {
                    Ok(vec![Row {
                        title: n.to_string().into(),
                        state: "".into(),
                        detail: "".into(),
                    }])
                }) as Query
            })
            .collect();
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        let mut paint = |list: &mut List, i: &mut Input| {
            i.chrome(&mut frame, 360.);
            list.paint(&mut frame, i, 0., 360., false, Language::German);
        };
        let bottom = FIRST_ITEM + PAGE;
        let selected = |list: &List, id| {
            list.item(id)
                .map(|read| read().unwrap()[0].english().title.to_string())
        };
        let at = (270., 150.);
        paint(&mut list, &mut i);
        assert!(list.scroll_by(at, 16.));
        paint(&mut list, &mut i);
        assert!(selected(&list, bottom).is_none());
        assert_eq!(i.hit(300., 297.), Action::None);
        assert!(list.scroll_by(at, 8.));
        paint(&mut list, &mut i);
        assert_eq!(i.hit(300., 297.), Action::Control(bottom));
        assert_eq!(i.hit(300., 299.), Action::None);
        assert_eq!(selected(&list, bottom).as_deref(), Some("4"));
        i.pressed = Action::Control(bottom);
        i.focus = i.pressed;
        paint(&mut list, &mut i);
        assert_eq!(list.shift, 24.);
        assert!(list.scroll_by(at, 96.));
        assert!(list.stale_action(bottom));
        paint(&mut list, &mut i);
        assert_eq!((i.pressed, i.focus), (Action::None, Action::None));
        assert!(list.scroll_by(at, -36.));
        paint(&mut list, &mut i);
        i.focus = Action::Control(bottom - 1);
        i.traverse(false);
        assert_eq!(i.focus, Action::Control(bottom));
        assert_eq!(selected(&list, bottom).as_deref(), Some("5"));
        paint(&mut list, &mut i);
        assert_eq!(i.focus, Action::Control(bottom - 1));
        assert_eq!(i.hit(300., 271.), i.focus);
        assert_eq!(selected(&list, bottom - 1).as_deref(), Some("5"));
        assert!(list.scroll_by(at, 44.));
        assert!(selected(&list, FIRST_ITEM).is_none());
        assert!(list.slot_visible(0, 0.));
        assert!(list.scroll_by(at, 10.));
        assert!(!list.slot_visible(0, 0.));
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn fixed_edit_buttons_follow_their_rows_without_stealing_footer_focus() {
        let mut list = sample_list(Source {
            read: Reader::Item(std::sync::Arc::new(|| Ok(vec![]))),
            loading: "",
            empty: "",
            more: "",
        });
        let edit = 341;
        let rows = list.data.as_mut().unwrap().as_mut().unwrap();
        rows[0].title = Cell::Button("Profile", crate::network::ADAPTERS, "Devices");
        rows[4].title = Cell::Button("DNS", edit, "Edit");
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer
            .frame(
                720,
                960,
                2.,
                Theme {
                    dark: true,
                    ..Default::default()
                },
            )
            .unwrap();
        let mut i = Input::default();
        let mut paint = |list: &mut List, i: &mut Input| {
            i.chrome(&mut frame, 360.);
            list.paint(&mut frame, i, 0., 360., false, Language::Turkish);
        };
        paint(&mut list, &mut i);
        let at = (300., 220.);
        let first = crate::network::ADAPTERS;
        i.pressed = Action::Control(first);
        assert!(!list.editable(edit));
        assert!(list.scroll_by(at, 44.));
        assert!(list.stale_action(first));
        assert!(list.stale_action(edit));
        assert!(!list.editable(first));
        assert!(list.editable(edit));
        paint(&mut list, &mut i);
        assert_eq!(i.pressed, Action::None);
        assert_eq!(i.hit(292., 64.), Action::None);
        assert_eq!(i.hit(292., 280.), Action::Control(edit));
        i.focus = Action::Control(REFRESH);
        paint(&mut list, &mut i);
        assert_eq!(list.shift, 44.);
        i.focus = Action::Control(edit);
        paint(&mut list, &mut i);
        assert_eq!((list.offset, list.shift), (1, 0.));
        assert_eq!(i.focus, Action::Control(edit));
        assert_eq!(i.hit(292., 271.), i.focus);
        assert!(list.editable(edit));
        assert!(list.scroll_by(at, 19.));
        assert!(list.reveal_edit(edit));
        assert_eq!((list.offset, list.shift), (4, 0.));
        assert!(list.editable(edit));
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
