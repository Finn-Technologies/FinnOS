//! The account count and search cover only other accounts. The signed-in
//! card stays on the first page, independent of the query.
use crate::{
    details::{Cell, Row},
    i18n::Language,
    search::Search,
};
use finn_native::{tokens::*, window::Input, Area, Frame};
use std::ops::Range;

pub const FILTER: usize = 388;
pub const CLEAR: usize = 389;

#[derive(Default)]
pub struct Directory {
    field: Search,
    // Indices into one snapshot. Never filter localized badges or the
    // rendered summary, which can contain arbitrary user-supplied names.
    matches: Option<Vec<usize>>,
}

fn matches(row: &Row, query: &str) -> bool {
    if row.state == Cell::CurrentUser {
        return true;
    }
    let name = matches!(&row.title, Cell::Literal(s) if s.to_lowercase().contains(query));
    let username = matches!(&row.detail, Cell::Joined(_, parts)
        if matches!(parts.first(), Some(Cell::Literal(s)) if s.to_lowercase().contains(query)));
    name || username
}

impl Directory {
    pub fn refresh(&mut self, rows: &[Row]) {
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
        if rows.len() <= 5 {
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

    pub fn paint(
        &self,
        f: &mut Frame,
        i: &mut Input,
        (rows, mut page): (&[Row], Range<usize>),
        Area(x, top, w, h): Area,
        busy: bool,
        labels: Language,
    ) {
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
        for (n, slot) in page.take(count).enumerate() {
            let Some(row) = self.row(rows, slot) else {
                continue;
            };
            let top = y + n as f32 * height;
            if n > 0 {
                f.rect(Area(x + SP_3, top, w - SP_6, 1.), 0., WINDOW_DIVIDER, None);
            }
            super::paint(
                f,
                &row.visible(labels),
                Area(x, top + (height - 54.) * 0.5, w, 54.),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{window::Action, Renderer, Theme};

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
