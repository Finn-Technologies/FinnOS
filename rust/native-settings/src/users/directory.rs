//! The account count and search cover only other accounts. The signed-in
//! card stays on the first page, independent of the query.
use crate::{
    details::{Cell, Row},
    i18n::Language,
    search::Search,
};
use finn_native::{
    tokens::*,
    window::{Action, Input},
    Area, Frame,
};
use std::ops::Range;

pub const FILTER: usize = 388;
pub const CLEAR: usize = 389;
const FIRST: usize = 390;
pub const CLOSE: usize = FIRST + 4;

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
    visible: Range<usize>,
    selected: Option<Selected>,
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
        self.visible = 0..0;
        self.selected = None;
    }

    pub fn has_row_targets(&self) -> bool {
        !self.visible.is_empty()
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
        let Some(position) = self.visible.clone().nth(id - FIRST) else {
            return false;
        };
        let Some(row) = self.row(rows, position) else {
            return false;
        };
        if row.state == Cell::CurrentUser || !matches!(row.detail, Cell::Account(_)) {
            return false;
        }
        self.visible = 0..0;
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
        (rows, mut page): (&[Row], Range<usize>),
        Area(x, top, w, h): Area,
        busy: bool,
        labels: Language,
    ) {
        self.visible = 0..0;
        if let Some(row) = self.selected.and_then(|s| self.row(rows, s.position)) {
            if let Cell::Account(identity) = &row.detail {
                detail(f, i, Area(x, top, w, h), row, identity, busy, labels);
                return;
            }
        }
        let mut y = top;
        let current = rows.first().filter(|r| r.state == Cell::CurrentUser);
        if let Some(signed) = current.filter(|_| page.start == 0) {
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
        let height = ((top + h - y) / count as f32).floor().min(64.);
        f.card(Area(x, y, w, height * count as f32), false);
        if !busy {
            self.visible = page.start..page.start + count;
        }
        for (n, slot) in page.take(count).enumerate() {
            let Some(row) = self.row(rows, slot) else {
                continue;
            };
            let top = y + n as f32 * height;
            if n > 0 {
                f.rect(Area(x + SP_3, top, w - SP_6, 1.), 0., WINDOW_DIVIDER, None);
            }
            let action = Action::Control(FIRST + n);
            let target = Area(x + 1., top + 1., w - 2., height - 2.);
            let available = !busy && matches!(row.detail, Cell::Account(_));
            if available {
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
                (&rows, 0..3),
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

    #[test]
    fn account_page_changes_invalidate_targets_until_the_new_rows_are_painted() {
        use crate::details::{List, Reader, Source};
        use finn_native::window::NamedKey;
        let mut list = List::new(Source {
            read: Reader::Accounts(|| Ok(data(1010))),
            ..crate::users::SOURCE
        });
        list.refresh();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !list.poll() {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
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
                    (rows, first..first + 3),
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
