//! Keep the embedded face and its metrics for supported text. When shaping
//! produces .notdef, retry whole clusters with the image's Noto fonts.
use rustybuzz::{script, Direction, Face, GlyphBuffer, ShapePlan, UnicodeBuffer};
use std::{fs, io::Read, path::Path, sync::OnceLock};

pub(crate) const EMOJI: &str = "NotoColorEmoji.ttf";

// Measurement, editing and painting use the same immutable Fixel face.
// Keep only the OpenType plans for the two common UI cases. No label
// text, user input, glyph buffers or pixel sizes belong in these slots.
pub(super) struct Primary {
    pub face: Face<'static>,
    latin: OnceLock<ShapePlan>,
    neutral: OnceLock<ShapePlan>,
}

impl Primary {
    pub(super) fn new(face: Face<'static>) -> Self {
        Self {
            face,
            latin: OnceLock::new(),
            neutral: OnceLock::new(),
        }
    }

    fn shape(&self, buf: UnicodeBuffer) -> GlyphBuffer {
        // buffer() guesses the script and leaves it unset for punctuation
        // and digits. UnicodeBuffer reports that case as UNKNOWN.
        let (slot, script) = match (buf.direction(), buf.script(), buf.language()) {
            (Direction::LeftToRight, script::LATIN, None) => (&self.latin, Some(script::LATIN)),
            (Direction::LeftToRight, script::UNKNOWN, None) => (&self.neutral, None),
            _ => return rustybuzz::shape(&self.face, &[], buf),
        };
        let plan =
            slot.get_or_init(|| ShapePlan::new(&self.face, buf.direction(), script, None, &[]));
        rustybuzz::shape_with_plan(&self.face, plan, buf)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Font<'a> {
    pub name: &'static str,
    pub face: &'a Face<'static>,
}

pub(crate) struct Run<'a> {
    pub start: usize,
    pub font: Font<'a>,
    pub glyphs: GlyphBuffer,
}

pub(crate) struct Line<'a> {
    pub runs: Vec<Run<'a>>,
    pub layout: Option<crate::bidi::Layout>,
}

// Arch and Debian put these packages under different directories.
// Never take a file name or search path from the text being displayed.
fn read_font(name: &str) -> Option<Vec<u8>> {
    let root = Path::new(env!("kFontDir")).parent()?;
    let cap = if name.ends_with(".ttc") || name == EMOJI {
        24
    } else {
        2
    } * 1024
        * 1024;
    for dir in ["noto", "noto-cjk", "truetype/noto", "opentype/noto"] {
        let path = root.join(dir).join(name);
        let Ok(meta) = path.metadata() else { continue };
        if !meta.is_file() || meta.len() > cap {
            continue;
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        let n = fs::File::open(path)
            .ok()?
            .take(cap + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if n as u64 == meta.len() {
            return Some(bytes);
        }
    }
    None
}

fn cjk_index(locale: &str) -> u32 {
    match locale.split(['.', '@']).next().unwrap_or("") {
        "ko" | "ko_KR" => 1,
        "zh_TW" => 3,
        "zh_HK" | "zh_MO" => 4,
        "zh" | "zh_CN" | "zh_SG" => 2,
        _ => 0,
    }
}

fn installed(
    name: &'static str,
    data: &'static OnceLock<Option<Vec<u8>>>,
    face: &'static OnceLock<Option<Face<'static>>>,
) -> Option<Font<'static>> {
    face.get_or_init(|| {
        let bytes = data.get_or_init(|| read_font(name)).as_deref()?;
        let index = if name.ends_with(".ttc") {
            ["LC_ALL", "LC_CTYPE", "LANG"]
                .into_iter()
                .filter_map(|key| std::env::var(key).ok())
                .find(|val| !val.is_empty())
                .map_or(0, |locale| cjk_index(&locale))
        } else {
            0
        };
        Face::from_slice(bytes, index)
    })
    .as_ref()
    .map(|face| Font { name, face })
}

// Each expansion owns one bounded, process-wide, immutable backing store.
// Only the families needed by the current text are opened and parsed.
macro_rules! noto {
    ($name:expr) => {{
        static DATA: OnceLock<Option<Vec<u8>>> = OnceLock::new();
        static FACE: OnceLock<Option<Face<'static>>> = OnceLock::new();
        installed($name, &DATA, &FACE)
    }};
}

pub(crate) fn buffer(text: &str) -> UnicodeBuffer {
    let mut buf = UnicodeBuffer::new();
    buf.push_str(text);
    buf.guess_segment_properties();
    buf
}

fn fallback(text: &str) -> Option<Font<'static>> {
    use script::*;
    // Most ideographic punctuation has the Common script.
    let script = match text.chars().next()? {
        '\u{3000}'..='\u{303f}' | '\u{ff01}'..='\u{ffef}' => HAN,
        _ => buffer(text).script(),
    };
    let font = match script {
        HAN | HANGUL | HIRAGANA | KATAKANA | BOPOMOFO => noto!("NotoSansCJK-Regular.ttc"),
        ARABIC => noto!("NotoSansArabic-Regular.ttf"),
        ARMENIAN => noto!("NotoSansArmenian-Regular.ttf"),
        BENGALI => noto!("NotoSansBengali-Regular.ttf"),
        DEVANAGARI => noto!("NotoSansDevanagari-Regular.ttf"),
        ETHIOPIC => noto!("NotoSansEthiopic-Regular.ttf"),
        GEORGIAN => noto!("NotoSansGeorgian-Regular.ttf"),
        GUJARATI => noto!("NotoSansGujarati-Regular.ttf"),
        GURMUKHI => noto!("NotoSansGurmukhi-Regular.ttf"),
        HEBREW => noto!("NotoSansHebrew-Regular.ttf"),
        KANNADA => noto!("NotoSansKannada-Regular.ttf"),
        KHMER => noto!("NotoSansKhmer-Regular.ttf"),
        LAO => noto!("NotoSansLao-Regular.ttf"),
        MALAYALAM => noto!("NotoSansMalayalam-Regular.ttf"),
        MYANMAR => noto!("NotoSansMyanmar-Regular.ttf"),
        ORIYA => noto!("NotoSansOriya-Regular.ttf"),
        SINHALA => noto!("NotoSansSinhala-Regular.ttf"),
        TAMIL => noto!("NotoSansTamil-Regular.ttf"),
        TELUGU => noto!("NotoSansTelugu-Regular.ttf"),
        THAI => noto!("NotoSansThai-Regular.ttf"),
        TIBETAN => noto!("NotoSerifTibetan-Regular.ttf"),
        _ => noto!("NotoSans-Regular.ttf"),
    };
    let covers = |f: &Font| {
        text.chars().all(|ch| {
            matches!(ch, '\u{200c}' | '\u{200d}' | '\u{fe0e}' | '\u{fe0f}')
                || f.face.glyph_index(ch).is_some()
        })
    };
    font.filter(covers)
        .or_else(|| noto!("NotoSansSymbols2-Regular.ttf").filter(covers))
        .or_else(|| noto!("NotoSansSymbols-Regular.ttf").filter(covers))
        .or_else(|| noto!("NotoSansMath-Regular.ttf").filter(covers))
}

fn color_emoji(text: &str) -> Option<Font<'static>> {
    if !crate::grapheme::emoji_presentation(text) {
        return None;
    }
    let font = noto!(EMOJI)?;
    let glyphs = rustybuzz::shape(font.face, &[], buffer(text));
    let mut visible = false;
    for (info, pos) in glyphs.glyph_infos().iter().zip(glyphs.glyph_positions()) {
        if info.glyph_id == 0 {
            return None;
        }
        if pos.x_advance != 0 {
            let id = rustybuzz::ttf_parser::GlyphId(info.glyph_id as u16);
            let image = font.face.glyph_raster_image(id, u16::MAX)?;
            if !crate::emoji::supported(&image) {
                return None;
            }
            visible = true;
        }
    }
    visible.then_some(font)
}

pub(super) fn shape<'a>(primary: &'a Primary, text: &str) -> Line<'a> {
    let layout = crate::bidi::layout(text);
    let mut runs = Vec::with_capacity(layout.as_ref().map_or(1, |l| l.spans.len()));
    if let Some(layout) = &layout {
        for span in &layout.spans {
            shape_span(
                primary,
                &text[span.bytes.clone()],
                span.bytes.start,
                span.level & 1 != 0,
                &mut runs,
            );
        }
    } else {
        shape_span(primary, text, 0, false, &mut runs);
    }
    Line { runs, layout }
}

fn shape_span<'a>(
    primary: &'a Primary,
    text: &str,
    base: usize,
    rtl: bool,
    runs: &mut Vec<Run<'a>>,
) {
    let font = Font {
        name: "Fixel",
        face: &primary.face,
    };
    // Neutral characters and fallback clusters must use the direction of
    // the enclosing run, even if the substring contains no strong letters.
    let directed = |s: &str| {
        let mut buf = buffer(s);
        buf.set_direction(if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        buf
    };
    let glyphs = primary.shape(directed(text));
    let infos = glyphs.glyph_infos();
    if infos.iter().all(|g| g.glyph_id != 0) && !crate::grapheme::may_have_emoji(text) {
        runs.push(Run {
            font,
            glyphs,
            start: base,
        });
        return;
    }

    // Rustybuzz clusters are monotone in visual order. A letter and its
    // combining marks can share a cluster. Resolve them together, then
    // reshape neighbouring clusters in the same face for joining/ligatures.
    let mut clusters: Vec<(usize, bool)> = Vec::new();
    for g in infos {
        let start = g.cluster as usize;
        if let Some((_, missing)) = clusters.last_mut().filter(|(at, _)| *at == start) {
            *missing |= g.glyph_id == 0;
        } else {
            clusters.push((start, g.glyph_id == 0));
        }
    }
    if rtl {
        clusters.reverse();
    }
    clusters.push((text.len(), false));
    let mut spans: Vec<(usize, Font)> = Vec::new();
    for pair in clusters.windows(2) {
        let (start, missing) = pair[0];
        let cluster = &text[start..pair[1].0];
        let chosen = if let Some(emoji) = color_emoji(cluster) {
            emoji
        } else if missing {
            fallback(cluster).unwrap_or_else(|| {
                // Report once without logging a search query or device name.
                use std::{io::Write, sync::Once};
                static WARNING: Once = Once::new();
                WARNING.call_once(|| {
                    let _ = writeln!(
                        std::io::stderr(),
                        "Missing font coverage. Some characters will appear as placeholders."
                    );
                });
                font
            })
        } else {
            font
        };
        if spans.last().is_none_or(|(_, f)| f.name != chosen.name) {
            spans.push((start, chosen));
        }
    }
    spans.push((text.len(), font));
    let offset = runs.len();
    for pair in spans.windows(2) {
        let (start, font) = pair[0];
        let buf = directed(&text[start..pair[1].0]);
        let glyphs = if std::ptr::eq(font.face, &primary.face) {
            primary.shape(buf)
        } else {
            rustybuzz::shape(font.face, &[], buf)
        };
        runs.push(Run {
            font,
            glyphs,
            start: base + start,
        });
    }
    if rtl {
        runs[offset..].reverse();
    }
}

impl Line<'_> {
    pub fn prefix(&self, size: f32, available: f32) -> usize {
        let mut width = 0.;
        let mut overflows = |(_, advance): &(usize, f32)| {
            width += advance;
            width > available
        };
        let end = if self.layout.is_some() {
            // Ellipsis removes a logical suffix, even in a mixed line.
            let mut logical: Vec<_> = self.advances(size).collect();
            logical.sort_by_key(|&(at, _)| at);
            logical.into_iter().find(&mut overflows)
        } else {
            self.advances(size).find(&mut overflows)
        };
        end.map_or(0, |(at, _)| at)
    }

    pub fn width(&self, size: f32) -> f32 {
        self.runs
            .iter()
            .map(|run| {
                run.glyphs
                    .glyph_positions()
                    .iter()
                    .map(|pos| pos.x_advance as f32)
                    .sum::<f32>()
                    * size
                    / run.font.face.units_per_em() as f32
            })
            .sum()
    }

    pub fn advances(&self, size: f32) -> impl DoubleEndedIterator<Item = (usize, f32)> + '_ {
        self.runs.iter().flat_map(move |run| {
            let factor = size / run.font.face.units_per_em() as f32;
            run.glyphs
                .glyph_infos()
                .iter()
                .zip(run.glyphs.glyph_positions())
                .map(move |(g, p)| (run.start + g.cluster as usize, p.x_advance as f32 * factor))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tokens::WINDOW_INK, Renderer, Theme};

    #[test]
    fn only_matching_fixel_runs_reuse_plans() {
        let renderer = Renderer::new().unwrap();
        let primary = &renderer.primary;
        let compare = |text: &str, direction: Direction, language: Option<&str>| {
            let input = || {
                let mut buf = buffer(text);
                buf.set_direction(direction);
                if let Some(lang) = language {
                    buf.set_language(lang.parse().unwrap());
                }
                buf
            };
            let metrics = |glyphs: GlyphBuffer| {
                glyphs
                    .glyph_infos()
                    .iter()
                    .zip(glyphs.glyph_positions())
                    .map(|(g, p)| {
                        (
                            g.glyph_id,
                            g.cluster,
                            p.x_advance,
                            p.y_advance,
                            p.x_offset,
                            p.y_offset,
                        )
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                metrics(primary.shape(input())),
                metrics(rustybuzz::shape(&primary.face, &[], input())),
                "{text}"
            );
        };
        use Direction::{LeftToRight, RightToLeft};
        compare("Αθήνα", LeftToRight, None);
        compare("Wi-Fi", RightToLeft, None);
        compare("123", RightToLeft, None);
        compare("İstanbul", LeftToRight, Some("tr"));
        assert!(primary.latin.get().is_none() && primary.neutral.get().is_none());
        compare("AV office", LeftToRight, None);
        assert!(primary.latin.get().is_some() && primary.neutral.get().is_none());
        for text in ["", "1,234.56", "…", "A\u{301}V", "Ölçü", "Größe", "52%"] {
            compare(text, LeftToRight, None);
        }
        assert!(primary.neutral.get().is_some());
        compare("אב 12", RightToLeft, None);
        compare("ffi", LeftToRight, Some("de"));
        compare("123.4", LeftToRight, None);
    }

    #[test]
    fn fixel_kerning_and_cluster_metrics_are_unchanged() {
        let renderer = Renderer::new().unwrap();
        for text in ["", "Wi-Fi", "Ömer", "office A\u{301}V", "45.25%"] {
            let line = shape(&renderer.primary, text);
            assert_eq!(line.runs.len(), 1);
            assert_eq!(line.runs[0].font.name, "Fixel");
            let reference = rustybuzz::shape(&renderer.primary.face, &[], buffer(text));
            let scale = 12. / renderer.primary.face.units_per_em() as f32;
            assert!(line.advances(12.).eq(reference
                .glyph_infos()
                .iter()
                .zip(reference.glyph_positions())
                .map(|(g, p)| (g.cluster as usize, p.x_advance as f32 * scale))));
        }
    }

    #[test]
    fn exact_measured_width_draws_the_last_glyph() {
        let mut renderer = Renderer::new().unwrap();
        let mut frame = renderer.frame(300, 34, 1., Theme::default()).unwrap();
        for text in [
            "Brightness",
            "Settings",
            "Netzwerk",
            "Ekran",
            "Café 漢字",
            "مرحبا",
            "abc אבג 123 (test)",
            "شبكة Wi-Fi 5",
        ] {
            for size in [12., 14., 15.25, 18.] {
                let width = frame.measure(text, size);
                let mut render = |max| {
                    frame.pixels.data_mut().fill(0);
                    frame.label(text, 3., 16., size, max, WINDOW_INK);
                    frame.pixels.data().to_vec()
                };
                assert!(render(width) == render(290.), "{text} {size}");
            }
        }
    }

    #[test]
    fn clusters_keep_logical_byte_indices_and_mirrored_glyphs() {
        let renderer = Renderer::new().unwrap();
        let text = "aאב12b";
        let line = shape(&renderer.primary, text);
        let order: Vec<_> = line.advances(14.).map(|(at, _)| at).collect();
        assert_eq!(order, [0, 5, 6, 3, 1, 7]);
        let mut logical: Vec<_> = line.advances(14.).collect();
        logical.sort_by_key(|p| p.0);
        let mut width = 0.;
        for (byte, advance) in logical {
            assert_eq!(line.prefix(14., width + advance * 0.5), byte);
            width += advance;
        }

        let line = shape(&renderer.primary, "אב (X)");
        let left = &line.runs[0];
        let first = left.glyphs.glyph_infos()[0];
        assert_eq!(left.start + first.cluster as usize, "אב (X".len());
        assert_eq!(
            first.glyph_id,
            u32::from(renderer.primary.face.glyph_index('(').unwrap().0)
        );
    }

    #[test]
    fn missing_faces_leave_a_visible_placeholder_and_valid_offsets() {
        let renderer = Renderer::new().unwrap();
        let text = "Ö\u{10ffff}me";
        let line = shape(&renderer.primary, text);
        assert_eq!(line.runs.len(), 1);
        assert!(line.runs[0]
            .glyphs
            .glyph_infos()
            .iter()
            .any(|g| g.glyph_id == 0));
        assert!(line.width(14.) > shape(&renderer.primary, "Öme").width(14.));
        for width in 0..45 {
            assert!(text.is_char_boundary(line.prefix(14., width as f32)));
        }
        assert!(noto!("not-an-installed-face.ttf").is_none());
    }

    #[test]
    fn locale_selects_the_regular_regional_cjk_face() {
        for (locale, index) in [
            ("ko_KR.UTF-8", 1),
            ("zh_CN", 2),
            ("zh_TW.utf8", 3),
            ("zh_HK@variant", 4),
            ("ja_JP", 0),
            ("C", 0),
        ] {
            assert_eq!(cjk_index(locale), index);
        }
    }

    #[test]
    #[ignore = "requires the image's Noto Sans, symbols, math and CJK packages"]
    fn installed_noto_shapes_missing_clusters_and_preserves_fixel() {
        let mut renderer = Renderer::new().unwrap();
        for text in [
            "Wi-Fi 測試 Café",
            "漢語 한글「日本語」",
            "مرحبا بالعالم",
            "שָׁלוֹם",
            "אב ← Wi-Fi 2.4 GHz",
            "Finn شبكة (١٢٣) 5G",
            "हिन्दी বাংলা ไทย",
            "ქართული",
            "∫∮⌘ℂℝ",
        ] {
            let line = shape(&renderer.primary, text);
            assert!(line.runs.iter().any(|r| r.font.name != "Fixel"), "{text}");
            for run in &line.runs {
                for g in run.glyphs.glyph_infos() {
                    assert_ne!(
                        g.glyph_id,
                        0,
                        "{text} {} {}",
                        run.font.name,
                        run.start + g.cluster as usize
                    );
                }
            }
            if text.starts_with("Wi-Fi") {
                assert_eq!(line.runs.len(), 3);
                assert_eq!(line.runs[0].font.name, "Fixel");
                assert_eq!(line.runs[2].font.name, "Fixel");
            }
            let width = line.width(14.);
            for space in 0..width.ceil() as usize {
                assert!(text.is_char_boundary(line.prefix(14., space as f32)));
            }
            for scale in [1., 1.25, 2.] {
                let mut frame = renderer.frame(480, 90, scale, Theme::default()).unwrap();
                let dx = frame.label(text, 12., 18., 14., 400., WINDOW_INK);
                assert!((width - dx).abs() < 0.01, "{text}");
                assert!(frame.label(text, 12., 46., 14., 26., WINDOW_INK) > 0.);
            }
        }
        for name in [
            "Fixel",
            "NotoSansCJK-Regular.ttc",
            "NotoSansArabic-Regular.ttf",
        ] {
            assert!(renderer
                .glyphs
                .iter()
                .any(|((font, _), path)| *font == name && path.is_some()));
        }
    }
}
