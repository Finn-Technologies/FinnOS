//! 60fps damped harmonic oscillator spring physics and GDK frame-clock driver.
//!
//! All spring animations automatically snap when `preferences::reduced_motion()`
//! is enabled and return `ControlFlow::Break` immediately on settle so idle
//! surfaces consume 0% CPU.

use gtk::{glib, prelude::*, TickCallbackId, Widget};
use std::{cell::RefCell, rc::Rc};

/// Maximum frame delta accepted per step (50 ms) to guard against stalls.
pub const MAX_DT: f64 = 0.05;
/// Internal integration sub-step (240 Hz) keeping stiff springs unconditionally stable.
const MAX_SUBSTEP: f64 = 1.0 / 240.0;
/// Default convergence tolerance for position and velocity.
pub const DEFAULT_EPS: f64 = 0.001;
/// Matches `grid_step 22ms linear` in `ui/_tokens.fui`.
pub const GRID_STAGGER_MS: u64 = 22;
/// Matches `grid_delay 60ms linear` in `ui/_tokens.fui`.
pub const GRID_DELAY_MS: u64 = 60;

/// Damped harmonic oscillator driven by Hooke's law and viscous damping.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub stiffness: f64,
    pub damping: f64,
    pub mass: f64,
    pub value: f64,
    pub target: f64,
    pub velocity: f64,
}

impl Spring {
    /// Creates a spring resting at `initial`.
    pub const fn new(stiffness: f64, damping: f64, mass: f64, initial: f64) -> Self {
        Self {
            stiffness,
            damping,
            mass,
            value: initial,
            target: initial,
            velocity: 0.0,
        }
    }

    /// Preset matching `surface_open 240ms out` in `ui/_tokens.fui`.
    pub const fn surface_open(initial: f64) -> Self {
        Self::new(340.0, 32.0, 1.0, initial)
    }

    /// Preset matching `surface_close 160ms in_out` in `ui/_tokens.fui`.
    pub const fn surface_close(initial: f64) -> Self {
        Self::new(520.0, 46.0, 1.0, initial)
    }

    /// Preset matching `hover_in 110ms out` in `ui/_tokens.fui`.
    pub const fn hover(initial: f64) -> Self {
        Self::new(650.0, 42.0, 1.0, initial)
    }

    /// Preset matching `press_in 80ms out` in `ui/_tokens.fui`.
    pub const fn press(initial: f64) -> Self {
        Self::new(900.0, 48.0, 1.0, initial)
    }

    /// Preset for toggles, sliders, and inline interactive controls.
    pub const fn control(initial: f64) -> Self {
        Self::new(580.0, 38.0, 1.0, initial)
    }

    /// Preset matching `grid_cell 200ms out` in `ui/_tokens.fui`.
    pub const fn grid_tile(initial: f64) -> Self {
        Self::new(380.0, 30.0, 1.0, initial)
    }

    /// Updates the spring target without resetting momentum.
    pub fn set_target(&mut self, target: f64) {
        self.target = target;
    }

    /// Immediately settles the spring at its current target.
    pub fn snap(&mut self) {
        self.value = self.target;
        self.velocity = 0.0;
    }

    /// Immediately moves both value and target to `value` with zero velocity.
    pub fn snap_to(&mut self, value: f64) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    /// Returns true once both displacement and velocity are within `eps`.
    pub fn is_settled(&self, eps: f64) -> bool {
        let e = eps.max(0.0);
        (self.value - self.target).abs() <= e && self.velocity.abs() <= e
    }

    /// Advances the oscillator using semi-implicit Euler with clamped sub-steps.
    pub fn step(&mut self, dt: f64) -> f64 {
        if !dt.is_finite() || dt <= 0.0 {
            return self.value;
        }
        let m = if self.mass.is_finite() && self.mass > 0.0 {
            self.mass
        } else {
            1.0
        };
        let k = self.stiffness.max(0.0);
        let c = self.damping.max(0.0);

        let mut remaining = dt.clamp(0.0, MAX_DT);
        while remaining > 0.0 {
            let h = remaining.min(MAX_SUBSTEP);
            let force = -k * (self.value - self.target) - c * self.velocity;
            let accel = force / m;
            self.velocity += accel * h;
            self.value += self.velocity * h;
            remaining -= h;
        }
        if !self.value.is_finite() || !self.velocity.is_finite() {
            self.snap();
        }
        self.value
    }
}

/// Applies a new target, returning `true` if reduced motion or tolerance snapped immediately.
pub fn apply_target(spring: &mut Spring, target: f64, reduced_motion: bool, eps: f64) -> bool {
    spring.set_target(target);
    if reduced_motion || spring.is_settled(eps) {
        spring.snap();
        true
    } else {
        false
    }
}

/// Cubic ease-out curve clamped to `[0, 1]`.
pub fn ease_out_cubic(t: f64) -> f64 {
    let x = t.clamp(0.0, 1.0);
    1.0 - (1.0 - x).powi(3)
}

/// Cubic ease-in-out curve clamped to `[0, 1]`.
pub fn ease_in_out_cubic(t: f64) -> f64 {
    let x = t.clamp(0.0, 1.0);
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) * 0.5
    }
}

struct SpringState {
    spring: Spring,
    eps: f64,
    last_time_us: Option<i64>,
    start_time_us: Option<i64>,
    delay_us: i64,
    tick_id: Option<TickCallbackId>,
}

/// Drives a [`Spring`] on a GTK widget's frame clock with zero idle CPU usage.
#[derive(Clone)]
pub struct SpringController {
    widget: glib::WeakRef<Widget>,
    state: Rc<RefCell<SpringState>>,
    on_frame: Rc<dyn Fn(f64)>,
}

impl SpringController {
    /// Attaches a spring controller to `widget`; `on_frame` is invoked on each frame and on settle.
    pub fn new<W: IsA<Widget>>(
        widget: &W,
        spring: Spring,
        on_frame: impl Fn(f64) + 'static,
    ) -> Self {
        let weak = glib::WeakRef::new();
        weak.set(Some(widget.upcast_ref::<Widget>()));
        Self {
            widget: weak,
            state: Rc::new(RefCell::new(SpringState {
                spring,
                eps: DEFAULT_EPS,
                last_time_us: None,
                start_time_us: None,
                delay_us: 0,
                tick_id: None,
            })),
            on_frame: Rc::new(on_frame),
        }
    }

    /// Overrides the settle tolerance used to stop the frame-clock callback.
    pub fn with_epsilon(self, eps: f64) -> Self {
        self.state.borrow_mut().eps = eps.max(1e-6);
        self
    }

    /// Returns the spring's current animated value.
    pub fn value(&self) -> f64 {
        self.state.borrow().spring.value
    }

    /// Returns the spring's current target value.
    pub fn target(&self) -> f64 {
        self.state.borrow().spring.target
    }

    /// Returns true while a frame-clock tick callback is registered.
    pub fn is_animating(&self) -> bool {
        self.state.borrow().tick_id.is_some()
    }

    /// Updates spring stiffness, damping, and mass while preserving current position and velocity.
    pub fn set_spring_params(&self, stiffness: f64, damping: f64, mass: f64) {
        let mut st = self.state.borrow_mut();
        st.spring.stiffness = stiffness;
        st.spring.damping = damping;
        st.spring.mass = mass;
    }

    /// Animates smoothly toward `target`, or snaps immediately if reduced motion is enabled.
    pub fn set_target(&self, target: f64) {
        self.set_target_after(target, 0);
    }

    /// Animates toward `target` after `delay_ms` on the frame clock (instant under reduced motion).
    pub fn set_target_after(&self, target: f64, delay_ms: u64) {
        let reduced = crate::preferences::reduced_motion();
        let (snapped_val, should_start) = {
            let mut st = self.state.borrow_mut();
            let eps = st.eps;
            if apply_target(&mut st.spring, target, reduced, eps) {
                if let Some(id) = st.tick_id.take() {
                    id.remove();
                }
                st.last_time_us = None;
                st.start_time_us = None;
                st.delay_us = 0;
                (Some(st.spring.value), false)
            } else {
                st.delay_us = (delay_ms as i64).saturating_mul(1000);
                st.start_time_us = None;
                let start = st.tick_id.is_none();
                if start {
                    st.last_time_us = None;
                }
                (None, start)
            }
        };

        // Call `on_frame` after dropping the RefCell borrow so callbacks can re-enter safely.
        if let Some(val) = snapped_val {
            (self.on_frame)(val);
            return;
        }
        if !should_start {
            return;
        }
        let Some(widget) = self.widget.upgrade() else {
            return;
        };

        let state_ref = self.state.clone();
        let on_frame = self.on_frame.clone();
        let id = widget.add_tick_callback(move |_, clock| {
            let now = clock.frame_time();
            let reduced = crate::preferences::reduced_motion();
            let (emit, done) = {
                let mut st = state_ref.borrow_mut();
                if reduced {
                    st.spring.snap();
                    st.tick_id = None;
                    st.last_time_us = None;
                    st.start_time_us = None;
                    st.delay_us = 0;
                    (Some(st.spring.value), true)
                } else {
                    if st.delay_us > 0 {
                        let start = *st.start_time_us.get_or_insert(now);
                        if now.saturating_sub(start) < st.delay_us {
                            st.last_time_us = Some(now);
                            return glib::ControlFlow::Continue;
                        }
                        st.delay_us = 0;
                    }
                    let dt = match st.last_time_us.replace(now) {
                        Some(prev) => ((now.saturating_sub(prev)) as f64) / 1_000_000.0,
                        None => 1.0 / 60.0,
                    };
                    let val = st.spring.step(dt);
                    let eps = st.eps;
                    if st.spring.is_settled(eps) {
                        st.spring.snap();
                        st.tick_id = None;
                        st.last_time_us = None;
                        st.start_time_us = None;
                        (Some(st.spring.value), true)
                    } else {
                        (Some(val), false)
                    }
                }
            };
            if let Some(val) = emit {
                on_frame(val);
            }
            if done {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
        self.state.borrow_mut().tick_id = Some(id);
    }

    /// Cancels any active animation and jumps immediately to `value`.
    pub fn snap_to(&self, value: f64) {
        {
            let mut st = self.state.borrow_mut();
            if let Some(id) = st.tick_id.take() {
                id.remove();
            }
            st.last_time_us = None;
            st.start_time_us = None;
            st.delay_us = 0;
            st.spring.snap_to(value);
        }
        (self.on_frame)(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_to_settle(mut s: Spring, target: f64, dt: f64) -> (Spring, usize, f64) {
        s.set_target(target);
        let mut max_val = s.value;
        for step in 1..=600 {
            let v = s.step(dt);
            if v > max_val {
                max_val = v;
            }
            if s.is_settled(DEFAULT_EPS) {
                return (s, step, max_val);
            }
        }
        (s, 600, max_val)
    }

    #[test]
    fn all_presets_converge_within_reasonable_time() {
        let presets = [
            Spring::surface_open(0.0),
            Spring::surface_close(0.0),
            Spring::hover(0.0),
            Spring::press(0.0),
            Spring::control(0.0),
            Spring::grid_tile(0.0),
        ];
        for preset in presets {
            let (settled, steps, _) = run_to_settle(preset, 1.0, 1.0 / 60.0);
            assert!(
                settled.is_settled(DEFAULT_EPS),
                "preset {preset:?} did not settle (value={}, vel={})",
                settled.value,
                settled.velocity
            );
            assert!(steps < 120, "preset {preset:?} took {steps} frames");
        }
    }

    #[test]
    fn underdamped_overshoots_and_critically_damped_does_not() {
        let under = Spring::new(400.0, 16.0, 1.0, 0.0);
        let (_, _, max_under) = run_to_settle(under, 1.0, 1.0 / 60.0);
        assert!(max_under > 1.05, "expected overshoot, got {max_under}");

        // Critical damping: c = 2 * sqrt(k * m) = 2 * 20 = 40.
        let critical = Spring::new(400.0, 40.0, 1.0, 0.0);
        let (_, _, max_crit) = run_to_settle(critical, 1.0, 1.0 / 60.0);
        assert!(max_crit <= 1.001, "unexpected overshoot: {max_crit}");
    }

    #[test]
    fn dt_clamping_prevents_instability() {
        let mut s = Spring::press(0.0);
        s.set_target(1.0);
        let v_huge = s.step(10.0);
        assert!(v_huge.is_finite());
        let mut s2 = Spring::press(0.0);
        s2.set_target(1.0);
        let v_max = s2.step(MAX_DT);
        assert!((v_huge - v_max).abs() < 1e-12);

        let before = s.value;
        assert_eq!(s.step(-1.0), before);
        assert_eq!(s.step(f64::NAN), before);
        assert_eq!(s.step(f64::INFINITY), before);
    }

    #[test]
    fn reduced_motion_snaps_immediately() {
        let mut s = Spring::surface_open(0.0);
        assert!(apply_target(&mut s, 1.0, true, DEFAULT_EPS));
        assert_eq!(s.value, 1.0);
        assert_eq!(s.velocity, 0.0);
        assert!(s.is_settled(DEFAULT_EPS));

        let mut s2 = Spring::surface_open(0.0);
        assert!(!apply_target(&mut s2, 1.0, false, DEFAULT_EPS));
        assert_eq!(s2.value, 0.0);
    }

    #[test]
    fn easing_curves_match_endpoints_and_monotonicity() {
        assert_eq!(ease_out_cubic(-0.5), 0.0);
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert_eq!(ease_out_cubic(2.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5);

        assert_eq!(ease_in_out_cubic(-1.0), 0.0);
        assert_eq!(ease_in_out_cubic(0.0), 0.0);
        assert!((ease_in_out_cubic(0.5) - 0.5).abs() < 1e-12);
        assert_eq!(ease_in_out_cubic(1.0), 1.0);
        assert_eq!(ease_in_out_cubic(2.0), 1.0);
        assert!(ease_in_out_cubic(0.25) < 0.25);
        assert!(ease_in_out_cubic(0.75) > 0.75);
    }
}
