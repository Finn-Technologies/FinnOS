//! Optional shell and control artwork. Keep parsing off the startup path
//! for applications that never show these symbols.
use crate::{tokens::Pair, Frame};
use resvg::usvg;
use std::collections::hash_map::Entry;

const ICONS: &[(&str, &[u8])] = include!(concat!(env!("OUT_DIR"), "/status_icons.rs"));

impl Frame<'_> {
    /// Use a bundled status or control glyph at a logical size. Returns false
    /// when the artwork is unavailable so callers can use a generic icon.
    pub fn status_icon(&mut self, name: &str, x: f32, y: f32, width: f32, ink: Pair) -> bool {
        let Some(&(key, svg)) = ICONS.iter().find(|(key, _)| *key == name) else {
            return false;
        };
        if let Entry::Vacant(entry) = self.renderer.icons.entry(key) {
            let mut options = usvg::Options::default();
            if key.starts_with("volume-slider-") || matches!(key, "chevrons-up-down" | "play") {
                // These controls ship with translucent fills or strokes.
                // Apply the theme opacity only once, including high contrast.
                options.style_sheet = Some("path { fill-opacity: 1; stroke-opacity: 1 }".into());
            }
            let Ok(tree) = usvg::Tree::from_data(svg, &options) else {
                return false;
            };
            entry.insert(crate::Icon::new(tree));
        }
        self.monochrome_icon(key, x, y, width, ink);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tokens::*, Renderer, Theme};

    #[test]
    fn optional_status_icons_are_lazy_bounded_and_tinted() {
        let mut renderer = Renderer::new().unwrap();
        let initial = renderer.icons.len();
        for scale in [1., 1.25, 2.] {
            for dark in [false, true] {
                let mut frame = renderer
                    .frame(
                        96,
                        96,
                        scale,
                        Theme {
                            dark,
                            ..Theme::default()
                        },
                    )
                    .unwrap();
                assert!(!frame.status_icon("../missing", 0., 0., 21., FILL));
                assert!(frame.pixels.data().iter().all(|byte| *byte == 0));
                for &(name, _) in ICONS {
                    frame.pixels.data_mut().fill(0);
                    assert!(frame.status_icon(name, 4., 4., 20., FILL));
                    let mut peak = 0;
                    for (i, pixel) in frame.pixels.pixels().iter().enumerate() {
                        if pixel.alpha() > 0 {
                            let bounds = (4. * scale) as usize..(24. * scale) as usize;
                            assert!(
                                bounds.contains(&(i % 96)) && bounds.contains(&(i / 96)),
                                "{name}"
                            );
                            assert_eq!(pixel.red(), pixel.alpha(), "{name}");
                            peak = peak.max(pixel.alpha());
                        }
                    }
                    assert!(peak > 100, "{name}");
                }
                assert_eq!(frame.renderer.icons.len(), initial + ICONS.len());
            }
        }
    }
}
