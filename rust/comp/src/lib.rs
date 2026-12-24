//! Compositor policy for an immutable scene snapshot. The compositor must
//! assign roles, resolve output geometry and verify lock ownership before use.
#![no_std]
#![forbid(unsafe_code)]

pub mod blur;
pub mod spring;

use core::num::NonZeroU64;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[repr(u8)]
pub enum SceneLayer {
    Background,
    LayerBackground,
    LayerBottom,
    Toplevels,
    LayerTop,
    Fullscreen,
    LayerOverlay,
    SessionLock,
}

impl SceneLayer {
    pub const fn z_base(self) -> u16 {
        self as u16 * 1000
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Background => "background",
            Self::LayerBackground => "layer-background",
            Self::LayerBottom => "layer-bottom",
            Self::Toplevels => "toplevels",
            Self::LayerTop => "layer-top",
            Self::Fullscreen => "fullscreen",
            Self::LayerOverlay => "layer-overlay",
            Self::SessionLock => "session-lock",
        }
    }

    /// Drawing and pointer dispatch must resolve every tie the same way.
    pub fn priority(self, focused: bool, index: usize) -> (Self, bool, usize) {
        (self, focused, index)
    }

    pub fn accepts_input(self, locked: bool) -> bool {
        if locked {
            self == Self::SessionLock
        } else {
            self != Self::Background
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    fn contains(self, x: f64, y: f64) -> bool {
        let dx = x - self.x as f64;
        let dy = y - self.y as f64;
        dx >= 0. && dy >= 0. && dx < self.width as f64 && dy < self.height as f64
    }
}

#[derive(Clone, Copy)]
pub struct Surface<'a> {
    pub id: NonZeroU64,
    pub layer: SceneLayer,
    /// Fullscreen surfaces use the assigned output's bounds.
    pub frame: Rect,
    /// Resolved xdg window geometry in surface coordinates.
    pub content: Rect,
    pub title_height: u32,
    /// None means unrestricted. An explicitly empty region passes through.
    pub input_region: Option<&'a [Rect]>,
    /// None means visible on every desktop.
    pub desktop: Option<u32>,
    pub mapped: bool,
    pub minimized: bool,
    pub focused: bool,
}

#[derive(Debug, PartialEq)]
pub enum Target {
    Decoration,
    Client { x: f64, y: f64 },
}

impl Surface<'_> {
    fn target(&self, x: f64, y: f64) -> Option<Target> {
        let f = self.frame;
        if !f.contains(x, y) {
            return None;
        }
        let dy = y - f.y as f64 - self.title_height as f64;
        if dy < 0. {
            return Some(Target::Decoration);
        }
        let c = self.content;
        if c.width == 0 || c.height == 0 {
            return None;
        }
        let x = c.x as f64 + (x - f.x as f64) * c.width as f64 / f.width as f64;
        let y = c.y as f64 + dy * c.height as f64 / (f.height - self.title_height) as f64;
        if let Some(region) = self.input_region {
            if !region.iter().any(|r| r.contains(x, y)) {
                return None;
            }
        }
        Some(Target::Client { x, y })
    }
}

/// Surfaces are supplied bottom to top. Layer precedence must survive any
/// number of clients, even when the legacy 1000-slot Z range overflows.
pub fn hit_test(
    stack: &[Surface<'_>],
    desktop: u32,
    locked: bool,
    x: f64,
    y: f64,
) -> Option<(NonZeroU64, Target)> {
    let mut best = None;
    let mut hit = None;
    for (i, s) in stack.iter().enumerate() {
        if !s.layer.accepts_input(locked)
            || !s.mapped
            || s.minimized
            || s.desktop.is_some_and(|d| d != desktop)
        {
            continue;
        }
        let priority = s.layer.priority(s.focused, i);
        if best.is_some_and(|p| p >= priority) {
            continue;
        }
        if let Some(target) = s.target(x, y) {
            best = Some(priority);
            hit = Some((s.id, target));
        }
    }
    hit
}

#[cfg(test)]
mod tests {
    use super::*;
    use SceneLayer::*;

    fn surface(id: u64, layer: SceneLayer) -> Surface<'static> {
        let frame = Rect {
            x: 0,
            y: 0,
            width: 200,
            height: 100,
        };
        Surface {
            id: NonZeroU64::new(id).unwrap(),
            layer,
            frame,
            content: frame,
            title_height: 0,
            input_region: None,
            desktop: None,
            mapped: true,
            minimized: false,
            focused: false,
        }
    }
    fn pick(stack: &[Surface<'_>], locked: bool) -> Option<u64> {
        hit_test(stack, 1, locked, 50., 40.).map(|(id, _)| id.get())
    }
    #[test]
    fn lock_never_falls_through() {
        let app = surface(1, Toplevels);
        let mut lock = surface(2, SessionLock);
        assert_eq!(pick(&[app], true), None);
        assert_eq!(pick(&[lock, app], true), Some(2));
        lock.input_region = Some(&[]);
        assert_eq!(pick(&[lock, app], true), None);
        assert_eq!(pick(&[surface(3, Background)], false), None);
    }
    #[test]
    fn focus_wins_within_arbitrarily_large_layers() {
        let mut stack = [surface(1, Toplevels); 1600];
        stack[0] = surface(2, Toplevels);
        stack[0].focused = true;
        assert_eq!(pick(&stack, false), Some(2));
    }
    #[test]
    fn focus_cannot_cross_layers() {
        let mut stack = [surface(1, Toplevels); 1600];
        stack[1599].focused = true;
        stack[0] = surface(2, LayerTop);
        assert_eq!(pick(&stack, false), Some(2));
        stack[1] = surface(3, Fullscreen);
        assert_eq!(pick(&stack, false), Some(3));
    }
    #[test]
    fn desktop_and_visibility() {
        let mut a = surface(1, Toplevels);
        let b = surface(2, Toplevels);
        assert_eq!(pick(&[a, b], false), Some(2));
        a.focused = true;
        assert_eq!(pick(&[a, b], false), Some(1));
        a.desktop = Some(2);
        assert_eq!(pick(&[a, b], false), Some(2));
        a.desktop = Some(1);
        a.minimized = true;
        assert_eq!(pick(&[a, b], false), Some(2));
        a.minimized = false;
        a.mapped = false;
        assert_eq!(pick(&[a, b], false), Some(2));
    }
    #[test]
    fn scaled_mask_and_decoration() {
        let mut overlay = surface(2, LayerOverlay);
        overlay.title_height = 20;
        overlay.content = Rect {
            x: 10,
            y: 15,
            width: 100,
            height: 40,
        };
        let mask = [Rect {
            x: 35,
            y: 25,
            width: 1,
            height: 1,
        }];
        overlay.input_region = Some(&mask);
        let stack = [surface(1, Toplevels), overlay];
        let at = |x, y| hit_test(&stack, 1, false, x, y);
        assert_eq!(
            at(50., 40.),
            Some((overlay.id, Target::Client { x: 35., y: 25. }))
        );
        assert_eq!(at(52., 40.).unwrap().0, stack[0].id);
        assert_eq!(at(50., 19.), Some((overlay.id, Target::Decoration)));
        assert_eq!(at(200., 40.), None);
        assert_eq!(at(50., 100.), None);
        assert_eq!(at(f64::NAN, 0.), None);
    }
}
