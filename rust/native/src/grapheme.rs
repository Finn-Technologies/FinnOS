//! Unicode 15.1 default extended grapheme clusters (UAX #29, revision 43).
//! The editor and shaped hit tests must agree on the same UTF-8 boundaries.
mod properties;

/// Text and emoji selectors take precedence over the default presentation.
pub(crate) fn emoji_presentation(cluster: &str) -> bool {
    !cluster.contains('\u{fe0e}') && may_have_emoji(cluster)
}

pub(crate) fn may_have_emoji(text: &str) -> bool {
    use properties::EMOJI_PRESENTATION;
    if text.is_ascii() {
        return false;
    }
    if text.contains(['\u{fe0f}', '\u{20e3}']) {
        return true;
    }
    // A modifier can select emoji presentation for a text-default base.
    text.chars().any(|ch| {
        let n = ch as u32;
        n >= EMOJI_PRESENTATION[0].0
            && EMOJI_PRESENTATION
                .get(EMOJI_PRESENTATION.partition_point(|&(_, end)| end < n))
                .is_some_and(|&(start, _)| n >= start)
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Class {
    Other,
    Cr,
    Lf,
    Control,
    L,
    V,
    T,
    Lv,
    Lvt,
    Prepend,
    Extend,
    SpacingMark,
    Zwj,
    RegionalIndicator,
    IndicConsonant,
    IndicExtend,
    IndicLinker,
    ExtendedPictographic,
}

fn class(ch: char) -> Class {
    use properties::RANGES;
    let n = ch as u32;
    match n {
        0x20..=0x7e => Class::Other,
        0xac00..=0xd7a3 if (n - 0xac00).is_multiple_of(28) => Class::Lv,
        0xac00..=0xd7a3 => Class::Lvt,
        _ => RANGES
            .get(RANGES.partition_point(|&(_, last, _)| last < n))
            .filter(|&&(first, _, _)| n >= first)
            .map_or(Class::Other, |&(_, _, category)| category),
    }
}

#[derive(Default)]
struct Context {
    odd_regional: bool,
    pictographic: bool,
    after_emoji_joiner: bool,
    consonant: bool,
    linked: bool,
}

impl Context {
    fn breaks(&self, prev: Class, next: Class) -> bool {
        use Class::*;
        match (prev, next) {
            (Cr, Lf) => false,                                               // GB3
            (Cr | Lf | Control, _) | (_, Cr | Lf | Control) => true,         // GB4–5
            (L, L | V | Lv | Lvt) | (Lv | V, V | T) | (Lvt | T, T) => false, // GB6–8
            (_, Extend | IndicExtend | IndicLinker | Zwj | SpacingMark) | (Prepend, _) => false, // GB9–9b
            (_, IndicConsonant) if self.linked => false, // GB9c
            (Zwj, ExtendedPictographic) if self.after_emoji_joiner => false, // GB11
            (RegionalIndicator, RegionalIndicator) if self.odd_regional => false, // GB12–13
            _ => true,
        }
    }

    fn advance(&mut self, next: Class) {
        use Class::*;
        self.odd_regional = next == RegionalIndicator && !self.odd_regional;
        self.after_emoji_joiner = next == Zwj && self.pictographic;
        if !matches!(next, Extend | IndicExtend | IndicLinker) {
            self.pictographic = next == ExtendedPictographic;
        }
        match next {
            IndicExtend | Zwj => {}
            IndicLinker => self.linked = self.consonant,
            _ => {
                self.consonant = next == IndicConsonant;
                self.linked = false;
            }
        }
    }
}

/// Byte offsets before each extended grapheme and at the end of the line.
/// An empty string has just one position, zero.
pub fn boundaries(text: &str) -> impl Iterator<Item = usize> + '_ {
    let mut state = Context::default();
    let mut previous = Class::Other;
    text.char_indices()
        .filter_map(move |(at, ch)| {
            let next = class(ch);
            let boundary = at == 0 || state.breaks(previous, next);
            state.advance(next);
            previous = next;
            boundary.then_some(at)
        })
        .chain([text.len()])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_inputs_keep_joiners_marks_and_flag_pairs() {
        let clusters = ["a\u{301}", "🇮🇪", "🇹🇷", "🇩", "👨🏾‍💻", "क्‍ष", "한", "글", "\r\n"];
        let text = clusters.concat();
        let offsets: Vec<_> = boundaries(&text).collect();
        assert_eq!(
            offsets
                .windows(2)
                .map(|pair| &text[pair[0]..pair[1]])
                .collect::<Vec<_>>(),
            clusters
        );
        assert_eq!(boundaries("").collect::<Vec<_>>(), [0]);
        assert_eq!(
            boundaries("office").collect::<Vec<_>>(),
            [0, 1, 2, 3, 4, 5, 6]
        );
    }

    #[test]
    #[ignore = "requires the Unicode 15.1.0 GraphemeBreakTest data"]
    fn unicode_grapheme_break_test() {
        let root = std::env::var_os("FINN_UCD_DIR").unwrap_or_else(|| "/usr/share/unicode".into());
        let data = std::fs::read_to_string(
            std::path::Path::new(&root).join("auxiliary/GraphemeBreakTest.txt"),
        )
        .unwrap();
        assert!(data.starts_with("# GraphemeBreakTest-15.1.0.txt"));
        let mut cases = 0;
        for (line, source) in data.lines().enumerate() {
            let mut text = String::new();
            let mut expected = Vec::new();
            for token in source.split('#').next().unwrap().split_whitespace() {
                match token {
                    "×" => (),
                    "÷" => expected.push(text.len()),
                    hex => {
                        text.push(char::from_u32(u32::from_str_radix(hex, 16).unwrap()).unwrap())
                    }
                }
            }
            if !expected.is_empty() {
                assert_eq!(
                    boundaries(&text).collect::<Vec<_>>(),
                    expected,
                    "line {}",
                    line + 1
                );
                cases += 1;
            }
        }
        assert_eq!(cases, 1187);
    }
}
