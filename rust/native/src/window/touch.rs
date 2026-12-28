//! Direct touch uses the current frame's controls, independently of the mouse.
use super::{content_point, Action, Input, TouchPhase, WindowEvent};
use winit::event::{DeviceId, Touch};

type Point = (f32, f32);

// Allow a little motion while tapping, measured in logical surface units.
const TAP_SLOP: f32 = 8.;

#[derive(Debug, Default)]
pub(super) struct Contacts {
    down: Vec<(DeviceId, u64)>,
    active: Option<Gesture>,
}

#[derive(Debug, Clone, Copy)]
struct Gesture {
    origin: Point,
    target: Action,
    field: bool,
    mode: Mode,
}

#[derive(Debug, Clone, Copy)]
enum Mode {
    Tap,
    Slide,
    Scroll(f32),
}

#[derive(Debug, PartialEq)]
pub(super) enum Change {
    Ignore,
    Redraw,
    Activate(Action),
    Place(usize, usize),
    Scroll(Point, f32),
}

impl Contacts {
    // No promotion of a second finger to primary, even when the first
    // lifts or a third arrives. IDs are reusable after the last release.
    fn single(&mut self, t: &Touch) -> bool {
        let finger = (t.device_id, t.id);
        if t.phase == TouchPhase::Started {
            if self.down.contains(&finger) {
                return false;
            }
            self.down.push(finger);
            return self.down.len() == 1;
        }
        let single = self.down.as_slice() == [finger];
        if matches!(t.phase, TouchPhase::Cancelled | TouchPhase::Ended) {
            self.down.retain(|id| *id != finger);
        }
        single && t.phase != TouchPhase::Cancelled
    }

    pub(super) fn interrupted(&self, event: &WindowEvent) -> bool {
        self.active.is_some()
            && (matches!(
                event,
                WindowEvent::Focused(false)
                    | WindowEvent::Resized(_)
                    | WindowEvent::ScaleFactorChanged { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::CursorLeft { .. }
                    | WindowEvent::CursorMoved { .. }
                    | WindowEvent::Ime(
                        winit::event::Ime::Preedit(..) | winit::event::Ime::Commit(_)
                    )
            ) || matches!(event, WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed()))
    }
}

impl Input {
    pub(super) fn press_visible(&self) -> bool {
        self.pressed.is_interactive()
            && (self.pressed == self.hover
                || self.touch.active.is_some_and(|g| g.target == self.pressed))
    }

    pub(super) fn prune_touch(&mut self) {
        let Some(g) = self.touch.active else { return };
        if g.target.is_interactive()
            && !matches!(g.mode, Mode::Scroll(_))
            && (self.hit(g.origin.0, g.origin.1) != g.target
                || self.fields.contains(g.target) != g.field
                || self.pressed != g.target)
        {
            self.cancel_touch();
        }
    }

    pub(super) fn cancel_touch(&mut self) -> Change {
        if self.touch.active.take().is_none() {
            return Change::Ignore;
        }
        self.pressed = Action::None;
        self.sliding = None;
        Change::Redraw
    }

    pub(super) fn touch_event(&mut self, t: &Touch, scale: f64, fit: f32, enabled: bool) -> Change {
        if !self.touch.single(t)
            || !enabled
            || self.inactive
            || !scale.is_finite()
            || scale <= 0.
            || !fit.is_finite()
            || fit <= 0.
        {
            return self.cancel_touch();
        }
        let p = t.location.to_logical::<f32>(scale);
        let at = content_point((p.x, p.y), fit);
        if !at.0.is_finite() || !at.1.is_finite() {
            return self.cancel_touch();
        }
        if t.phase == TouchPhase::Started {
            // A held mouse press owns its drag and release.
            if self.pressed != Action::None
                || self.sliding.is_some()
                || self.fields.dragging.is_some()
            {
                return Change::Ignore;
            }
            self.fields.cancel();
            let target = self.hit(at.0, at.1);
            if target == Action::Drag {
                return Change::Ignore;
            }
            self.touch.active = Some(Gesture {
                origin: at,
                target,
                field: self.fields.contains(target),
                mode: Mode::Tap,
            });
            self.pressed = target;
            self.slide(at.0);
            return if target.is_interactive() {
                Change::Redraw
            } else {
                Change::Ignore
            };
        }

        let Some(mut g) = self.touch.active else {
            return Change::Ignore;
        };
        let end = t.phase == TouchPhase::Ended;
        if matches!(g.mode, Mode::Tap) {
            // Button IDs may be reused after a list or device refresh.
            // Respect a client discarding a press, even if it paints the
            // same ID again before the finger comes up.
            if self.pressed != g.target {
                return self.cancel_touch();
            }
            let dx = (at.0 - g.origin.0).abs();
            let dy = (at.1 - g.origin.1).abs();
            if dx.max(dy) * fit > TAP_SLOP {
                if dy > dx && g.origin.1 >= 54. {
                    self.pressed = Action::None;
                    self.sliding = None;
                    g.mode = Mode::Scroll(g.origin.1);
                } else if dx > dy && self.sliding.is_some() {
                    g.mode = Mode::Slide;
                } else {
                    return self.cancel_touch();
                }
            } else if g.target.is_interactive() && self.hit(at.0, at.1) != g.target {
                // A small step across the edge can be the start of a
                // longer pan. Disarm the tap without losing its origin.
                self.pressed = Action::None;
                self.sliding = None;
                g.target = Action::None;
                self.touch.active = (!end).then_some(g);
                return Change::Redraw;
            }
        }

        if let Mode::Scroll(previous) = g.mode {
            // Keep the gesture in its original pane. A reversal never
            // rearms a button under the finger.
            g.mode = Mode::Scroll(at.1);
            self.touch.active = (!end).then_some(g);
            let distance = previous - at.1;
            return if distance.is_finite() && distance != 0. {
                Change::Scroll(g.origin, distance)
            } else {
                Change::Ignore
            };
        }

        if self.pressed != g.target || (matches!(g.mode, Mode::Slide) && self.sliding.is_none()) {
            return self.cancel_touch();
        }
        let moved = self.slide(at.0);
        if !end {
            self.touch.active = Some(g);
            return if moved {
                Change::Redraw
            } else {
                Change::Ignore
            };
        }
        self.touch.active = None;
        self.pressed = Action::None;
        if let Action::Control(id) = g.target {
            if g.field {
                return self
                    .fields
                    .tap(id, at.0)
                    .map_or(Change::Redraw, |pos| Change::Place(id, pos));
            }
        }
        if g.target.is_interactive() {
            // Keep the slider fraction available until the callback returns.
            Change::Activate(g.target)
        } else {
            Change::Ignore
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{TextLine, LABEL, SURFACE_PRESSED};
    use super::*;
    use crate::{Area, Renderer, Theme};
    use std::time::Instant;
    use TouchPhase::*;

    const BUTTON: Action = Action::Control(7);

    fn finger(id: u64, phase: TouchPhase, x: f64, y: f64) -> Touch {
        Touch {
            device_id: DeviceId::dummy(),
            phase,
            location: (x, y).into(),
            force: None,
            id,
        }
    }

    fn input() -> Input {
        let mut input = Input::default();
        input.register(Area(30., 100., 160., 36.), BUTTON);
        input
    }

    fn send(i: &mut Input, phase: TouchPhase, x: f64, y: f64) -> Change {
        i.touch_event(&finger(1, phase, x, y), 1., 1., true)
    }

    #[test]
    fn taps_use_fitted_targets_without_borrowing_pointer_hover() {
        for (scale, fit) in [(1., 1.), (1.25, 1.), (2., 0.75)] {
            let mut i = input();
            i.hover = Action::Close;
            let f = scale * f64::from(fit);
            let p = |phase| finger(1, phase, 75. * f, 115. * f);
            assert_eq!(i.touch_event(&p(Started), scale, fit, true), Change::Redraw);
            assert_eq!(i.pressed, BUTTON);
            assert_eq!(i.highlight(BUTTON), Some(SURFACE_PRESSED));
            let now = Instant::now();
            let theme = Theme {
                reduced: true,
                ..Theme::default()
            };
            i.sync_transitions(now, theme);
            assert_eq!(i.highlight(BUTTON), Some(SURFACE_PRESSED));
            assert_eq!(
                i.touch_event(&p(Ended), scale, fit, true),
                Change::Activate(BUTTON)
            );
            assert_eq!(i.touch_event(&p(Ended), scale, fit, true), Change::Ignore);
            i.sync_transitions(now, theme);
            assert_eq!((i.hover, i.pressed), (Action::Close, Action::None));
            assert!(i.highlight(BUTTON).is_none());
        }
    }

    #[test]
    fn second_contact_cancels_until_all_fingers_lift() {
        for lift in [[1, 2], [2, 1]] {
            let mut i = input();
            let mut event = |id, phase| i.touch_event(&finger(id, phase, 72., 115.), 1., 1., true);
            assert_eq!(event(1, Started), Change::Redraw);
            assert_eq!(event(2, Started), Change::Redraw);
            assert_eq!(event(lift[0], Ended), Change::Ignore);
            assert_eq!(event(3, Started), Change::Ignore);
            assert_eq!(event(3, Ended), Change::Ignore);
            assert_eq!(event(lift[1], Ended), Change::Ignore);
            assert_eq!(event(1, Started), Change::Redraw);
            assert_eq!(event(1, Cancelled), Change::Redraw);
            assert_eq!(event(1, Ended), Change::Ignore);
            assert_eq!(event(1, Started), Change::Redraw);
            assert_eq!(event(1, Ended), Change::Activate(BUTTON));
        }
    }

    #[test]
    fn leaving_or_replacing_a_target_prevents_activation_even_on_return() {
        let mut i = input();
        for (x, y) in [
            (29., 115.),
            (45., 115.),
            (f64::NAN, 115.),
            (32., f64::INFINITY),
        ] {
            send(&mut i, Started, 32., 115.);
            assert_eq!(send(&mut i, Moved, x, y), Change::Redraw);
            assert_eq!(send(&mut i, Ended, 32., 115.), Change::Ignore);
        }
        send(&mut i, Started, 72., 115.);
        i.forget_buttons(|id| id == 7);
        assert_eq!(send(&mut i, Ended, 72., 115.), Change::Redraw);
        send(&mut i, Started, 72., 115.);
        i.targets.clear();
        i.prune_missing_targets();
        i.register(Area(30., 100., 160., 36.), BUTTON);
        assert_eq!(send(&mut i, Ended, 72., 115.), Change::Ignore);
        i.pressed = Action::Close;
        assert_eq!(send(&mut i, Started, 72., 115.), Change::Ignore);
        assert_eq!(send(&mut i, Ended, 72., 115.), Change::Ignore);
        assert_eq!(i.pressed, Action::Close);
    }

    #[test]
    fn scrolling_tracks_the_original_pane_and_cannot_rearm_a_tap() {
        let mut i = input();
        let at = (72., 115.);
        send(&mut i, Started, 72., 115.);
        assert_eq!(send(&mut i, Moved, 74., 111.), Change::Ignore);
        assert_eq!(send(&mut i, Moved, 73., 99.), Change::Scroll(at, 16.));
        assert_eq!(i.pressed, Action::None);
        assert_eq!(send(&mut i, Moved, 240., 81.), Change::Scroll(at, 18.));
        assert_eq!(send(&mut i, Ended, 72., 115.), Change::Scroll(at, -34.));
        assert_eq!(send(&mut i, Started, 25., 90.), Change::Ignore);
        assert_eq!(
            send(&mut i, Ended, 25., 115.),
            Change::Scroll((25., 90.), -25.)
        );
        i.register(Area(30., 4., 36., 36.), Action::Close);
        send(&mut i, Started, 45., 20.);
        assert_eq!(send(&mut i, Ended, 45., 70.), Change::Redraw);
    }

    #[test]
    fn a_small_first_step_across_the_edge_can_continue_scrolling() {
        let mut i = input();
        send(&mut i, Started, 70., 102.);
        assert_eq!(send(&mut i, Moved, 70., 99.), Change::Redraw);
        assert_eq!(i.pressed, Action::None);
        assert_eq!(
            send(&mut i, Moved, 70., 78.),
            Change::Scroll((70., 102.), 24.)
        );
        assert_eq!(send(&mut i, Ended, 70., 78.), Change::Ignore);
    }

    #[test]
    fn slider_drag_keeps_preview_through_release_and_vertical_motion_discards_it() {
        let slider = || {
            let mut i = input();
            i.sliders.push((7, Area(30., 100., 160., 36.)));
            send(&mut i, Started, 110., 115.);
            assert_eq!(i.slider_fraction(7), Some(0.5));
            i
        };
        let mut i = slider();
        assert_eq!(send(&mut i, Moved, 213., 114.), Change::Redraw);
        assert_eq!(i.slider_fraction(7), Some(1.));
        assert_eq!(send(&mut i, Ended, 20., 116.), Change::Activate(BUTTON));
        assert_eq!(i.slider_fraction(7), Some(0.));
        let mut i = slider();
        assert_eq!(
            send(&mut i, Moved, 109., 128.),
            Change::Scroll((110., 115.), -13.)
        );
        assert_eq!(i.slider_fraction(7), None);
        assert_eq!(send(&mut i, Ended, 109., 128.), Change::Ignore);
        let mut i = slider();
        send(&mut i, Moved, 165., 115.);
        i.forget_buttons(|id| id == 7);
        assert_eq!(send(&mut i, Ended, 165., 115.), Change::Redraw);
        assert!(i.slider_fraction(7).is_none());
    }

    #[test]
    fn field_tap_places_the_caret_on_release_without_activating_or_starting_a_drag() {
        let mut i = Input::default();
        let mut renderer = Renderer::new().unwrap();
        let frame = renderer.frame(360, 480, 1., Theme::default()).unwrap();
        let text = "e\u{301}🙂";
        let line = TextLine::new(&frame, 40., LABEL, text, 0..text.len());
        i.register_text(Area(30., 100., 160., 36.), 7, line);
        send(&mut i, Started, 38., 115.);
        assert!(i.fields.dragging.is_none());
        assert_eq!(send(&mut i, Ended, 38., 115.), Change::Place(7, 0));
        send(&mut i, Started, 130., 115.);
        assert_eq!(
            send(&mut i, Ended, 130., 115.),
            Change::Place(7, text.len())
        );
        assert!(i.fields.dragging.is_none());
    }
}
