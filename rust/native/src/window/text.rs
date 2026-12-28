//! Map logical pointer coordinates to the UTF-8 positions of a painted line.
//! Only advances and byte offsets survive the frame.
use super::{
    gesture::{Click, Stamp},
    Action, Area, Frame, Input,
};
use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextSelection {
    Place(usize),
    Extend(usize),
    Word(usize),
    All,
}

#[derive(Debug)]
pub struct TextLine {
    stops: Vec<(usize, f32)>,
    len: usize,
    rtl: bool,
    viewport: Option<Viewport>,
    editor: Option<(super::EditLabels, bool)>,
}

#[derive(Clone, Copy, Debug)]
struct Viewport {
    left: f32,
    end: f32,
    offset: f32,
}

impl TextLine {
    /// Determine editing direction from the entire paragraph, ignoring
    /// nested isolates and text outside the paragraph.
    pub fn right_to_left(text: &str) -> bool {
        crate::bidi::layout(text).is_some_and(|layout| layout.rtl)
    }

    /// Positions follow shaped glyphs, including kerning. Adjacent glyphs
    /// in one grapheme share an advance. Split a ligature into equal stops
    /// for its graphemes, never inside a mark or joined sequence.
    pub fn new(frame: &Frame, x: f32, size: f32, text: &str, visible: Range<usize>) -> Self {
        let shown = &text[visible.clone()];
        let line = crate::font::shape(&frame.renderer.primary, shown);
        let rtl = line.layout.as_ref().is_some_and(|layout| layout.rtl);
        let mut advances = vec![None; shown.len()];
        for (at, advance) in line.advances(size) {
            *advances[at].get_or_insert(0.) += advance;
        }
        let mut stops = Vec::with_capacity(shown.len() + 1);
        let mut left = x;
        let mut append = |bytes: Range<usize>, reverse: bool| {
            let first = stops.len();
            let right = left + advances[bytes.clone()].iter().flatten().sum::<f32>();
            let mut offset = if reverse { right } else { left };
            let boundaries: Vec<_> = crate::grapheme::boundaries(&shown[bytes.clone()])
                .map(|at| bytes.start + at)
                .collect();
            let mut cells = boundaries
                .windows(2)
                .map(|p| {
                    let widths = &advances[p[0]..p[1]];
                    (p[0], widths.iter().flatten().copied().reduce(|a, b| a + b))
                })
                .peekable();
            while let Some((start, width)) = cells.next() {
                let advance = width.unwrap_or(0.) * if reverse { -1. } else { 1. };
                let begin = stops.len();
                stops.push((visible.start + start, offset));
                // A ligature omits clusters. A formatting control with a
                // real zero advance must not take space from its neighbour.
                while let Some((at, _)) = cells.next_if(|(_, width)| width.is_none()) {
                    stops.push((visible.start + at, offset));
                }
                let count = stops.len() - begin;
                for (n, (_, pos)) in stops[begin..].iter_mut().enumerate() {
                    *pos += advance * n as f32 / count as f32;
                }
                offset += advance;
            }
            stops.push((
                visible.start + bytes.end,
                if reverse { left } else { right },
            ));
            if reverse {
                stops[first..].reverse();
            }
            left = right;
        };
        if let Some(layout) = line.layout {
            for span in layout.spans {
                append(span.bytes, span.level & 1 != 0);
            }
            stops.dedup();
        } else {
            append(0..shown.len(), false);
        }
        Self {
            stops,
            len: text.len(),
            rtl,
            viewport: None,
            editor: None,
        }
    }

    /// Scroll a complete shaped line. Re-shaping the visible substring can
    /// change the paragraph direction, joining or neutral punctuation.
    pub fn follow(&mut self, at: usize, width: f32, previous: f32) -> f32 {
        self.viewport = None;
        let left = self.stops[0].1;
        let right = self.stops.last().unwrap().1;
        let end = left + width.max(0.);
        if right <= end {
            if self.rtl {
                // Short right-to-left fields align their leading edge
                // with the right of the text area, just before Clear.
                self.viewport = Some(Viewport {
                    left,
                    end,
                    offset: right - end,
                });
            }
            return 0.;
        }
        let caret = self.edge(at).clamp(left, right);
        // At Home and End reveal the corresponding paragraph edge
        // as well as the caret. The last number in an RTL line can
        // otherwise disappear when moving back from Home.
        let preferred = if at == 0 || at == self.len {
            if (at == 0) == self.rtl {
                right - end
            } else {
                0.
            }
        } else {
            previous
        };
        let offset = preferred
            .max(0.)
            .min(right - end)
            .clamp(caret - end, caret - left);
        self.viewport = Some(Viewport { left, end, offset });
        offset
    }

    fn project(&self, pos: f32) -> f32 {
        self.viewport
            .map_or(pos, |v| (pos - v.offset).clamp(v.left, v.end))
    }

    /// Keep an overflowing line inside its text area, including partial
    /// glyphs, fallback runs and colour emoji at either edge.
    pub fn paint(
        &self,
        frame: &mut Frame,
        text: &str,
        center: f32,
        size: f32,
        color: crate::tokens::Pair,
    ) {
        let x = self.stops[0].1;
        let Some(v) = self.viewport else {
            frame.label(text, x, center, size, f32::INFINITY, color);
            return;
        };
        if self.stops.last().unwrap().1 <= v.end {
            frame.label(text, x - v.offset, center, size, f32::INFINITY, color);
            return;
        }
        let scale = frame.scale;
        let x0 = (v.left * scale).ceil().max(0.);
        let x1 = (v.end * scale).floor().min(frame.pixels.width() as f32);
        let y0 = ((center - size) * scale).floor().max(0.);
        let y1 = ((center + size) * scale)
            .ceil()
            .min(frame.pixels.height() as f32);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let Some(mut layer) =
            frame
                .renderer
                .frame((x1 - x0) as u32, (y1 - y0) as u32, scale, frame.theme)
        else {
            return;
        };
        layer.label(
            text,
            x - v.offset - x0 / scale,
            center - y0 / scale,
            size,
            f32::INFINITY,
            color,
        );
        frame.pixels.draw_pixmap(
            x0 as i32,
            y0 as i32,
            layer.pixels.as_ref(),
            &Default::default(),
            Default::default(),
            None,
        );
    }

    /// At a direction boundary there can be two carets for one byte.
    /// Prefer the side matching the paragraph's writing direction.
    pub fn edge(&self, at: usize) -> f32 {
        let mut nearest = self.stops[0];
        for pair in self.stops.windows(2) {
            let [(a, left), (b, right)] = [pair[0], pair[1]];
            if left < right && (a > b) == self.rtl {
                if at == a {
                    return self.project(left);
                }
                if at == b {
                    return self.project(right);
                }
            }
            if b.abs_diff(at) < nearest.0.abs_diff(at) {
                nearest = pair[1];
            }
        }
        self.project(nearest.1)
    }

    /// The logical selection can cross several separated visual regions.
    /// Adjacent cells, including those from different runs, share one fill.
    pub fn highlights(&self, range: Range<usize>) -> Vec<Range<f32>> {
        let mut result: Vec<Range<f32>> = Vec::new();
        for pair in self.stops.windows(2) {
            let [(a, left), (b, right)] = [pair[0], pair[1]];
            let (left, right) = (self.project(left), self.project(right));
            if right <= left || a == b || !range.contains(&a.min(b)) {
                continue;
            }
            if let Some(last) = result.last_mut().filter(|r| r.end == left) {
                last.end = right;
            } else {
                result.push(left..right);
            }
        }
        result
    }

    /// Keep hit tests in the original text while the displayed line has
    /// a preedit in place of the selection. Clicking cancels composition.
    pub fn map_preedit(&mut self, replaced: Range<usize>, bytes: usize) {
        let Some(end) = replaced.start.checked_add(bytes).filter(|&n| n <= self.len) else {
            return;
        };
        let Some(len) = (self.len - bytes).checked_add(replaced.len()) else {
            return;
        };
        if replaced.start > replaced.end {
            return;
        }
        for (at, _) in &mut self.stops {
            if *at >= end {
                *at = *at - end + replaced.end;
            } else if *at > replaced.start {
                *at = replaced.start;
            }
        }
        self.len = len;
    }

    fn hit(&self, x: f32, word: bool) -> usize {
        let x = self
            .viewport
            .map_or(x, |v| x.clamp(v.left, v.end) + v.offset);
        for pair in self.stops.windows(2) {
            let [(a, left), (b, right)] = [pair[0], pair[1]];
            if word && x < right {
                return a.min(b);
            }
            if !word && x < (left + right) * 0.5 {
                return a;
            }
        }
        self.stops.last().unwrap().0
    }

    fn drag(&self, x: f32, area: Area) -> usize {
        // Drag past the field to include text scrolled out of view.
        let rtl = self.rtl;
        if x < area.0 {
            if rtl {
                self.len
            } else {
                0
            }
        } else if x >= area.0 + area.2 {
            if rtl {
                0
            } else {
                self.len
            }
        } else {
            self.hit(x, false)
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Fields {
    rows: Vec<(usize, Area, TextLine)>,
    click: Option<(usize, Click, u8)>,
    pub(super) dragging: Option<(usize, usize)>,
}

impl Fields {
    pub(super) fn tap(&self, id: usize, x: f32) -> Option<usize> {
        let (_, _, line) = self.rows.iter().find(|(target, _, _)| *target == id)?;
        Some(line.hit(x, false))
    }

    #[cfg(target_os = "linux")]
    pub(super) fn insertion(&self, id: usize, x: f32) -> Option<usize> {
        let (_, _, line) = self.rows.iter().find(|(target, _, _)| *target == id)?;
        // A leading decoration such as the search icon can focus the field
        // but is not a paste target. Clear has its own hit region.
        (x >= line.stops.first()?.1).then(|| line.hit(x, false))
    }

    pub(super) fn editor(&self, action: Action) -> Option<super::edit::Editor> {
        let (id, area, line) = self
            .rows
            .iter()
            .find(|(id, _, _)| Action::Control(*id) == action)?;
        let (labels, selection) = line.editor?;
        Some(super::edit::Editor {
            id: *id,
            area: *area,
            labels,
            state: super::EditState::rendered(line.len > 0, selection),
        })
    }

    pub(super) fn clear(&mut self) {
        self.rows.clear();
    }

    pub(super) fn contains(&self, action: Action) -> bool {
        self.rows
            .iter()
            .any(|(id, _, _)| Action::Control(*id) == action)
    }

    pub(super) fn cancel(&mut self) {
        self.dragging = None;
        self.click = None;
    }

    pub(super) fn press(
        &mut self,
        action: Action,
        at: (f32, f32),
        shift: bool,
        now: Stamp,
    ) -> Option<(usize, TextSelection)> {
        let last = self.click.take();
        self.dragging = None;
        let (id, _, line) = self
            .rows
            .iter()
            .find(|(id, _, _)| Action::Control(*id) == action)?;
        let click = Click(at, now);
        let count = last
            .filter(|&(last_id, prev, clicks)| {
                !shift && last_id == *id && clicks < 3 && click.follows(prev)
            })
            .map_or(1, |(_, _, count)| count + 1);
        if !shift {
            self.click = Some((*id, click, count));
        }
        let pos = line.hit(at.0, false);
        self.dragging = Some((*id, pos));
        Some((
            *id,
            match count {
                3 => TextSelection::All,
                2 => TextSelection::Word(line.hit(at.0, true)),
                _ if shift => TextSelection::Extend(pos),
                _ => TextSelection::Place(pos),
            },
        ))
    }

    pub(super) fn drag(&mut self, x: f32) -> Option<(usize, TextSelection)> {
        let (id, previous) = self.dragging?;
        let (_, area, line) = self.rows.iter().find(|(target, _, _)| *target == id)?;
        let pos = line.drag(x, *area);
        if pos == previous {
            return None;
        }
        self.click = None;
        self.dragging = Some((id, pos));
        Some((id, TextSelection::Extend(pos)))
    }
}

impl Input {
    /// Text fields capture the press for selection instead of activating
    /// the default action (such as choosing a search result) on release.
    pub fn register_text(&mut self, area: Area, id: usize, line: TextLine) {
        self.register(area, Action::Control(id));
        self.fields.rows.push((id, area, line));
    }

    /// Opt an editable field into the keyboard and pointer context menu.
    /// The client handles its actions through the same editing shortcuts.
    pub fn register_editor(&mut self, area: Area, id: usize, mut line: TextLine, selection: bool) {
        line.editor = self.edit_labels.map(|labels| (labels, selection));
        self.register_text(area, id, line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{tokens::LABEL, Renderer, Theme};

    #[test]
    fn pointer_and_drag_never_split_a_grapheme() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.25, 2.] {
            let frame = renderer.frame(480, 240, scale, Theme::default()).unwrap();
            for text in ["ae\u{301}ffi", "مَرْحَبًا", "🇹🇷 A 👨🏾‍💻", "क्ष!"]
            {
                let line = TextLine::new(&frame, 22., LABEL, text, 0..text.len());
                let stops: Vec<_> = crate::grapheme::boundaries(text).collect();
                assert_eq!(line.stops.len(), stops.len());
                let span = line.stops.last().unwrap().1 - line.stops[0].1;
                assert!((span - frame.measure(text, LABEL)).abs() < 0.01);
                for n in 0..=500 {
                    let x = n as f32 * 0.5;
                    assert!(stops.contains(&line.hit(x, false)));
                    assert!(stops.contains(&line.hit(x, true)));
                    assert!(stops.contains(&line.drag(x, Area(22., 6., 145., 32.))));
                }
            }
        }
    }

    #[test]
    fn mixed_selections_follow_glyphs_and_keep_logical_bytes() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.25, 2.] {
            let frame = renderer.frame(480, 240, scale, Theme::default()).unwrap();
            let text = "xAאבגZy";
            let mut line = TextLine::new(&frame, 15., LABEL, text, 1..9);
            let left = line.edge(2);
            let right = line.edge(8);
            assert!(left > 15. && left < line.edge(6));
            assert!(line.edge(6) < line.edge(4) && line.edge(4) < right);
            assert_eq!(line.hit((left + line.edge(6)) * 0.5, true), 6);
            assert_eq!(line.hit(line.edge(4), false), 4);
            assert_eq!(line.hit(line.edge(6), false), 6);
            assert_eq!(line.highlights(0..4), [15.0..left, line.edge(4)..right]);
            assert_eq!(
                line.highlights(2..8),
                std::iter::once(left..right).collect::<Vec<_>>()
            );
            assert_eq!(line.highlights(0..text.len()).len(), 1);
            assert!(line.highlights(0..1).is_empty());
            assert_eq!(line.drag(0., Area(10., 5., 120., 20.)), 0);
            line.map_preedit(2..3, 6);
            assert_eq!(line.hit(line.edge(4), false), 4);
            assert!(line.stops.iter().all(|(at, _)| *at <= 4));
        }
    }

    #[test]
    fn scrolling_preserves_number_runs_and_tracks_the_same_logical_hit() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.25, 2.] {
            let frame = renderer.frame(540, 120, scale, Theme::default()).unwrap();
            let text = "אבג 01 02 03 04 05 06 07 08 09 10 11 12 13 14 15 16 17 18 19 20";
            let mut line = TextLine::new(&frame, 20., LABEL, text, 0..text.len());
            let end = text.len();
            let first = line.follow(end, 96., 0.);
            assert_eq!(first, 0.);
            let number = line.edge(end - 1);
            assert!(number > 20. && number < line.edge(end));
            assert_eq!(line.hit(number, false), end - 1);
            assert_eq!(line.hit(number + 1., true), end - 1);
            let shift = line.follow(0, 96., first);
            assert!(shift > 0.);
            assert!((line.edge(0) - 116.).abs() < 0.001);
            assert_eq!(line.hit(116., false), 0);
            assert_eq!(line.follow(end, 96., shift), first);
            assert_eq!(line.edge(end - 1), number);
            let mut scroll = 0.;
            for caret in crate::grapheme::boundaries(text) {
                scroll = line.follow(caret, 96., scroll);
                assert!((20.0..=116.0).contains(&line.edge(caret)));
                assert!(line
                    .highlights(0..end)
                    .iter()
                    .all(|r| r.start >= 20. && r.end <= 116.));
                assert_eq!(line.follow(caret, 96., scroll), scroll);
            }
            let short = "שלום";
            let mut line = TextLine::new(&frame, 20., LABEL, short, 0..short.len());
            assert_eq!(line.follow(0, 96., scroll), 0.);
            assert!((line.edge(0) - 116.).abs() < 0.001);
            assert_eq!(line.hit(116., false), 0);
            assert_eq!(line.hit(20., false), short.len());
        }
    }

    #[test]
    fn viewport_limits_glyphs_and_selection_at_every_scale() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.25, 2.] {
            let mut frame = renderer.frame(360, 90, scale, Theme::default()).unwrap();
            for text in [
                "AB 👩🏽‍💻 e\u{301}CDEF 1234567890",
                "אבג 01 02 03 04 05 06",
                "12 قهوة في محطة الرياض",
            ] {
                let mut line = TextLine::new(&frame, 18.25, LABEL, text, 0..text.len());
                for width in [0., 1., 53.5] {
                    frame.pixels.data_mut().fill(0);
                    line.follow(text.len(), width, 0.);
                    line.paint(&mut frame, text, 20., LABEL, crate::tokens::WINDOW_INK);
                    let mut visible = false;
                    for (n, pixel) in frame.pixels.pixels().iter().enumerate() {
                        if pixel.alpha() != 0 {
                            visible = true;
                            let px = (n % 360) as f32;
                            assert!(
                                px >= (18.25 * scale).ceil()
                                    && px < ((18.25 + width) * scale).floor()
                            );
                        }
                    }
                    assert!(width < 50. || visible);
                    if width == 0. {
                        assert!(line.highlights(0..text.len()).is_empty());
                    }
                }
            }
        }
    }

    #[test]
    fn rtl_paragraph_drag_and_number_order_are_independent() {
        let mut renderer = Renderer::new().unwrap();
        let frame = renderer.frame(480, 240, 1., Theme::default()).unwrap();
        let text = "אב 123";
        let line = TextLine::new(&frame, 15., LABEL, text, 0..text.len());
        assert!(line.edge(0) > line.edge(2));
        assert!(line.edge(6) < line.edge(7));
        assert_eq!(line.hit(line.edge(7), false), 7);
        assert_eq!(line.drag(0., Area(10., 5., 120., 20.)), text.len());
        assert_eq!(line.drag(150., Area(10., 5., 120., 20.)), 0);
    }

    #[test]
    fn preedit_hits_refer_to_the_original_selection() {
        let mut renderer = Renderer::new().unwrap();
        let frame = renderer.frame(480, 240, 1., Theme::default()).unwrap();
        let shown = "aTürkçez";
        let mut line = TextLine::new(&frame, 40., LABEL, shown, 0..shown.len());
        let middle = line.edge(4);
        let right = line.edge(9);
        let after = line.edge(10);
        line.map_preedit(1..3, 8);
        assert_eq!(line.hit(middle, false), 1);
        assert_eq!(line.hit(right, false), 3);
        assert_eq!(line.hit(after, false), 4);
        assert_eq!(line.drag(600., Area(10., 20., 200., 30.)), 4);
    }

    #[test]
    fn hit_tests_use_utf8_offsets_at_every_scale() {
        let mut renderer = Renderer::new().unwrap();
        for scale in [1., 1.25, 2.] {
            let frame = renderer.frame(480, 240, scale, Theme::default()).unwrap();
            let s = "offİce Écran";
            let line = TextLine::new(&frame, 44., LABEL, s, 0..s.len());
            for (i, _) in s.char_indices() {
                assert_eq!(line.hit(line.edge(i), false), i);
            }
            assert!((line.edge(s.len()) - 44. - frame.measure(s, LABEL)).abs() < 0.01);
            let line = TextLine::new(&frame, 44., LABEL, s, 3..7);
            assert_eq!(line.hit(0., false), 3);
            assert_eq!(line.hit(150., false), 7);
            assert_eq!(line.drag(150., Area(40., 10., 60., 20.)), s.len());
            assert_eq!(line.drag(32., Area(40., 10., 60., 20.)), 0);
            let empty = TextLine::new(&frame, 44., LABEL, "", 0..0);
            assert_eq!(empty.hit(80., false), 0);
        }
    }

    #[test]
    fn fallback_stops_match_painted_width_across_faces_and_directions() {
        let mut renderer = Renderer::new().unwrap();
        let frame = renderer.frame(480, 240, 1.25, Theme::default()).unwrap();
        for (s, rtl) in [
            ("漢字 Café 한글", false),
            ("שלום", true),
            ("مرحبا بالعالم", true),
        ] {
            let line = TextLine::new(&frame, 12., LABEL, s, 0..s.len());
            for at in s.char_indices().map(|(at, _)| at).chain([s.len()]) {
                assert_eq!(line.hit(line.edge(at), false), at, "{s}");
            }
            let (left, right) = if rtl { (s.len(), 0) } else { (0, s.len()) };
            assert!((line.edge(left) - 12.).abs() < 0.01);
            assert!((line.edge(right) - 12. - frame.measure(s, LABEL)).abs() < 0.01);
        }
    }

    #[test]
    fn click_count_is_local_and_drag_expires_when_field_disappears() {
        let mut input = Input::default();
        let area = Area(0., 0., 90., 20.);
        let now = Stamp(std::time::Instant::now(), None);
        for id in [2, 3] {
            input.register_text(
                area,
                id,
                TextLine {
                    stops: vec![(0, 10.), (2, 22.)],
                    len: 2,
                    rtl: false,
                    viewport: None,
                    editor: None,
                },
            );
        }
        let action = Action::Control(2);
        for sel in [
            TextSelection::Place(2),
            TextSelection::Word(0),
            TextSelection::All,
        ] {
            assert_eq!(
                input.fields.press(action, (19., 10.), false, now),
                Some((2, sel))
            );
        }
        assert_eq!(
            input
                .fields
                .press(Action::Control(3), (19., 10.), true, now),
            Some((3, TextSelection::Extend(2)))
        );
        assert_eq!(input.fields.drag(6.), Some((3, TextSelection::Extend(0))));
        assert!(input.fields.drag(7.).is_none());
        input.pressed = Action::Control(3);
        input.fields.clear();
        input.prune_missing_targets();
        assert_eq!(input.pressed, Action::None);
        assert!(input.fields.dragging.is_none());
    }
}
