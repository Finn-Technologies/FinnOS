//! Share the SDK's multi-click timing and distance in logical coordinates.
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub(super) struct Stamp(pub Instant, pub Option<u32>);

#[derive(Debug, Clone, Copy)]
pub(super) struct Click(pub (f32, f32), pub Stamp);

impl Click {
    fn nearby(self, (x, y): (f32, f32)) -> bool {
        let Self((left, top), _) = self;
        (x - left).hypot(y - top) <= 4.
    }

    pub(super) fn follows(self, previous: Self) -> bool {
        let Stamp(now, time) = self.1;
        let Stamp(last, previous_time) = previous.1;
        let interval = match (time, previous_time) {
            (Some(now), Some(last)) => Duration::from_millis(now.wrapping_sub(last).into()),
            _ => now.saturating_duration_since(last),
        };
        previous.nearby(self.0) && interval <= Duration::from_millis(400)
    }
}

#[derive(Default)]
pub(super) enum Title {
    #[default]
    Idle,
    Held(Click),
    Released(Click),
}

impl Title {
    /// Return true once per completed pair. A second press during a grab
    /// cannot end a double click without an intervening release.
    pub(super) fn press(&mut self, at: Click) -> bool {
        if matches!(self, Self::Released(last) if at.follows(*last)) {
            *self = Self::Idle;
            true
        } else {
            *self = Self::Held(at);
            false
        }
    }

    pub(super) fn release(&mut self) {
        if let Self::Held(at) = *self {
            *self = Self::Released(at);
        }
    }

    /// On Wayland a move request can make the compositor take the pointer
    /// immediately. Wait for actual motion with the button held.
    pub(super) fn start_move(&mut self, at: (f32, f32)) -> bool {
        match *self {
            Self::Held(first) | Self::Released(first) if !first.nearby(at) => {
                matches!(std::mem::take(self), Self::Held(_))
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn use_the_button_interval_even_when_delivery_is_delayed_or_the_counter_wraps() {
        let now = Instant::now();
        let press = |ms| Click((10., 20.), Stamp(now, Some(ms)));
        assert!(press(120).follows(press(u32::MAX - 279)));
        assert!(!press(121).follows(press(u32::MAX - 279)));
        assert!(!press(940).follows(press(299)));
    }

    #[test]
    fn a_missing_time_on_either_press_uses_the_local_interval_for_both() {
        let now = Instant::now();
        for (a, b) in [(Some(200), None), (None, Some(500))] {
            let press = |ms| Click((10., 20.), Stamp(now + Duration::from_millis(ms), b));
            let first = Click((10., 20.), Stamp(now, a));
            assert!(press(15).follows(first));
            assert!(!press(600).follows(first));
        }
    }

    #[test]
    fn title_counts_released_pairs_within_the_text_selection_thresholds() {
        let now = Instant::now();
        let click = |x, ms| Click((x, 20.), Stamp(now + Duration::from_millis(ms), None));
        let mut title = Title::default();
        assert!(!title.press(click(80., 0)));
        assert!(!title.press(click(80., 1)));
        assert!(!title.start_move((81., 22.)));
        title.release();
        assert!(title.press(click(84., 401)));
        title.release();
        assert!(!title.press(click(84., 410)));
        title.release();
        assert!(!title.press(click(84., 811)));
        title.release();
        assert!(!title.press(click(88.1, 812)));
    }

    #[test]
    fn a_drag_or_leaving_the_first_click_cancels_the_pair() {
        let first = Click((100., 16.), Stamp(Instant::now(), None));
        for held in [false, true] {
            let mut title = Title::default();
            assert!(!title.press(first));
            if !held {
                title.release();
            }
            assert_eq!(title.start_move((103., 19.)), held);
            assert!(!title.start_move((110., 20.)));
            title.release();
            assert!(!title.press(first));
        }
    }
}
