use super::*;
use tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, Stroke, Transform};

const WIDE: f32 = 780.;
const SMALL: f32 = 13.;
const SNIPPET_CHARS: usize = 130;

#[derive(Default)]
pub(super) struct Index {
    pub query: Editor,
    hidden: bool,
    width: f32,
    pub(super) offset: usize,
    limit: usize,
}

pub(super) struct Preview {
    title: String,
    body: String,
    questions: Vec<Range<usize>>,
    answers: Vec<Range<usize>>,
    width: f32,
    result: bool,
    height: f32,
}
impl Preview {
    fn new(f: &Frame, t: &Turn, width: f32) -> Self {
        let title = snippet(&t.question, 92);
        let body = snippet(&t.answer, SNIPPET_CHARS);
        let result =
            body.len() <= 10 && body.chars().any(|c| c.is_ascii_digit()) && t.note == "On device";
        let questions = wrap_at(f, &title, width - 24., BODY);
        let answers = wrap_at(f, &body, width - 24., LABEL);
        let height = 56.
            + questions.len().min(3) as f32 * 17.
            + if result {
                46.
            } else {
                answers.len().min(4) as f32 * 16.
            };
        Self {
            title,
            body,
            questions,
            answers,
            width,
            result,
            height,
        }
    }
}
impl Index {
    pub fn reset(&mut self) {
        self.query = Editor::default();
        self.offset = 0;
    }
}

fn matches_turn(turn: &Turn, q: &str) -> bool {
    q.is_empty()
        || turn.question.to_lowercase().contains(q)
        || turn.answer.to_lowercase().contains(q)
}

impl App {
    pub fn in_chat(&self) -> bool {
        self.page == Page::Chat && !self.dictation_only && !self.chat.turns.is_empty()
    }

    pub(super) fn finding(&self) -> bool {
        self.in_chat()
            && self.window_width >= WIDE
            && !self.chat.index.hidden
            && self.input.focus == Action::Control(FIND)
    }

    pub(super) fn navigate_chat(&mut self, id: usize) -> bool {
        if !self.in_chat() {
            return false;
        }
        let c = &mut self.chat;
        match id {
            RAIL if self.window_width >= WIDE => c.index.hidden = !c.index.hidden,
            FIND if self.window_width >= WIDE => {
                c.index.hidden = false;
                self.input.focus = Action::Control(FIND);
                return true;
            }
            FIND_CLEAR => c.index.reset(),
            LATEST => {
                c.scroll = None;
                c.jump = None;
                c.index.offset = 0;
            }
            JUMP.. if id - JUMP < c.turns.len() => c.jump = Some(id - JUMP),
            _ => return false,
        }
        self.input.focus = Action::Control(DRAFT);
        true
    }

    pub(super) fn index_key(&mut self, key: &Key, ctrl: bool, shift: bool) -> bool {
        if !self.in_chat() {
            return false;
        }
        if ctrl && matches!(key, Key::Character(k) if k.eq_ignore_ascii_case("f")) {
            return self.navigate_chat(FIND);
        }
        if !self.finding() {
            return false;
        }
        match key {
            Key::Named(NamedKey::Escape) => self.navigate_chat(FIND_CLEAR),
            Key::Named(NamedKey::Enter) => {
                let q = self.chat.index.query.text.trim().to_lowercase();
                if let Some(i) = self.chat.turns.iter().rposition(|t| matches_turn(t, &q)) {
                    self.navigate_chat(JUMP + i);
                }
                true
            }
            Key::Named(NamedKey::Tab) => false,
            _ if !ctrl || matches!(key, Key::Character(k) if k.eq_ignore_ascii_case("a")) => {
                self.chat.index.offset = 0;
                self.chat.index.query.key(key, ctrl, shift);
                true
            }
            _ => false,
        }
    }

    pub fn scroll_at(&mut self, x: f32, lines: i32) {
        if self.in_chat() && x >= 0. && x < self.chat.index.width {
            let index = &mut self.chat.index;
            index.offset = index
                .offset
                .saturating_add_signed(lines as isize * 18)
                .min(index.limit);
        } else {
            self.scroll(lines);
        }
    }

    pub(super) fn conversation(&mut self, f: &mut Frame, w: f32, h: f32, now: Instant) {
        let wide = w >= WIDE;
        let rail = if wide && !self.chat.index.hidden {
            (w * 0.3125).round().min(250.)
        } else {
            0.
        };
        self.chat.index.width = rail;
        if rail == 0. && self.input.focus == Action::Control(FIND) {
            self.input.focus = Action::Control(DRAFT);
        }
        let area = Area(0., 0., w, h);
        if self.opaque {
            f.rect(area, R_LG, SURFACE_CANVAS, None);
        }
        f.window_glass(w, h, Some(rail));
        let p = if f.theme.reduced {
            1.
        } else {
            self.reveal.map_or(1., |start| {
                (now.saturating_duration_since(start).as_secs_f32() / 0.28).min(1.)
            })
        };
        if p >= 1. {
            self.reveal = None;
        }
        let travel = 1. - (1. - p).powi(3);
        let width = (w - rail - if wide { 80. } else { 24. }).min(720.);
        let x = rail + ((w - rail - width) / 2.).round();
        let size = if wide { BODY } else { SMALL };
        let model = self.router.manual.as_deref().map(short).unwrap_or("Auto");
        let pick_w = (f.measure(model, BODY) + 36.).min(if wide { 145. } else { 94. });
        let text_w = width - 110. - pick_w;
        let multi = !self.listening()
            && (self.chat.draft.text.contains('\n')
                || f.measure(&self.chat.draft.text, size) > text_w - 4.);
        let height = if multi { 2. * (size + 6.) } else { 0. } + if wide { 40. } else { 34. };
        let destination = h - height - if wide { 23. } else { 12. };
        let top = (destination * travel).round();
        if top > 52. {
            self.input.chrome(f, w);
            if rail > 0. {
                f.label("DeepSystem", SP_3, 43., SECTION, rail - 56., WINDOW_INK);
                self.round(f, Action::Control(RAIL), rail - 25., 43.);
            } else if wide {
                self.round(f, Action::Control(RAIL), 25., 20.);
            }
        } else {
            self.begin_capsule(area);
        }
        let (status, tag) = self.prompt_status();
        let gap = if status.is_empty() && tag.is_empty() {
            10.
        } else {
            34.
        };
        let pad = if wide { 16. } else { 6. };
        // Build the per-turn layout before any visible index cards use it.
        if top > 95. || rail > 0. {
            self.transcript(
                f,
                Area(x + pad, 0., width - 2. * pad, destination - gap),
                top - gap,
                wide,
            );
        }
        if rail > 0. {
            self.index_cards(f, rail, h);
        }
        let inside = 44.;
        let origin = (w - 300.) / 2.;
        let left = origin + (x + inside - origin) * travel;
        let length = 300. + (width - inside * 2. - 300.) * travel;
        let cy = top + height / 2.;
        let field = Area(left, top, length, height);
        f.rect(
            field,
            height.min(38.) / 2.,
            if f.theme.dark {
                WINDOW_SELECTION
            } else {
                TILE.scale_alpha(0.88)
            },
            Some(HAIR),
        );
        let busy = self.busy();
        let listening = self.listening();
        if !busy {
            self.input.register(field, Action::Control(DRAFT));
        }
        if listening {
            self.meter(f, left + 12., cy, length - 24.);
        } else {
            let leading = size + 6.;
            let lines = if multi { 3. } else { 1. };
            self.chat.draft.paint_at(
                f,
                Area(
                    left + 12.,
                    cy - leading * lines / 2.,
                    length - 22. - if busy { 0. } else { pick_w },
                    leading * lines,
                ),
                "Ask DeepSystem",
                self.input.focus == Action::Control(DRAFT) && !busy,
                false,
                size,
            );
        }
        if !busy {
            self.picker(f, left + length - pick_w, cy, pick_w);
        }
        if travel > 0.5 {
            if !busy || listening {
                self.round(
                    f,
                    Action::Control(if listening { STOP } else { MORE }),
                    left - 26.,
                    cy,
                );
            }
            let right = if listening || (!busy && self.chat.draft.text.trim().is_empty()) {
                DICTATE
            } else if busy {
                STOP
            } else {
                SEND
            };
            self.round(f, Action::Control(right), left + length + 26., cy);
        }
        if top > 80. {
            let remaining = if tag.is_empty() { 0. } else { 100. };
            f.label(
                &status,
                x + 8.,
                top - 17.,
                LABEL,
                width - 16. - remaining,
                DIM,
            );
            if !tag.is_empty() {
                self.input.button(
                    f,
                    Area(x + width - 96., top - 29., 92., 24.),
                    if tag == "Latest" { LATEST } else { UNSET },
                    &tag,
                    false,
                );
            }
        }
    }

    fn round(&mut self, f: &mut Frame, action: Action, x: f32, y: f32) {
        let area = Area(x - 16., y - 16., 32., 32.);
        self.input.register(area, action);
        let focus = self.input.focus == action;
        let solid = matches!(action, Action::Control(SEND | STOP))
            || action == Action::Control(DICTATE) && self.listening();
        let bg = if solid {
            f.theme.focus()
        } else if f.theme.dark {
            WINDOW_SELECTION
        } else {
            TILE.scale_alpha(0.86)
        };
        let sz = if matches!(action, Action::Control(MORE | SEND | STOP | DICTATE)) {
            16.
        } else {
            13.
        };
        let disk = Area(x - sz, y - sz, sz * 2., sz * 2.);
        if action == Action::Control(RAIL) {
            if let Some(hover) = self.input.highlight(action) {
                f.rect(disk, R_SM, hover, None);
            } else if focus {
                f.rect(disk, R_SM, TILE, Some(f.theme.focus()));
            }
        } else {
            f.rect(
                disk,
                sz,
                bg,
                Some(if focus { f.theme.focus() } else { HAIR }),
            );
            if let Some(hover) = self.input.highlight(action) {
                f.rect(disk, sz, hover, None);
            }
        }
        let ink = if solid { FILL } else { INK };
        let mut path = PathBuilder::new();
        let mut line = |x1: f32, y1: f32, x2: f32, y2: f32| {
            path.move_to(x + x1, y + y1);
            path.line_to(x + x2, y + y2);
        };
        match action {
            Action::Control(FIND_CLEAR) => {
                line(-3.7, -3.7, 3.7, 3.7);
                line(3.7, -3.7, -3.7, 3.7);
            }
            Action::Control(RAIL) => {
                for j in [-5., 5.] {
                    line(-7., j, 7., j);
                }
                for j in [-7., -2., 7.] {
                    line(j, -5., j, 5.);
                }
            }
            Action::Control(MORE) => {
                line(-5.5, 0., 5.5, 0.);
                line(0., -5.5, 0., 5.5);
            }
            Action::Control(STOP) => {
                f.rect(Area(x - 4.5, y - 4.5, 9., 9.), 2., ink, None);
                return;
            }
            Action::Control(SEND) => {
                line(0., 6., 0., -6.);
                line(-5., -1., 0., -6.);
                line(5., -1., 0., -6.);
            }
            Action::Control(DICTATE) if self.listening() => {
                line(-6., 0., -2., 4.);
                line(-2., 4., 6., -4.);
            }
            Action::Control(DICTATE) => {
                line(0., 4., 0., 7.);
                path.move_to(x - 5., y);
                path.cubic_to(x - 5., y + 6., x + 5., y + 6., x + 5., y);
                path.move_to(x - 2.5, y);
                path.line_to(x - 2.5, y - 4.);
                path.cubic_to(x - 2.5, y - 7.5, x + 2.5, y - 7.5, x + 2.5, y - 4.);
                path.line_to(x + 2.5, y);
                path.cubic_to(x + 2.5, y + 3.4, x - 2.5, y + 3.4, x - 2.5, y);
            }
            _ => return,
        }
        let mut p = Paint::default();
        p.set_color(f.theme.color(ink));
        let scale = f.pixels.width() as f32 / self.window_width;
        f.pixels.stroke_path(
            &path.finish().unwrap(),
            &p,
            &Stroke {
                width: if solid { 1.9 } else { 1.45 },
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            },
            Transform::from_scale(scale, scale),
            None,
        );
    }

    fn transcript(&mut self, f: &mut Frame, area: Area, bottom: f32, wide: bool) {
        let Area(left, _, width, settled) = area;
        let size = if wide { BODY + 1. } else { SMALL };
        let leading = if wide { 22. } else { 18. };
        let c = &mut self.chat;
        let mut total = 0;
        let mut jump = None;
        let mut anchor = None;
        // Preserve the turn being read across a resize, even when only earlier answers wrap differently.
        let reflow = c
            .layouts
            .first()
            .is_some_and(|l| l.width != width || l.font != size);
        if let Some(mut offset) = c.scroll.filter(|_| reflow) {
            for (i, (l, t)) in c.layouts.iter().zip(&c.turns).enumerate() {
                if offset < l.rows(t) {
                    anchor = Some((i, offset, l.rows(t)));
                    break;
                }
                offset -= l.rows(t);
            }
        }
        let question_w = (width * 0.78).min(width - 88.);
        c.layouts.resize_with(c.turns.len(), Default::default);
        for (i, (t, l)) in c.turns.iter().zip(&mut c.layouts).enumerate() {
            if c.jump == Some(i) {
                jump = Some(total);
            }
            if l.width != width || l.font != size {
                l.font = size;
                l.width = width;
                l.question = wrap_at(f, &t.question, question_w - 24., size);
                l.answer.clear();
                l.len = 0;
            }
            if l.len != t.answer.len() {
                if l.len < 4 * SNIPPET_CHARS || t.answer.len() < l.len {
                    l.preview = None;
                }
                let start = if t.answer.len() < l.len {
                    l.answer.clear();
                    0
                } else {
                    l.answer.pop().map_or(0, |r| r.start)
                };
                l.answer.extend(
                    wrap_at(f, &t.answer[start..], width - 3., size)
                        .into_iter()
                        .map(|r| r.start + start..r.end + start),
                );
                l.len = t.answer.len();
            }
            if let Some((_, row, old)) = anchor.filter(|(n, _, _)| *n == i) {
                c.scroll = Some(total + row * l.rows(t) / old);
            }
            total += l.rows(t);
        }
        let cap = ((settled - 49.) / leading).max(1.) as usize;
        let max = total.saturating_sub(cap);
        let offset = jump.or(c.scroll).unwrap_or(max).min(max);
        c.scroll = (offset < max).then_some(offset);
        self.max_scroll = max;
        let mut y = 49. - offset as f32 * leading;
        let visible_top = 47.;
        for (i, (t, l)) in c.turns.iter().zip(&c.layouts).enumerate() {
            let start = y;
            let block = l.rows(t) as f32 * leading;
            if start + block <= visible_top {
                y += block;
                continue;
            }
            if start >= bottom {
                break;
            }
            let qh = l.question.len() as f32 * leading + 10.;
            let qw = if l.question.len() == 1 {
                (f.measure(&t.question, size) + 23.).min(question_w)
            } else {
                question_w
            };
            let qx = left + width - qw;
            let a = start.max(visible_top);
            let b = (start + qh).min(bottom);
            if b > a {
                let selected = c.jump == Some(i);
                f.rect(
                    Area(qx, a, qw, b - a),
                    14f32.min((b - a) / 2.),
                    if selected { TILE_ON } else { WINDOW_SELECTION },
                    selected.then(|| f.theme.focus().scale_alpha(0.35)),
                );
            }
            let draw_lines =
                |f: &mut Frame, text: &str, rows: &[Range<usize>], x: f32, top: f32, limit: f32| {
                    let skip = ((visible_top - top) / leading).ceil().max(0.) as usize;
                    for (n, r) in rows.iter().enumerate().skip(skip) {
                        let yy = top + n as f32 * leading;
                        if yy + leading > bottom {
                            break;
                        }
                        f.label(&text[r.clone()], x, yy + leading / 2., size, limit, INK);
                    }
                };
            draw_lines(f, &t.question, &l.question, qx + 11., start + 5., qw - 18.);
            let answer_y = start + qh + leading - 10.;
            draw_lines(f, &t.answer, &l.answer, left, answer_y, width);
            let foot = answer_y + l.answer.len() as f32 * leading + leading * 0.66;
            if foot >= visible_top + 10. && foot < bottom - 10. {
                let message = if !wide && t.complete {
                    short(&t.model)
                } else {
                    &t.note
                };
                f.label(message, left, foot, LABEL_SM, width - 40., DIM);
                if self.can_copy && !t.answer.is_empty() && self.pending.is_none() {
                    Self::reply_copy(&mut self.input, f, left + width - 14., foot, i)
                }
            }
            let cy = foot + leading * 0.72;
            if self.pending.is_none() && cy >= visible_top && cy + 29. < bottom {
                if let Some(card) = &t.card {
                    self.input.button(
                        f,
                        Area(left, cy, width.min(230.), 28.),
                        APPLY + i,
                        &card.label(),
                        false,
                    );
                }
                if let Some(s) = &t.snapshot {
                    self.input.button(
                        f,
                        Area(left, cy, 112., 28.),
                        ADD + i * 2,
                        "Add to draft",
                        false,
                    );
                    if !s.windows.is_empty() {
                        self.input.button(
                            f,
                            Area(left + 120., cy, 119., 28.),
                            ADD + i * 2 + 1,
                            "Focus window",
                            false,
                        );
                    }
                }
            }
            y = start + block;
        }
        if max > 0 && bottom >= settled {
            let track = settled - 48.;
            let thumb = (track * cap as f32 / total as f32).max(18.).min(track);
            f.rect(
                Area(
                    left + width + 9.,
                    48. + (track - thumb) * offset as f32 / max as f32,
                    2.5,
                    thumb,
                ),
                R_PILL,
                WINDOW_CAPTION.scale_alpha(0.38),
                None,
            )
        }
    }

    fn index_cards(&mut self, f: &mut Frame, w: f32, h: f32) {
        let find = Area(SP_3, 64., w - 2. * SP_3, 30.);
        let focus = self.finding();
        self.input.register(find, Action::Control(FIND));
        f.rect(
            find,
            R_PILL,
            WINDOW_GLAZE,
            Some(if focus {
                f.theme.focus()
            } else {
                WINDOW_DIVIDER
            }),
        );
        f.icon("Search2", 17., 69.);
        let query = &self.chat.index.query;
        if query.text.is_empty() {
            f.label(
                "Find in this chat",
                47.,
                79.,
                LABEL,
                find.2 - 43.,
                WINDOW_HINT,
            );
        }
        let line = LABEL + 6.;
        query.paint_at(
            f,
            Area(47., 79. - line / 2., w - 94., line),
            "",
            focus,
            false,
            LABEL,
        );
        if !query.text.is_empty() {
            self.round(f, Action::Control(FIND_CLEAR), w - 30., 79.);
        }
        let c = &mut self.chat;
        let q = c.index.query.text.trim().to_lowercase();
        let col = ((find.2 - 10.) / 2.).floor();
        let mut ends = [0., 18.];
        let mut cards = Vec::new();
        // Keep only small snippets in the overview, including during a stream.
        for (i, t) in c
            .turns
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, t)| matches_turn(t, &q))
        {
            let col_id = if ends[0] <= ends[1] { 0 } else { 1 };
            // Only a changed snippet or a change in card width needs shaping.
            let slot = &mut c.layouts[i].preview;
            if slot.as_ref().is_some_and(|p| p.width != col) {
                *slot = None;
            }
            let preview = slot.get_or_insert_with(|| Preview::new(f, t, col));
            let area = Area(
                SP_3 + col_id as f32 * (col + 10.),
                ends[col_id],
                col,
                preview.height,
            );
            ends[col_id] += preview.height + 11.;
            cards.push((i, area));
        }
        c.index.limit = (ends[0].max(ends[1]) - (h - 114.)).max(0.).ceil() as usize;
        c.index.offset = c.index.offset.min(c.index.limit);
        if cards.is_empty() {
            f.label("No matches", SP_3, 130., BODY, find.2, WINDOW_CAPTION);
        }
        for (i, area) in cards {
            let Area(x, y, cw, ch) = area;
            let y = 114. + y - c.index.offset as f32;
            let top = y.max(102.);
            let bottom = (y + ch).min(h - 6.);
            if bottom - top < 6. {
                continue;
            }
            let Preview {
                title,
                body,
                questions,
                answers,
                result,
                ..
            } = c.layouts[i].preview.as_ref().unwrap();
            let result = *result;
            let rect = Area(x, top, cw, bottom - top);
            let action = Action::Control(JUMP + i);
            self.input.register(rect, action);
            let active = c.jump == Some(i) || self.input.focus == action;
            let tint = if result {
                TILE_ON.lerp(TILE, 0.42)
            } else {
                TILE
            };
            let r = R_XL.min((bottom - top) * 0.5);
            f.rect(
                rect,
                r,
                tint.scale_alpha(0.92),
                active.then(|| f.theme.focus()),
            );
            if let Some(fill) = self.input.highlight(action) {
                f.rect(rect, r, fill, None);
            }
            let result_size = if result && f.measure(body, 26.) <= cw - 24. {
                26.
            } else {
                BODY
            };
            let mut line = |text: &str, cy: f32, size: f32, ink: Pair| {
                if cy - size / 2. > top + 1. && cy + size / 2. < bottom - 1. {
                    f.label(text, x + 12., cy, size, cw - 23., ink);
                }
            };
            line(&format!("{:02}", i + 1), y + 18., LABEL_SM, DIM);
            let mut cy = y + 40.;
            for (n, row) in questions.iter().take(3).enumerate() {
                line(
                    if n == 2 {
                        &title[row.start..]
                    } else {
                        &title[row.clone()]
                    },
                    cy,
                    BODY,
                    INK,
                );
                cy += 17.;
            }
            if result {
                line(body, cy + 18., result_size, ON);
            } else {
                for (n, row) in answers.iter().take(4).enumerate() {
                    line(
                        if n == 3 {
                            &body[row.start..]
                        } else {
                            &body[row.clone()]
                        },
                        cy + 5.,
                        LABEL,
                        DIM,
                    );
                    cy += 16.;
                }
            }
        }
    }
}

fn snippet(text: &str, n: usize) -> String {
    text.chars()
        .take(n)
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    fn sample() -> App {
        let mut a = App::new(Settings::default(), String::new(), None, "");
        for (question, answer) in [
            ("Plan a morning photo walk", "Begin at the pond just after sunrise. Follow the boardwalk to the reeds, then circle back through the garden."),
            ("What should I pack?", "A camera, a small towel and a spare battery. A polarizing filter helps with glare on water."),
            ("3 × 24", "72"),
            ("How can I photograph a reflection?", "Get low, keep the lens level and wait for the wind to drop. Try including a little of the bank to frame the reflection."),
            ("Why do drops roll off lotus leaves?", "A lotus leaf has tiny bumps covered in wax crystals. They hold a thin layer of air under each drop, so very little water touches the leaf.\n\nAs the drop rolls away, it picks up dust and leaves a clean path behind it."),
            ("Where else can I see that?", "Look at a nasturtium leaf after rain. Tilt it gently and watch the beads race toward the edge.\n\nFor a close-up, put the light behind the leaf. The rim of each drop will catch the light."),
        ] {
            a.chat.turns.push(Turn {
                question: question.into(),
                answer: answer.into(),
                note: if answer == "72" { "On device" } else { "" }.into(),
                ..Default::default()
            });
        }
        a.can_copy = true;
        a
    }

    fn paint(a: &mut App, w: u32, h: u32, dark: bool, name: &str) {
        let out = std::env::var_os("FINN_CHAT_PREVIEW_DIR");
        let s = if out.is_some() && !name.is_empty() {
            2
        } else {
            1
        };
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer
            .frame(
                w * s,
                h * s,
                s as f32,
                Theme {
                    dark,
                    ..Default::default()
                },
            )
            .unwrap();
        a.paint(&mut f, w as f32, h as f32);
        if let Some(dir) = out.filter(|_| !name.is_empty()) {
            f.pixels
                .save_png(std::path::PathBuf::from(dir).join(format!("{name}.png")))
                .unwrap();
        }
    }

    fn assert_native_chrome(a: &App, w: f32) {
        assert_eq!(a.input.hit(100., 20.), Action::Drag);
        assert_eq!(a.input.hit(w - 80., 20.), Action::Maximize);
        assert_eq!(a.input.hit(w - 50., 20.), Action::Minimize);
        assert_eq!(a.input.hit(w - 20., 20.), Action::Close);
    }

    #[test]
    fn compact_tracks_live_window_theme_without_losing_the_draft() {
        let mut a = sample();
        a.insert("Keep this");
        let mut renderer = Renderer::new().unwrap();
        for opaque in [false, true] {
            a.opaque = opaque;
            for dark in [false, true, false] {
                let theme = Theme {
                    dark,
                    ..Default::default()
                };
                let mut reference = renderer.frame(388, 460, 1., theme).unwrap();
                if opaque {
                    reference.rect(Area(0., 0., 388., 460.), R_LG, SURFACE_CANVAS, None);
                }
                reference.window_glass(388., 460., Some(0.));
                let expected = reference.pixels.pixel(32, 20).unwrap();
                drop(reference);
                let mut frame = renderer.frame(388, 460, 1., theme).unwrap();
                a.paint(&mut frame, 388., 460.);
                assert_eq!(frame.pixels.pixel(32, 20).unwrap(), expected);
                assert_eq!(a.chat.draft.text, "Keep this");
                assert_eq!(a.chat.turns.len(), 6);
            }
        }
    }

    #[test]
    fn resize_find_and_restore_one_conversation() {
        let mut a = sample();
        paint(&mut a, 388, 460, false, "compact-light");
        paint(&mut a, 388, 460, true, "compact");
        assert_native_chrome(&a, 388.);
        assert_eq!(a.input.hit(358., 431.), Action::Control(DICTATE));
        assert_eq!(a.input.hit(30., 431.), Action::Control(MORE));
        assert!(a.max_scroll > 0);
        paint(&mut a, 1080, 728, false, "expanded");
        assert_native_chrome(&a, 1080.);
        assert_eq!(a.input.hit(60., 130.), Action::Control(JUMP + 5));
        assert_eq!(a.chat.index.width, 250.);
        assert_eq!(a.input.hit(225., 43.), Action::Control(RAIL));
        assert_eq!(a.input.hit(60., 60.), Action::None);
        assert_eq!(a.input.hit(60., 79.), Action::Control(FIND));
        a.insert("Draft");
        a.key(&Key::Character("f".into()), true, false);
        a.insert("Boardwalk");
        paint(&mut a, 1080, 728, false, "");
        assert_eq!(a.input.hit(60., 130.), Action::Control(JUMP));
        a.key(&Key::Named(NamedKey::Enter), false, false);
        paint(&mut a, 1080, 728, false, "");
        assert_eq!(a.chat.jump, Some(0));
        assert_eq!(a.chat.scroll, Some(0));
        a.activate(RAIL);
        paint(&mut a, 1080, 728, false, "");
        assert_eq!(a.chat.index.width, 0.);
        assert_native_chrome(&a, 1080.);
        assert_eq!(a.input.hit(25., 20.), Action::Control(RAIL));
        assert_ne!(a.input.hit(60., 79.), Action::Control(FIND));
        a.activate(LATEST);
        paint(&mut a, 388, 460, false, "");
        assert_eq!(a.chat.scroll, None);
        assert_eq!(a.chat.turns.len(), 6);
        assert_eq!(a.chat.draft.text, "Draft");
        assert_eq!(a.input.hit(358., 431.), Action::Control(SEND));
        assert_native_chrome(&a, 388.);
    }

    #[test]
    fn expanding_during_the_first_slide_and_stream() {
        let mut a = App::new(Settings::default(), "24*7".into(), None, "");
        a.submit(None);
        let mut renderer = Renderer::new().unwrap();
        let mut f = renderer.frame(900, 480, 1., Theme::default()).unwrap();
        a.paint_at(&mut f, 900., 480., a.reveal.unwrap());
        assert_eq!(a.input.hit(50., 130.), Action::Control(JUMP));
        a.chat.turns[0].answer = "168".into();
        a.chat.turns[0].note = "On device".into();
        a.reveal = None;
        a.paint(&mut f, 900., 480.);
        assert!(a.chat.layouts[0].preview.as_ref().unwrap().result);
        a.activate(RAIL);
        a.paint(&mut f, 900., 480.);
        a.key(&Key::Character("f".into()), true, false);
        a.insert("168");
        assert_eq!(a.chat.index.query.text, "168");
        assert!(a.chat.draft.text.is_empty());
    }

    #[test]
    fn sidebar_scroll_is_independent_and_clear_removes_previews() {
        let mut a = sample();
        paint(&mut a, 820, 358, true, "");
        assert!(a.chat.index.limit > 0);
        a.scroll_at(100., 6);
        assert_eq!(a.chat.scroll, None);
        assert!(a.chat.index.offset > 0);
        a.scroll_at(640., -2);
        assert!(a.chat.scroll.is_some());
        a.activate(FIND);
        a.insert("nothing matches");
        paint(&mut a, 820, 358, true, "");
        assert_eq!(a.chat.index.limit, 0);
        a.key(&Key::Named(NamedKey::Escape), false, false);
        assert_eq!(a.input.focus, Action::Control(DRAFT));
        a.activate(CONFIRM);
        assert!(a.chat.index.query.text.is_empty() && a.chat.turns.is_empty());
    }
}
