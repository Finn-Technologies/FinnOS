//! The account count and search cover only other accounts. The signed-in
//! card stays on the first page, independent of the query.
use crate::{
    choice_list::{card_pane, paint_thumb},
    details::{Cell, Row},
    i18n::Language,
    search::Search,
};
use finn_native::{
    tokens::*,
    window::{Action, Input, NamedKey},
    Area, Frame,
};
use std::ops::Range;

pub const FILTER: usize = 388;
pub const CLEAR: usize = 389;
pub const FIRST: usize = 390;
// A partially visible row at each edge can add one more control.
const SLOTS: usize = 5;
pub const CLOSE: usize = FIRST + SLOTS;

pub fn handles(id: usize) -> bool {
    row_slot(id) || id == CLOSE
}

pub fn row_slot(id: usize) -> bool {
    (FIRST..CLOSE).contains(&id)
}

#[derive(Clone, Copy)]
struct Selected {
    position: usize,
    control: usize,
}

#[derive(Default)]
pub struct Directory {
    field: Search,
    // Indices into one snapshot. Never filter localized badges or the
    // rendered summary, which can contain arbitrary user-supplied names.
    matches: Option<Vec<usize>>,
    visible: [Option<usize>; SLOTS],
    viewport: Option<(Area, f32)>,
    pinned: bool,
    selected: Option<Selected>,
    // Keep key repeats in result order even before the new page is drawn.
    // Only painted slots in `visible` can open an account.
    next_focus: Option<Selected>,
}

fn matches(row: &Row, query: &str) -> bool {
    if row.state == Cell::CurrentUser {
        return true;
    }
    let name = matches!(&row.title, Cell::Literal(s) if s.to_lowercase().contains(query));
    let username = matches!(&row.detail, Cell::Account(account)
        if account.username.to_lowercase().contains(query));
    name || username
}

impl Directory {
    pub fn refresh(&mut self, rows: &[Row]) {
        self.invalidate();
        // FinnOS shows the field above five accounts including the
        // signed-in user. Clear hidden queries when the list shrinks.
        if rows.len() <= 5 {
            self.field.clear();
        }
        let query = self.field.text().trim().to_lowercase();
        self.matches = (!query.is_empty()).then(|| {
            rows.iter()
                .enumerate()
                .filter_map(|(n, row)| matches(row, &query).then_some(n))
                .collect()
        });
    }

    pub fn edit(
        &mut self,
        rows: &[Row],
        offset: &mut usize,
        edit: impl FnOnce(&mut Search),
    ) -> bool {
        if rows.len() <= 5 || self.detail_open() {
            return false;
        }
        let previous = self.field.text().to_owned();
        edit(&mut self.field);
        if previous != self.field.text() {
            *offset = 0;
            self.refresh(rows);
        }
        true
    }

    pub fn count(&self, rows: &[Row]) -> usize {
        self.matches.as_ref().map_or(rows.len(), Vec::len)
    }

    fn row<'a>(&self, rows: &'a [Row], n: usize) -> Option<&'a Row> {
        let index = match &self.matches {
            Some(matches) => *matches.get(n)?,
            None => n,
        };
        rows.get(index)
    }

    pub fn invalidate(&mut self) {
        self.clear_targets();
        self.viewport = None;
        self.pinned = false;
        self.selected = None;
    }

    pub fn clear_targets(&mut self) {
        self.visible.fill(None);
        self.next_focus = None;
    }

    pub fn requested_focus(&self, i: &Input) -> Option<usize> {
        self.next_focus
            .filter(|s| i.focus == Action::Control(s.control) && i.pressed == Action::None)
            .map(|s| s.control)
    }

    pub fn navigate(
        &mut self,
        key: NamedKey,
        i: &mut Input,
        rows: &[Row],
        size: usize,
        offset: &mut usize,
        shift: &mut f32,
    ) -> bool {
        let Action::Control(id) = i.focus else {
            return false;
        };
        if i.shift || i.shortcut {
            return false;
        }
        if self.detail_open() {
            // A repeat arriving just after Space must not follow the
            // previous list's focus order into sidebar search.
            return id == CLOSE && matches!(key, NamedKey::ArrowDown | NamedKey::ArrowUp);
        }
        let count = self.count(rows);
        let first = usize::from(rows.first().is_some_and(|r| r.state == Cell::CurrentUser));
        let target = if id == FILTER && key == NamedKey::ArrowDown && rows.len() > 5 {
            if count <= first {
                return true;
            }
            self.visible
                .iter()
                .flatten()
                .copied()
                .next()
                .unwrap_or(first)
        } else if row_slot(id) {
            let Some(current) = self.visible[id - FIRST].or_else(|| {
                self.next_focus
                    .filter(|s| s.control == id)
                    .map(|s| s.position)
            }) else {
                return false;
            };
            match key {
                NamedKey::Home => first,
                NamedKey::End => count - 1,
                NamedKey::ArrowDown => (current + 1).min(count - 1),
                NamedKey::ArrowUp => current.saturating_sub(1).max(first),
                _ => return false,
            }
        } else {
            return false;
        };
        i.pressed = Action::None;
        if let Some(slot) = self.visible.iter().position(|n| *n == Some(target)) {
            i.focus = Action::Control(FIRST + slot);
        } else {
            // Match explicit paging. The signed-in card takes one slot
            // on the first page and is never a directory selection.
            *offset = target / size * size;
            *shift = 0.;
            self.invalidate();
            i.forget_buttons(row_slot);
            let control = FIRST + target % size - if *offset == 0 { first } else { 0 };
            self.next_focus = Some(Selected {
                position: target,
                control,
            });
            i.focus = Action::Control(control);
        }
        true
    }

    pub fn viewport(&self) -> Option<(Area, f32)> {
        self.viewport.filter(|_| !self.detail_open())
    }

    pub fn pinned(&self) -> bool {
        self.pinned
    }

    pub fn detail_open(&self) -> bool {
        self.selected.is_some()
    }

    pub fn activate(&mut self, id: usize, rows: &[Row], i: &mut Input) -> bool {
        if id == CLOSE {
            if let Some(selected) = self.selected.take() {
                i.focus = Action::Control(selected.control);
                return true;
            }
            return false;
        }
        if !handles(id) || self.detail_open() {
            return false;
        }
        let Some(position) = self.visible[id - FIRST] else {
            return false;
        };
        let Some(row) = self.row(rows, position) else {
            return false;
        };
        if row.state == Cell::CurrentUser || !matches!(row.detail, Cell::Account(_)) {
            return false;
        }
        self.clear_targets();
        self.selected = Some(Selected {
            position,
            control: id,
        });
        i.focus = Action::Control(CLOSE);
        true
    }

    pub fn paint(
        &mut self,
        f: &mut Frame,
        i: &mut Input,
        (rows, mut page, shift): (&[Row], Range<usize>, f32),
        Area(x, top, w, h): Area,
        busy: bool,
        labels: Language,
    ) {
        self.clear_targets();
        if let Some(row) = self.selected.and_then(|s| self.row(rows, s.position)) {
            if let Cell::Account(identity) = &row.detail {
                detail(f, i, Area(x, top, w, h), row, identity, busy, labels);
                return;
            }
        }
        let offset = page.start;
        let mut y = top;
        let current = rows.first().filter(|r| r.state == Cell::CurrentUser);
        let previous = self.viewport.take();
        // Continuous scrolling moves the other accounts within the card.
        // Explicit paging still frees the whole pane on later pages.
        self.pinned = current.is_some() && (page.start == 0 || self.pinned);
        if let Some(signed) = current.filter(|_| self.pinned) {
            f.card(Area(x, y, w, 114.), false);
            super::paint(f, &signed.visible(labels), Area(x, y, w, 54.));
            super::avatar::paint(f, i, Area(x, y + 54., w, 60.), busy, labels);
            page.start += 1;
            y += 114. + SP_3;
        }
        let others = rows.len() - usize::from(current.is_some());
        let title = labels.text("Accounts");
        let width = f.measure(title, LABEL).ceil();
        f.label(title, x, y + 16., LABEL, width, WINDOW_INK);
        let value = others.to_string();
        let ink = f.measure(&value, LABEL_SM).ceil();
        let badge = (ink + 10.).max(18.);
        let left = x + width + SP_2;
        f.rect(Area(left, y + 8., badge, 16.), R_PILL, SURFACE_INPUT, None);
        f.label(
            &value,
            left + (badge - ink) * 0.5,
            y + 16.,
            LABEL_SM,
            ink,
            WINDOW_CAPTION,
        );
        if rows.len() > 5 {
            let fw = (w * 0.45).floor().clamp(120., 180.);
            if busy {
                f.label(
                    self.field.text(),
                    x + w - fw,
                    y + 16.,
                    LABEL,
                    fw,
                    WINDOW_CAPTION,
                );
            } else {
                self.field.filter(
                    f,
                    i,
                    Area(x + w - fw, y, fw, 32.),
                    (FILTER, CLEAR),
                    labels.text("Filter accounts"),
                );
            }
        }
        y += 32. + SP_3;
        let count = page.end.min(self.count(rows)).saturating_sub(page.start);
        if count == 0 {
            let message = if others == 0 {
                "No other accounts yet"
            } else {
                "No matches"
            };
            f.card(Area(x, y, w, 54.), false);
            f.label(
                labels.text(message),
                x + SP_3,
                y + 27.,
                BODY,
                w - SP_6,
                WINDOW_CAPTION,
            );
            return;
        }
        let capacity = page.len();
        // A short final page must keep the same stride when the user
        // scrolls back. A single page can still use the taller rows.
        let overflow = self
            .count(rows)
            .saturating_sub(capacity + usize::from(self.pinned));
        let scrollable = overflow > 0;
        let slots = if scrollable { capacity } else { count };
        let height = ((top + h - y) / slots as f32).floor().min(64.);
        let extent = (capacity as f32 * height).min(top + h - y);
        if !busy {
            let area = Area(x, y, w, extent);
            self.viewport = Some((area, height));
            if scrollable {
                i.drag_scroll_area(area);
                paint_thumb(
                    f,
                    i,
                    card_pane(area),
                    offset as f32 * height + shift,
                    overflow as f32 * height,
                    previous == self.viewport,
                );
            }
        }
        let bottom = if shift > 0. {
            extent
        } else {
            height * count as f32
        };
        let bounds = Area(x, y, w, bottom);
        f.card(bounds, false);
        let end = (page.end + usize::from(shift > 0.)).min(self.count(rows));
        let mut draw = |f: &mut Frame, i: &mut Input, x: f32, y: f32| {
            for (n, slot) in (page.start..end).enumerate() {
                let Some(row) = self.row(rows, slot) else {
                    continue;
                };
                let top = y + n as f32 * height - shift;
                if n > 0 {
                    f.rect(Area(x + SP_3, top, w - SP_6, 1.), 0., WINDOW_DIVIDER, None);
                }
                let action = Action::Control(FIRST + n);
                let target = Area(x + 1., top + 1., w - 2., height - 2.);
                let available = !busy && matches!(row.detail, Cell::Account(_));
                if available {
                    if n as f32 * height + 1. - shift < extent
                        && (n + 1) as f32 * height - 1. > shift
                    {
                        self.visible[n] = Some(slot);
                    }
                    i.register(target, action);
                    highlight(f, i, action, target);
                }
                super::paint(
                    f,
                    &row.visible(labels),
                    Area(x, top + (height - 54.) * 0.5, w - 24., 54.),
                );
                if available {
                    f.monochrome_icon(
                        "ChevronRight",
                        x + w - 28.,
                        top + height * 0.5 - 8.,
                        16.,
                        if i.focus == action {
                            f.theme.focus_ring()
                        } else {
                            MUTE
                        },
                    );
                }
            }
        };
        if shift > 0. {
            i.button_viewport(f, bounds, |layer, i| draw(layer, i, 0., 0.));
        } else {
            draw(f, i, x, y);
        }
    }
}

fn highlight(f: &mut Frame, i: &Input, action: Action, area: Area) {
    let focus = (i.focus == action).then_some(f.theme.focus_ring());
    let hover = i.highlight(action);
    if focus.is_some() || hover.is_some() {
        f.rect(area, R_NAV, hover.unwrap_or(SURFACE_HOVER), focus);
    }
}

fn detail(
    f: &mut Frame,
    i: &mut Input,
    Area(x, y, w, _): Area,
    row: &Row,
    identity: &super::Identity,
    busy: bool,
    labels: Language,
) {
    let selected = Area(x, y, w, 64.);
    f.rect(
        selected,
        R_SM,
        f.theme
            .focus()
            .scale_alpha(if f.theme.dark { 0.22 } else { 0.12 }),
        Some(HAIR),
    );
    super::paint(f, &row.visible(labels), Area(x, y + 5., w - 40., 54.));
    let close = Area(x + w - 40., y + 16., 32., 32.);
    if !busy {
        let action = Action::Control(CLOSE);
        i.register(close, action);
        highlight(f, i, action, close);
    }
    f.monochrome_icon(
        "X",
        close.0 + 9.,
        close.1 + 9.,
        14.,
        if busy { WINDOW_HINT } else { WINDOW_INK },
    );

    let top = y + 64. + SP_3;
    let uid = identity.uid.to_string();
    let values = [
        ("Username", identity.username.as_str()),
        ("User ID", uid.as_str()),
        ("Account type", labels.text(identity.kind)),
    ];
    let height = 50.;
    f.card(Area(x, top, w, height * values.len() as f32), false);
    for (n, (caption, value)) in values.into_iter().enumerate() {
        let top = top + height * n as f32;
        if n > 0 {
            f.rect(Area(x + SP_3, top, w - SP_6, 1.), 0., WINDOW_DIVIDER, None);
        }
        let caption = labels.text(caption);
        let cw = f.measure(caption, LABEL).ceil();
        let vw = f.measure(value, BODY).ceil();
        let available = w - 2. * SP_3;
        if cw + vw + SP_4 <= available {
            f.label(caption, x + SP_3, top + 25., LABEL, cw, WINDOW_CAPTION);
            f.label(value, x + w - SP_3 - vw, top + 25., BODY, vw, WINDOW_INK);
        } else {
            f.label(
                caption,
                x + SP_3,
                top + 14.,
                LABEL,
                available,
                WINDOW_CAPTION,
            );
            f.label(value, x + SP_3, top + 34., BODY, available, WINDOW_INK);
        }
    }
    crate::i18n::wrapped(
        f,
        labels.text("Manage accounts in full Settings."),
        x + SP_1,
        top + 3. * height + 20.,
        LABEL,
        w - SP_2,
        WINDOW_CAPTION,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    const ACCOUNTS: &str = "river:x:1010:1010:Alex River:/home/river:/bin/bash
fen:x:1011:1011:Jules Martín:/home/fen:/bin/bash
matin:x:1012:1012:Mila Linden:/home/matin:/bin/bash
sable:x:1013:1013:Éva Dell:/home/sable:/bin/bash
ciel:x:1014:1014:Mika River:/home/ciel:/bin/bash
kana:x:1015:1015:青木 みのり:/home/kana:/bin/bash
juno:x:1016:1016:Ada Rain:/home/juno:/bin/bash
cloud:x:1017:1017:ÉVA Arda:/home/cloud:/bin/bash";

    fn data(uid: u32) -> Vec<Row> {
        super::super::rows(ACCOUNTS, None, None, "", uid)
    }

    #[test]
    fn account_filter_keeps_the_signed_in_card_and_matches_only_names_or_logins() {
        let rows = data(1010);
        assert_eq!(rows.len(), 8);
        let mut directory = Directory::default();
        for (query, names) in [
            ("  ÉVA ", vec!["Éva Dell", "ÉVA Arda"]),
            ("RIVER", vec!["Mika River"]),
            ("  MATIN", vec!["Mila Linden"]),
            ("木", vec!["青木 みのり"]),
            ("zero", vec![]),
            ("Local", vec![]),
            ("home", vec![]),
        ] {
            let mut offset = 3;
            assert!(directory.edit(&rows, &mut offset, |f| {
                f.select_all();
                f.paste(query);
            }));
            assert_eq!(offset, 0);
            assert_eq!(directory.count(&rows), 1 + names.len());
            assert_eq!(directory.row(&rows, 0), rows.first());
            for (n, name) in names.iter().enumerate() {
                assert_eq!(directory.row(&rows, n + 1).unwrap().english().title, *name);
            }
            assert!(directory.row(&rows, directory.count(&rows)).is_none());
        }
        let mut offset = 0;
        directory.edit(&rows, &mut offset, |f| {
            f.select_all();
            f.paste("  ");
        });
        assert_eq!(directory.count(&rows), rows.len());
    }

    #[test]
    fn account_refresh_reindexes_matches_and_clears_queries_hidden_below_six_accounts() {
        let mut rows = data(998);
        let mut directory = Directory::default();
        let mut offset = 3;
        assert!(directory.edit(&rows, &mut offset, |f| f.paste("cloud")));
        assert_eq!(directory.row(&rows, 0), rows.last());
        rows.reverse();
        directory.refresh(&rows[..6]);
        assert_eq!(directory.count(&rows[..6]), 1);
        assert_eq!(directory.row(&rows[..6], 0), rows.first());
        directory.refresh(&rows[..5]);
        assert!(!directory.edit(&rows[..5], &mut offset, |_| panic!("hidden field")));
        directory.refresh(&rows);
        assert_eq!(directory.count(&rows), 8);
        assert_eq!(directory.field.text(), "");
        directory.edit(&rows, &mut offset, |f| f.paste("no-match"));
        assert_eq!(directory.count(&rows), 0);
    }

    #[test]
    fn account_details_reject_stale_rows_hidden_fields_and_busy_controls() {
        let rows = data(1010);
        let mut directory = Directory::default();
        let mut renderer = Renderer::new().unwrap();
        let mut paint = |directory: &mut Directory, busy| {
            let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            let mut i = Input::default();
            directory.paint(
                &mut f,
                &mut i,
                (&rows, 0..3, 0.),
                Area(12., 64., 336., 278.),
                busy,
                Language::English,
            );
            i
        };
        let mut i = paint(&mut directory, false);
        assert_eq!(i.hit(124., 96.), Action::None);
        assert_eq!(i.hit(124., 258.), Action::Control(FIRST));
        assert_eq!(i.hit(124., 312.), Action::Control(FIRST + 1));
        assert!(!directory.activate(FIRST + 2, &rows, &mut i));
        let mut offset = 0;
        directory.edit(&rows, &mut offset, |field| field.paste("Éva"));
        assert!(
            !directory.activate(FIRST, &rows, &mut i),
            "stale unfiltered target"
        );
        let mut i = paint(&mut directory, false);
        assert!(directory.activate(FIRST + 1, &rows, &mut i));
        let selected = directory.selected.unwrap();
        let row = directory.row(&rows, selected.position).unwrap();
        assert_eq!(row.english().title, "ÉVA Arda");
        let Cell::Account(account) = &row.detail else {
            unreachable!()
        };
        assert_eq!((account.username.as_str(), account.uid), ("cloud", 1017));
        assert_eq!(i.focus, Action::Control(CLOSE));
        assert!(!directory.edit(&rows, &mut offset, |_| panic!("hidden editor")));
        let mut i = paint(&mut directory, false);
        assert_eq!(i.hit(283., 96.), Action::None);
        assert_eq!(i.hit(324., 96.), Action::Control(CLOSE));
        assert_eq!(i.hit(224., 206.), Action::None);
        assert_eq!(i.hit(124., 312.), Action::None);
        assert!(!directory.activate(FIRST, &rows, &mut i));
        assert!(directory.activate(CLOSE, &rows, &mut i));
        assert_eq!(i.focus, Action::Control(FIRST + 1));
        assert_eq!(directory.field.text(), "Éva");
        let mut i = paint(&mut directory, true);
        assert_eq!(i.hit(124., 258.), Action::None);
        assert!(!directory.activate(FIRST, &rows, &mut i));
        let mut i = paint(&mut directory, false);
        assert!(directory.activate(FIRST, &rows, &mut i));
        directory.refresh(&rows[..1]);
        assert!(!directory.detail_open());
        assert!(!directory.activate(CLOSE, &rows[..1], &mut i));
        assert!(!directory.activate(FIRST, &rows[..1], &mut i));
    }

    fn loaded(signed_in: bool) -> crate::details::List {
        use crate::details::{List, Reader, Source};
        let mut list = List::new(Source {
            read: if signed_in {
                Reader::Accounts(|| Ok(data(1010)))
            } else {
                Reader::Accounts(|| Ok(data(9000)))
            },
            ..crate::users::SOURCE
        });
        list.refresh();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !list.poll() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        list
    }

    #[test]
    fn account_thumb_tracks_pinned_rows_and_short_pages() {
        use crate::details::List;
        use finn_native::window::NamedKey::PageDown;

        let mut renderer = Renderer::new().unwrap();
        for (left, width, scale) in [(250., 550., 1.), (0., 360., 1.25), (0., 360., 2.)] {
            let mut list = loaded(true);
            let right = left + width;
            let mut read = |list: &mut List, busy, y: f32, height: f32| {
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
                let pixels = frame.pixels.pixels();
                let bg = pixels[((y - 6.) * scale) as usize * cols + column];
                let top = (y * scale) as usize;
                (top + 1..((y + height) * scale) as usize - 1)
                    .filter(|row| pixels[row * cols + column] != bg)
                    .map(|row| row - top)
                    .collect::<Vec<_>>()
            };
            // The signed-in card stays fixed above two scrolling rows.
            let top = read(&mut list, false, 234., 108.);
            assert!(!top.is_empty() && top.last().copied().unwrap() < (33. * scale) as usize);
            assert!(!list.scroll_by((right - 9., 250.), 80.));
            assert!(list.scroll_by((right - 50., 250.), 800.));
            assert!(!list.account_action(FIRST, &mut Input::default()));
            let bottom = read(&mut list, false, 234., 108.);
            assert!(!bottom.is_empty() && bottom[0] > (75. * scale) as usize);
            assert!(list.avatar_visible());
            // Paging frees the whole card. Only two of three rows remain,
            // so the thumb belongs at the end of the taller track.
            assert!(list.scroll_by((right - 50., 250.), -800.));
            assert_eq!(read(&mut list, false, 234., 108.), top);
            list.key(PageDown);
            let middle = read(&mut list, false, 108., 192.);
            assert!(!middle.is_empty() && middle[0] > (68. * scale) as usize);
            list.key(PageDown);
            let last = read(&mut list, false, 108., 192.);
            assert!(!list.avatar_visible());
            assert!(!last.is_empty() && last[0] > (117. * scale) as usize);
            assert!(list.scroll_by((right - 50., 140.), -900.));
            assert!(!list.scroll_by((right - 50., 140.), 100.));
            assert_eq!(read(&mut list, false, 234., 108.), top);
            assert!(list.avatar_visible());
            assert!(read(&mut list, true, 234., 108.).is_empty());
            assert!(list.edit_accounts(|field| field.paste("Éva")));
            assert!(read(&mut list, false, 234., 108.).is_empty());
            assert!(list.edit_accounts(Search::clear));
            assert_eq!(read(&mut list, false, 234., 108.), top);
            let mut i = Input::default();
            assert!(list.account_action(FIRST, &mut i));
            assert!(read(&mut list, false, 234., 108.).is_empty());
            assert!(list.account_action(CLOSE, &mut i));
            assert_eq!(read(&mut list, false, 234., 108.), top);
        }
    }

    #[test]
    fn scrolling_preserves_the_palette_and_selects_only_visible_accounts() {
        use finn_native::window::NamedKey;
        let mut list = loaded(true);
        let mut renderer = Renderer::new().unwrap();
        let mut i = Input::default();
        let mut paint = |list: &mut crate::details::List, i: &mut Input| {
            let mut f = renderer.frame(450, 600, 1.25, Theme::default()).unwrap();
            i.chrome(&mut f, 360.);
            list.paint(&mut f, i, 0., 360., false, Language::English);
            f.pixels
        };
        let at = (144., 250.);
        let initial = paint(&mut list, &mut i);
        assert!(!list.scroll_by((245., 210.), 24.));
        assert!(!list.scroll_by((245., 343.), 24.));
        assert!(list.scroll_by(at, 24.));
        assert!(!list.account_action(FIRST, &mut i));
        assert!(list.edit_accounts(|_| {}));
        let moved = paint(&mut list, &mut i);
        let top = (232. * 1.25) as usize * initial.width() as usize;
        assert!(initial.pixels()[..top] == moved.pixels()[..top]);
        assert!(initial.pixels() != moved.pixels());
        assert_eq!(i.hit(240., 205.), Action::Control(FILTER));
        assert_eq!(i.hit(140., 233.), Action::None);
        assert_eq!(i.hit(140., 237.), Action::Control(FIRST));
        assert_eq!(i.hit(140., 335.), Action::Control(FIRST + 2));
        assert_eq!(i.hit(140., 343.), Action::None);
        assert!(list.account_action(FIRST + 2, &mut i));
        let detail = paint(&mut list, &mut i);
        assert!(!list.scroll_by(at, 24.));
        assert!(list.account_action(CLOSE, &mut i));
        paint(&mut list, &mut i);
        assert_eq!(i.focus, Action::Control(FIRST + 1));
        assert_eq!(i.hit(140., 310.), i.focus);
        assert!(list.avatar_visible());
        assert!(list.account_action(FIRST + 1, &mut i));
        assert!(paint(&mut list, &mut i).pixels() == detail.pixels());
        assert!(list.account_action(CLOSE, &mut i));
        paint(&mut list, &mut i);
        assert!(list.scroll_by(at, 800.));
        assert!(!list.account_action(FIRST + 1, &mut i));
        paint(&mut list, &mut i);
        assert!(list.avatar_visible());
        assert_eq!(i.hit(170., 367.), Action::None);
        list.key(NamedKey::PageUp);
        paint(&mut list, &mut i);
        assert!(!list.avatar_visible());
        assert!(list.scroll_by((245., 142.), -800.));
        assert!(!list.scroll_by((245., 142.), 24.));
        paint(&mut list, &mut i);
        assert!(list.avatar_visible());
        assert!(list.scroll_by(at, 72.));
        paint(&mut list, &mut i);
        assert!(list.edit_accounts(|field| field.paste("Éva")));
        assert!(!list.scroll_by(at, 24.));
        paint(&mut list, &mut i);
        assert_eq!(i.hit(144., 335.), Action::Control(FIRST + 1));
        assert!(!list.scroll_by(at, 24.));
        assert!(list.account_action(FIRST, &mut i));
        assert!(paint(&mut list, &mut i).pixels() == detail.pixels());
    }

    #[test]
    fn tab_reveals_a_fifth_row_and_a_held_press_does_not_follow_the_list() {
        let mut list = loaded(false);
        let mut renderer = Renderer::new().unwrap();
        let mut i = Input::default();
        let mut paint = |list: &mut crate::details::List, i: &mut Input| {
            let mut f = renderer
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
            i.chrome(&mut f, 360.);
            list.paint(&mut f, i, 0., 360., false, Language::Turkish);
        };
        let at = (140., 132.);
        paint(&mut list, &mut i);
        assert!(list.scroll_by(at, 1.));
        paint(&mut list, &mut i);
        assert!(!list.account_action(FIRST + 4, &mut i));
        assert!(list.scroll_by(at, 23.));
        paint(&mut list, &mut i);
        assert_eq!(i.hit(140., 335.), Action::Control(FIRST + 4));
        i.focus = Action::Control(FIRST + 3);
        i.traverse(false);
        assert_eq!(i.focus, Action::Control(FIRST + 4));
        paint(&mut list, &mut i);
        assert_eq!(i.focus, Action::Control(FIRST + 3));
        assert_eq!(i.hit(140., 305.), i.focus);
        i.pressed = i.focus;
        assert!(list.scroll_by(at, 57.));
        paint(&mut list, &mut i);
        assert_eq!((i.focus, i.pressed), (Action::None, Action::None));
        assert!(!list.account_action(FIRST, &mut i));

        // Five matching names without a signed-in card. Page Down leaves
        // a single row that moves exactly 24 px on the return gesture.
        assert!(list.edit_accounts(|field| field.paste("e")));
        paint(&mut list, &mut i);
        list.key(finn_native::window::NamedKey::PageDown);
        paint(&mut list, &mut i);
        assert_eq!(i.hit(140., 164.), Action::Control(FIRST));
        assert_eq!(i.hit(140., 166.), Action::None);
        assert!(list.scroll_by(at, -24.));
        paint(&mut list, &mut i);
        assert_eq!(i.hit(140., 188.), Action::Control(FIRST + 1));
        assert_eq!(i.hit(140., 190.), Action::None);
    }

    #[test]
    fn account_space_clears_the_visible_filter_and_returns_focus() {
        use finn_native::window::{Client, Key, NamedKey::Space};
        let mut renderer = Renderer::new().unwrap();
        for (width, height) in [(360, 480), (800, 500)] {
            let mut s = crate::Settings::new();
            s.page = crate::USERS;
            s.lists[crate::USERS] = Some(loaded(true));
            let mut i = Input::default();
            let mut frame = renderer.frame(width, height, 1., Theme::default()).unwrap();
            let (w, h) = (width as f32, height as f32);
            s.paint(&mut frame, &mut i, w, h);
            i.focus = Action::Control(FILTER);
            s.key(&Key::Character("river".into()), &mut i);
            assert!(s.edit_accounts(|field| assert_eq!(field.text(), "river")));
            s.paint(&mut frame, &mut i, w, h);
            i.traverse(false);
            assert_eq!(i.focus, Action::Control(CLEAR));
            i.pressed = Action::Control(FIRST);
            let space = Key::Named(Space);
            for (shift, shortcut) in [(false, true), (true, false)] {
                i.shift = shift;
                i.shortcut = shortcut;
                s.key(&space, &mut i);
                assert!(s.edit_accounts(|field| assert_eq!(field.text(), "river")));
                assert_eq!(i.focus, Action::Control(CLEAR));
                assert_eq!(i.pressed, Action::Control(FIRST));
            }
            i.shift = false;
            i.shortcut = false;
            s.key(&space, &mut i);
            assert!(s.edit_accounts(|field| assert!(field.text().is_empty())));
            assert_eq!(i.focus, Action::Control(FILTER));
            assert_eq!(i.pressed, Action::None);
            s.paint(&mut frame, &mut i, w, h);
            s.key(&Key::Character("fen".into()), &mut i);
            i.focus = Action::Control(CLEAR);
            s.key(&space, &mut i);
            assert!(s.edit_accounts(|field| assert_eq!(field.text(), "fen")));
            assert!(!s.list().unwrap().account_detail());
        }
    }

    #[test]
    fn account_space_waits_for_the_detail_before_a_second_activation() {
        use finn_native::window::{Client, Key, NamedKey::*};
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(800, 500, 1., Theme::default()).unwrap();
        for signed in [true, false] {
            let mut s = crate::Settings::new();
            s.page = crate::USERS;
            s.lists[crate::USERS] = Some(loaded(signed));
            let mut i = Input::default();
            s.paint(&mut frame, &mut i, 800., 500.);
            i.focus = Action::Control(FIRST);
            i.pressed = Action::Control(FIRST + 1);
            let space = Key::Named(Space);
            s.key(&space, &mut i);
            assert_eq!(i.focus, Action::Control(CLOSE));
            assert_eq!(i.pressed, Action::None);
            s.key(&space, &mut i);
            assert!(s.list().unwrap().account_detail());
            s.paint(&mut frame, &mut i, 800., 500.);
            i.pressed = Action::Control(CLOSE);
            s.key(&space, &mut i);
            assert_eq!(i.focus, Action::Control(FIRST));
            assert_eq!(i.pressed, Action::None);
            assert!(!s.list().unwrap().account_detail());
        }
    }

    #[test]
    fn account_keys_follow_other_users_across_pages_and_back() {
        use finn_native::window::{Client, Key, NamedKey::*};
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(800, 500, 1., Theme::default()).unwrap();
        for signed in [true, false] {
            let mut s = crate::Settings::new();
            s.page = crate::USERS;
            s.lists[crate::USERS] = Some(loaded(signed));
            let mut i = Input::default();
            s.paint(&mut frame, &mut i, 800., 500.);
            i.focus = Action::Control(FILTER);
            let slots: &[usize] = if signed {
                &[0, 1, 0, 1, 2, 0, 1]
            } else {
                &[0, 1, 2, 3, 0, 1, 2, 3]
            };
            let last = *slots.last().unwrap();
            for (key, slot) in slots
                .iter()
                .map(|&n| (ArrowDown, n))
                .chain([(ArrowDown, last), (Home, 0), (ArrowUp, 0), (End, last)])
                .chain(slots.iter().rev().skip(1).map(|&n| (ArrowUp, n)))
            {
                s.key(&Key::Named(key), &mut i);
                s.paint(&mut frame, &mut i, 800., 500.);
                assert_eq!(i.focus, Action::Control(FIRST + slot), "{signed} {key:?}");
            }
            s.key(&Key::Named(Space), &mut i);
            assert_eq!(i.focus, Action::Control(CLOSE));
            s.key(&Key::Named(ArrowDown), &mut i);
            assert_eq!(i.focus, Action::Control(CLOSE));
            assert!(s.list().unwrap().account_detail());
            s.key(&Key::Named(Escape), &mut i);
            assert_eq!(i.focus, Action::Control(FIRST));
        }
    }

    #[test]
    fn account_keys_repeat_before_paint_without_opening_a_reused_slot() {
        use finn_native::window::{Client, Key, NamedKey::*};
        let mut s = crate::Settings::new();
        s.page = crate::USERS;
        s.lists[crate::USERS] = Some(loaded(true));
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        s.paint(&mut frame, &mut i, 360., 480.);
        i.focus = Action::Control(FIRST);
        i.pressed = i.focus;
        for key in [End, ArrowUp, ArrowUp, Space] {
            s.key(&Key::Named(key), &mut i);
        }
        assert!(!s.list().unwrap().account_detail());
        assert_eq!(i.pressed, Action::None);
        s.paint(&mut frame, &mut i, 360., 480.);
        assert_eq!(i.focus, Action::Control(FIRST + 2));
        s.key(&Key::Named(Space), &mut i);
        assert!(s.list().unwrap().account_detail());
        s.key(&Key::Named(Escape), &mut i);
        s.paint(&mut frame, &mut i, 360., 480.);
        s.key(&Key::Named(End), &mut i);
        s.key(&Key::Named(F5), &mut i);
        assert_eq!(i.focus, Action::Control(crate::details::REFRESH));
        assert!(!s.list().unwrap().account_action(FIRST + 1, &mut i));
    }

    #[test]
    fn account_keys_keep_the_filter_caret_and_stop_at_matching_names() {
        use finn_native::window::{Client, Key, NamedKey::*};
        let mut s = crate::Settings::new();
        s.page = crate::USERS;
        s.lists[crate::USERS] = Some(loaded(true));
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(800, 500, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        s.paint(&mut frame, &mut i, 800., 500.);
        i.focus = Action::Control(FILTER);
        assert!(s.edit_accounts(|field| field.paste("absent")));
        s.paint(&mut frame, &mut i, 800., 500.);
        for key in [Home, End, ArrowDown] {
            s.key(&Key::Named(key), &mut i);
            assert_eq!(i.focus, Action::Control(FILTER));
        }
        assert!(s.edit_accounts(|field| {
            field.clear();
            field.paste("éva");
        }));
        s.paint(&mut frame, &mut i, 800., 500.);
        for (key, slot) in [(ArrowDown, 0), (End, 1), (ArrowDown, 1), (Home, 0)] {
            s.key(&Key::Named(key), &mut i);
            assert_eq!(i.focus, Action::Control(FIRST + slot));
        }
    }

    #[test]
    fn account_card_keeps_page_history() {
        use finn_native::window::Client;

        let mut s = crate::Settings::new();
        s.page = crate::USERS;
        s.lists[crate::USERS] = Some(loaded(true));
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(800, 500, 1., Theme::default()).unwrap();
        let mut input = Input::default();
        s.paint(&mut frame, &mut input, 800., 500.);
        s.activate(FIRST, &mut input);
        assert_eq!(input.focus, Action::Control(CLOSE));
        crate::tests::check_detail_history(&mut s, &mut input, FIRST);
    }

    #[test]
    fn account_page_changes_invalidate_targets_until_the_new_rows_are_painted() {
        use crate::details::List;
        use finn_native::window::NamedKey;
        let mut list = loaded(true);
        let mut renderer = Renderer::new().unwrap();
        let mut paint = |list: &mut List| {
            let mut f = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            let mut i = Input::default();
            list.paint_with(
                &mut f,
                &mut i,
                (0., 360.),
                false,
                Language::English,
                super::super::paint,
            );
            i
        };
        let mut i = paint(&mut list);
        assert!(list.avatar_visible());
        assert!(list.edit_accounts(|field| {
            let _ = field.text();
        }));
        assert!(!list.stale_action(FIRST));
        assert!(list.edit_accounts(|field| field.paste("cloud")));
        assert!(list.stale_action(FIRST));
        assert!(!list.stale_action(FILTER));
        assert!(list.edit_accounts(Search::clear));
        paint(&mut list);
        assert!(!list.stale_action(FIRST));
        list.key(NamedKey::PageDown);
        assert!(list.stale_action(FIRST));
        assert!(!list.account_action(FIRST, &mut i));
        let mut i = paint(&mut list);
        assert_eq!(i.hit(144., 144.), Action::Control(FIRST));
        assert!(list.account_action(FIRST, &mut i));
        let mut i = paint(&mut list);
        assert_eq!(i.hit(48., 367.), Action::None);
        assert_eq!(i.hit(172., 367.), Action::None);
        assert!(!list.avatar_visible());
        list.key(NamedKey::PageUp);
        assert!(list.account_action(CLOSE, &mut i));
        assert!(!list.avatar_visible());
        list.key(NamedKey::PageUp);
        let mut i = paint(&mut list);
        assert!(list.avatar_visible());
        assert!(list.account_action(FIRST, &mut i));
        assert!(!list.avatar_visible());
        list.refresh();
        assert!(!list.account_action(FIRST, &mut i));
        assert!(!list.account_action(CLOSE, &mut i));
    }

    #[test]
    fn users_search_waits_for_a_filter_and_does_not_open_a_person() {
        use crate::{
            details::{List, Reader, Source},
            Settings, USERS,
        };
        use finn_native::window::{Client, Key, NamedKey};

        let mut renderer = Renderer::new().unwrap();
        for case in ["ready", "short", "unavailable", "cancel", "other"] {
            let mut settings = Settings::new();
            let read = match case {
                "short" => Reader::Accounts(|| Ok(data(1010).into_iter().take(5).collect())),
                "unavailable" => Reader::Accounts(|| Err("Could not read the account list")),
                _ => Reader::Accounts(|| Ok(data(1010))),
            };
            settings.lists[USERS] = Some(List::new(Source {
                read,
                ..crate::users::SOURCE
            }));
            let mut input = Input::default();
            settings.key(&Key::Character("Filter accounts".into()), &mut input);
            settings.key(&Key::Named(NamedKey::Enter), &mut input);
            assert_eq!(settings.page, USERS);
            assert_eq!(settings.pending_panel, Some(FILTER));
            assert_eq!(input.focus, Action::None);
            if case == "cancel" {
                settings.key(&Key::Named(NamedKey::Escape), &mut input);
            }
            if case == "other" {
                input.focus = Action::Control(crate::SEARCH);
            }
            let list = settings.list().unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !list.poll() {
                assert!(std::time::Instant::now() < deadline);
                std::thread::yield_now();
            }
            let mut frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
            settings.paint(&mut frame, &mut input, 360., 480.);
            assert!(settings.pending_panel.is_none());
            assert_eq!(
                input.focus,
                match case {
                    "ready" => Action::Control(FILTER),
                    "other" => Action::Control(crate::SEARCH),
                    _ => Action::None,
                },
                "{case}"
            );
            if case == "ready" {
                assert!(settings.edit_accounts(|field| assert!(field.text().is_empty())));
                settings.key(&Key::Character("river".into()), &mut input);
                assert!(settings.edit_accounts(|field| assert_eq!(field.text(), "river")));
            }
        }
    }

    #[test]
    fn account_field_targets_follow_the_visible_page_and_availability() {
        let rows = data(1010);
        let mut directory = Directory::default();
        let mut renderer = Renderer::new().unwrap();
        for (width, scale, lang) in [
            (360., 1., Language::German),
            (550., 1.5, Language::Turkish),
            (360., 2., Language::English),
        ] {
            for (n, first, busy) in [(6, 0, false), (5, 0, false), (8, 3, false), (8, 0, true)] {
                let rows = &rows[..n];
                directory.refresh(rows);
                let mut f = renderer
                    .frame(
                        (width * scale) as u32,
                        (480. * scale) as u32,
                        scale,
                        Theme::default(),
                    )
                    .unwrap();
                let mut i = Input::default();
                directory.paint(
                    &mut f,
                    &mut i,
                    (rows, first..first + 3, 0.),
                    Area(12., 64., width - 24., 278.),
                    busy,
                    lang,
                );
                let top = if first == 0 { 190. } else { 64. };
                assert_eq!(
                    i.hit(width - 70., top + 16.),
                    if n > 5 && !busy {
                        Action::Control(FILTER)
                    } else {
                        Action::None
                    }
                );
            }
        }
    }
}
