//! Window the sidebar in complete rows. The first eight retain their
//! positions at the minimum window height, including both group gaps.
use super::{ABOUT, GENERAL};
use finn_native::{tokens::*, window::Action, Area, Frame};

const TOP: f32 = 114.;
const HEIGHT: f32 = 36.;
const STEP: f32 = 41.;

#[derive(Default)]
pub struct Sidebar {
    rows: Vec<usize>,
    first: usize,
    grouped: bool,
    bounds: Option<Area>,
    selected: Option<usize>,
}

impl Sidebar {
    pub fn hide(&mut self) {
        self.bounds = None;
    }

    fn positions(&self, first: usize) -> impl Iterator<Item = (usize, f32)> + '_ {
        let bottom = self.bounds.map_or(0., |a| a.1 + a.3 - SP_2);
        self.rows[first..]
            .iter()
            .copied()
            .scan(TOP, move |next, id| {
                if *next > TOP && self.grouped && matches!(id, GENERAL | ABOUT) {
                    *next += 15.;
                }
                let y = *next;
                *next += STEP;
                (y + HEIGHT <= bottom).then_some((id, y))
            })
    }

    fn limit(&self) -> usize {
        // Leave no unnecessary space below the last item on tall outputs.
        (0..self.rows.len())
            .find(|&first| first + self.positions(first).count() == self.rows.len())
            .unwrap_or(0)
    }

    pub fn layout(
        &mut self,
        rows: Vec<usize>,
        grouped: bool,
        w: f32,
        h: f32,
        selected: usize,
        focus: Action,
    ) {
        let changed = rows != self.rows || self.grouped != grouped;
        if changed {
            self.first = 0;
            self.rows = rows;
            self.grouped = grouped;
        }
        // Like FinnApplicationWindow, reveal selection when the page or
        // viewport changes. Doing this on every paint would undo scrolling.
        let reveal = changed
            || self.selected != Some(selected)
            || self.bounds.is_none_or(|area| area.3 != h - 54.);
        self.selected = Some(selected);
        self.bounds = Some(Area(0., 54., w, h - 54.));
        let limit = self.limit();
        self.first = self.first.min(limit);
        // Arrow keys can be exploring a different destination. Never
        // move actual keyboard focus just to show the selected page.
        let target = match focus {
            Action::Control(id) if self.rows.contains(&id) => id,
            _ if reveal && grouped => selected,
            _ => return,
        };
        if let Some(index) = self.rows.iter().position(|&n| n == target) {
            self.first = self.first.min(index);
            while self.first < index.min(limit) && !self.visible(target) {
                self.first += 1;
            }
        }
    }

    pub fn visible(&self, id: usize) -> bool {
        self.positions(self.first).any(|(row, _)| row == id)
    }

    pub fn targets(&self) -> impl Iterator<Item = (usize, Area)> + '_ {
        let w = self.bounds.map_or(0., |a| a.2);
        self.positions(self.first)
            .map(move |(id, y)| (id, Area(SP_3, y, w - SP_6, HEIGHT)))
    }

    pub fn indicator(&self, f: &mut Frame) {
        let Some(Area(_, y, w, h)) = self.bounds else {
            return;
        };
        let count = self.positions(self.first).count();
        if count > 0 && count < self.rows.len() {
            let step = (y + h - TOP - SP_2) / self.rows.len() as f32;
            let top = TOP + self.first as f32 * step;
            f.rect(
                Area(w - 6., top, 3., step * count as f32),
                R_PILL,
                TRACK.scale_alpha(0.44),
                None,
            );
        }
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn scroll(&mut self, at: (f32, f32), down: bool, focus: &mut Action) -> bool {
        if !self.bounds.is_some_and(|area| area.contains(at.0, at.1)) {
            return false;
        }
        // Consume even at the ends. A wheel over the sidebar must never
        // turn a page in an unrelated detail pane.
        self.first = if down {
            (self.first + 1).min(self.limit())
        } else {
            self.first.saturating_sub(1)
        };
        if matches!(*focus, Action::Control(id) if id < super::SEARCH && !self.visible(id)) {
            *focus = Action::None;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_reveals_whole_rows_and_reflows_on_resize_and_filter() {
        let mut view = Sidebar::default();
        let ids = || (0..14).collect();
        for height in [480., 500.] {
            view.layout(ids(), true, 250., height, ABOUT, Action::Control(0));
            let tops = view.targets().map(|(_, a)| a.1).collect::<Vec<_>>();
            assert_eq!(tops, [114., 155., 196., 252., 293., 334., 375., 431.]);
            for id in (0..14).chain((0..14).rev()) {
                view.layout(ids(), true, 250., height, ABOUT, Action::Control(id));
                assert!(view.visible(id));
                assert!(view
                    .targets()
                    .all(|(_, a)| a.1 >= TOP && a.1 + a.3 <= height - SP_2));
            }
        }
        view.layout(ids(), true, 360., 480., ABOUT, Action::Control(13));
        assert!(!view.visible(0));
        view.layout(ids(), true, 360., 800., ABOUT, Action::None);
        assert_eq!(view.targets().count(), 14);
        view.layout(ids(), true, 360., 480., ABOUT, Action::Control(13));
        view.layout(vec![GENERAL, ABOUT], false, 360., 480., ABOUT, Action::None);
        assert_eq!(
            view.targets().map(|(_, a)| a.1).collect::<Vec<_>>(),
            [114., 155.]
        );
        view.layout(vec![], false, 360., 480., ABOUT, Action::None);
        assert!(view.targets().next().is_none());
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn selection_tracks_routes_and_reflow_but_does_not_fight_the_wheel_or_keys() {
        use crate::{COMPAT, POWER, SEARCH, WIFI};
        let mut view = Sidebar::default();
        let pages = || (0..=COMPAT).collect();
        let mut focus = Action::Control(SEARCH);
        view.layout(pages(), true, 250., 500., POWER, focus);
        assert!(view.visible(POWER));
        for _ in 0..10 {
            view.scroll((130., 220.), false, &mut focus);
            view.layout(pages(), true, 250., 500., POWER, focus);
        }
        assert!(view.visible(WIFI));
        assert!(!view.visible(POWER));
        assert_eq!(focus, Action::Control(SEARCH));
        view.layout(pages(), true, 250., 500., COMPAT, focus);
        assert!(view.visible(COMPAT));
        view.layout(pages(), true, 250., 500., POWER, Action::Control(WIFI));
        assert!(view.visible(WIFI));
        view.layout(vec![POWER], false, 250., 500., POWER, focus);
        assert_eq!(view.targets().count(), 1);
        view.layout(pages(), true, 250., 500., POWER, focus);
        assert!(view.visible(POWER));
        view.layout(pages(), true, 250., 760., POWER, focus);
        assert!(view.visible(WIFI) && view.visible(POWER));
        view.layout(
            pages(),
            true,
            250.,
            480.,
            POWER,
            Action::Control(crate::details::REFRESH),
        );
        assert!(view.visible(POWER));
        view.hide();
        view.layout(pages(), true, 360., 480., WIFI, focus);
        assert!(view.visible(WIFI));
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn wheel_is_local_and_drops_only_focus_that_scrolled_offscreen() {
        let mut view = Sidebar::default();
        let mut focus = Action::Control(1);
        view.layout((0..14).collect(), true, 250., 480., ABOUT, focus);
        for at in [(-1., 150.), (20., 42.), (250., 140.), (90., 480.)] {
            assert!(!view.scroll(at, true, &mut focus));
            assert!(view.visible(0));
        }
        let at = (230., 140.);
        assert!(view.scroll(at, true, &mut focus));
        assert_eq!(focus, Action::Control(1));
        assert!(view.scroll(at, true, &mut focus));
        assert_eq!(focus, Action::None);
        for id in [super::super::SEARCH, 105] {
            focus = Action::Control(id);
            for down in [true, false] {
                for _ in 0..20 {
                    assert!(view.scroll(at, down, &mut focus));
                }
                assert_eq!(focus, Action::Control(id));
                assert!(view.visible(if down { 13 } else { 0 }));
            }
        }
        view.hide();
        assert!(!view.scroll(at, false, &mut focus));
        assert!(view.targets().next().is_none());
    }
}
