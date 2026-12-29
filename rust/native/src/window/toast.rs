//! Short confirmations over the client, below any active edit menu.
use super::*;

const HOLD: Duration = Duration::from_millis(2800);
const TEXT: f32 = (BODY + LABEL) * 0.5;
const LINE: f32 = 15.;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Default)]
pub(super) enum Request {
    #[default]
    Idle,
    Show(String, ToastKind),
    Dismiss,
}

impl Input {
    /// Show a short, localized plain text message. A new message replaces
    /// the previous one without taking focus or adding a click target.
    pub fn show_toast(&mut self, message: String, kind: ToastKind) {
        if !message.trim().is_empty() {
            self.next_toast = Request::Show(message, kind);
        }
    }

    /// Keep the message below a toolbar on short windows when possible.
    /// Set this each frame while painting the controls to protect.
    pub fn toast_below(&mut self, bottom: f32) {
        self.toast_floor = self.toast_floor.max(bottom);
    }

    /// Let a short confirmation temporarily replace a hint. Call on each
    /// frame and paint the usual hint when this returns false. Inline
    /// messages fade in place so they stay clear of neighboring controls.
    pub fn toast_in(&mut self, f: &Frame, slot: Area) -> bool {
        let Area(x, y, w, h) = slot;
        let active = match self.next_toast {
            Request::Idle => self.toast_active,
            Request::Show(..) => true,
            Request::Dismiss => false,
        };
        if active
            && [x, y, w, h].into_iter().all(f32::is_finite)
            && x >= 0.
            && y >= 0.
            && x + w <= f.pixels.width() as f32 / f.scale
            && y + h <= f.pixels.height() as f32 / f.scale
            && w >= 80.
            && h >= 40.
        {
            self.toast_slot = Some(slot);
            return true;
        }
        false
    }

    /// Clear obsolete feedback, for example if a later operation has failed.
    pub fn dismiss_toast(&mut self) {
        self.next_toast = Request::Dismiss;
    }
}

#[derive(Debug, Default)]
pub(super) struct Overlay {
    note: Option<Note>,
    shown_before: bool,
    floor: f32,
    slot: Option<Area>,
}

#[derive(Debug, Eq, PartialEq)]
enum Phase {
    First,
    Again,
    Holding,
    Leaving,
}

#[derive(Debug)]
struct Note {
    message: String,
    kind: ToastKind,
    phase: Phase,
    since: Instant,
    deadline: Option<Instant>,
    area: Option<Area>,
    from: f32,
    opacity: f32,
}

impl Overlay {
    pub fn apply(&mut self, input: &mut Input, now: Instant) {
        self.floor = std::mem::take(&mut input.toast_floor);
        self.slot = input.toast_slot.take();
        match std::mem::take(&mut input.next_toast) {
            Request::Idle => {}
            Request::Show(text, kind) => self.show(text, kind, now),
            Request::Dismiss => self.note = None,
        }
    }

    fn show(&mut self, message: String, kind: ToastKind, now: Instant) {
        if let Some(note) = &mut self.note {
            note.message = message;
            note.kind = kind;
            note.deadline = Some(now + HOLD);
            if note.phase == Phase::Leaving {
                note.phase = Phase::Again;
                note.since = now;
                note.from = note.opacity;
            }
            return;
        }
        self.note = Some(Note {
            message,
            kind,
            phase: if self.shown_before {
                Phase::Again
            } else {
                Phase::First
            },
            since: now,
            deadline: Some(now + HOLD),
            area: None,
            from: 0.,
            opacity: 0.,
        });
        self.shown_before = true;
    }

    pub fn visible(&self) -> bool {
        self.note.is_some()
    }

    // The client paints before the overlay advances. Restore its hint
    // on the final fade frame even if no other input arrives.
    pub fn active_at(&self, now: Instant, reduced: bool) -> bool {
        self.note.as_ref().is_some_and(|note| {
            note.phase != Phase::Leaving
                || now.saturating_duration_since(note.since) < note.duration(reduced)
        })
    }

    pub fn animating(&self) -> bool {
        self.note
            .as_ref()
            .is_some_and(|n| n.phase != Phase::Holding)
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.note.as_ref().and_then(|n| n.deadline)
    }

    /// Like FinnToast's HoverHandler, restart the full interval on exit.
    /// A stationary visible message sleeps until expiry.
    pub fn expire(&mut self, now: Instant, cursor: (f32, f32)) -> bool {
        let Some(note) = &mut self.note else {
            return false;
        };
        if note.phase == Phase::Leaving {
            return false;
        }
        if note.area.is_some_and(|a| a.contains(cursor.0, cursor.1)) {
            note.deadline = None;
        } else if now >= *note.deadline.get_or_insert(now + HOLD) {
            note.phase = Phase::Leaving;
            note.from = note.opacity;
            note.since = now;
            note.deadline = None;
            return true;
        }
        false
    }

    pub fn paint(&mut self, f: &mut Frame, width: f32, height: f32, now: Instant) {
        let Some(note) = &mut self.note else { return };
        if !note.advance(now, f.theme.reduced) {
            self.note = None;
            return;
        }
        note.area = note.draw(f, width, height, self.floor, self.slot);
    }
}

impl Note {
    fn duration(&self, reduced: bool) -> Duration {
        if reduced {
            Duration::from_millis(90)
        } else if self.phase == Phase::Again {
            MOTION_SURFACE_CLOSE
        } else {
            MOTION_NOTE
        }
    }

    // In the Qt control the initial reveal and dismissal ease out.
    // Reopening the same overlay uses the shorter ease-in curve.
    fn advance(&mut self, now: Instant, reduced: bool) -> bool {
        if self.phase == Phase::Holding {
            return true;
        }
        let again = self.phase == Phase::Again;
        let duration = self.duration(reduced);
        let elapsed = now.saturating_duration_since(self.since);
        if elapsed >= duration {
            if self.phase == Phase::Leaving {
                return false;
            }
            self.opacity = 1.;
            self.phase = Phase::Holding;
        } else {
            let t = elapsed.as_secs_f32() / duration.as_secs_f32();
            let amount = if again { t * t * t } else { ease_out_cubic(t) };
            let to = if self.phase == Phase::Leaving { 0. } else { 1. };
            self.opacity = self.from + (to - self.from) * amount;
        }
        true
    }

    fn draw(
        &self,
        f: &mut Frame,
        width: f32,
        height: f32,
        floor: f32,
        slot: Option<Area>,
    ) -> Option<Area> {
        if self.opacity <= 0.01 || width <= 80. {
            return None;
        }
        let text = self.message.trim();
        let w = (f.measure(text, TEXT).ceil() + 48.)
            .min(420.)
            .min(slot.map_or(width - 32., |a| a.2));
        let limit = w - 48.;
        // Elide the last line to fit the reserved hint. A long message
        // must never spill from an inline slot onto the controls below.
        let capacity = slot.map_or(3, |a| (((a.3 - 20.) / LINE) as usize).clamp(1, 3));
        let lines = wrap(f, text, limit, capacity);
        let block = lines.len() as f32 * LINE;
        let h = (block + 20.).max(40.);
        let dy = if f.theme.reduced {
            0.
        } else {
            (1. - self.opacity) * 10.
        };
        // The panel is inset six pixels. Give the controls and window
        // edge two pixels each before giving up space to the shadow.
        let y = (height - h - 16.).max(floor - 4.).min(height - h + 4.);
        let area = if let Some(Area(left, top, sw, sh)) = slot {
            Area(
                left + ((sw - w) * 0.5).floor(),
                top + ((sh - h) * 0.5).floor(),
                w,
                h,
            )
        } else {
            Area(((width - w) * 0.5).round(), y + dy, w, h)
        };
        let dot = match self.kind {
            ToastKind::Info => f.theme.focus(),
            ToastKind::Success => SUCCESS,
            ToastKind::Warning => WARNING,
            ToastKind::Error => DANGER,
        };
        f.paint_layer(area, self.opacity, 1., |f, Area(x, y, _, _)| {
            // FinnGlassPanel reserves six pixels for its shadow.
            if !f.theme.high_contrast {
                for spread in [3., 2., 1.] {
                    let inset = 6. - spread;
                    f.rect(
                        Area(x + inset, y + inset + 1.5, w - 2. * inset, h - 2. * inset),
                        R_LG + spread,
                        Pair(0x06000000, 0x0e000000),
                        None,
                    );
                }
            }
            f.rect(
                Area(x + 6., y + 6., w - 12., h - 12.),
                R_LG,
                TILE,
                Some(HAIR),
            );
            let center = y + h * 0.5;
            f.rect(Area(x + 16., center - 3., 6., 6.), 3., dot, None);
            for (index, line) in lines.iter().enumerate() {
                let at = center - block * 0.5 + (index as f32 + 0.5) * LINE;
                f.label(line, x + 32., at, TEXT, limit, WINDOW_INK);
            }
        });
        Some(area)
    }
}

fn wrap<'a>(f: &Frame, mut text: &'a str, limit: f32, capacity: usize) -> Vec<&'a str> {
    let mut lines = Vec::with_capacity(capacity);
    while lines.len() + 1 < capacity && f.measure(text, TEXT) > limit {
        let Some(split) = text
            .match_indices(' ')
            .map(|(n, _)| n)
            .take_while(|&n| f.measure(&text[..n], TEXT) <= limit)
            .last()
        else {
            break;
        };
        lines.push(&text[..split]);
        text = text[split..].trim_start();
    }
    // The label painter elides an overlong final line at a grapheme boundary.
    lines.push(text);
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compact_footer_keeps_its_actions_clear_and_resets_on_navigation() {
        let mut input = Input::default();
        let mut overlay = Overlay::default();
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
        let now = Instant::now();
        input.show_toast(
            "Vurgu rengi Turuncu olarak ayarlandı".into(),
            ToastKind::Success,
        );
        input.toast_below(448.);
        input.toast_below(400.);
        overlay.apply(&mut input, now);
        overlay.paint(&mut f, 360., 480., now + MOTION_NOTE);
        let a = overlay.note.as_ref().unwrap().area.unwrap();
        assert_eq!(a.1 + 6., 450.);
        assert_eq!(a.1 + a.3 - 6., 478.);
        overlay.apply(&mut input, now + MOTION_NOTE);
        overlay.paint(&mut f, 360., 480., now + MOTION_NOTE);
        assert_eq!(overlay.note.unwrap().area.unwrap().1, 424.);
    }

    #[test]
    fn inline_feedback_releases_the_hint_when_the_last_fade_finishes() {
        let mut renderer = Renderer::new().unwrap();
        for reduced in [true, false] {
            let mut input = Input::default();
            let mut overlay = Overlay::default();
            let mut f = renderer
                .frame(
                    360,
                    480,
                    1.,
                    Theme {
                        reduced,
                        ..Theme::default()
                    },
                )
                .unwrap();
            let slot = Area(12., 322., 336., 44.);
            let now = Instant::now();
            assert!(!input.toast_in(&f, slot));
            input.show_toast(
                "Anzeigeskalierung auf 125 % eingestellt".into(),
                ToastKind::Success,
            );
            assert!(!input.toast_in(&f, Area(f32::NAN, 0., 200., 80.)));
            assert!(!input.toast_in(&f, Area(0., 0., 32., 32.)));
            assert!(!input.toast_in(&f, Area(20., 452., 200., 40.)));
            assert!(input.toast_in(&f, slot));
            overlay.apply(&mut input, now);
            let duration = overlay.note.as_ref().unwrap().duration(reduced);
            overlay.paint(&mut f, 360., 480., now + duration / 2);
            let Area(x, y, w, h) = overlay.note.as_ref().unwrap().area.unwrap();
            assert_eq!((y, h), (324., 40.));
            assert!(x >= slot.0 && x + w <= slot.0 + slot.2);
            input.toast_active = overlay.active_at(now + duration, reduced);
            assert!(input.toast_slot.is_none() && input.toast_in(&f, slot));
            overlay.apply(&mut input, now + duration);
            overlay.paint(&mut f, 360., 480., now + duration);
            assert_eq!(overlay.note.as_ref().unwrap().area.unwrap().1, y);
            assert!(overlay.expire(now + HOLD, (0., 0.)));
            let end = now + HOLD + duration;
            assert!(overlay.active_at(end - Duration::from_millis(1), reduced));
            input.toast_active = overlay.active_at(end, reduced);
            assert!(!input.toast_in(&f, slot));
            overlay.apply(&mut input, end);
            overlay.paint(&mut f, 360., 480., end);
            assert!(!overlay.visible());
            input.show_toast(
                "Long notes should not obscure the controls below a narrow slot".into(),
                ToastKind::Success,
            );
            assert!(input.toast_in(&f, Area(22., 95., 120., 40.)));
            overlay.apply(&mut input, end);
            overlay.paint(&mut f, 360., 480., end + Duration::from_secs(1));
            assert_eq!(
                overlay.note.as_ref().unwrap().area,
                Some(Area(22., 95., 120., 40.))
            );
            assert!(!overlay.expire(end + HOLD, (82., 115.)));
            assert_eq!(overlay.deadline(), None);
            input.show_toast("Saved".into(), ToastKind::Success);
            input.dismiss_toast();
            assert!(!input.toast_in(&f, slot));
        }
    }

    #[test]
    fn a_later_failure_cancels_pending_or_visible_success() {
        let mut input = Input::default();
        let mut overlay = Overlay::default();
        let now = Instant::now();
        input.show_toast("Saved".into(), ToastKind::Success);
        input.dismiss_toast();
        overlay.apply(&mut input, now);
        assert!(!overlay.visible());
        input.show_toast("Saved".into(), ToastKind::Success);
        overlay.apply(&mut input, now);
        overlay.apply(&mut input, now);
        assert!(overlay.visible());
        input.dismiss_toast();
        overlay.apply(&mut input, now);
        assert!(!overlay.visible() && !overlay.animating());
        assert!(overlay.deadline().is_none());
        assert!(matches!(input.next_toast, Request::Idle));
    }

    #[test]
    fn hover_pauses_the_timeout_and_replacements_keep_their_position() {
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(360, 180, 1., Theme::default()).unwrap();
        let mut note = Overlay::default();
        let start = Instant::now();
        let first = "Accent color set to Purple";
        note.show(first.into(), ToastKind::Success, start);
        assert!(note.animating());
        assert_eq!(note.deadline(), Some(start + HOLD));
        note.paint(&mut f, 360., 180., start + MOTION_NOTE);
        assert!(note.visible() && !note.animating());
        let card = note.note.as_ref().unwrap().area.unwrap();
        assert_eq!((card.1, card.3), (124., 40.));
        assert!((card.2 - 211.4).abs() < 4.);
        assert!((card.0 + card.2 * 0.5 - 180.).abs() <= 0.5);
        let at = (180., 144.);
        assert!(!note.expire(start + HOLD, at));
        assert!(note.deadline().is_none());
        let later = start + HOLD * 4;
        assert!(!note.expire(later, at));
        note.show(
            "Akzentfarbe auf Graphit gesetzt".into(),
            ToastKind::Success,
            later,
        );
        note.paint(&mut f, 360., 180., later);
        assert!(!note.animating());
        assert!(!note.expire(later, at));
        assert!(note.deadline().is_none());
        let away = (0., 0.);
        assert!(!note.expire(later, away));
        assert_eq!(note.deadline(), Some(later + HOLD));
        assert!(!note.expire(later + HOLD - Duration::from_millis(1), away));
        assert!(note.expire(later + HOLD, away));
        assert!(note.animating() && note.deadline().is_none());
        assert!(!note.expire(later + HOLD, at));
        note.paint(&mut f, 360., 180., later + HOLD + MOTION_NOTE);
        assert!(!note.animating() && !note.visible());
    }

    #[test]
    fn measured_motion_curves_and_reversals_survive_both_scales() {
        let mut renderer = Renderer::new().unwrap();
        for (scale, reduced, dark) in [
            (1., false, false),
            (1.25, true, false),
            (2., false, true),
            (2., true, true),
        ] {
            let theme = Theme {
                dark,
                reduced,
                ..Theme::default()
            };
            let mut f = renderer
                .frame((360. * scale) as u32, (180. * scale) as u32, scale, theme)
                .unwrap();
            let mut overlay = Overlay::default();
            let start = Instant::now();
            let duration = if reduced {
                Duration::from_millis(90)
            } else {
                MOTION_NOTE
            };
            let again = if reduced {
                duration
            } else {
                MOTION_SURFACE_CLOSE
            };
            let label = "Vurgu rengi Turuncu olarak ayarlandı";
            overlay.show(label.into(), ToastKind::Success, start);
            overlay.paint(&mut f, 360., 180., start);
            assert!(f.pixels.data().iter().all(|v| *v == 0));
            overlay.paint(&mut f, 360., 180., start + duration / 2);
            let current = overlay.note.as_ref().unwrap();
            assert!((current.opacity - 0.875).abs() < 0.001);
            assert_eq!(current.area.unwrap().1, if reduced { 124. } else { 125.25 });
            let alpha = f.pixels.pixels().iter().map(|p| p.alpha()).max().unwrap();
            assert!((221..=225).contains(&alpha));
            overlay.paint(&mut f, 360., 180., start + duration);
            assert!(!overlay.animating());
            let close = start + HOLD;
            assert!(overlay.expire(close, (0., 0.)));
            let reverse = close + duration / 2;
            overlay.paint(&mut f, 360., 180., reverse);
            let previous = overlay.note.as_ref().unwrap().opacity;
            assert!((previous - 0.125).abs() < 0.001);
            overlay.show(label.into(), ToastKind::Info, reverse);
            overlay.paint(&mut f, 360., 180., reverse);
            assert_eq!(overlay.note.as_ref().unwrap().opacity, previous);
            overlay.paint(&mut f, 360., 180., reverse + again / 2);
            assert!(
                (overlay.note.as_ref().unwrap().opacity - (previous + (1. - previous) * 0.125))
                    .abs()
                    < 0.001
            );
            overlay.paint(&mut f, 360., 180., reverse + again);
            assert!(!overlay.animating());
        }
    }

    #[test]
    fn a_plain_text_note_keeps_focus_and_wraps_in_a_narrow_window() {
        let mut input = Input {
            focus: Action::Control(24),
            ..Default::default()
        };
        input.show_toast(" ".into(), ToastKind::Info);
        assert!(matches!(input.next_toast, Request::Idle));
        let text = "Fotos aus Downloads & Bilder aktualisiert. ".repeat(4);
        input.show_toast(text.clone(), ToastKind::Info);
        assert_eq!(input.focus, Action::Control(24));
        assert!(input.targets.is_empty());
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer
            .frame(
                360,
                180,
                1.,
                Theme {
                    high_contrast: true,
                    ..Theme::default()
                },
            )
            .unwrap();
        let lines = wrap(&f, &text, 280., 3);
        assert_eq!(lines.len(), 3);
        assert!(lines[..2].iter().all(|s| f.measure(s, TEXT) <= 280.));
        assert_eq!(lines.join(" "), text);
        let mut overlay = Overlay::default();
        let now = Instant::now();
        overlay.apply(&mut input, now);
        overlay.paint(&mut f, 360., 180., now + MOTION_NOTE);
        assert_eq!(overlay.note.unwrap().area, Some(Area(16., 99., 328., 65.)));
    }
}
