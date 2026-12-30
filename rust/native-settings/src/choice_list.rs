//! Four visible rows and, during a gesture, one more clipped row.
//! Reuse slot IDs only after repainting their new contents.
use finn_native::{
    tokens::HAIR,
    window::{Action, Input, NamedKey},
    Area, Frame,
};

pub const PAGE: usize = 4;

/// Contiguous card rows have an inset hit area and a shared divider.
/// Spaced SDK buttons own their whole rectangle but never the gap.
#[derive(Default)]
pub struct ChoiceList<const FIRST: usize, const ROW: usize, const GAP: usize = 0> {
    offset: usize,
    shift: f32,
    drawn: bool,
    next_focus: Option<usize>,
    #[cfg(feature = "sdk-preferences")]
    bounds: Option<Area>,
}

impl<const FIRST: usize, const ROW: usize, const GAP: usize> ChoiceList<FIRST, ROW, GAP> {
    const STRIDE: f32 = (ROW + GAP) as f32;
    const HEIGHT: f32 = (ROW * PAGE + GAP * (PAGE - 1)) as f32;

    #[cfg(feature = "sdk-preferences")]
    pub fn offset(&self) -> usize {
        self.offset
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn drawn(&self) -> bool {
        self.drawn
    }

    // A trackpad gesture can arrive with the opening click. Use the
    // parent's pane for scrolling before the first frame. Row actions
    // still require a successful paint.
    #[cfg(feature = "sdk-preferences")]
    pub fn set_bounds(&mut self, x: f32, y: f32, width: f32) -> Area {
        let area = Area(x, y, width, Self::HEIGHT);
        self.bounds = Some(area);
        area
    }

    pub fn reset(&mut self) {
        self.offset = 0;
        self.next_focus = None;
        self.shift = 0.;
        self.drawn = false;
    }

    pub fn return_to(&mut self, index: usize) {
        self.reset();
        self.offset = index / PAGE * PAGE;
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn position(&self, count: usize) -> String {
        if self.offset.is_multiple_of(PAGE) && self.shift == 0. {
            return format!("{} / {}", self.offset / PAGE + 1, count.div_ceil(PAGE));
        }
        // A gesture can straddle two numbered pages. Report the actual
        // choice range, excluding fully clipped buttons and their gaps.
        let first = self.offset + usize::from(!self.visible(0)) + 1;
        let last = (self.offset + PAGE + usize::from(self.visible(PAGE))).min(count);
        format!("{first}–{last} / {count}")
    }

    pub fn previous(&self) -> bool {
        self.offset > 0 || self.shift > 0.
    }

    pub fn next(&self, count: usize) -> bool {
        self.offset + PAGE < count
    }

    pub fn page(&mut self, forward: bool) {
        self.next_focus = None;
        if forward {
            self.offset += PAGE - self.offset % PAGE;
        } else {
            let previous = self.offset.saturating_sub(usize::from(self.shift == 0.));
            self.offset = previous / PAGE * PAGE;
        }
        self.shift = 0.;
        self.drawn = false;
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn scroll_by(&mut self, at: (f32, f32), distance: f32, count: usize) -> bool {
        if count <= PAGE
            || !distance.is_finite()
            || !self.bounds.is_some_and(|a| a.contains(at.0, at.1))
        {
            return false;
        }
        let stride = Self::STRIDE;
        let current = self.offset as f32 * stride + self.shift;
        // Explicit paging can show a short last page beyond the gesture limit.
        let limit = (count - PAGE) as f32 * stride;
        let next = (current + distance).clamp(0., limit.max(current));
        if next != current {
            self.offset = (next / stride).floor() as usize;
            self.shift = next % stride;
            self.next_focus = None;
            self.drawn = false;
        }
        true
    }

    fn visible(&self, slot: usize) -> bool {
        if slot > PAGE {
            return false;
        }
        let inset = if GAP == 0 { 1. } else { 0. };
        let top = slot as f32 * Self::STRIDE - self.shift;
        top + ROW as f32 - inset > 0. && top + inset < Self::HEIGHT
    }

    /// Enter a visible list or keep moving past a page boundary. The
    /// current output and a selected refresh rate are disabled buttons.
    pub fn navigate(
        &mut self,
        key: NamedKey,
        input: &mut Input,
        count: usize,
        enabled: impl Fn(usize) -> bool,
    ) -> bool {
        if input.shortcut || input.shift || count == 0 {
            return false;
        }
        let current = match input.focus {
            Action::Control(id) => match self.focused_index(id) {
                Some(n) if n < count => Some(n),
                _ => return false,
            },
            Action::None if self.drawn => None,
            _ => return false,
        };
        let first = self.offset + usize::from(!self.visible(0));
        let end = (self.offset + PAGE + usize::from(self.visible(PAGE))).min(count);
        let next = match key {
            NamedKey::ArrowDown => (current.map_or(first, |n| n + 1)..count).find(|&n| enabled(n)),
            NamedKey::ArrowUp => (0..current.unwrap_or(end)).rev().find(|&n| enabled(n)),
            NamedKey::Home => (0..count).find(|&n| enabled(n)),
            NamedKey::End => (0..count).rev().find(|&n| enabled(n)),
            _ => return false,
        };
        if let Some(n) = next.or(current.filter(|&n| enabled(n))) {
            self.focus_row(n, input);
        }
        true
    }

    // Only a keyboard move can be extended before the next paint.
    // Activation still goes through index(), which rejects stale targets.
    fn focused_index(&self, id: usize) -> Option<usize> {
        self.index(id)
            .or_else(|| (self.next_focus == Some(id)).then(|| self.offset + (id - FIRST)))
    }

    pub fn focus_row(&mut self, index: usize, input: &mut Input) {
        if self.contains(index) {
            self.reveal(index);
        } else {
            self.return_to(index);
        }
        let id = FIRST + (index - self.offset);
        input.pressed = Action::None;
        input.focus = Action::Control(id);
        self.next_focus = (!self.drawn).then_some(id);
    }

    pub fn index(&self, id: usize) -> Option<usize> {
        let slot = id.checked_sub(FIRST)?;
        (self.drawn && self.visible(slot)).then(|| self.offset + slot)
    }

    pub fn contains(&self, index: usize) -> bool {
        index
            .checked_sub(self.offset)
            .is_some_and(|slot| self.visible(slot))
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn fully_visible(&self, index: usize) -> bool {
        self.drawn && self.whole_rows().contains(&index)
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn invalidate(&mut self) {
        self.next_focus = None;
        self.drawn = false;
    }

    #[cfg(feature = "sdk-preferences")]
    pub fn whole_rows(&self) -> std::ops::Range<usize> {
        self.offset + usize::from(self.shift > 0.)..self.offset + PAGE
    }

    // Both keyboard traversal and selection should leave the full label
    // visible. Return the new slot so focus can follow the same item.
    pub fn reveal(&mut self, index: usize) -> Option<usize> {
        if self.shift == 0. {
            return None;
        }
        match index.checked_sub(self.offset)? {
            0 => {}
            PAGE => self.offset += 1,
            _ => return None,
        }
        self.shift = 0.;
        self.drawn = false;
        Some(FIRST + index - self.offset)
    }

    fn prepare(&mut self, i: &mut Input) {
        let requested = self.next_focus.take();
        let focus = match i.focus {
            Action::Control(id) if i.pressed == Action::None && requested == Some(id) => requested,
            Action::Control(id) if i.pressed == Action::None => {
                self.index(id).and_then(|index| self.reveal(index))
            }
            _ => None,
        };
        if self.drawn {
            return;
        }
        let row = |id: usize| (FIRST..=FIRST + PAGE).contains(&id);
        #[cfg(feature = "sdk-preferences")]
        i.forget_buttons(row);
        #[cfg(not(feature = "sdk-preferences"))]
        for action in [&mut i.pressed, &mut i.hover, &mut i.focus] {
            if matches!(*action, Action::Control(id) if row(id)) {
                *action = Action::None;
            }
        }
        if let Some(id) = focus {
            i.focus = Action::Control(id);
        }
    }

    pub fn paint(
        &mut self,
        f: &mut Frame,
        i: &mut Input,
        (x, y, width): (f32, f32, f32),
        count: usize,
        busy: bool,
        row: impl Fn(&mut Frame, &mut Input, Area, usize, Option<usize>),
    ) {
        if busy {
            self.next_focus = None;
            self.drawn = false;
        }
        self.prepare(i);
        self.drawn = false;
        #[cfg(feature = "sdk-preferences")]
        {
            self.bounds = None;
        }
        let stride = Self::STRIDE;
        let height = (count.saturating_sub(self.offset) as f32 * stride - GAP as f32 - self.shift)
            .min(Self::HEIGHT);
        if height <= 0. {
            return;
        }
        let card = Area(x, y, width, height);
        if GAP == 0 {
            f.card(card, false);
        }
        let draw = |f: &mut Frame, i: &mut Input, x: f32, y: f32| {
            let slots = PAGE + usize::from(self.shift > 0.);
            for (slot, index) in (self.offset..count).take(slots).enumerate() {
                let top = y + slot as f32 * stride - self.shift;
                let area = Area(x, top, width, ROW as f32);
                let control = (!busy).then_some(FIRST + slot);
                row(f, i, area, index, control);
                if GAP == 0 && index + 1 < count && top + stride < y + height {
                    f.rect(Area(x, top + stride - 1., width, 1.), 0., HAIR, None);
                }
            }
        };
        #[cfg(feature = "sdk-preferences")]
        if self.shift > 0. {
            if !i.button_viewport(f, card, |f, i| draw(f, i, 0., 0.)) {
                return;
            }
        } else {
            draw(f, i, x, card.1);
        }
        #[cfg(not(feature = "sdk-preferences"))]
        draw(f, i, x, card.1);
        self.drawn = !busy;
        #[cfg(feature = "sdk-preferences")]
        if !busy {
            // Keep the same viewport when dragging back from a short
            // final page. The painted card grows as rows come into view.
            let area = self.set_bounds(x, y, width);
            if count > PAGE {
                i.drag_scroll_area(area);
            }
        }
    }
}
