//! High contrast uses opaque window surfaces and the same ink and fill
//! endpoints as FinnUI. Ordinary rendering keeps the generated pairs intact.
use crate::tokens::*;

pub(super) fn luminance(argb: u32) -> f32 {
    let [_, r, g, b] = argb.to_be_bytes();
    let linear = |v: u8| {
        let v = f32::from(v) / 255.;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}

const PAPER: Pair = Pair(FILL.0, WINDOW_INK.0);
const TEXT: Pair = Pair(WINDOW_INK.0, FILL.1);

// Keep the light/dark contrast ramp aligned with src/ui/finn/tokens.hpp.
// Build the steps from SDK endpoints, including in standalone exports.
fn shade(light: u8, dark: u8) -> Pair {
    Pair(
        PAPER.lerp(TEXT, 1. - f32::from(light) / 255.).0,
        PAPER.lerp(TEXT, f32::from(dark) / 255.).1,
    )
}

pub(super) fn resolve(token: Pair) -> Pair {
    match token {
        BONE | GLASS | SURFACE_CANVAS | WINDOW_GLAZE => PAPER,
        INK | WINDOW_INK | HAIR | HAIR_SOFT | WINDOW_DIVIDER => TEXT,
        TILE | HERO_TINT => shade(242, 24),
        SURFACE_INPUT => shade(255, 18),
        TRACK => shade(90, 110),
        DIM | WINDOW_HINT => shade(15, 240),
        MUTE | WINDOW_CAPTION => shade(45, 210),
        _ => token,
    }
}

fn ratio(fg: u32, bg: u32) -> f32 {
    let a = luminance(fg);
    let b = luminance(bg);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub(super) fn focus(accent: Pair, dark: bool) -> Pair {
    // An arbitrary user swatch can disappear against fields or buttons.
    // Substitute only for rendering and leave the saved swatch untouched.
    if [TILE, SURFACE_INPUT, WINDOW_GLAZE, TILE_ON]
        .iter()
        .any(|&surface| ratio(accent.channel(dark), resolve(surface).channel(dark)) < 3.)
    {
        ON
    } else {
        accent
    }
}

pub(super) fn ring(accent: Pair, dark: bool) -> Pair {
    // A custom swatch can blend into the surrounding window even in
    // normal mode. Adjust only this outline, never the user's fill.
    if [SURFACE_CANVAS, GLASS, SURFACE_INPUT]
        .iter()
        .any(|p| ratio(accent.channel(dark), p.channel(dark)) < 3.)
    {
        ON
    } else {
        accent
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Renderer, Theme};

    #[test]
    fn neutral_levels_match_finnui() {
        for (token, light, dark) in [
            (BONE, 255, 0),
            (INK, 0, 255),
            (HAIR, 0, 255),
            (TILE, 242, 24),
            (SURFACE_INPUT, 255, 18),
            (TRACK, 90, 110),
            (DIM, 15, 240),
            (MUTE, 45, 210),
        ] {
            let gray = |v| u32::from_be_bytes([255, v, v, v]);
            assert_eq!(resolve(token), Pair(gray(light), gray(dark)));
        }
    }

    #[test]
    fn contrast_is_specific_to_the_active_file_and_does_not_change_the_accent() {
        let system = "high_contrast=1\nreduced_motion=1\naccent=#FEFEFE";
        assert!(Theme::from_sources([system], || None).high_contrast);
        for user in ["", "high_contrast=on", "high_contrast=0"] {
            assert!(!Theme::from_sources([system, user], || None).high_contrast);
        }
        let theme = Theme::from_sources([system, "high_contrast=0\nhigh_contrast = yes"], || None);
        assert!(theme.high_contrast && theme.reduced);
        assert_eq!(theme.accent, Some(0xfffefefe));
        assert_eq!(theme.focus(), ON);
        assert_eq!(
            Theme {
                high_contrast: false,
                ..theme
            }
            .focus()
            .0,
            0xfffefefe
        );
    }

    #[test]
    fn focus_ring_keeps_contrast_with_light_and_dark_surfaces() {
        for dark in [true, false] {
            for swatch in [ACCENT, FILL, PAPER, TEXT, SUCCESS, DANGER, SURFACE_CANVAS] {
                let outline = ring(swatch, dark).channel(dark);
                for surface in [SURFACE_CANVAS, GLASS, SURFACE_INPUT] {
                    assert!(ratio(outline, surface.channel(dark)) >= 3.);
                }
            }
        }
    }

    #[test]
    fn text_edges_and_focus_have_contrast_on_native_surfaces() {
        for dark in [false, true] {
            let channel = |token| resolve(token).channel(dark);
            for surface in [WINDOW_GLAZE, TILE, SURFACE_INPUT, TILE_ON, SURFACE_CANVAS] {
                let bg = channel(surface);
                assert_eq!(bg >> 24, 255);
                for text in [WINDOW_INK, WINDOW_HINT, WINDOW_CAPTION, MUTE, DIM] {
                    assert!(ratio(channel(text), bg) >= 7.);
                }
                for edge in [HAIR, HAIR_SOFT, WINDOW_DIVIDER] {
                    assert!(ratio(channel(edge), bg) >= 3.);
                }
                for swatch in [ACCENT, FILL, PAPER, TEXT, SUCCESS, DANGER] {
                    assert!(ratio(focus(swatch, dark).channel(dark), bg) >= 3.);
                }
            }
            assert!(ratio(channel(TRACK), channel(TILE)) >= 3.);
            assert!(ratio(channel(KNOB), channel(TRACK)) >= 3.);
        }
    }

    #[test]
    fn glass_becomes_opaque_in_both_modes_and_corners_stay_clear() {
        let mut renderer = Renderer::new().unwrap();
        for dark in [false, true] {
            for high_contrast in [false, true] {
                let theme = Theme {
                    dark,
                    high_contrast,
                    ..Theme::default()
                };
                let mut frame = renderer.frame(420, 480, 1., theme).unwrap();
                frame.window_glass(420., 480., Some(135.));
                for x in [40, 320] {
                    let px = frame.pixels.pixel(x, 402).unwrap();
                    assert_eq!(px.alpha() == 255, high_contrast);
                }
                assert_eq!(frame.pixels.pixel(0, 0).unwrap().alpha(), 0);
            }
        }
    }
}
