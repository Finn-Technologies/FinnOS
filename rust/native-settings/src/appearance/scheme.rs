//! Miniature desktop and window inspired by the Settings theme chooser.
//! Resolve each sample against its own scheme, even in the opposite mode.
use finn_native::{tokens::*, window::Input, Area, Frame};

const WIDTH: f32 = 56.;
const HEIGHT: f32 = 36.;

fn preview(f: &mut Frame, x: f32, y: f32, dark: bool) {
    let sample = |token: Pair| {
        let color = token.channel(dark);
        Pair(color, color)
    };
    let desktop = Area(x, y, WIDTH, HEIGHT);
    let glass = sample(GLASS);
    let edge = Some(WINDOW_DIVIDER);
    if f.theme.high_contrast {
        f.rect(desktop, R_XS, sample(SURFACE_CANVAS), edge);
    } else {
        let blue = sample(NETWORK_BADGE);
        f.vertical_gradient(
            desktop,
            R_XS,
            0.,
            glass.lerp(blue, if dark { 0.06 } else { 0.12 }),
            glass.lerp(blue, 0.4),
        );
        f.rect(desktop, R_XS, glass.scale_alpha(0.), edge);
    }
    // A title bar and three indicators echo the window in the Qt preview.
    let window = Area(x + 17., y + 11., 39., 25.);
    let body = sample(TILE);
    let bar = sample(SURFACE_INPUT);
    f.rect(window, R_XS, body, edge);
    f.rect(Area(window.0, window.1, window.2, SP_2), R_XS, bar, None);
    f.rect(
        Area(window.0, window.1 + SP_1, window.2, SP_1),
        0.,
        bar,
        None,
    );
    for (n, color) in [DANGER, WARNING, SUCCESS].into_iter().enumerate() {
        f.rect(
            Area(window.0 + 5. + n as f32 * SP_2, window.1 + 14., 5., 5.),
            R_PILL,
            sample(color),
            None,
        );
    }
    f.rect(
        Area(x + SP_1, y + SP_1, SP_5, 6.),
        R_PILL,
        f.theme.focus(),
        edge,
    );
}

pub(super) fn button(f: &mut Frame, i: &mut Input, a: Area, dark: bool, label: &str, busy: bool) {
    let id = if dark { super::DARK } else { super::LIGHT };
    let selected = f.theme.dark == dark;
    let ink = i.button_surface(f, a, id, selected, !busy);
    let available = a.2 - WIDTH - SP_3 - SP_4;
    let size = if f.measure(label, BODY) <= available {
        BODY
    } else {
        LABEL
    };
    let width = f.measure(label, size).min(available);
    let x = (a.0 + (a.2 - WIDTH - SP_3 - width) / 2.).round();
    let center = a.1 + a.3 * 0.5;
    if selected {
        // Keep a visible choice even when the user's accent matches TILE.
        f.rect(
            Area(
                x - SP_HALF,
                center - HEIGHT * 0.5 - SP_HALF,
                WIDTH + SP_1,
                HEIGHT + SP_1,
            ),
            R_SM,
            ink,
            None,
        );
    }
    preview(f, x, center - HEIGHT * 0.5, dark);
    f.label(label, x + WIDTH + SP_3, center, size, available, ink);
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn both_samples_keep_their_scheme_and_follow_the_current_accent() {
        let mut renderer = Renderer::new().unwrap();
        for dark in [false, true] {
            for scale in [1., 1.25, 2.] {
                let mut f = renderer
                    .frame(
                        256,
                        96,
                        scale,
                        Theme {
                            dark,
                            accent: Some(WARNING.0),
                            ..Theme::default()
                        },
                    )
                    .unwrap();
                preview(&mut f, 4., 4., false);
                preview(&mut f, 68., 4., true);
                let color = |x: f32, y: f32| {
                    let p = f
                        .pixels
                        .pixel((x * scale) as u32, (y * scale) as u32)
                        .unwrap();
                    u32::from_be_bytes([p.alpha(), p.red(), p.green(), p.blue()])
                };
                for (x, tile) in [(4., TILE.0), (68., TILE.1)] {
                    assert_eq!(color(x + 10., 11.), WARNING.0);
                    assert_eq!(color(x + 48., 30.), tile);
                    assert_ne!(color(x + 8., 17.), color(x + 8., 35.));
                }
            }
        }
    }
}
