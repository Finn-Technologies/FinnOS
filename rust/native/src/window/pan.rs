//! A mouse press in a scrollable list may still turn into a row click.
use super::{Action, Area, CursorIcon, ElementState, Input, MouseButton, PageScroll, WindowEvent};

type Point = (f32, f32);

// The Qt Settings sidebar uses the platform drag threshold (10 logical
// pixels on the Linux reference). Fit scales content, not pointer slop.
const THRESHOLD: f32 = 10.;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Content,
    Pages(usize, usize),
    Thumb {
        length: f32,
        offset: f32,
        limit: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Region {
    area: Area,
    kind: Kind,
}

impl Region {
    fn hit(self, (x, y): Point) -> bool {
        if !self.area.contains(x, y) {
            return false;
        }
        if let Kind::Thumb {
            length,
            offset,
            limit,
        } = self.kind
        {
            let top = self.area.1 + offset / limit * (self.area.3 - length);
            return y >= top && y < top + length;
        }
        true
    }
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

impl Pan {
    fn matches(self, region: &Region) -> bool {
        // A moving thumb is registered at its new offset. A change
        // to the track, extent or scroll position ends this grab.
        let mut expected = self.region;
        if let (
            Kind::Thumb { offset, .. },
            Kind::Thumb {
                offset: now, limit, ..
            },
        ) = (&mut expected.kind, region.kind)
        {
            if self
                .last
                .is_none_or(|last| (last - now).abs() > 4. * f32::EPSILON * limit)
            {
                return false;
            }
            *offset = now;
        }
        expected == *region
    }
}

impl Input {
    /// Opt a list into primary-button scrolling for this frame. Register
    /// the viewport in window coordinates outside button_viewport. The
    /// client must accept scroll_pixels at the original press position.
    pub fn drag_scroll_area(&mut self, region: Area) {
        self.pan_areas.push(Region {
            area: region,
            kind: Kind::Content,
        });
    }

    /// Let a vertical drag trigger the registered previous or next
    /// button once. Use this for discrete pages loaded on demand.
    /// As with drag_scroll_area, register the viewport on each paint.
    pub fn drag_page_area(&mut self, area: Area, previous: usize, next: usize) {
        self.pan_areas.push(Region {
            area,
            kind: Kind::Pages(previous, next),
        });
    }

    /// Register a vertical scroll thumb in the gutter beside a list.
    /// Length and track use window coordinates. Offset and limit use
    /// content pixels, like Client::scroll_pixels. Only the thumb grabs.
    /// Register the current offset on each paint. As for drag_scroll_area,
    /// accept scroll_pixels at the original press position.
    pub fn drag_scroll_thumb(&mut self, track: Area, length: f32, offset: f32, limit: f32) {
        let Area(x, y, w, h) = track;
        if [x, y, w, h, length, limit].iter().all(|n| n.is_finite())
            && w > 0.
            && length > 0.
            && length < h
            && limit > 0.
            && (0.0..=limit).contains(&offset)
        {
            self.pan_areas.push(Region {
                area: track,
                kind: Kind::Thumb {
                    length,
                    offset,
                    limit,
                },
            });
        }
    }

    /// Current content offset and original scroll limit for this thumb
    /// grab. Paged lists can keep the range stable when dragging back
    /// from a short final page. A content drag has no thumb position.
    pub fn scroll_thumb_drag(&self, track: Area) -> Option<(f32, f32)> {
        let pan = self.pan?;
        let Kind::Thumb { limit, .. } = pan.region.kind else {
            return None;
        };
        (pan.region.area == track).then_some((pan.last?, limit))
    }

    pub(super) fn thumb_cursor(&self, at: Point) -> Option<CursorIcon> {
        if let Some(pan) = self.pan {
            return matches!(pan.region.kind, Kind::Thumb { .. }).then_some(CursorIcon::Grabbing);
        }
        if self.inactive || self.pressed != Action::None {
            return None;
        }
        self.pan_areas
            .iter()
            .rev()
            .find(|r| r.hit(at))
            .filter(|r| matches!(r.kind, Kind::Thumb { .. }))
            .map(|_| CursorIcon::Grab)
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
        let Some(&region) = self.pan_areas.iter().rev().find(|r| r.hit(at)) else {
            return;
        };
        let last = match region.kind {
            Kind::Thumb { .. } if self.pressed != Action::None => return,
            Kind::Thumb { offset, .. } => Some(offset),
            _ => None,
        };
        self.pan = Some(Pan {
            region,
            origin: at,
            target: self.pressed,
            last,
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
        if !self.pan_areas.iter().any(|region| pan.matches(region))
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
        // Keep the original grab point through clamping. Reversing an
        // overshoot only moves the list once the thumb can move again.
        if let Kind::Thumb {
            length,
            offset,
            limit,
        } = pan.region.kind
        {
            let travel = pan.region.area.3 - length;
            let next = (offset + (at.1 - pan.origin.1) / travel * limit).clamp(0., limit);
            let distance = next - pan.last.replace(next).unwrap_or(offset);
            return (distance != 0.).then_some(Motion::Pixels(pan.origin, distance));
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
        if let Kind::Pages(previous, next) = pan.region.kind {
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

    const TRACK: Area = Area(238., 114., 11., 378.);

    #[test]
    fn thumb_tracks_the_press_even_after_overshooting_a_clamped_end() {
        let mut i = Input::default();
        let at = (245., 234.);
        i.drag_scroll_thumb(TRACK, 216., 0., 241.);
        assert_eq!(i.thumb_cursor(at), Some(CursorIcon::Grab));
        i.begin_pan(at);
        assert!(i.panning());
        assert_eq!(i.thumb_cursor((602., 220.)), Some(CursorIcon::Grabbing));
        for (delta, expected) in [
            (81., Some(120.5)),
            (220., Some(120.5)),
            (192., None),
            (81., Some(-120.5)),
            (0., Some(-120.5)),
            (-70., None),
        ] {
            assert_eq!(
                i.pan_motion((602., at.1 + delta), 0.75),
                expected.map(|dy| Motion::Pixels(at, dy))
            );
            i.pan_areas.clear();
            let value = (delta / 162. * 241.).clamp(0., 241.);
            i.drag_scroll_thumb(TRACK, 216., value, 241.);
            i.prune_pan();
            assert!(i.panning());
        }
        assert!(i.interrupts_pan(&WindowEvent::Focused(false)));
        i.cancel_pan();
        assert!(!i.panning());
        assert_eq!(i.pan_motion(at, 1.), None);
        assert_eq!(i.pressed, Action::None);
    }

    #[test]
    fn a_thumb_reports_its_own_position_until_the_grab_ends() {
        let mut i = Input::default();
        let at = (245., 430.);
        i.drag_scroll_thumb(TRACK, 216., 480., 480.);
        assert_eq!(i.scroll_thumb_drag(TRACK), None);
        i.begin_pan(at);
        assert_eq!(i.scroll_thumb_drag(PANE), None);
        assert_eq!(i.scroll_thumb_drag(TRACK), Some((480., 480.)));
        assert_eq!(
            i.pan_motion((30., at.1 - 81.), 1.),
            Some(Motion::Pixels(at, -240.))
        );
        assert_eq!(i.scroll_thumb_drag(TRACK), Some((240., 480.)));
        i.pan_areas.clear();
        i.drag_scroll_thumb(TRACK, 216., 240., 480.);
        i.prune_pan();
        assert_eq!(
            i.pan_motion((30., at.1 + 20.), 1.),
            Some(Motion::Pixels(at, 240.))
        );
        assert_eq!(i.scroll_thumb_drag(TRACK), Some((480., 480.)));
        i.cancel_pan();
        assert_eq!(i.scroll_thumb_drag(TRACK), None);
        i.drag_scroll_area(PANE);
        i.begin_pan(AT);
        assert!(i.pan_motion((AT.0, AT.1 - 24.), 1.).is_some());
        assert_eq!(i.scroll_thumb_drag(PANE), None);
    }

    #[test]
    fn thumb_honours_its_edges_and_cannot_follow_a_replacement_view() {
        let at = (245., 240.);
        for (size, offset, limit) in [
            (0., 0., 241.),
            (378., 0., 241.),
            (216., 0., 0.),
            (216., 242., 241.),
            (216., f32::NAN, 241.),
            (216., 0., f32::INFINITY),
        ] {
            let mut i = Input::default();
            i.drag_scroll_thumb(TRACK, size, offset, limit);
            i.begin_pan(at);
            assert!(i.pan.is_none());
        }
        for (size, offset, limit) in [(216., 0., 241.), (210., 121., 241.), (216., 121., 242.)] {
            let mut i = Input::default();
            i.drag_scroll_thumb(TRACK, 216., 120.5, 241.);
            for miss in [(237., 240.), (249., 240.), (245., 194.9), (245., 411.)] {
                assert_eq!(i.thumb_cursor(miss), None);
                i.begin_pan(miss);
                assert!(i.pan.is_none());
            }
            i.pressed = ROW;
            i.begin_pan(at);
            assert!(i.pan.is_none());
            i.pressed = Action::None;
            i.begin_pan(at);
            assert_eq!(
                i.pan_motion((245., 240.5), 1.),
                Some(Motion::Pixels(at, 120.5 + 0.5 / 162. * 241. - 120.5))
            );
            i.pan_areas.clear();
            i.drag_scroll_thumb(TRACK, size, offset, limit);
            i.prune_pan();
            assert!(i.pan.is_none());
        }
    }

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
