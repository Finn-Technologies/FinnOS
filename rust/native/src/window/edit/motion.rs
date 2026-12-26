//! FinnContextMenu timing, observed from the live Qt card. The first
//! reveal and dismissal use the longer curve. Opening the same overlay
//! again uses the short curve. Reduced motion only changes opacity.
use super::{
    ease_out_cubic, Area, Duration, Frame, Instant, Menu, MOTION_HOVER_IN, MOTION_PRESS_IN,
};
use resvg::tiny_skia::{FilterQuality, PixmapPaint, Transform};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Visual {
    pub opacity: f32,
    pub zoom: f32,
}

impl Default for Visual {
    fn default() -> Self {
        Self::HIDDEN
    }
}

impl Visual {
    const HIDDEN: Self = Self {
        opacity: 0.,
        zoom: 0.96,
    };
    pub const SHOWN: Self = Self {
        opacity: 1.,
        zoom: 1.,
    };

    pub fn render(self, f: &mut Frame, area: Area, draw: impl FnOnce(&mut Frame, Area)) {
        if self.opacity <= 0. {
            return;
        }
        if self == Self::SHOWN {
            draw(f, area);
            return;
        }
        // Composite the card, ink, border and shadow together. Fading
        // individual colors would expose the backing layers under text.
        let Area(x, y, w, h) = area;
        let scale = f.scale;
        let Some(mut layer) = f.renderer.frame(
            (w * scale).ceil() as u32,
            (h * scale).ceil() as u32,
            scale,
            f.theme,
        ) else {
            draw(f, area);
            return;
        };
        draw(&mut layer, Area(0., 0., w, h));
        f.pixels.draw_pixmap(
            0,
            0,
            layer.pixels.as_ref(),
            &PixmapPaint {
                opacity: self.opacity,
                quality: FilterQuality::Bilinear,
                ..Default::default()
            },
            Transform::from_scale(self.zoom, self.zoom).post_translate(x * scale, y * scale),
            None,
        );
    }
}

#[derive(Debug, Default)]
pub(in crate::window) struct Motion {
    since: Option<Instant>,
    shown_before: bool,
    repeat: bool,
    departing: Option<Menu>,
    last: Visual,
    from: Visual,
}

impl Motion {
    pub fn active(&self) -> bool {
        self.since.is_some()
    }

    pub fn open(&mut self, now: Instant) {
        self.repeat = self.shown_before;
        self.shown_before = true;
        self.since = Some(now);
        self.departing = None;
        self.last = Visual::HIDDEN;
        self.from = Visual::HIDDEN;
    }

    pub fn close(&mut self, menu: Menu, now: Instant) {
        if self.last.opacity <= 0. {
            self.cancel();
            return;
        }
        self.since = Some(now);
        self.departing = Some(menu);
        self.from = self.last;
    }

    pub fn cancel(&mut self) {
        self.since = None;
        self.last = Visual::HIDDEN;
        self.from = Visual::HIDDEN;
        self.departing = None;
    }

    fn sample(&mut self, now: Instant, reduced: bool) -> Visual {
        let Some(start) = self.since else {
            return Visual::SHOWN;
        };
        let closing = self.departing.is_some();
        let again = self.repeat && !closing;
        let elapsed = now.saturating_duration_since(start);
        let fade = if reduced {
            Duration::from_millis(60)
        } else if again {
            MOTION_PRESS_IN
        } else {
            MOTION_HOVER_IN
        };
        let scale = if reduced {
            Duration::ZERO
        } else if again {
            MOTION_PRESS_IN
        } else {
            Duration::from_millis(130)
        };
        let to = if closing {
            Visual::HIDDEN
        } else {
            Visual::SHOWN
        };
        let from = self.from;
        let progress = |duration: Duration| {
            if elapsed >= duration {
                1.
            } else {
                elapsed.as_secs_f32() / duration.as_secs_f32()
            }
        };
        let alpha = progress(fade);
        let alpha = if again {
            alpha * alpha * alpha
        } else {
            ease_out_cubic(alpha)
        };
        let value = Visual {
            opacity: from.opacity + (to.opacity - from.opacity) * alpha,
            zoom: if reduced {
                1.
            } else {
                from.zoom + (to.zoom - from.zoom) * ease_out_cubic(progress(scale))
            },
        };
        if elapsed >= fade.max(scale) {
            self.cancel();
        }
        self.last = value;
        value
    }

    pub fn paint(&mut self, menu: Option<&mut Menu>, f: &mut Frame, width: f32, height: f32) {
        if menu.is_none() && self.departing.is_none() {
            return;
        }
        // Sample after painting the client. On slower surfaces the
        // transition may have ended while the background was rendering.
        let visual = self.sample(Instant::now(), f.theme.reduced);
        if let Some(menu) = menu.or(self.departing.as_mut()) {
            menu.paint(f, width, height, visual);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{tests::menu, ElementState, MouseButton};
    use super::*;

    #[test]
    fn first_open_close_and_reopen_follow_the_qt_card() {
        let mut motion = Motion::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        motion.open(start);
        assert_eq!(motion.sample(start, false), Visual::HIDDEN);
        let first = motion.sample(at(16), false);
        assert!((first.opacity - 0.375970).abs() < 1e-5);
        assert!((first.zoom - 0.973026).abs() < 1e-5);
        assert_eq!(motion.sample(at(110), false).opacity, 1.);
        assert!(motion.active());
        assert_eq!(motion.sample(at(130), false), Visual::SHOWN);
        assert!(!motion.active());
        motion.close(menu(true, true), at(200));
        let close = motion.sample(at(216), false);
        assert!((close.opacity - 0.624030).abs() < 1e-5);
        assert!((close.zoom - 0.986974).abs() < 1e-5);
        motion.sample(at(330), false);
        assert!(!motion.active() && motion.departing.is_none());
        motion.open(at(400));
        let again = motion.sample(at(440), false);
        assert!((again.opacity - 0.125).abs() < 1e-6);
        assert!((again.zoom - 0.995).abs() < 1e-6);
        assert_eq!(motion.sample(at(480), false), Visual::SHOWN);
    }

    #[test]
    fn reduced_motion_never_zooms_and_interruption_keeps_the_last_opacity() {
        let mut motion = Motion::default();
        let start = Instant::now();
        motion.open(start);
        let mid = start + Duration::from_millis(30);
        let shown = motion.sample(mid, true);
        assert_eq!(
            shown,
            Visual {
                opacity: 0.875,
                zoom: 1.
            }
        );
        motion.close(menu(false, true), mid);
        assert_eq!(motion.sample(mid, true), shown);
        assert_eq!(
            motion.sample(mid + Duration::from_millis(60), true),
            Visual {
                opacity: 0.,
                zoom: 1.
            }
        );
        assert!(!motion.active());
        let next = mid + Duration::from_secs(1);
        motion.open(next);
        assert_eq!(
            motion.sample(next + Duration::from_millis(30), true),
            Visual {
                opacity: 0.125,
                zoom: 1.
            }
        );
        motion.cancel();
        assert!(!motion.active() && motion.departing.is_none());
    }

    #[test]
    fn closing_before_the_first_paint_never_shows_a_phantom_layer() {
        let mut motion = Motion::default();
        let start = Instant::now();
        motion.open(start);
        motion.close(menu(false, true), start);
        assert!(!motion.active() && motion.departing.is_none());
    }

    #[test]
    fn a_stationary_pointer_tracks_the_row_while_the_card_expands() {
        let mut renderer = crate::Renderer::new().unwrap();
        let mut frame = renderer
            .frame(360, 480, 1., crate::Theme::default())
            .unwrap();
        let mut m = menu(true, true);
        m.paint(
            &mut frame,
            360.,
            480.,
            Visual {
                opacity: 0.5,
                zoom: 0.96,
            },
        );
        let a = m.bounds.unwrap();
        let position = (a.0 + 20., a.1 + 110.);
        m.mouse(position, MouseButton::Left, ElementState::Pressed);
        assert_eq!(m.activate(), Some(3));
        m.paint(&mut frame, 360., 480., Visual::SHOWN);
        assert_eq!(m.at(position), None);
        assert_eq!(m.activate(), None);
    }

    #[test]
    fn layer_fades_once_and_the_live_hit_tracks_the_scaled_row() {
        let mut renderer = crate::Renderer::new().unwrap();
        for scale in [1., 1.25, 2.] {
            let mut f = renderer
                .frame(720, 960, scale, crate::Theme::default())
                .unwrap();
            let mut m = menu(true, true);
            m.paint(
                &mut f,
                360.,
                480.,
                Visual {
                    opacity: 0.5,
                    zoom: 0.96,
                },
            );
            let a = m.bounds.unwrap();
            assert_eq!(m.at((a.0 + 20., a.1 + 110.)), Some(3));
            assert_eq!(m.at((a.0 + 20., a.1 + 140.)), None);
            let maximum = f.pixels.pixels().iter().map(|px| px.alpha()).max().unwrap();
            assert!((125..=129).contains(&maximum));
            assert_eq!(f.pixels.pixel(0, 0).unwrap().alpha(), 0);
        }
    }
}
