//! Signed-in user's gradient preference. The silhouette and clip path
//! always come from the embedded profile icon, never from a home directory.
mod presets;
use super::{preferences, tokens::*, usvg, Area, Frame, Renderer, Transform};
use presets::PRESETS;

pub(super) const PROFILE: &str = include_str!("../../ui/icons/pfp.svg");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Avatar {
    id: &'static str,
    name: &'static str,
    top: u32,
    bottom: u32,
}

impl Default for Avatar {
    fn default() -> Self {
        PRESETS[0]
    }
}

impl Avatar {
    pub const CHOICES: &'static [Self] = &PRESETS;

    pub fn name(self) -> &'static str {
        self.name
    }

    pub fn save(self) -> std::io::Result<()> {
        preferences::save_avatar(self.id)
    }

    // Match parse_settings: a user file replaces system presets, the
    // last nonempty value wins and unknown IDs use the first color.
    pub(super) fn parse(text: &str) -> Self {
        let value = preferences::assignments(text)
            .rev()
            .find_map(|(key, value)| (key == "avatar_color" && !value.is_empty()).then_some(value));
        PRESETS
            .iter()
            .find(|p| Some(p.id) == value)
            .copied()
            .unwrap_or_default()
    }

    fn profile(self) -> Result<usvg::Tree, usvg::Error> {
        let color = |argb: u32| format!("#{:06X}", argb & 0xffffff);
        let blue = Self::default();
        let svg = PROFILE
            .replace(&color(blue.top), &color(self.top))
            .replace(&color(blue.bottom), &color(self.bottom));
        usvg::Tree::from_str(&svg, &usvg::Options::default())
    }
}

impl Renderer {
    // Cache just the current SVG. The idle theme check neither allocates
    // another pixmap nor reads a second copy of the preference file.
    pub(super) fn set_avatar(&mut self, avatar: Avatar) -> bool {
        if avatar == self.avatar {
            return false;
        }
        let Ok(tree) = avatar.profile() else {
            return false;
        };
        self.icons.insert("Profile", super::Icon::new(tree));
        self.avatar = avatar;
        true
    }
}

impl Frame<'_> {
    pub fn avatar(&self) -> Avatar {
        self.renderer.avatar
    }

    /// The same live icon as the Profile sidebar badge, at account size.
    pub fn profile(&mut self, x: f32, y: f32, diameter: f32) {
        if ![x, y, diameter].into_iter().all(f32::is_finite) || diameter <= 0. {
            return;
        }
        let tree = &self.renderer.icons["Profile"].tree;
        let scale = diameter / tree.size().width();
        let t = Transform::from_scale(scale, scale)
            .post_translate(x, y)
            .post_scale(self.scale, self.scale);
        resvg::render(tree, t, &mut self.pixels.as_mut());
    }

    pub fn avatar_swatch(&mut self, area: Area, avatar: Avatar) {
        self.vertical_gradient(
            area,
            R_PILL,
            0.,
            Pair(avatar.top, avatar.top),
            Pair(avatar.bottom, avatar.bottom),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Theme;

    #[test]
    fn desktop_separators_distinguish_avatar_keys_and_ids() {
        let value = Avatar::parse("avatar_color=teal\n\u{a0}avatar_color=coral\n");
        assert_eq!(value.name(), "Teal");
        assert_eq!(
            Avatar::parse("avatar_color=mint\u{2003}"),
            Avatar::default()
        );
    }

    #[test]
    fn last_nonempty_exact_id_wins_and_unknown_falls_back() {
        assert_eq!(
            Avatar::parse("avatar_color=mint\n avatar_color = teal \r\navatar_color=\n").name(),
            "Teal"
        );
        for invalid in [
            "",
            "#avatar_color=coral",
            "avatar_color=Teal",
            "avatar_color=slate\navatar_color=other",
        ] {
            assert_eq!(Avatar::parse(invalid), Avatar::default());
        }
        for a in PRESETS {
            assert_eq!(Avatar::parse(&format!("avatar_color={}", a.id)), a);
        }
    }

    #[test]
    fn every_profile_keeps_the_original_clipped_silhouette_and_gradient() {
        let mut renderer = Renderer::new().unwrap();
        let mut original = None;
        for avatar in PRESETS.into_iter().chain([Avatar::default()]) {
            let changed = avatar != renderer.avatar;
            assert_eq!(renderer.set_avatar(avatar), changed);
            assert!(!renderer.set_avatar(avatar));
            let mut f = renderer.frame(120, 120, 1., Theme::default()).unwrap();
            assert_eq!(f.avatar(), avatar);
            f.profile(0., 0., 60.);
            f.avatar_swatch(Area(60., 0., 60., 60.), avatar);
            let px = |x, y| f.pixels.pixel(x, y).unwrap().demultiply();
            assert_eq!(px(0, 0).alpha(), 0);
            assert_eq!(px(30, 60).alpha(), 0);
            assert!(px(30, 22).green() > 235);
            assert!(px(30, 54).green() > 205);
            // Sample exposed background above the head and below the chin.
            for y in [1, 40] {
                let pixel = px(30, y);
                let swatch = px(90, y);
                assert_eq!(pixel.alpha(), 255);
                let [_, r, g, b] = std::array::from_fn(|i| {
                    let top = f32::from(avatar.top.to_be_bytes()[i]);
                    let bottom = f32::from(avatar.bottom.to_be_bytes()[i]);
                    (top + (bottom - top) * (y as f32 + 0.5) / 60.).round() as u8
                });
                for (a, b, c) in [
                    (pixel.red(), swatch.red(), r),
                    (pixel.green(), swatch.green(), g),
                    (pixel.blue(), swatch.blue(), b),
                ] {
                    assert!(
                        a.abs_diff(b) <= 2 && a.abs_diff(c) <= 2,
                        "{avatar:?} at {y}: {a}, {b}, {c}"
                    );
                }
            }
            if avatar == Avatar::default() {
                assert_eq!(original.get_or_insert_with(|| f.pixels.clone()), &f.pixels);
            }
        }
    }
}
