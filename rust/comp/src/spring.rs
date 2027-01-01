//! Deterministic `#![no_std]` damped harmonic oscillator springs for compositor
//! window open/close/move/resize and workspace slide animations.
//!
//! The built-in critically damped curves use the closed-form solution. Custom
//! curves retain the substepped integrator without pulling in libm.

const MAX_DT_SECS: f64 = 0.05;
const SUBSTEP_SECS: f64 = 0.004;

/// Physical parameters of a damped spring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpringConfig {
    pub stiffness: f64,
    pub damping: f64,
    pub mass: f64,
}

impl SpringConfig {
    /// Geometry reaches 95% in about 198 ms.
    pub const WINDOW: Self = Self {
        stiffness: 576.0,
        damping: 48.0,
        mass: 1.0,
    };

    /// Opacity leads geometry, reaching 95% in about 132 ms.
    pub const SNAPPY: Self = Self {
        stiffness: 1296.0,
        damping: 72.0,
        mass: 1.0,
    };

    /// Horizontal virtual-desktop slide transition (smooth critically damped).
    pub const WORKSPACE: Self = Self {
        stiffness: 400.0,
        damping: 40.0,
        mass: 1.0,
    };
}

/// Scalar spring state with zero-idle settle detection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub config: SpringConfig,
    pub value: f64,
    pub target: f64,
    pub velocity: f64,
}

impl Spring {
    pub const fn new(config: SpringConfig, initial: f64) -> Self {
        Self {
            config,
            value: initial,
            target: initial,
            velocity: 0.0,
        }
    }

    pub fn set_target(&mut self, target: f64) {
        self.target = target;
    }

    pub fn snap(&mut self, value: f64) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn is_settled(&self, value_eps: f64, vel_eps: f64) -> bool {
        (self.value - self.target).abs() <= value_eps && self.velocity.abs() <= vel_eps
    }

    /// Advances the spring by `dt_secs` (clamped to `[0, 0.05]`).
    /// Returns `true` if still animating, `false` once snapped and settled.
    pub fn step(&mut self, dt_secs: f64, value_eps: f64, vel_eps: f64) -> bool {
        if self.value == self.target && self.velocity == 0.0 {
            return false;
        }
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return !self.is_settled(value_eps, vel_eps);
        }
        let mut remaining = dt_secs.min(MAX_DT_SECS);
        let mass = if self.config.mass > 1e-6 {
            self.config.mass
        } else {
            1.0
        };
        let rate = self.config.damping / (2.0 * mass);
        if rate * rate * mass == self.config.stiffness && (0.0..=40.0).contains(&rate) {
            // [3/3] Padé approximation to exp(-rate * dt / 8), then square
            // three times. The reduced argument is bounded by 0.25.
            let x = rate * remaining / 8.0;
            let even = 120.0 + 12.0 * x * x;
            let odd = x * (60.0 + x * x);
            let mut decay = (even - odd) / (even + odd);
            for _ in 0..3 {
                decay *= decay;
            }
            let offset = self.value - self.target;
            let drift = (self.velocity + rate * offset) * remaining;
            self.value = self.target + (offset + drift) * decay;
            self.velocity = (self.velocity - rate * drift) * decay;
            remaining = 0.0;
        }
        while remaining > 0.0 {
            let h = remaining.min(SUBSTEP_SECS);
            let force = -self.config.stiffness * (self.value - self.target)
                - self.config.damping * self.velocity;
            self.velocity += (force / mass) * h;
            self.value += self.velocity * h;
            remaining -= h;
        }
        if self.is_settled(value_eps, vel_eps) {
            self.snap(self.target);
            false
        } else {
            true
        }
    }
}

/// Complete animated transform for a managed compositor window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WindowMotion {
    pub x: Spring,
    pub y: Spring,
    pub width: Spring,
    pub height: Spring,
    pub opacity: Spring,
    pub scale: Spring,
}

impl WindowMotion {
    pub const fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x: Spring::new(SpringConfig::WINDOW, x),
            y: Spring::new(SpringConfig::WINDOW, y),
            width: Spring::new(SpringConfig::WINDOW, width),
            height: Spring::new(SpringConfig::WINDOW, height),
            opacity: Spring::new(SpringConfig::SNAPPY, 1.0),
            scale: Spring::new(SpringConfig::WINDOW, 1.0),
        }
    }

    /// Configures a smooth entrance animation from slightly scaled-down transparent state.
    pub fn begin_open(&mut self, x: f64, y: f64, width: f64, height: f64, reduced_motion: bool) {
        if reduced_motion {
            self.x.snap(x);
            self.y.snap(y);
            self.width.snap(width);
            self.height.snap(height);
            self.opacity.snap(1.0);
            self.scale.snap(1.0);
            return;
        }
        self.x.snap(x);
        self.y.snap(y + height.min(800.0) * 0.025);
        self.y.set_target(y);
        self.width.snap(width);
        self.height.snap(height);
        self.opacity.snap(0.0);
        self.opacity.set_target(1.0);
        self.scale.snap(0.965);
        self.scale.set_target(1.0);
    }

    /// Configures a smooth exit animation towards transparent scaled-down state.
    pub fn begin_close(&mut self, reduced_motion: bool) {
        if reduced_motion {
            self.opacity.snap(0.0);
            self.scale.snap(0.965);
            return;
        }
        self.opacity.set_target(0.0);
        self.scale.set_target(0.965);
    }

    pub fn minimize(&mut self, bottom: f64, reduced: bool) {
        self.opacity.set_target(0.0);
        self.scale.set_target(0.78);
        self.y.set_target(bottom - self.height.target * 0.5);
        if reduced {
            self.step(0.0, true);
        }
    }

    /// Animates move/resize to a new target frame.
    pub fn set_target_rect(
        &mut self,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
        reduced_motion: bool,
    ) {
        if reduced_motion {
            self.x.snap(x);
            self.y.snap(y);
            self.width.snap(width);
            self.height.snap(height);
            return;
        }
        self.x.set_target(x);
        self.y.set_target(y);
        self.width.set_target(width);
        self.height.set_target(height);
    }

    /// Advances all six window springs. Returns `true` while any channel moves.
    pub fn step(&mut self, dt_secs: f64, reduced_motion: bool) -> bool {
        if reduced_motion {
            self.x.snap(self.x.target);
            self.y.snap(self.y.target);
            self.width.snap(self.width.target);
            self.height.snap(self.height.target);
            self.opacity.snap(self.opacity.target);
            self.scale.snap(self.scale.target);
            return false;
        }
        let mut active = false;
        active |= self.x.step(dt_secs, 0.25, 0.5);
        active |= self.y.step(dt_secs, 0.25, 0.5);
        active |= self.width.step(dt_secs, 0.25, 0.5);
        active |= self.height.step(dt_secs, 0.25, 0.5);
        active |= self.opacity.step(dt_secs, 0.004, 0.01);
        active |= self.scale.step(dt_secs, 0.001, 0.005);
        active
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn motion_matches_across_refresh_rates_and_reversals() {
        for config in [SpringConfig::WINDOW, SpringConfig::SNAPPY, SpringConfig::WORKSPACE] {
            let sample = |hz: usize| {
                let mut s = Spring::new(config, 0.);
                for target in [1000., -200.] {
                    s.set_target(target);
                    for _ in 0..hz / 6 {
                        s.step(1. / hz as f64, 0., 0.);
                    }
                }
                s
            };
            for hz in [30, 90, 120, 144] {
                assert!((sample(hz).value - sample(60).value).abs() < 0.0001);
                assert!((sample(hz).velocity - sample(60).velocity).abs() < 0.001);
            }
        }
    }

    #[test]
    fn spring_converges_and_settles_cleanly() {
        let mut s = Spring::new(SpringConfig::WINDOW, 0.0);
        s.set_target(400.0);
        let mut active = true;
        for _ in 0..180 {
            active = s.step(1.0 / 60.0, 0.25, 0.5);
            if !active {
                break;
            }
        }
        assert!(!active);
        assert_eq!(s.value, 400.0);
        assert_eq!(s.velocity, 0.0);
    }

    #[test]
    fn large_dt_is_clamped_without_exploding() {
        let mut s = Spring::new(SpringConfig::SNAPPY, 0.0);
        s.set_target(100.0);
        s.step(10.0, 0.1, 0.1);
        assert!(s.value.is_finite());
        assert!(s.value > 0.0 && s.value < 120.0);
    }

    #[test]
    fn reduced_motion_snaps_immediately() {
        let mut m = WindowMotion::new(10.0, 20.0, 300.0, 200.0);
        m.set_target_rect(500.0, 120.0, 800.0, 600.0, false);
        assert!(m.step(1.0 / 60.0, false));
        assert!(!m.step(1.0 / 60.0, true));
        assert_eq!(m.x.value, 500.0);
        assert_eq!(m.y.value, 120.0);
        assert_eq!(m.width.value, 800.0);
        assert_eq!(m.height.value, 600.0);
    }

    #[test]
    fn workspace_slide_progresses_monotonically_near_critical() {
        let mut ws = Spring::new(SpringConfig::WORKSPACE, 0.0);
        ws.set_target(1280.0);
        let mut prev = 0.0;
        for _ in 0..120 {
            ws.step(1.0 / 60.0, 0.25, 0.5);
            assert!(ws.value >= prev - 1e-6);
            assert!(ws.value <= 1285.0);
            prev = ws.value;
        }
        assert_eq!(ws.value, 1280.0);
    }
}
