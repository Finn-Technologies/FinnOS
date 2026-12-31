//! Output actions are valid only for a visible, noncurrent device.
use super::{Language, Sink, FIRST_OUTPUT};
use crate::choice_list::ChoiceList;
use finn_native::{
    tokens::*,
    window::{Action, Input},
    Area, Frame,
};

pub(super) type Picker = ChoiceList<FIRST_OUTPUT, 44>;
pub(super) const TOP: f32 = 100.;

impl Picker {
    pub(super) fn output<'a>(&self, id: usize, devices: &'a [Sink]) -> Option<&'a Sink> {
        devices.get(self.index(id)?).filter(|s| !s.selected)
    }

    pub(super) fn paint_outputs(
        &mut self,
        f: &mut Frame,
        i: &mut Input,
        devices: &[Sink],
        (x, width): (f32, f32),
        busy: bool,
        labels: Language,
    ) {
        self.paint(
            f,
            i,
            (x, TOP, width),
            devices.len(),
            busy,
            |f, i, area, n, id| {
                let sink = &devices[n];
                row(f, i, area, sink, id.filter(|_| !sink.selected), labels);
            },
        );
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
    #[cfg(feature = "sdk-preferences")]
    use crate::choice_list::PAGE;
    use crate::sound::{Reading, Request, Sound, NEXT, PREVIOUS, REFRESH};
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
    fn list_navigation_skips_active_outputs_and_clamps_at_both_ends() {
        use finn_native::window::NamedKey::{ArrowDown, ArrowUp, End, Home};
        let mut s = chooser();
        let mut i = Input::default();
        let mut r = Renderer::new().unwrap();
        paint(&mut s, &mut i, &mut r, false);
        for (key, target) in [
            (ArrowDown, 1),
            (ArrowUp, 1),
            (ArrowDown, 2),
            (ArrowDown, 3),
            (ArrowDown, 4),
            (ArrowUp, 3),
            (End, 8),
            (ArrowDown, 8),
            (Home, 1),
        ] {
            i.pressed = Action::Control(FIRST_OUTPUT + 1);
            assert!(s.key(key, &mut i));
            assert_eq!(i.pressed, Action::None);
            paint(&mut s, &mut i, &mut r, false);
            let Action::Control(id) = i.focus else {
                panic!()
            };
            assert_eq!(s.picker.output(id, &s.devices).unwrap().id, 11 + target);
            assert!(s.choosing && s.pending.is_none());
        }
        s.devices[0].selected = false;
        s.devices[4].selected = true;
        i.focus = Action::Control(FIRST_OUTPUT + 3);
        assert!(s.key(ArrowDown, &mut i));
        assert_eq!(i.focus, Action::Control(FIRST_OUTPUT + 1));
        assert!(!s.enabled(FIRST_OUTPUT + 1));
        assert!(s.key(ArrowDown, &mut i));
        paint(&mut s, &mut i, &mut r, false);
        assert_eq!(i.focus, Action::Control(FIRST_OUTPUT + 2));
        assert_eq!(
            s.picker.output(FIRST_OUTPUT + 2, &s.devices).unwrap().id,
            17
        );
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
        s.start(Request::Refresh, || Reading {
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
    fn opening_gesture_uses_the_last_pane_without_enabling_unpainted_outputs() {
        let mut s = chooser();
        s.choosing = false;
        let mut r = Renderer::new().unwrap();
        let mut i = Input::default();
        paint(&mut s, &mut i, &mut r, false);
        s.activate(crate::sound::SELECT);
        assert!(s.scroll_by((100., 170.), 96., &i));
        assert!(!s.enabled(FIRST_OUTPUT));
        paint(&mut s, &mut i, &mut r, false);
        assert_eq!(s.picker.output(FIRST_OUTPUT, &s.devices).unwrap().id, 13);
        assert_eq!(
            s.picker.output(FIRST_OUTPUT + PAGE, &s.devices).unwrap().id,
            17
        );
    }

    #[cfg(feature = "sdk-preferences")]
    #[test]
    fn gestures_clip_edge_targets_and_tab_reveals_the_same_sink() {
        let mut s = chooser();
        let mut r = Renderer::new().unwrap();
        let mut i = Input::default();
        let point = (125., 222.);
        assert!(!s.scroll_by(point, 24., &i));
        paint(&mut s, &mut i, &mut r, false);
        assert!(!s.scroll_by((120., 98.), 24., &i));
        assert!(!s.scroll_by((120., 277.), 24., &i));
        assert!(!s.scroll_by(point, f32::NAN, &i));
        assert!(s.scroll_by(point, 1., &i));
        assert!(!s.enabled(FIRST_OUTPUT + 1));
        paint(&mut s, &mut i, &mut r, false);
        let edge = FIRST_OUTPUT + PAGE;
        assert!(!s.enabled(edge));
        assert!(s.scroll_by(point, 23., &i));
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
        assert!(s.scroll_by(point, 1000., &i));
        paint(&mut s, &mut i, &mut r, false);
        assert_eq!(i.focus, Action::None);
        assert_eq!(s.picker.output(edge - 1, &s.devices).unwrap().id, 19);
        assert!(!s.enabled(NEXT));
        assert!(s.scroll_by(point, -1., &i));
        paint(&mut s, &mut i, &mut r, false);
        assert!(!s.enabled(FIRST_OUTPUT));
        assert_eq!(i.hit(120., 100.), Action::None);
        assert!(s.scroll_by(point, -1000., &i));
        paint(&mut s, &mut i, &mut r, false);
        assert!(!s.enabled(PREVIOUS));
        assert!(!s.enabled(FIRST_OUTPUT));
        assert_eq!(
            s.picker.output(FIRST_OUTPUT + 1, &s.devices).unwrap().id,
            12
        );
        s.devices.truncate(PAGE);
        assert!(!s.scroll_by(point, 24., &i));
    }
}
