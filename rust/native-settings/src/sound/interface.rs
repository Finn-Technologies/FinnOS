//! Read-only presentation of interface sounds. There is no playback service.
//! No input object enters this module, even when saved choices are available.
use crate::i18n::{self, Language};
#[cfg(feature = "sdk-preferences")]
use finn_native::preferences::sounds::InterfaceSounds;
use finn_native::{tokens::*, Area, Frame};

#[derive(Default)]
pub(super) struct Interface {
    #[cfg(feature = "sdk-preferences")]
    saved: Option<InterfaceSounds>,
}

const TITLES: [&str; 5] = [
    "Alert sound",
    "Alert volume",
    "Play sound on startup",
    "Play UI sound effects",
    "Play feedback when volume is changed",
];

impl Interface {
    pub(super) fn load() -> Self {
        Self {
            #[cfg(feature = "sdk-preferences")]
            saved: InterfaceSounds::load().ok(),
        }
    }

    #[cfg(feature = "sdk-preferences")]
    fn show_status(
        &self,
        f: &mut Frame,
        x: f32,
        w: f32,
        labels: Language,
    ) -> Option<InterfaceSounds> {
        let saved = self.saved?;
        let status = labels.text("System sounds unavailable");
        let sw = f.measure(status, LABEL).ceil();
        let title = f.measure(labels.text("Sound"), SECTION);
        // Allow room for the alert label, two speakers and a 64 px bar.
        if sw + SP_3 + title > w || f.measure(labels.text("Alert volume"), LABEL) + 146. > w {
            return None;
        }
        let y = if x == SP_3 { 49. } else { 43. };
        f.label(
            status,
            x + w - sw,
            i18n::label_center(y, LABEL),
            LABEL,
            sw,
            WINDOW_HINT,
        );
        Some(saved)
    }

    pub(super) fn paint(&self, f: &mut Frame, x: f32, w: f32, labels: Language) {
        const HEIGHT: f32 = 32.;
        f.card(Area(x, 64., w, HEIGHT * TITLES.len() as f32), false);

        // A failed read or a narrow title bar keeps the earlier fallback.
        #[cfg(feature = "sdk-preferences")]
        let saved = self.show_status(f, x, w, labels);

        for (n, source) in TITLES.iter().enumerate() {
            let y = 64. + HEIGHT * (n as f32 + 0.5);
            let text_y = i18n::label_center(y, LABEL);
            let title = labels.text(source);
            let right = x + w - 10.;
            let mut text_value = |value: &str| {
                let width = f.measure(value, LABEL).ceil();
                f.label(value, right - width, text_y, LABEL, width, WINDOW_CAPTION);
                w - width - 30.
            };
            #[cfg(not(feature = "sdk-preferences"))]
            let space = text_value(labels.text("Unavailable"));
            #[cfg(feature = "sdk-preferences")]
            let space = match (saved, n) {
                (None, _) => text_value(labels.text("Unavailable")),
                (Some(settings), 0) => {
                    text_value(labels.text(settings.alert.unwrap_or("Unavailable")))
                }
                (Some(settings), 1) => {
                    let width = f.measure(title, LABEL).ceil();
                    let bar = (w - width - 82.).min(150.);
                    volume(f, right, y, bar, settings.volume);
                    width
                }
                (Some(settings), _) => {
                    let on = [settings.startup, settings.effects, settings.feedback][n - 2];
                    switch(f, right + 3., y, on);
                    w - 58.
                }
            };
            i18n::wrapped(f, title, x + 10., text_y, LABEL, space, WINDOW_HINT);
            if n + 1 < TITLES.len() {
                f.rect(
                    Area(x + 1., y + HEIGHT * 0.5, w - 2., 0.5),
                    0.,
                    WINDOW_DIVIDER,
                    None,
                );
            }
        }
    }
}

#[cfg(feature = "sdk-preferences")]
fn switch(f: &mut Frame, right: f32, y: f32, on: bool) {
    let track = match (on, f.theme.high_contrast) {
        (true, false) => f.theme.focus().scale_alpha(0.48),
        (false, false) => TRACK.scale_alpha(0.56),
        (true, true) => WINDOW_HINT,
        (false, true) => TRACK,
    };
    let knob = if f.theme.high_contrast && f.theme.dark && on {
        TILE
    } else {
        KNOB
    };
    let dx = if on { 16. } else { 28. };
    f.rect(Area(right - 30., y - 9., 30., 18.), R_PILL, track, None);
    f.rect(Area(right - dx, y - 7., 14., 14.), R_PILL, knob, None);
}

#[cfg(feature = "sdk-preferences")]
fn volume(f: &mut Frame, right: f32, y: f32, w: f32, percent: u8) {
    let x = right - w - 25.;
    let top = y - 9.;
    let area = Area(x, top, w, 18.);
    let track = if f.theme.high_contrast || f.theme.dark {
        TRACK
    } else {
        TRACK.scale_alpha(0.4)
    };
    // Use the SDK slider speakers. A reduced SDK may only ship the
    // shell status symbols used by the live output control below.
    if !f.status_icon("volume-slider-min", x - 28., top, 18., WINDOW_CAPTION) {
        f.status_icon("volume-min", x - 26., y - 8., 16., WINDOW_CAPTION);
    }
    if !f.status_icon("volume-slider-max", right - 15., top, 18., WINDOW_CAPTION) {
        f.status_icon("volume-max", right - 14., y - 8., 16., WINDOW_CAPTION);
    }
    f.rect(area, R_PILL, track, None);
    let fill = if f.theme.dark { WINDOW_CAPTION } else { TILE };
    // Clip a full-width pill to leave a flat boundary at the stored level.
    f.viewport(Area(x, top, w * f32::from(percent) / 100., 18.), |layer| {
        layer.rect(Area(0., 0., w, 18.), R_PILL, fill, None);
    });
    f.rect(area, R_PILL, Pair(0, 0), Some(HAIR_SOFT));
}

#[cfg(all(test, feature = "sdk-preferences"))]
mod tests {
    use super::*;
    use crate::sound::Sound;
    use finn_native::{
        window::{Action, Input},
        Renderer, Theme,
    };

    #[test]
    fn alert_volume_uses_slider_silhouettes_and_one_layer_of_caption_ink() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.25, 1.5, 2.] {
            for dark in [false, true] {
                for high_contrast in [false, true] {
                    let theme = Theme {
                        dark,
                        high_contrast,
                        ..Theme::default()
                    };
                    let mut frame = renderer.frame(500, 52, scale, theme).unwrap();
                    volume(&mut frame, 243., 13., 150., 50);
                    // The 18 px speakers start at 40 and 228, each separated
                    // from the bar by 10 px. Only the loud end has waves.
                    let peak = |start: f32, end: f32| {
                        let left = (start * scale).round() as u32;
                        let right = (end * scale).round() as u32;
                        (left..right)
                            .flat_map(|x| (0..52).map(move |y| (x, y)))
                            .map(|(x, y)| frame.pixels.pixel(x, y).unwrap().alpha())
                            .max()
                            .unwrap()
                    };
                    let alpha = theme.color(WINDOW_CAPTION).to_color_u8().alpha();
                    assert_eq!(peak(39., 45.), 0);
                    assert_eq!(peak(46., 53.), alpha);
                    assert_eq!(peak(54., 66.), 0);
                    assert_eq!(peak(220., 228.), 0);
                    assert_eq!(peak(229., 236.), alpha);
                    assert!(peak(242., 246.) > alpha / 2);
                }
            }
        }
    }

    #[test]
    fn alert_bar_loads_its_own_icons_and_has_no_audio_targets() {
        for (scale, dark, high_contrast) in [
            (1., false, false),
            (1.25, true, false),
            (1.5, false, true),
            (2., true, true),
        ] {
            let mut renderer = Renderer::new().unwrap();
            let theme = Theme {
                dark,
                high_contrast,
                ..Theme::default()
            };
            let mut sound = Sound {
                interface: Interface {
                    saved: Some(InterfaceSounds::default()),
                },
                ..Sound::default()
            };
            let mut input = Input::default();
            let mut frame = renderer.frame(1100, 800, scale, theme).unwrap();
            sound.paint(
                &mut frame,
                &mut input,
                (0., 550.),
                false,
                false,
                Language::English,
            );
            for y in [80., 112., 144., 176., 208.] {
                for x in [22., 370., 510., 524.] {
                    assert_eq!(input.hit(x, y), Action::None);
                }
            }
            let red = |x: f32| {
                frame
                    .pixels
                    .pixel((x * scale) as u32, (112. * scale) as u32)
                    .unwrap()
                    .red()
            };
            assert!(red(370.).abs_diff(red(490.)) > 32);
            // The first visit must match a renderer that has already cached
            // both optional status icons for a different audio output.
            let first = frame.pixels;
            let mut warm = renderer.frame(48, 48, scale, theme).unwrap();
            for name in ["volume-min", "volume-max"] {
                warm.status_icon(name, 0., 0., 16., WINDOW_INK);
            }
            let mut frame = renderer.frame(1100, 800, scale, theme).unwrap();
            sound.paint(
                &mut frame,
                &mut Input::default(),
                (0., 550.),
                false,
                false,
                Language::English,
            );
            assert!(first.data() == frame.pixels.data());
        }
    }
}
