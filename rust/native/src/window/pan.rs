//! A mouse press in a scrollable list may still turn into a row click.
use super::{Action, Area, ElementState, Input, MouseButton, PageScroll, WindowEvent};

type Point = (f32, f32);

// The Qt Settings sidebar uses the platform drag threshold (10 logical
// pixels on the Linux reference). Fit scales content, not pointer slop.
const THRESHOLD: f32 = 10.;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Region {
    area: Area,
    pages: Option<(usize, usize)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Motion {
    Pixels(Point, f32),
    Page(usize),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Pan {
    region: Region,
    origin: Point,
    target: Action,
    last: Option<f32>,
}

impl Input {
    /// Opt a list into primary-button scrolling for this frame. Register
    /// the viewport in window coordinates outside button_viewport. The
    /// client must accept scroll_pixels at the original press position.
    pub fn drag_scroll_area(&mut self, region: Area) {
        self.pan_areas.push(Region {
            area: region,
            pages: None,
        });
    }

    /// Let a vertical drag trigger the registered previous or next
    /// button once. Use this for discrete pages loaded on demand.
    /// As with drag_scroll_area, register the viewport on each paint.
    pub fn drag_page_area(&mut self, area: Area, previous: usize, next: usize) {
        self.pan_areas.push(Region {
            area,
            pages: Some((previous, next)),
        });
    }

    pub(super) fn begin_pan(&mut self, at: Point) {
        if self.inactive
            || self.sliding.is_some()
            || self.fields.dragging.is_some()
            || !matches!(self.pressed, Action::Control(_) | Action::None)
            || self.fields.contains(self.pressed)
        {
            return;
        }
        let Some(&region) = self
            .pan_areas
            .iter()
            .rev()
            .find(|r| r.area.contains(at.0, at.1))
        else {
            return;
        };
        self.pan = Some(Pan {
            region,
            origin: at,
            target: self.pressed,
            last: None,
        });
    }

    pub(super) fn panning(&self) -> bool {
        self.pan.is_some_and(|pan| pan.last.is_some())
    }

    pub(super) fn cancel_pan(&mut self) {
        if self.pan.take().is_some() {
            self.pressed = Action::None;
        }
    }

    pub(super) fn prune_pan(&mut self) {
        let Some(pan) = self.pan else { return };
        // A pending click may have lost its target on refresh. Once
        // scrolling, allow the pressed row to move out of the viewport.
        if !self.pan_areas.contains(&pan.region)
            || (pan.last.is_none()
                && (self.pressed != pan.target
                    || self.hit(pan.origin.0, pan.origin.1) != pan.target))
        {
            self.cancel_pan();
        }
    }

    pub(super) fn pan_motion(&mut self, at: Point, fit: f32) -> Option<Motion> {
        let pan = self.pan.as_mut()?;
        if !at.0.is_finite() || !at.1.is_finite() || !fit.is_finite() || fit <= 0. {
            self.cancel_pan();
            return None;
        }
        if pan.last.is_none() {
            let dx = (at.0 - pan.origin.0).abs();
            let dy = (at.1 - pan.origin.1).abs();
            if dx.max(dy) * fit <= THRESHOLD {
                return None;
            }
            // Returning over the same row after a drag cannot select it,
            // even after moving sideways or hitting a scroll limit.
            self.pressed = Action::None;
            if dy <= dx {
                self.pan = None;
                return None;
            }
        }
        let distance = pan.last.replace(at.1).unwrap_or(pan.origin.1) - at.1;
        if let Some((previous, next)) = pan.region.pages {
            // Count displacement from the press, so a reversal below the
            // page threshold can still cancel the gesture.
            let delta = (pan.origin.1 - at.1) * fit;
            if delta.abs() < PageScroll::PIXELS as f32 {
                return None;
            }
            // A new page may already occupy this rectangle before release.
            // End the drag even if the requested direction is unavailable.
            self.pan = None;
            let id = if delta > 0. { next } else { previous };
            return self
                .targets
                .iter()
                .any(|(_, action)| *action == Action::Control(id))
                .then_some(Motion::Page(id));
        }
        (distance != 0.).then_some(Motion::Pixels(pan.origin, distance))
    }

    pub(super) fn interrupts_pan(&self, event: &WindowEvent) -> bool {
        self.pan.is_some()
            && match event {
                WindowEvent::CursorLeft { .. }
                | WindowEvent::Focused(false)
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
                | WindowEvent::Touch(_)
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::Ime(winit::event::Ime::Preedit(..) | winit::event::Ime::Commit(_)) => {
                    true
                }
                WindowEvent::MouseInput { button, state, .. } => {
                    *button != MouseButton::Left || *state == ElementState::Pressed
                }
                WindowEvent::KeyboardInput { event, .. } => event.state.is_pressed(),
                WindowEvent::ModifiersChanged(m) => !m.state().is_empty(),
                _ => false,
            }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ROW: Action = Action::Control(7);
    const PANE: Area = Area(10., 110., 200., 240.);
    const AT: Point = (32., 150.);

    fn list() -> Input {
        let mut i = Input::default();
        i.register(Area(10., 132., 200., 36.), ROW);
        i.pressed = ROW;
        i.drag_scroll_area(PANE);
        i.begin_pan(AT);
        i
    }

    #[test]
    fn drag_uses_screen_threshold_and_preserves_the_origin_across_panes() {
        let mut i = list();
        assert_eq!(i.pan_motion((32., 130.), 0.5), None);
        assert_eq!(i.pressed, ROW);
        assert_eq!(
            i.pan_motion((33., 126.), 0.5),
            Some(Motion::Pixels(AT, 24.))
        );
        assert!(i.panning());
        assert_eq!(i.pressed, Action::None);
        i.targets.clear();
        i.prune_pan();
        assert_eq!(
            i.pan_motion((450., 139.), 0.5),
            Some(Motion::Pixels(AT, -13.))
        );
        assert_eq!(i.pan_motion(AT, 0.5), Some(Motion::Pixels(AT, -11.)));
        assert_eq!(i.pressed, Action::None);
        i.pan_areas.clear();
        i.prune_pan();
        assert_eq!(i.pan_motion((32., 188.), 0.5), None);
        assert!(i.pan.is_none());
    }

    #[test]
    fn moving_sideways_or_losing_the_pressed_row_disarms_release() {
        let mut i = list();
        assert_eq!(i.pan_motion((44., 145.), 1.), None);
        assert_eq!(i.pan_motion(AT, 1.), None);
        assert!(i.pan.is_none());
        assert_eq!(i.pressed, Action::None);
        let mut i = list();
        i.register(Area(10., 132., 200., 36.), Action::Control(8));
        i.prune_pan();
        assert_eq!(i.pressed, Action::None);
        assert!(i.pan.is_none());
    }

    #[test]
    fn outside_presses_fields_and_sliders_keep_their_own_gestures() {
        let mut i = list();
        i.pan = None;
        i.begin_pan((32., 98.));
        assert!(i.pan.is_none());
        i.fields.dragging = Some((7, 0));
        i.begin_pan(AT);
        assert!(i.pan.is_none());
        i.fields.cancel();
        i.sliding = Some((7, 0.32));
        i.begin_pan(AT);
        assert!(i.pan.is_none());
        assert_eq!(i.pressed, ROW);
        i.sliding = None;
        i.pressed = Action::None;
        i.begin_pan((32., 170.));
        assert_eq!(
            i.pan_motion((32., 155.), 1.),
            Some(Motion::Pixels((32., 170.), 15.))
        );
    }

    fn gallery() -> Input {
        let mut i = list();
        i.register(Area(10., 360., 64., 28.), Action::Control(8));
        i.register(Area(120., 360., 64., 28.), Action::Control(9));
        i.drag_page_area(PANE, 8, 9);
        i.begin_pan(AT);
        i
    }

    #[test]
    fn a_page_uses_net_distance_and_only_turns_once() {
        let mut i = gallery();
        assert_eq!(i.pan_motion((32., 141.), 1.), None);
        assert_eq!(i.pressed, ROW);
        for y in [100., 130., 71., 150.] {
            assert_eq!(i.pan_motion((32., y), 1.), None);
            assert_eq!(i.pressed, Action::None);
        }
        assert_eq!(i.pan_motion((32., 230.), 1.), Some(Motion::Page(8)));
        assert_eq!(i.pan_motion((32., 40.), 1.), None);
        assert_eq!(i.pressed, Action::None);
        let mut i = gallery();
        assert_eq!(i.pan_motion((32., 50.), 0.5), None);
        assert_eq!(i.pan_motion((32., -10.), 0.5), Some(Motion::Page(9)));
        assert_eq!(i.pan_motion(AT, 0.5), None);
    }

    #[test]
    fn paging_requires_a_live_button_and_the_same_region() {
        let mut i = gallery();
        i.targets
            .retain(|(_, action)| *action != Action::Control(9));
        assert_eq!(i.pan_motion((32., 40.), 1.), None);
        assert_eq!(i.pan_motion((32., 290.), 1.), None);
        assert_eq!(i.pressed, Action::None);
        let mut i = gallery();
        i.pan_motion((32., 120.), 1.);
        i.pan_areas.clear();
        i.drag_scroll_area(PANE);
        i.prune_pan();
        assert!(i.pan.is_none());
        assert_eq!(i.pan_motion((32., 40.), 1.), None);
    }

    #[test]
    fn pending_and_scrolling_presses_are_cancelled_on_interruption() {
        for moved in [false, true] {
            let mut i = list();
            if moved {
                i.pan_motion((32., 136.), 1.);
            }
            assert!(i.interrupts_pan(&WindowEvent::Focused(false)));
            assert!(
                i.interrupts_pan(&WindowEvent::Resized(winit::dpi::PhysicalSize::new(
                    620, 480
                )))
            );
            assert!(!i.interrupts_pan(&WindowEvent::RedrawRequested));
            i.cancel_pan();
            assert!(i.pan.is_none());
            assert_eq!(i.pressed, Action::None);
        }
    }
}
