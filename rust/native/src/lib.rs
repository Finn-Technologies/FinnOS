//! Logical-pixel controls for CPU-rendered FinnOS clients.
#![deny(unsafe_code)]
mod avatar;
pub use avatar::Avatar;
mod bidi;
pub mod compatibility;
mod contrast;
mod emoji;
mod font;
mod glass;
mod glyph;
pub mod grapheme;
mod panel;
pub mod preferences;
mod thumbnail;
pub use thumbnail::Thumbnail;
mod schedule;
mod status;
mod symbol;
#[cfg(target_os = "linux")]
mod wayland;
use resvg::{tiny_skia::*, usvg};
use rustybuzz::{ttf_parser::OutlineBuilder, Face};
use std::collections::HashMap;
/// The installed assistant entry point shared with FinnUI.
pub const ASSISTANT_BINARY: &str = env!("kDeepSystemBinary");

pub mod tokens {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Pair(pub u32, pub u32);
    impl Pair {
        pub fn channel(self, dark: bool) -> u32 {
            if dark {
                self.1
            } else {
                self.0
            }
        }
        pub fn scale_alpha(self, factor: f32) -> Self {
            Self(
                scale_argb_alpha(self.0, factor),
                scale_argb_alpha(self.1, factor),
            )
        }
        pub fn lerp(self, other: Self, t: f32) -> Self {
            Self(lerp_argb(self.0, other.0, t), lerp_argb(self.1, other.1, t))
        }
        pub fn is_transparent(self) -> bool {
            (self.0 >> 24) == 0 && (self.1 >> 24) == 0
        }
    }
    fn scale_argb_alpha(argb: u32, factor: f32) -> u32 {
        let [a, r, g, b] = argb.to_be_bytes();
        let f = if factor.is_finite() {
            factor.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let a = (f32::from(a) * f).round() as u8;
        u32::from_be_bytes([a, r, g, b])
    }
    fn lerp_argb(from: u32, to: u32, t: f32) -> u32 {
        let t = if t.is_finite() {
            t.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let a = from.to_be_bytes();
        let b = to.to_be_bytes();
        let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
        u32::from_be_bytes([
            mix(a[0], b[0]),
            mix(a[1], b[1]),
            mix(a[2], b[2]),
            mix(a[3], b[3]),
        ])
    }
    include!(concat!(env!("OUT_DIR"), "/tokens.rs"));
}
use tokens::*;

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Theme {
    pub dark: bool,
    pub reduced: bool,
    pub high_contrast: bool,
    pub accent: Option<u32>,
}
impl Theme {
    pub fn load() -> Self {
        Self::sample().0
    }
    fn sample() -> (Self, Avatar, Option<schedule::Daily>) {
        let user = preferences::user_path();
        let mut avatar = Avatar::default();
        let sources = [Some(std::path::PathBuf::from(env!("kSettingsPath"))), user]
            .into_iter()
            .flatten()
            .filter_map(|p| std::fs::read_to_string(p).ok())
            .inspect(|text| avatar = Avatar::parse(text));
        let (mut theme, daily) = Self::with_schedule(sources, schedule::local_minute);
        if matches!(
            std::env::var("FINN_REDUCED_MOTION").as_deref(),
            Ok(v) if {
                let v = v.trim();
                !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false")
            }
        ) {
            theme.reduced = true;
        }
        (theme, avatar, daily)
    }
    #[cfg(test)]
    fn from_sources(
        sources: impl IntoIterator<Item = impl AsRef<str>>,
        now: impl FnOnce() -> Option<u16>,
    ) -> Self {
        Self::with_schedule(sources, now).0
    }
    fn with_schedule(
        sources: impl IntoIterator<Item = impl AsRef<str>>,
        now: impl FnOnce() -> Option<u16>,
    ) -> (Self, Option<schedule::Daily>) {
        let mut theme = Self::default();
        let mut schedule = None;
        for data in sources {
            // Preserve SDK fallback colors and motion. Like the installed
            // desktop, take contrast and the schedule from the most specific file.
            theme.high_contrast = false;
            theme.merge(data.as_ref());
            schedule = Some(schedule::Daily::parse(data.as_ref(), schedule::DARK));
        }
        if let Some(schedule) = schedule {
            theme.dark = schedule.resolve(theme.dark, now);
        }
        (theme, schedule.filter(|d| d.enabled))
    }
    fn merge(&mut self, data: &str) {
        for (key, v) in preferences::assignments(data) {
            let enabled = matches!(v, "true" | "TRUE" | "1" | "yes" | "on");
            match key {
                "dark" => self.dark = enabled,
                "high_contrast" => self.high_contrast = matches!(v, "true" | "TRUE" | "1" | "yes"),
                "reduced_motion" => self.reduced = enabled,
                "accent"
                    if v.starts_with('#')
                        && v.len() == 7
                        && v[1..].bytes().all(|c| c.is_ascii_hexdigit()) =>
                {
                    self.accent = Some(0xff000000 | u32::from_str_radix(&v[1..], 16).unwrap())
                }
                _ => {}
            }
        }
    }
    pub fn color(self, p: Pair) -> Color {
        let p = if self.high_contrast {
            contrast::resolve(p)
        } else {
            p
        };
        let [a, r, g, b] = p.channel(self.dark).to_be_bytes();
        Color::from_rgba8(r, g, b, a)
    }
    /// Use the SDK's contrasting outline for custom controls as well.
    pub fn focus_ring(self) -> Pair {
        contrast::ring(self.focus(), self.dark)
    }
    pub fn focus(self) -> Pair {
        let accent = self.accent.map_or(ACCENT, |v| Pair(v, v));
        if self.high_contrast {
            contrast::focus(accent, self.dark)
        } else {
            accent
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area(pub f32, pub f32, pub f32, pub f32);
impl Area {
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.0 && y >= self.1 && x < self.0 + self.2 && y < self.1 + self.3
    }
    fn path(self, radius: f32) -> Path {
        let Area(x, y, w, h) = self;
        let r = radius.min(w * 0.5).min(h * 0.5);
        let mut p = PathBuilder::new();
        // Cubic control points for circular quarter arcs.
        let k = r * 0.5522848;
        p.move_to(x + r, y);
        p.line_to(x + w - r, y);
        p.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
        p.line_to(x + w, y + h - r);
        p.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
        p.line_to(x + r, y + h);
        p.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
        p.line_to(x, y + r);
        p.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
        p.close();
        p.finish().unwrap()
    }
}
#[derive(Default)]
struct Outline(PathBuilder);
impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y)
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y)
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.0.quad_to(a, b, x, y)
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.0.cubic_to(a, b, c, d, x, y)
    }
    fn close(&mut self) {
        self.0.close()
    }
}

struct Icon {
    tree: usvg::Tree,
    tinted: Option<TintedIcon>,
    symbol: Option<symbol::Raster>,
}

impl Icon {
    fn new(tree: usvg::Tree) -> Self {
        Self {
            tree,
            tinted: None,
            symbol: None,
        }
    }
}

struct TintedIcon {
    scale: f32,
    ink: ColorU8,
    pixels: Pixmap,
}

pub struct Renderer {
    primary: font::Primary,
    avatar: Avatar,
    dark_schedule: Option<schedule::Daily>,
    icons: HashMap<&'static str, Icon>,
    glyphs: HashMap<(&'static str, u16), Option<Path>>,
    coverage: glyph::Cache,
    panels: panel::Cache,
    emoji: emoji::Cache,
    glass: Option<glass::Glass>,
}
impl Renderer {
    pub fn new() -> Result<Self, String> {
        let face = Face::from_slice(
            include_bytes!("../../../assets/fonts/FixelDisplay/FixelDisplay-Regular.otf"),
            0,
        )
        .ok_or("Invalid Fixel Display Regular")?;
        let mut icons = HashMap::new();
        macro_rules! assets { ($($name:literal),*)=>{$(
            let svg=include_bytes!(concat!("../../ui/assets/",$name,".svg"));
            let tree=usvg::Tree::from_data(svg,&usvg::Options::default()).map_err(|e|format!("{}: {e}",$name))?;
            icons.insert($name,Icon::new(tree));
        )*};}
        assets!(
            "Expand",
            "Minimise",
            "X",
            "Light",
            "Search2",
            "Wifi1",
            "Wifi2",
            "Bluetooth",
            "Globe",
            "Cog",
            "SwatchBook",
            "SunDim",
            "Volume3"
        );
        let artwork: &[(&str, &[u8])] = &[
            (
                "Info",
                include_bytes!("../../../assets/icons/shell/info.svg"),
            ),
            (
                "Language",
                include_bytes!("../../ui/icons/language-skill.svg"),
            ),
            ("Profile", avatar::PROFILE.as_bytes()),
            (
                "ChevronRight",
                include_bytes!("../../ui/icons/chevron-right.svg"),
            ),
            ("Power", include_bytes!("../../ui/icons/power.svg")),
            #[cfg(has_folder_icon)]
            (
                "Folder",
                include_bytes!("../../../assets/icons/shell/folder.svg"),
            ),
            (
                "Intelligence",
                include_bytes!("../../../assets/icons/apps/deepsystem.svg"),
            ),
        ];
        for &(name, svg) in artwork {
            let tree = usvg::Tree::from_data(svg, &usvg::Options::default())
                .map_err(|e| format!("{name}: {e}"))?;
            icons.insert(name, Icon::new(tree));
        }
        Ok(Self {
            primary: font::Primary::new(face),
            avatar: Avatar::default(),
            dark_schedule: None,
            icons,
            glyphs: HashMap::new(),
            coverage: glyph::Cache::default(),
            panels: panel::Cache::default(),
            emoji: emoji::Cache::default(),
            glass: None,
        })
    }
    pub fn frame(
        &mut self,
        width: u32,
        height: u32,
        scale: f32,
        theme: Theme,
    ) -> Option<Frame<'_>> {
        self.frame_with(Pixmap::new(width, height)?, scale, theme)
    }
    pub fn frame_with(&mut self, pixels: Pixmap, scale: f32, theme: Theme) -> Option<Frame<'_>> {
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        Some(Frame {
            renderer: self,
            pixels,
            theme,
            scale,
            window_radius: R_LG,
            repaint: false,
            canvas_kind: None,
        })
    }
}
pub struct Frame<'a> {
    renderer: &'a mut Renderer,
    pub pixels: Pixmap,
    pub theme: Theme,
    scale: f32,
    window_radius: f32,
    repaint: bool,
    canvas_kind: Option<glass::Canvas>,
}
impl Frame<'_> {
    /// The enabled dark appearance schedule sampled with this window's
    /// theme. Its hours stay in local time even across midnight.
    pub fn dark_schedule(&self) -> Option<preferences::display::Daily> {
        self.renderer.dark_schedule
    }

    fn transform(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }

    /// Draw in local coordinates on a transparent layer clipped to the
    /// given viewport. Return false if there is no drawable region.
    pub fn viewport(&mut self, area: Area, paint: impl FnOnce(&mut Frame)) -> bool {
        let Area(x, y, w, h) = area;
        if ![x, y, w, h].into_iter().all(f32::is_finite) || x < 0. || y < 0. || w <= 0. || h <= 0. {
            return false;
        }
        let px = |v: f32| (v * self.scale).round() as u32;
        let (left, top) = (px(x), px(y));
        let right = px(x + w).min(self.pixels.width());
        let bottom = px(y + h).min(self.pixels.height());
        if left >= right || top >= bottom {
            return false;
        }
        let Some(mut layer) =
            self.renderer
                .frame(right - left, bottom - top, self.scale, self.theme)
        else {
            return false;
        };
        paint(&mut layer);
        self.pixels.draw_pixmap(
            left as i32,
            top as i32,
            layer.pixels.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        true
    }

    pub fn rect(&mut self, area: Area, r: f32, fill: Pair, edge: Option<Pair>) {
        self.panel(area, r, fill, edge, panel::Style::Rect);
    }

    /// Keep a half-pixel outline inside its fill. High contrast retains
    /// the full centered stroke used for ordinary controls.
    pub fn inset_rect(&mut self, area: Area, r: f32, fill: Pair, edge: Option<Pair>) {
        if self.theme.high_contrast || area.2 <= 1. || area.3 <= 1. {
            self.rect(area, r, fill, edge);
        } else {
            self.panel(area, r, fill, edge, panel::Style::Inset);
        }
    }

    fn panel(&mut self, area: Area, r: f32, fill: Pair, edge: Option<Pair>, style: panel::Style) {
        let fill_color = self.theme.color(fill);
        let edge_color = edge
            .map(|e| self.theme.color(e))
            .filter(|c| c.alpha() > 0.0);
        if fill_color.alpha() <= 0.0 && edge_color.is_none() {
            return;
        }
        let shape = if self.repaint {
            panel::Shape::new(
                &self.pixels,
                area,
                r,
                self.scale,
                fill_color,
                edge_color,
                self.theme.high_contrast,
            )
            .map(|shape| shape.styled(style))
        } else {
            None
        };
        if let Some(shape) = &shape {
            if self.renderer.panels.restore(shape, &mut self.pixels) {
                return;
            }
        }
        let path = area.path(r);
        let mut paint = Paint::default();
        if style == panel::Style::Hero {
            self.vertical_gradient(area, r, 0.5, fill, HERO_TINT);
        } else if fill_color.alpha() > 0.0 {
            paint.set_color(fill_color);
            self.pixels
                .fill_path(&path, &paint, FillRule::Winding, self.transform(), None);
        }
        if let Some(edge_color) = edge_color {
            paint.set_color(edge_color);
            if style == panel::Style::Rect {
                self.pixels.stroke_path(
                    &path,
                    &paint,
                    &Stroke {
                        width: if self.theme.high_contrast { 1. } else { 0.5 },
                        ..Default::default()
                    },
                    self.transform(),
                    None,
                );
            } else {
                // A centered subpixel stroke leaks into the space between
                // controls. Fill the inner half-pixel over the finished surface.
                let Area(x, y, w, h) = area;
                let inside = Area(x + 0.5, y + 0.5, w - 1., h - 1.);
                let mut ring = PathBuilder::new();
                ring.push_path(&path);
                ring.push_path(&inside.path((r - 0.5).max(0.)));
                self.pixels.fill_path(
                    &ring.finish().unwrap(),
                    &paint,
                    FillRule::EvenOdd,
                    self.transform(),
                    None,
                );
            }
        }
        if let Some(shape) = shape {
            self.renderer.panels.capture(shape, &self.pixels);
        }
    }
    /// Fill a rounded surface from top to bottom. The first color extends
    /// to `start` (a fraction of the height), then blends into the second.
    pub fn vertical_gradient(
        &mut self,
        area: Area,
        radius: f32,
        start: f32,
        top: Pair,
        bottom: Pair,
    ) {
        if area.2 <= 0.
            || area.3 <= 0.
            || !(0.0..1.0).contains(&start)
            || ![area.0, area.1, area.0 + area.2, area.1 + area.3, radius]
                .into_iter()
                .all(f32::is_finite)
        {
            return;
        }
        let Some(shader) = LinearGradient::new(
            Point::from_xy(0., area.1 + area.3 * start),
            Point::from_xy(0., area.1 + area.3),
            vec![
                GradientStop::new(0., self.theme.color(top)),
                GradientStop::new(1., self.theme.color(bottom)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return;
        };
        self.pixels.fill_path(
            &area.path(radius.max(0.)),
            &Paint {
                shader,
                ..Default::default()
            },
            FillRule::Winding,
            self.transform(),
            None,
        );
    }
    fn paint_layer(
        &mut self,
        area: Area,
        opacity: f32,
        zoom: f32,
        draw: impl FnOnce(&mut Frame, Area),
    ) {
        if opacity <= 0. {
            return;
        }
        if opacity >= 1. && zoom == 1. {
            draw(self, area);
            return;
        }
        // Composite the card, ink, border and shadow together. Fading
        // individual colors would expose the backing layers under text.
        let Area(x, y, w, h) = area;
        let scale = self.scale;
        let Some(mut layer) = self.renderer.frame(
            (w * scale).ceil() as u32,
            (h * scale).ceil() as u32,
            scale,
            self.theme,
        ) else {
            draw(self, area);
            return;
        };
        draw(&mut layer, Area(0., 0., w, h));
        self.pixels.draw_pixmap(
            0,
            0,
            layer.pixels.as_ref(),
            &PixmapPaint {
                opacity,
                quality: FilterQuality::Bilinear,
                ..Default::default()
            },
            Transform::from_scale(zoom, zoom).post_translate(x * scale, y * scale),
            None,
        );
    }

    pub fn card(&mut self, area: Area, hero: bool) {
        if hero && !self.theme.high_contrast && area.2 > 1. && area.3 > 1. {
            self.panel(area, R_SM, TILE, Some(HAIR_SOFT), panel::Style::Hero);
        } else {
            self.inset_rect(area, R_SM, TILE, Some(HAIR_SOFT));
        }
    }
    pub fn window_glass(&mut self, width: f32, height: f32, detail: Option<f32>) {
        if !self.glass_on_canvas(width, height, detail) {
            self.paint_glass(width, height, detail);
        }
    }

    fn paint_glass(&mut self, width: f32, height: f32, detail: Option<f32>) {
        let area = Area(0., 0., width, height);
        let r = self.window_radius;
        self.rect(area, r, WINDOW_GLAZE, None);
        if let Some(start) = detail {
            // The second glaze must share both outer corner arcs with the first.
            let mut path = PathBuilder::new();
            let k = r * 0.5522848;
            path.move_to(start, 0.);
            path.line_to(width - r, 0.);
            path.cubic_to(width - r + k, 0., width, r - k, width, r);
            path.line_to(width, height - r);
            path.cubic_to(
                width,
                height - r + k,
                width - r + k,
                height,
                width - r,
                height,
            );
            path.line_to(start, height);
            path.close();
            let shape = if start > 0. {
                path.finish().unwrap()
            } else {
                area.path(r)
            };
            let mut paint = Paint::default();
            paint.set_color(self.theme.color(WINDOW_GLAZE));
            self.pixels
                .fill_path(&shape, &paint, FillRule::Winding, self.transform(), None);
            if start > 0. {
                self.rect(Area(start, 0., 0.5, height), 0., WINDOW_DIVIDER, None)
            }
        }
    }
    pub fn has_icon(&self, name: &str) -> bool {
        self.renderer.icons.contains_key(name)
    }
    pub fn icon(&mut self, name: &str, x: f32, y: f32) {
        let icon = self
            .renderer
            .icons
            .get_mut(name)
            .expect("unknown embedded icon");
        let size = icon.tree.size();
        let factor = match name {
            "Language" | "Power" => 21. / size.width(),
            "Profile" | "Intelligence" => 26. / size.width(),
            _ => 1.,
        };
        // Use the original SVG alpha as a mask for the selected ink.
        let mask = match name {
            "Folder" => Some(self.theme.focus()),
            "Language" | "Power" => Some(FILL),
            "Search2" | "Light" | "Expand" | "Minimise" | "X" if self.theme.dark => {
                Some(WINDOW_INK)
            }
            _ => None,
        };
        let flip = name == "Volume3";
        if symbol::ARTWORK.contains(&name)
            && icon.small_symbol(
                &mut self.pixels,
                (x, y),
                self.scale,
                flip,
                mask.map(|token| self.theme.color(token).to_color_u8()),
            )
        {
            return;
        }
        if let Some(token) = mask {
            self.monochrome_icon(name, x, y, size.width() * factor, token);
            return;
        }
        let h = size.height() * factor;
        let t = Transform::from_scale(factor, if flip { -factor } else { factor })
            .post_translate(x, if flip { y + h } else { y })
            .post_scale(self.scale, self.scale);
        resvg::render(&icon.tree, t, &mut self.pixels.as_mut());
    }
    /// Tint the original SVG alpha mask at a logical width, preserving its
    /// proportions. The destination bounds also limit temporary storage.
    pub fn monochrome_icon(&mut self, name: &str, x: f32, y: f32, width: f32, token: Pair) {
        let Some(Icon { tree, tinted, .. }) = self.renderer.icons.get_mut(name) else {
            return;
        };
        let size = tree.size();
        let scale = self.scale * (width / size.width());
        let w = (size.width() * scale).ceil() as u32;
        let h = (size.height() * scale).ceil() as u32;
        if w > self.pixels.width() || h > self.pixels.height() || !x.is_finite() || !y.is_finite() {
            return;
        }
        let ink = self.theme.color(token).to_color_u8();
        let mut draw = |glyph: &Pixmap| {
            self.pixels.draw_pixmap(
                (x * self.scale).round() as i32,
                (y * self.scale).round() as i32,
                glyph.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        };
        // Fractional widths can round to the same pixel bounds yet have
        // different edge coverage. Match the exact SVG transform.
        if let Some(hit) = tinted.as_ref() {
            if hit.scale == scale && hit.ink == ink {
                draw(&hit.pixels);
                return;
            }
        }
        let Some(mut glyph) = Pixmap::new(w, h) else {
            return;
        };
        resvg::render(
            tree,
            Transform::from_scale(scale, scale),
            &mut glyph.as_mut(),
        );
        symbol::tint(&mut glyph, ink);
        draw(&glyph);
        // Keep one small rendering per embedded symbol. Larger requests
        // must not pin a window-sized surface after the draw completes.
        if w <= 64 && h <= 64 {
            *tinted = Some(TintedIcon {
                scale,
                ink,
                pixels: glyph,
            });
        }
    }
    pub fn measure(&self, text: &str, size: f32) -> f32 {
        font::shape(&self.renderer.primary, text).width(size)
    }
    // Text is aligned by cap height rather than the font's full ascender box.
    pub fn label(
        &mut self,
        text: &str,
        x: f32,
        center: f32,
        size: f32,
        max_width: f32,
        color: Pair,
    ) -> f32 {
        self.positioned_label(text, center, max_width, color, &|_| (x, size))
    }

    // Place the label using the same glyphs that will be painted.
    // Only a truncated line needs another shaping pass for the ellipsis.
    // Share the glyph painter across placement strategies.
    fn positioned_label(
        &mut self,
        text: &str,
        center: f32,
        max_width: f32,
        color: Pair,
        place: &dyn Fn(&font::Line<'_>) -> (f32, f32),
    ) -> f32 {
        let mut line = font::shape(&self.renderer.primary, text);
        let (x, size) = place(&line);
        let face = &self.renderer.primary.face;
        let factor = size / face.units_per_em() as f32;
        let base = center
            + face
                .capital_height()
                .map_or(size * 0.35, |h| f32::from(h) * factor * 0.5);
        let truncated = line.width(size) > max_width;
        if truncated {
            if max_width < size {
                return 0.;
            }
            let prefix = line.prefix(size, max_width - size);
            let end = grapheme::boundaries(text)
                .take_while(|&at| at <= prefix)
                .last()
                .unwrap_or(0);
            line = font::shape(&self.renderer.primary, &format!("{}…", &text[..end]));
        }
        let mut paint = Paint::default();
        let ink = self.theme.color(color);
        paint.set_color(ink);
        let mut dx = 0.;
        'runs: for run in line.runs {
            let face = run.font.face;
            let factor = size / face.units_per_em() as f32;
            let glyphs = run.glyphs;
            for (info, pos) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
                let id = info.glyph_id as u16;
                let tx = x + dx + pos.x_offset as f32 * factor;
                let ty = base - pos.y_offset as f32 * factor;
                // Do not clip a fitting label on accumulated subpixel rounding error.
                let next = dx + pos.x_advance as f32 * factor;
                if truncated && next > max_width {
                    break 'runs;
                }
                dx = next;
                let (name, face, id, factor) = if run.font.name == font::EMOJI {
                    if pos.x_advance == 0
                        || self.renderer.emoji.paint(
                            &mut self.pixels,
                            face,
                            id,
                            size * self.scale,
                            (tx * self.scale, ty * self.scale),
                            self.theme.color(color).alpha(),
                        )
                    {
                        continue;
                    }
                    // Even a corrupt bitmap leaves a visible placeholder.
                    let primary = &self.renderer.primary.face;
                    ("Fixel", primary, 0, size / primary.units_per_em() as f32)
                } else {
                    (run.font.name, face, id, factor)
                };
                // A long session can encounter many thousands of CJK outlines.
                if self.renderer.glyphs.len() >= 4096 {
                    self.renderer.glyphs.clear();
                }
                let path = self.renderer.glyphs.entry((name, id)).or_insert_with(|| {
                    let mut outline = Outline::default();
                    face.outline_glyph(rustybuzz::ttf_parser::GlyphId(id), &mut outline)?;
                    outline.0.finish()
                });
                if let Some(path) = path {
                    let t = Transform::from_scale(factor, -factor)
                        .post_translate(tx, ty)
                        .post_scale(self.scale, self.scale);
                    if self.repaint
                        && self
                            .renderer
                            .coverage
                            .paint(&mut self.pixels, (name, id), path, t, ink)
                    {
                        continue;
                    }
                    self.pixels
                        .fill_path(path, &paint, FillRule::Winding, t, None);
                }
            }
        }
        dx
    }
}

pub mod window;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn viewport_clips_local_paint_and_keeps_transparent_pixels() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [0.75, 1., 1.25, 2.] {
            let mut frame = renderer.frame(64, 64, scale, Theme::default()).unwrap();
            frame.pixels.fill(Color::from_rgba8(0, 0, 255, 255));
            for area in [
                Area(2., 2., 0., 1.),
                Area(f32::NAN, 2., 1., 2.),
                Area(3., 200., 3., 7.),
            ] {
                assert!(!frame.viewport(area, |_| panic!("outside the frame")));
            }
            assert!(frame.viewport(Area(4., 8., 12., 16.), |layer| {
                layer.rect(
                    Area(-3., -2., 11., 50.),
                    0.,
                    Pair(0xffff0000, 0xffff0000),
                    None,
                );
            }));
            for (n, pixel) in frame.pixels.pixels().iter().enumerate() {
                let red = ((4. * scale) as usize..(12. * scale) as usize).contains(&(n % 64))
                    && ((8. * scale) as usize..(24. * scale) as usize).contains(&(n / 64));
                assert_eq!(
                    (pixel.red(), pixel.blue()),
                    if red { (255, 0) } else { (0, 255) }
                );
            }
        }
    }

    #[test]
    fn tinted_symbols_follow_the_requested_width_scale_and_opacity() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.5, 2.] {
            let mut frame = renderer.frame(64, 64, scale, Theme::default()).unwrap();
            let ink = Pair(0x80FF0000, 0x8000FF00);
            for width in [0., -5., f32::NAN, f32::MAX] {
                frame.monochrome_icon("Search2", 4., 4., width, ink);
            }
            frame.monochrome_icon("Unknown", 4., 4., 15., ink);
            assert!(frame.pixels.data().iter().all(|&v| v == 0));
            frame.monochrome_icon("Search2", 4., 4., 15., ink);
            let mut covered = 0;
            for (n, pixel) in frame.pixels.pixels().iter().enumerate() {
                if pixel.alpha() == 0 {
                    continue;
                }
                covered += 1;
                let bounds = (4. * scale) as usize..(19. * scale).ceil() as usize;
                assert!(bounds.contains(&(n % 64)) && bounds.contains(&(n / 64)));
                assert!(pixel.alpha() <= 128);
                assert_eq!(pixel.red(), pixel.alpha());
                assert_eq!((pixel.green(), pixel.blue()), (0, 0));
            }
            assert!(covered > 20);
        }
    }

    #[test]
    fn tinted_icons_follow_exact_scale_color_and_clipping_on_repaint() {
        let mut renderer = Renderer::new().unwrap();
        let mut reference = Renderer::new().unwrap();
        let render = |r: &mut Renderer, scale, dark, width, x, opacity| {
            let mut frame = r
                .frame(
                    60,
                    48,
                    scale,
                    Theme {
                        dark,
                        ..Theme::default()
                    },
                )
                .unwrap();
            frame.pixels.fill(Color::from_rgba8(17, 33, 49, 223));
            frame.monochrome_icon("Search2", x, 4.25, width, WINDOW_INK.scale_alpha(opacity));
            frame.pixels
        };
        // The first two source rasters are both 17×17 but have different
        // coverage. Moving the glyph must only change the destination.
        for (scale, dark, width, x, opacity) in [
            (1., false, 16.25, 2., 1.),
            (1., false, 16.75, 2., 1.),
            (1., false, 16.75, -6.5, 1.),
            (1., true, 16.75, 2., 1.),
            (1., true, 16.75, 2., 0.5),
            (1.25, true, 16.75, 2., 0.5),
            (1.25, true, 16.75, 43., 0.5),
            (2., false, 16.25, 2., 1.),
        ] {
            reference.icons.get_mut("Search2").unwrap().tinted = None;
            let expected = render(&mut reference, scale, dark, width, x, opacity);
            assert_eq!(
                render(&mut renderer, scale, dark, width, x, opacity),
                expected
            );
            assert!(renderer.icons["Search2"].tinted.is_some());
        }
    }

    #[test]
    fn tinted_icons_only_keep_small_current_artwork() {
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(160, 160, 2., Theme::default()).unwrap();
        f.monochrome_icon("Power", 0., 0., 50., FILL);
        assert!(f.pixels.pixels().iter().any(|p| p.alpha() != 0));
        assert!(f.renderer.icons["Power"].tinted.is_none());
        f.monochrome_icon("Profile", 0., 0., 26., FILL);
        f.monochrome_icon("Power", 0., 0., 21., FILL);
        assert!(r.icons["Profile"].tinted.is_some());
        assert!(r.set_avatar(Avatar::CHOICES[1]));
        assert!(r.icons["Profile"].tinted.is_none());
        assert!(r.icons["Power"].tinted.is_some());
    }

    #[test]
    fn card_edges_stay_inside_the_fill_and_above_the_gradient() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.25, 1.5, 2.] {
            let start = (8. * scale) as u32;
            let end = (40. * scale) as u32;
            let mid = (24. * scale) as u32;
            for dark in [false, true] {
                for hero in [false, true] {
                    let theme = Theme {
                        dark,
                        ..Theme::default()
                    };
                    let mut frame = renderer.frame(96, 96, scale, theme).unwrap();
                    frame.card(Area(8., 8., 32., 32.), hero);
                    let at = |x, y| frame.pixels.pixel(x, y).unwrap();
                    for n in [start - 1, end] {
                        assert_eq!(at(n, mid).alpha(), 0);
                        assert_eq!(at(mid, n).alpha(), 0);
                    }
                    let top = at(mid, start).red();
                    if !dark && scale == 1. {
                        assert_eq!(top, 248);
                    }
                    for (border, fill) in [
                        (top, at(mid, start + 1).red()),
                        (at(mid, end - 1).red(), at(mid, end - 2).red()),
                        (at(start, mid).red(), at(start + 1, mid).red()),
                        (at(end - 1, mid).red(), at(end - 2, mid).red()),
                    ] {
                        assert!(if dark { border > fill } else { border < fill });
                    }
                }
            }
        }
    }

    #[test]
    fn gradients_respect_the_start_position_radius_and_scale() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.25, 2.] {
            let mut frame = renderer.frame(96, 96, scale, Theme::default()).unwrap();
            let area = Area(4., 4., 40., 40.);
            for start in [-1., 1., f32::NAN] {
                frame.vertical_gradient(area, R_MD, start, FILL, WINDOW_INK);
            }
            frame.vertical_gradient(Area(f32::NAN, 4., 40., 40.), R_MD, 0., FILL, WINDOW_INK);
            assert!(frame.pixels.data().iter().all(|&v| v == 0));
            frame.vertical_gradient(area, R_MD, 0.5, FILL, WINDOW_INK);
            let at = |x: f32, y: f32| {
                frame
                    .pixels
                    .pixel((x * scale) as u32, (y * scale) as u32)
                    .unwrap()
            };
            assert_eq!(at(4., 4.).alpha(), 0);
            assert_eq!(at(24., 21.).red(), 255);
            assert!((105..=150).contains(&at(24., 34.).red()));
            assert!(at(24., 42.).red() < 40);
            assert_eq!(at(24., 45.).alpha(), 0);
        }
    }

    #[test]
    fn desktop_separators_distinguish_theme_keys_and_values() {
        let source = "\tdark = 0\r\n\u{a0}dark=1\nreduced_motion=1\u{a0}\n\
                      high_contrast=\u{202f}1\naccent=#123456\n\u{2003}accent=#abcdef\n";
        let theme = Theme::from_sources([source], || Some(600));
        assert!(!theme.dark && !theme.high_contrast && !theme.reduced);
        assert_eq!(theme.accent, Some(0xff123456));
    }

    #[test]
    fn schedule_hours_come_from_the_same_source_as_the_effective_theme() {
        let system = "dark_schedule=1\ndark_start=1260\ndark_end=420";
        let (a, evening) = Theme::with_schedule([system], || Some(722));
        let (b, later) = Theme::with_schedule(
            [system, "dark_schedule=yes\ndark_start=1320\ndark_end=480"],
            || Some(722),
        );
        assert_eq!(a, b);
        assert!(!a.dark);
        assert_ne!(evening, later);
        let mut renderer = Renderer::new().unwrap();
        renderer.dark_schedule = later;
        let f = renderer.frame(200, 160, 1., b).unwrap();
        let span = f.dark_schedule().unwrap();
        assert_eq!((span.start, span.end), (1320, 480));
        for user in ["", "dark=1", "dark_schedule=0", "eye_schedule=1"] {
            let (_, disabled) = Theme::with_schedule([system, user], || Some(13));
            assert!(disabled.is_none());
        }
    }

    #[test]
    fn user_times_replace_the_system_schedule_without_losing_the_accent() {
        let system =
            "dark_schedule=1\ndark_start=500\ndark_end=700\naccent=#ffaa00\nreduced_motion=1";
        let theme = |user| Theme::from_sources([system, user], || Some(600));
        assert!(Theme::from_sources([system], || Some(600)).dark);
        assert!(!theme("dark_schedule=1").dark);
        let manual = theme("dark=0");
        assert!(!manual.dark && manual.reduced);
        assert_eq!(manual.accent, Some(0xffffaa00));
        assert!(theme("dark_schedule=1\ndark_start=0\ndark_end=601").dark);
    }
    #[test]
    fn user_preferences_overlay_system_without_losing_valid_accent() {
        let mut t = Theme::default();
        t.merge("accent=#a34Fbc\ndark=1");
        t.merge("dark=TRUE\nreduced_motion=TRUE");
        assert!(t.dark && t.reduced);
        t.merge("dark=0\nreduced_motion=true\naccent=#--1122");
        assert_eq!(
            t,
            Theme {
                dark: false,
                reduced: true,
                high_contrast: false,
                accent: Some(0xffa34fbc)
            }
        );
    }
    #[test]
    fn figma_assets_and_colors_are_present() {
        let r = Renderer::new().unwrap();
        assert_eq!(r.icons.len(), 19 + usize::from(cfg!(has_folder_icon)));
        for (&name, Icon { tree, .. }) in &r.icons {
            let expected = match name {
                "Info" => 15.,
                "Language" => 46.,
                "ChevronRight" => 36.,
                "Power" | "Folder" => 24.,
                "Profile" => 60.,
                "Intelligence" => 72.,
                "Expand" | "Minimise" | "X" | "Search2" => 20.,
                "Light" => 22.,
                _ => 21.,
            };
            assert_eq!(tree.size().width(), expected, "{name}");
            assert_eq!(tree.size().height(), expected, "{name}");
        }
        assert_eq!(WINDOW_GLAZE.0, 0xb3ffffff);
        assert_eq!(WINDOW_SELECTION.0, 0x1a505050);
    }
    #[test]
    fn pair_interpolation_and_transparent_rect_skip_work() {
        assert_eq!(SURFACE_HOVER.scale_alpha(0.0), Pair(0x00000000, 0x00ffffff));
        assert_eq!(SURFACE_HOVER.scale_alpha(1.0), SURFACE_HOVER);
        assert_eq!(SURFACE_HOVER.scale_alpha(0.5), Pair(0x07000000, 0x0affffff));
        assert_eq!(
            SURFACE_HOVER.lerp(SURFACE_PRESSED, 0.5),
            Pair(0x13000000, 0x1bffffff)
        );
        assert!(Pair(0x00123456, 0x00abcdef).is_transparent());
        assert!(!SURFACE_HOVER.is_transparent());
        assert_eq!(
            SURFACE_HOVER.scale_alpha(f32::NAN),
            Pair(0x00000000, 0x00ffffff)
        );

        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(16, 16, 1., Theme::default()).unwrap();
        f.pixels.fill(Color::from_rgba8(10, 20, 30, 255));
        f.rect(
            Area(0., 0., 16., 16.),
            0.,
            Pair(0x00ffffff, 0x00ffffff),
            None,
        );
        let px = f.pixels.pixel(8, 8).unwrap();
        assert_eq!(
            (px.red(), px.green(), px.blue(), px.alpha()),
            (10, 20, 30, 255)
        );
    }
}
