//! Output rows use a bounded set of controls. A slot only identifies
//! a device while the corresponding snapshot and position are on screen.
use super::{Language, Sink, FIRST_OUTPUT, PAGE};
use finn_native::{
    tokens::*,
    window::{Action, Input},
    Area, Frame,
};

const ROW: f32 = 44.;
const HEIGHT: f32 = ROW * PAGE as f32;

#[derive(Default)]
pub(super) struct Picker {
    offset: usize,
    shift: f32,
    drawn: bool,
    #[cfg(feature = "sdk-preferences")]
    bounds: Option<Area>,
}

impl Picker {
    pub fn previous(&self) -> bool {
        self.offset > 0 || self.shift > 0.
    }

    pub fn next(&self, count: usize) -> bool {
        self.offset + PAGE < count
    }

    pub fn page(&mut self, forward: bool) {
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
        let current = self.offset as f32 * ROW + self.shift;
        // Explicit paging can show a short last page beyond the gesture limit.
        let limit = (count - PAGE) as f32 * ROW;
        let next = (current + distance).clamp(0., limit.max(current));
        if next != current {
            self.offset = (next / ROW).floor() as usize;
            self.shift = next % ROW;
            self.drawn = false;
        }
        true
    }

    pub fn output<'a>(&self, id: usize, devices: &'a [Sink]) -> Option<&'a Sink> {
        let slot = id.checked_sub(FIRST_OUTPUT)?;
        if !self.drawn || slot > PAGE {
            return None;
        }
        let top = slot as f32 * ROW - self.shift;
        if top + ROW - 1. <= 0. || top + 1. >= HEIGHT {
            return None;
        }
        devices.get(self.offset + slot).filter(|s| !s.selected)
    }

    fn prepare(&mut self, i: &mut Input) {
        let mut focus = None;
        if self.drawn && self.shift > 0. && i.pressed == Action::None {
            // Reveal the same device when Tab reaches a clipped edge.
            if i.focus == Action::Control(FIRST_OUTPUT + PAGE) {
                self.offset += 1;
                focus = Some(FIRST_OUTPUT + PAGE - 1);
            } else if i.focus == Action::Control(FIRST_OUTPUT) {
                focus = Some(FIRST_OUTPUT);
            }
        }
        if self.drawn && focus.is_none() {
            return;
        }
        let row = |id: usize| (FIRST_OUTPUT..=FIRST_OUTPUT + PAGE).contains(&id);
        #[cfg(feature = "sdk-preferences")]
        i.forget_buttons(row);
        #[cfg(not(feature = "sdk-preferences"))]
        for action in [&mut i.pressed, &mut i.hover, &mut i.focus] {
            if matches!(*action, Action::Control(id) if row(id)) {
                *action = Action::None;
            }
        }
        if let Some(id) = focus {
            self.shift = 0.;
            i.focus = Action::Control(id);
        }
    }

    pub fn paint(
        &mut self,
        f: &mut Frame,
        i: &mut Input,
        devices: &[Sink],
        (x, width): (f32, f32),
        busy: bool,
        labels: Language,
    ) {
        self.prepare(i);
        self.drawn = false;
        #[cfg(feature = "sdk-preferences")]
        {
            self.bounds = None;
        }
        let height =
            (devices.len().saturating_sub(self.offset) as f32 * ROW - self.shift).min(HEIGHT);
        if height <= 0. {
            return;
        }
        let card = Area(x, 100., width, height);
        f.card(card, false);
        let draw = |f: &mut Frame, i: &mut Input, x: f32, y: f32| {
            for (slot, sink) in devices
                .iter()
                .skip(self.offset)
                .take(PAGE + usize::from(self.shift > 0.))
                .enumerate()
            {
                let top = y + slot as f32 * ROW - self.shift;
                let area = Area(x, top, width, ROW);
                let control = (!busy && !sink.selected).then_some(FIRST_OUTPUT + slot);
                row(f, i, area, sink, control, labels);
                if self.offset + slot + 1 < devices.len() && top + ROW < y + height {
                    f.rect(Area(x, top + ROW - 1., width, 1.), 0., HAIR, None);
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
        {
            self.bounds = (!busy).then_some(Area(x, card.1, width, HEIGHT));
        }
    }
}

fn row(
    f: &mut Frame,
    i: &mut Input,
    Area(x, y, width, height): Area,
    sink: &Sink,
    id: Option<usize>,
    labels: Language,
) {
    #[cfg(feature = "sdk-preferences")]
    let accent = f.theme.focus_ring();
    #[cfg(not(feature = "sdk-preferences"))]
    let accent = f.theme.focus();
    if let Some(id) = id {
        let target = Area(x + 1., y + 1., width - 2., height - 2.);
        let action = Action::Control(id);
        i.register(target, action);
        let focus = (i.focus == action).then_some(accent);
        let hover = i.highlight(action);
        if focus.is_some() || hover.is_some() {
            f.rect(target, R_NAV, hover.unwrap_or(SURFACE_HOVER), focus);
        }
    }
    let middle = y + height * 0.5;
    let dot = if sink.selected { accent } else { MUTE };
    f.rect(Area(x + 14., middle - 4., 8., 8.), R_PILL, dot, None);
    let mut right = x + width - 14.;
    if sink.selected {
        let label = labels.text("Active");
        let w = f.measure(label, LABEL_SM).ceil();
        right -= w;
        f.label(label, right, middle, LABEL_SM, w, accent);
        right -= SP_3;
    }
    let left = x + 32.;
    f.label(&sink.label, left, middle, BODY, right - left, INK);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::{Reading, Sound, NEXT, PREVIOUS, REFRESH};
    use finn_native::{Renderer, Theme};

    fn chooser() -> Sound {
        Sound {
            choosing: true,
            devices: (11..=19)
                .map(|id| Sink {
                    id,
                    selected: id == 11,
                    label: format!("USB Headphones • Device {id}"),
                })
                .collect(),
            ..Default::default()
        }
    }

    fn paint(s: &mut Sound, i: &mut Input, r: &mut Renderer, busy: bool) {
        let mut f = r
            .frame(
                450,
                600,
                1.25,
                Theme {
                    dark: true,
                    ..Default::default()
                },
            )
            .unwrap();
        i.chrome(&mut f, 360.);
        s.paint(&mut f, i, (0., 360.), busy, false, Language::German);
    }

    #[test]
    fn current_output_and_busy_picker_do_not_offer_changes() {
        let mut s = chooser();
        let mut r = Renderer::new().unwrap();
        let mut i = Input::default();
        paint(&mut s, &mut i, &mut r, false);
        assert_eq!(i.hit(30., 122.), Action::None);
        assert_eq!(i.hit(135., 166.), Action::Control(FIRST_OUTPUT + 1));
        assert_eq!(i.hit(135., 188.), Action::None);
        assert_eq!(i.hit(135., 254.), Action::Control(FIRST_OUTPUT + 3));
        assert_eq!(i.hit(135., 277.), Action::None);
        assert!(!s.enabled(FIRST_OUTPUT));
        assert!(!s.enabled(usize::MAX));
        let mut busy = Input::default();
        paint(&mut s, &mut busy, &mut r, true);
        for y in [166., 254., 322., 370.] {
            assert_eq!(busy.hit(135., y), Action::None);
        }
        assert!(!s.enabled(FIRST_OUTPUT + 1));
    }

    #[test]
    fn page_and_snapshot_changes_discard_a_held_output_before_reuse() {
        let mut s = chooser();
        let mut r = Renderer::new().unwrap();
        let mut i = Input::default();
        let slot = FIRST_OUTPUT + 1;
        paint(&mut s, &mut i, &mut r, false);
        i.pressed = Action::Control(slot);
        i.hover = i.pressed;
        i.focus = i.pressed;
        s.activate(NEXT);
        assert!(!s.enabled(slot));
        paint(&mut s, &mut i, &mut r, false);
        assert_eq!(
            (i.pressed, i.focus, i.hover),
            (Action::None, Action::None, Action::None)
        );
        assert_eq!(s.picker.output(slot, &s.devices).unwrap().id, 16);
        i.pressed = Action::Control(slot);
        s.activate(PREVIOUS);
        paint(&mut s, &mut i, &mut r, false);
        assert_eq!(i.pressed, Action::None);
        assert_eq!(s.picker.output(slot, &s.devices).unwrap().id, 12);
        i.pressed = Action::Control(slot);
        s.start(|| Reading {
            sinks: chooser().devices.into_iter().rev().collect(),
            volume: Ok((50., false)),
            message: None,
        });
        assert!(!s.enabled(REFRESH) && !s.enabled(slot));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !s.poll(false) {
            assert!(std::time::Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(!s.enabled(slot));
        paint(&mut s, &mut i, &mut r, false);
        assert_eq!(i.pressed, Action::None);
        assert_eq!(s.picker.output(slot, &s.devices).unwrap().id, 18);
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn gestures_clip_edge_targets_and_tab_reveals_the_same_sink() {
        let mut s = chooser();
        let mut r = Renderer::new().unwrap();
        let mut i = Input::default();
        let point = (125., 222.);
        assert!(!s.scroll_by(point, 24.));
        paint(&mut s, &mut i, &mut r, false);
        assert!(!s.scroll_by((120., 98.), 24.));
        assert!(!s.scroll_by((120., 277.), 24.));
        assert!(!s.scroll_by(point, f32::NAN));
        assert!(s.scroll_by(point, 1.));
        assert!(!s.enabled(FIRST_OUTPUT + 1));
        paint(&mut s, &mut i, &mut r, false);
        let edge = FIRST_OUTPUT + PAGE;
        assert!(!s.enabled(edge));
        assert!(s.scroll_by(point, 23.));
        paint(&mut s, &mut i, &mut r, false);
        assert_eq!(i.hit(140., 270.), Action::Control(edge));
        assert_eq!(i.hit(140., 276.), Action::None);
        assert_eq!(s.picker.output(edge, &s.devices).unwrap().id, 15);
        i.focus = Action::Control(edge - 1);
        i.traverse(false);
        assert_eq!(i.focus, Action::Control(edge));
        paint(&mut s, &mut i, &mut r, false);
        assert_eq!(i.focus, Action::Control(edge - 1));
        assert_eq!(i.hit(140., 234.), i.focus);
        assert_eq!(s.picker.output(edge - 1, &s.devices).unwrap().id, 15);
        assert!(s.scroll_by(point, 1000.));
        paint(&mut s, &mut i, &mut r, false);
        assert_eq!(i.focus, Action::None);
        assert_eq!(s.picker.output(edge - 1, &s.devices).unwrap().id, 19);
        assert!(!s.enabled(NEXT));
        assert!(s.scroll_by(point, -1.));
        paint(&mut s, &mut i, &mut r, false);
        assert!(!s.enabled(FIRST_OUTPUT));
        assert_eq!(i.hit(120., 100.), Action::None);
        assert!(s.scroll_by(point, -1000.));
        paint(&mut s, &mut i, &mut r, false);
        assert!(!s.enabled(PREVIOUS));
        assert!(!s.enabled(FIRST_OUTPUT));
        assert_eq!(
            s.picker.output(FIRST_OUTPUT + 1, &s.devices).unwrap().id,
            12
        );
        s.devices.truncate(PAGE);
        assert!(!s.scroll_by(point, 24.));
    }
}
