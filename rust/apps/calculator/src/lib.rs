//! Native CPU-rendered Calculator client built on `finn_native`.
#![forbid(unsafe_code)]

// The shared parser uses a mode-dependent conversion and tests decimal formatting.
#[allow(clippy::wrong_self_convention, clippy::approx_constant)]
mod expr;

use expr::{evaluate, format_result, AngleMode};
use finn_native::{
    tokens::*,
    window::{self, Action, Client, Input, Key, NamedKey},
    Area, Frame,
};
use std::error::Error;

const MAX_EXPR_CHARS: usize = 256;
const MAX_HISTORY: usize = 50;
const ID_MODE: usize = 0;
const ID_SCI: usize = 1;
const ID_HIST: usize = 2;
const NEWER: usize = 4;
const OLDER: usize = 5;
const PAGE: usize = 3;
const ID_LEFT_PAREN: usize = 3;
const MC: usize = 6;
const MR: usize = 7;
const M_ADD: usize = 8;
const M_SUB: usize = 9;
const ID_STD_BASE: usize = 10;
const ID_COPY: usize = 30;
const ID_RIGHT_PAREN: usize = 31;
const ID_BKSP: usize = ID_STD_BASE;
const ID_PERCENT: usize = ID_STD_BASE + 2;
const ID_SCI_BASE: usize = 40;
const ID_HIST_BASE: usize = 100;

const STD_KEYS: [[&str; 4]; 5] = [
    ["Del", "AC", "%", "÷"],
    ["7", "8", "9", "×"],
    ["4", "5", "6", "−"],
    ["1", "2", "3", "+"],
    ["±", "0", ".", "="],
];
const SCI_KEYS: [[(&str, &str); 3]; 6] = [
    [("sin", "sin("), ("cos", "cos("), ("tan", "tan(")],
    [("asin", "asin("), ("acos", "acos("), ("atan", "atan(")],
    [("sqrt", "sqrt("), ("ln", "ln("), ("log", "log(")],
    [(",", ","), ("abs", "abs("), ("^", "^")],
    [("π", "pi"), ("e", "e"), ("n!", "!")],
    [("pow", "pow("), ("x²", "square"), ("1/x", "reciprocal")],
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct HistoryEntry {
    expr: String,
    result: expr::EvalResult<String>,
    mode: AngleMode,
}

struct DisplaySlice {
    text: String,
    prefix_bytes: usize,
    char_start: usize,
    char_end: usize,
}

impl DisplaySlice {
    fn x_offset(&self, f: &Frame, size: f32, char_idx: usize) -> f32 {
        let rel = char_idx.clamp(self.char_start, self.char_end) - self.char_start;
        let tail = &self.text[self.prefix_bytes..];
        let rel_bytes = tail
            .char_indices()
            .nth(rel)
            .map_or(tail.len(), |(idx, _)| idx);
        f.measure(&self.text[..self.prefix_bytes + rel_bytes], size)
    }
}

struct Calculator {
    expr: String,
    cursor: Option<usize>,
    anchor: Option<usize>,
    subtitle: String,
    error: Option<&'static str>,
    just_eval: bool,
    repeat: Option<(f64, expr::Binary)>,
    mode: AngleMode,
    sci: bool,
    hist_open: bool,
    history: Vec<HistoryEntry>,
    offset: usize,
    memory: f64,
}

impl Calculator {
    fn new() -> Self {
        Self {
            expr: String::new(),
            cursor: None,
            anchor: None,
            subtitle: String::new(),
            error: None,
            just_eval: false,
            repeat: None,
            mode: AngleMode::Radians,
            sci: false,
            hist_open: false,
            history: Vec::new(),
            offset: 0,
            memory: 0.,
        }
    }
    fn char_len(&self) -> usize {
        self.expr.chars().count()
    }
    fn cursor_pos(&self) -> usize {
        let len = self.char_len();
        self.cursor.map_or(len, |pos| pos.min(len))
    }
    fn set_cursor(&mut self, pos: usize) {
        let len = self.char_len();
        self.cursor = (pos < len).then_some(pos);
    }
    fn byte_offset(&self, char_idx: usize) -> usize {
        self.expr
            .char_indices()
            .nth(char_idx)
            .map_or(self.expr.len(), |(idx, _)| idx)
    }
    fn selection(&self) -> Option<(usize, usize)> {
        let len = self.char_len();
        let anchor = self.anchor?.min(len);
        let cursor = self.cursor_pos();
        if anchor == cursor {
            None
        } else if anchor < cursor {
            Some((anchor, cursor))
        } else {
            Some((cursor, anchor))
        }
    }
    fn selected_text(&self) -> Option<&str> {
        let (start, end) = self.selection()?;
        Some(&self.expr[self.byte_offset(start)..self.byte_offset(end)])
    }
    fn copy_text(&self) -> &str {
        if let Some(message) = self.error {
            message
        } else if let Some(selected) = self.selected_text() {
            selected
        } else if self.expr.is_empty() {
            "0"
        } else {
            self.expr.as_str()
        }
    }
    fn select_all(&mut self) {
        if self.error.is_some() || self.expr.is_empty() {
            return;
        }
        self.just_eval = false;
        self.repeat = None;
        self.anchor = Some(0);
        self.cursor = None;
    }
    #[cfg(test)]
    fn select_range(&mut self, start: usize, end: usize) {
        if self.error.is_some() {
            return;
        }
        let len = self.char_len();
        let start = start.min(len);
        let end = end.min(len);
        self.just_eval = false;
        self.repeat = None;
        self.anchor = (start != end).then_some(start);
        self.set_cursor(end);
    }
    fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        let b_start = self.byte_offset(start);
        let b_end = self.byte_offset(end);
        self.expr.drain(b_start..b_end);
        self.anchor = None;
        self.set_cursor(start);
        self.just_eval = false;
        self.repeat = None;
        true
    }
    fn move_cursor(&mut self, target: usize, extend: bool) {
        if self.error.is_some() {
            return;
        }
        let len = self.char_len();
        let target = target.min(len);
        let pos = self.cursor_pos();
        self.just_eval = false;
        self.repeat = None;
        if extend {
            let anchor = self.anchor.map_or(pos, |a| a.min(len));
            self.anchor = (anchor != target).then_some(anchor);
        } else {
            self.anchor = None;
        }
        self.set_cursor(target);
    }
    fn move_left(&mut self, extend: bool) {
        if self.error.is_some() {
            return;
        }
        if !extend {
            if let Some((start, _)) = self.selection() {
                self.move_cursor(start, false);
                return;
            }
        }
        let target = self.cursor_pos().saturating_sub(1);
        self.move_cursor(target, extend);
    }
    fn move_right(&mut self, extend: bool) {
        if self.error.is_some() {
            return;
        }
        if !extend {
            if let Some((_, end)) = self.selection() {
                self.move_cursor(end, false);
                return;
            }
        }
        let target = (self.cursor_pos() + 1).min(self.char_len());
        self.move_cursor(target, extend);
    }
    fn move_home(&mut self, extend: bool) {
        self.move_cursor(0, extend);
    }
    fn move_end(&mut self, extend: bool) {
        let len = self.char_len();
        self.move_cursor(len, extend);
    }
    fn clear(&mut self) {
        self.expr.clear();
        self.cursor = None;
        self.anchor = None;
        self.subtitle.clear();
        self.error = None;
        self.repeat = None;
        self.just_eval = false;
    }
    fn backspace(&mut self) {
        if self.error.is_some() {
            self.clear();
            return;
        }
        if self.delete_selection() {
            return;
        }
        if self.just_eval {
            self.clear();
            return;
        }
        let pos = self.cursor_pos();
        if pos > 0 {
            let b_prev = self.byte_offset(pos - 1);
            let b_pos = self.byte_offset(pos);
            self.expr.drain(b_prev..b_pos);
            self.set_cursor(pos - 1);
        }
    }
    fn delete_forward(&mut self) {
        if self.error.is_some() {
            self.clear();
            return;
        }
        if self.delete_selection() {
            return;
        }
        let pos = self.cursor_pos();
        if pos < self.char_len() {
            let b_pos = self.byte_offset(pos);
            let b_next = self.byte_offset(pos + 1);
            self.expr.drain(b_pos..b_next);
            self.set_cursor(pos);
            self.just_eval = false;
            self.repeat = None;
        }
    }
    fn cut(&mut self, i: &mut Input) {
        if !i.can_copy() || self.error.is_some() {
            return;
        }
        let Some(selected) = self.selected_text().map(str::to_owned) else {
            return;
        };
        i.copy(&selected);
        self.delete_selection();
    }
    fn append(&mut self, token: &str, is_op: bool) {
        if self.error.is_some() {
            self.clear();
        }
        if self.just_eval {
            if !is_op {
                self.expr.clear();
                self.cursor = None;
                self.anchor = None;
            }
            self.subtitle.clear();
            self.just_eval = false;
            self.repeat = None;
        }
        let len = self.char_len();
        let tok_len = token.chars().count();
        if let Some((start, end)) = self.selection() {
            if len - (end - start) + tok_len <= MAX_EXPR_CHARS {
                let b_start = self.byte_offset(start);
                let b_end = self.byte_offset(end);
                self.expr.replace_range(b_start..b_end, token);
                self.anchor = None;
                self.set_cursor(start + tok_len);
            }
        } else if len + tok_len <= MAX_EXPR_CHARS {
            let pos = self.cursor_pos();
            let b_pos = self.byte_offset(pos);
            self.expr.insert_str(b_pos, token);
            self.set_cursor(pos + tok_len);
        }
    }
    fn toggle_sign(&mut self) {
        if self.error.is_some() {
            return;
        }
        let text = self.expr.as_str();
        let wrapped = text
            .strip_prefix("-(")
            .and_then(|s| s.strip_suffix(')'))
            .filter(|inner| {
                let mut depth = 0i32;
                for c in inner.chars() {
                    match c {
                        '(' => depth += 1,
                        ')' => depth -= 1,
                        _ => {}
                    }
                    if depth < 0 {
                        return false;
                    }
                }
                depth == 0
            });
        let next = if let Some(inner) = wrapped {
            inner.to_owned()
        } else if text == "-" || text.parse::<f64>().is_ok() || text.is_empty() {
            text.strip_prefix('-')
                .map_or_else(|| format!("-{text}"), str::to_owned)
        } else {
            format!("-({text})")
        };
        if next.chars().count() <= MAX_EXPR_CHARS {
            self.expr = next;
            self.cursor = None;
            self.anchor = None;
            self.just_eval = false;
        }
    }

    fn memory_action(&mut self, id: usize) {
        match id {
            MC => self.memory = 0.,
            MR => {
                let value = if self.memory.abs() >= 1e12
                    || (self.memory != 0. && self.memory.abs() < 1e-7)
                {
                    format!("{:e}", self.memory)
                } else {
                    self.memory.to_string()
                };
                let has_selection = self.error.is_none() && self.selection().is_some();
                let insert_pos = self
                    .selection()
                    .map_or_else(|| self.cursor_pos(), |(start, _)| start);
                let after_op = self.error.is_none()
                    && insert_pos > 0
                    && self.expr[..self.byte_offset(insert_pos)]
                        .ends_with(['+', '-', '−', '×', '÷', '*', '/', '^', '(', ',']);
                if has_selection || after_op {
                    let token = if self.memory < 0. && after_op {
                        format!("({value})")
                    } else {
                        value
                    };
                    self.append(&token, false);
                } else {
                    self.clear();
                    self.expr = value;
                    self.just_eval = true;
                }
            }
            M_ADD | M_SUB if self.error.is_none() => {
                let Ok(current) = evaluate(&self.expr, self.mode) else {
                    self.subtitle = "Cannot store this expression".into();
                    return;
                };
                let next = if id == M_ADD {
                    self.memory + current
                } else {
                    self.memory - current
                };
                if next.is_finite() {
                    self.memory = next;
                    self.subtitle.clear();
                } else {
                    self.subtitle = "Memory overflow".into();
                }
            }
            _ => {}
        }
    }

    // Preserve the most recent operand at the right edge, including multibyte operators.
    fn display_tail<'a>(
        f: &Frame,
        text: &'a str,
        size: f32,
        width: f32,
    ) -> std::borrow::Cow<'a, str> {
        if f.measure(text, size) <= width {
            return text.into();
        }
        let starts: Vec<_> = text.char_indices().map(|(i, _)| i).collect();
        let available = width - f.measure("…", size);
        let idx = starts.partition_point(|&i| f.measure(&text[i..], size) > available);
        format!(
            "…{}",
            &text[starts.get(idx).copied().unwrap_or(text.len())..]
        )
        .into()
    }
    fn display_window(
        f: &Frame,
        text: &str,
        size: f32,
        width: f32,
        cursor_char: usize,
    ) -> DisplaySlice {
        let starts: Vec<usize> = text
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(text.len()))
            .collect();
        let n = starts.len() - 1;
        if f.measure(text, size) <= width {
            return DisplaySlice {
                text: text.to_owned(),
                prefix_bytes: 0,
                char_start: 0,
                char_end: n,
            };
        }
        let cursor = cursor_char.min(n);
        let ell_w = f.measure("…", size);
        let slice_width = |s: usize, e: usize| {
            let mut w = f.measure(&text[starts[s]..starts[e]], size);
            if s > 0 {
                w += ell_w;
            }
            if e < n {
                w += ell_w;
            }
            w
        };
        let tail_start = {
            let available = width - ell_w;
            let idx = starts[1..=n].partition_point(|&b| f.measure(&text[b..], size) > available);
            (idx + 1).min(n)
        };
        let (char_start, char_end) = if cursor >= tail_start {
            (tail_start, n)
        } else {
            let head_end = (0..n)
                .collect::<Vec<_>>()
                .partition_point(|&e| slice_width(0, e + 1) <= width);
            if cursor == 0 || cursor < head_end {
                (0, head_end)
            } else {
                let left_budget = (width - ell_w).max(0.) * 0.5;
                let s = (1..=cursor)
                    .find(|&s| {
                        ell_w + f.measure(&text[starts[s]..starts[cursor]], size) <= left_budget
                    })
                    .unwrap_or(cursor);
                let e = if slice_width(s, n) <= width {
                    n
                } else {
                    let span = (cursor..n).collect::<Vec<_>>();
                    cursor + span.partition_point(|&e| slice_width(s, e + 1) <= width)
                };
                let s = (0..=s)
                    .find(|&cand| slice_width(cand, e) <= width)
                    .unwrap_or(s);
                (s, e)
            }
        };
        let mut rendered = String::new();
        let prefix_bytes = if char_start > 0 {
            rendered.push('…');
            '…'.len_utf8()
        } else {
            0
        };
        rendered.push_str(&text[starts[char_start]..starts[char_end]]);
        if char_end < n {
            rendered.push('…');
        }
        DisplaySlice {
            text: rendered,
            prefix_bytes,
            char_start,
            char_end,
        }
    }
    fn eval(&mut self) {
        if self.error.is_some() {
            return;
        }
        let raw = self.expr.trim().to_owned();
        if raw.is_empty() {
            return;
        }
        let (raw, outcome) = if self.just_eval {
            let Some((lhs, operation)) = self.repeat else {
                return;
            };
            let op = match operation.op {
                '*' => '×',
                '/' => '÷',
                '-' => '−',
                other => other,
            };
            let rhs = format_result(operation.rhs);
            let rhs = if operation.rhs < 0. {
                format!("({rhs})")
            } else {
                rhs
            };
            let lhs_label = if lhs < 0. && op == '^' {
                format!("({raw})")
            } else {
                raw
            };
            (
                format!("{lhs_label}{op}{rhs}"),
                operation.apply(lhs).map(|value| (value, Some(operation))),
            )
        } else {
            let outcome = expr::evaluate_with_repeat(&raw, self.mode);
            (raw, outcome)
        };
        self.repeat = outcome.ok().and_then(|(lhs, op)| op.map(|op| (lhs, op)));
        self.just_eval = outcome.is_ok();
        self.error = outcome.as_ref().err().copied();
        let result = outcome.map(|(value, _)| format_result(value));
        if let Ok(value) = &result {
            self.expr.clone_from(value);
            self.subtitle = format!("{raw} =");
        } else {
            self.subtitle.clone_from(&raw);
        }
        self.cursor = None;
        self.anchor = None;
        self.history.insert(
            0,
            HistoryEntry {
                expr: raw,
                result,
                mode: self.mode,
            },
        );
        self.history.truncate(MAX_HISTORY);
        self.offset = 0;
    }
    fn recall_history(&mut self, idx: usize) {
        if let Some(entry) = self.history.get(idx) {
            let Ok(value) = &entry.result else { return };
            self.expr.clone_from(value);
            self.cursor = None;
            self.anchor = None;
            self.subtitle = format!("{} ({})", entry.expr, entry.mode.label());
            self.error = None;
            self.repeat = None;
            self.just_eval = false;
        }
    }
    fn paint_display(&self, f: &mut Frame, area: Area) {
        f.card(area, false);
        let inner_w = (area.2 - 2. * SP_3).max(40.);
        let right = area.0 + area.2 - SP_3;
        let sub = if self.subtitle.is_empty() {
            self.mode.label()
        } else {
            &self.subtitle
        };
        let memory = if self.memory != 0. {
            let msg = format!("M {}", format_result(self.memory));
            f.label(
                &msg,
                area.0 + SP_3,
                area.1 + 20.,
                LABEL,
                inner_w * 0.4,
                WINDOW_INK,
            );
            inner_w * 0.45
        } else {
            0.
        };
        let sub = Self::display_tail(f, sub, LABEL, inner_w - memory);
        let sub_w = f.measure(&sub, LABEL).min(inner_w - memory);
        f.label(
            &sub,
            right - sub_w,
            area.1 + 20.,
            LABEL,
            inner_w,
            WINDOW_CAPTION,
        );
        let center_y = area.1 + 56.;
        if let Some(msg) = self.error {
            let size = [BODY, LABEL]
                .into_iter()
                .find(|&s| f.measure(msg, s) <= inner_w)
                .unwrap_or(LABEL);
            let text = Self::display_tail(f, msg, size, inner_w);
            let tw = f.measure(&text, size).min(inner_w);
            f.label(&text, right - tw, center_y, size, inner_w, DANGER);
            return;
        }
        let text = if self.expr.is_empty() {
            "0"
        } else {
            &self.expr
        };
        let size = [TIME, 26., CLOCK, BODY, LABEL]
            .into_iter()
            .find(|&s| f.measure(text, s) <= inner_w)
            .unwrap_or(LABEL);
        let cursor = self.cursor_pos();
        let slice = Self::display_window(f, text, size, inner_w, cursor);
        let tw = f.measure(&slice.text, size).min(inner_w);
        let text_x = right - tw;

        if !self.expr.is_empty() {
            if let Some((sel_start, sel_end)) = self.selection() {
                let x0 = if sel_start < slice.char_start {
                    text_x
                } else {
                    text_x + slice.x_offset(f, size, sel_start).min(tw)
                };
                let x1 = if sel_end > slice.char_end {
                    text_x + tw
                } else {
                    text_x + slice.x_offset(f, size, sel_end).min(tw)
                };
                let hl_h = (size * 1.1).max(16.);
                f.rect(
                    Area(x0, center_y - hl_h * 0.5, (x1 - x0).max(2.), hl_h),
                    R_XS,
                    f.theme.focus().scale_alpha(0.28),
                    None,
                );
            }
        }

        f.label(&slice.text, text_x, center_y, size, inner_w, WINDOW_INK);

        if !self.expr.is_empty()
            && self.selection().is_none()
            && (!self.just_eval || self.cursor.is_some())
        {
            let caret_x =
                (text_x + slice.x_offset(f, size, cursor).min(tw)).clamp(area.0 + SP_3, right + 1.);
            let caret_h = (size * 0.95).max(14.);
            f.rect(
                Area(caret_x, center_y - caret_h * 0.5, 2., caret_h),
                1.,
                f.theme.focus(),
                None,
            );
        }
    }
    fn paint_history(&self, f: &mut Frame, i: &mut Input, area: Area) {
        f.card(area, false);
        if self.history.is_empty() {
            let msg = "No calculations yet";
            let w = f.measure(msg, LABEL).min(area.2 - 16.);
            f.label(
                msg,
                area.0 + (area.2 - w) * 0.5,
                area.1 + area.3 * 0.5,
                LABEL,
                area.2 - 16.,
                WINDOW_CAPTION,
            );
            return;
        }
        let rows = (self.history.len() - self.offset).min(PAGE);
        let paging = self.history.len() > PAGE;
        if paging {
            let x = area.0 + area.2 - 68.;
            if self.offset > 0 {
                i.button(f, Area(x, area.1 + 6., 62., 28.), NEWER, "Newer", false);
            }
            if self.offset + PAGE < self.history.len() {
                i.button(f, Area(x, area.1 + 74., 62., 28.), OLDER, "Older", false);
            }
            let count = format!(
                "{} / {}",
                self.offset / PAGE + 1,
                self.history.len().div_ceil(PAGE)
            );
            let len = f.measure(&count, LABEL);
            f.label(
                &count,
                x + (62. - len) * 0.5,
                area.1 + 54.,
                LABEL,
                62.,
                WINDOW_CAPTION,
            );
        }
        let pad = 6.;
        let row_h = ((area.3 - 2. * pad - SP_1 * (rows - 1) as f32) / rows as f32).max(24.);
        for (idx, e) in self.history.iter().skip(self.offset).take(rows).enumerate() {
            let row = Area(
                area.0 + pad,
                area.1 + pad + idx as f32 * (row_h + SP_1),
                area.2 - 2. * pad - if paging { 68. } else { 0. },
                row_h,
            );
            let suffix = format!(
                " ({}) = {}",
                e.mode.label(),
                e.result.as_deref().unwrap_or("Error")
            );
            let expression =
                Self::display_tail(f, &e.expr, LABEL, row.2 - 10. - f.measure(&suffix, LABEL));
            if e.result.is_err() {
                f.label(
                    &format!("{expression}{suffix}"),
                    row.0 + 5.,
                    row.1 + row.3 / 2.,
                    LABEL,
                    row.2 - 10.,
                    DANGER,
                );
                continue;
            }
            i.button(
                f,
                row,
                ID_HIST_BASE + self.offset + idx,
                &format!("{expression}{suffix}"),
                false,
            );
        }
    }
}

impl Client for Calculator {
    fn wants_clipboard(&self) -> bool {
        true
    }
    fn initial_size(&self) -> (u32, u32) {
        (380, 540)
    }
    fn paint(&mut self, f: &mut Frame, i: &mut Input, w: f32, h: f32) {
        f.window_glass(w, h, None);
        i.chrome(f, w);
        f.label(
            "Calculator",
            SP_3,
            20.,
            SECTION,
            (w - 232.).max(80.),
            WINDOW_INK,
        );

        i.button(
            f,
            Area(w - 202., 6., 40., 28.),
            ID_MODE,
            self.mode.label(),
            self.mode == AngleMode::Degrees,
        );
        if i.can_copy() {
            i.button(f, Area(w - 156., 6., 56., 28.), ID_COPY, "Copy", false);
        } else {
            f.label("Copy", w - 142., 20., LABEL, 42., WINDOW_HINT);
        }

        let content_w = (w - 2. * SP_3).max(200.);
        let btn_w = (content_w - 18.) / 4.;
        let toolbar = [
            (ID_SCI, "Sci", self.sci),
            (ID_HIST, "History", self.hist_open),
            (ID_LEFT_PAREN, "(", false),
            (ID_RIGHT_PAREN, ")", false),
        ];
        for (idx, (id, label, active)) in toolbar.into_iter().enumerate() {
            i.button(
                f,
                Area(SP_3 + idx as f32 * (btn_w + 6.), 42., btn_w, 28.),
                id,
                label,
                active,
            );
        }
        self.paint_display(f, Area(SP_3, 78., content_w, 84.));

        let memory_width = (content_w - 18.) / 4.;
        for (index, (id, label)) in [(MC, "MC"), (MR, "MR"), (M_ADD, "M+"), (M_SUB, "M−")]
            .into_iter()
            .enumerate()
        {
            let rect = Area(
                SP_3 + index as f32 * (memory_width + 6.),
                170.,
                memory_width,
                28.,
            );
            i.button(f, rect, id, label, id == MR && self.memory != 0.);
        }
        let mut top = 206.;
        if self.hist_open {
            self.paint_history(f, i, Area(SP_3, top, content_w, 108.));
            top += 108. + SP_2;
        }
        let gap = if self.sci && content_w < 460. { 4. } else { 6. };
        let row_h = ((h - top - SP_3) - 4. * gap) / 5.;
        let cols = if self.sci { 7 } else { 4 };
        let col_w = (content_w - (cols - 1) as f32 * gap) / cols as f32;
        // The reference basic grid uses 48-point round keys on a 54-point
        // pitch. Constrain both axes together when history takes vertical space.
        let diameter = col_w.min(row_h).max(1.);
        let pitch = diameter + gap;
        let std_x = if self.sci {
            SP_3 + 3. * (col_w + gap)
        } else {
            (w - (4. * pitch - gap)) * 0.5
        };

        if self.sci {
            let row_h = (h - top - SP_3 + gap) / SCI_KEYS.len() as f32 - gap;
            for (r, row) in SCI_KEYS.iter().enumerate() {
                for (c, &(cap, _)) in row.iter().enumerate() {
                    let a = Area(
                        SP_3 + c as f32 * (col_w + gap),
                        top + r as f32 * (row_h + gap),
                        col_w,
                        row_h,
                    );
                    i.button(f, a, ID_SCI_BASE + r * 3 + c, cap, false);
                }
            }
        }
        for (r, row) in STD_KEYS.iter().enumerate() {
            for (c, &cap) in row.iter().enumerate() {
                let id = ID_STD_BASE + r * 4 + c;
                if self.sci || self.hist_open {
                    let a = Area(
                        (if self.sci { std_x } else { SP_3 }) + c as f32 * (col_w + gap),
                        top + r as f32 * (row_h + gap),
                        col_w,
                        row_h,
                    );
                    i.button(f, a, id, cap, cap == "=");
                    continue;
                }
                let x = std_x + c as f32 * pitch;
                let y = top + r as f32 * (row_h + gap) + (row_h - diameter) * 0.5;
                let key = Area(x, y, diameter, diameter);
                let action = Action::Control(id);
                i.register(key, action);
                let edge = if i.focus == action {
                    f.theme.focus()
                } else {
                    HAIR_SOFT
                };
                let fill = if r == 0 || c == 3 { TILE_ON } else { TILE };
                f.rect(key, R_PILL, fill, Some(edge));
                if let Some(hover) = i.highlight(action) {
                    f.rect(key, R_PILL, hover, None);
                }
                let size = if cap.len() > 1 && cap.is_ascii() {
                    SECTION
                } else {
                    (diameter * 0.46).clamp(BODY, TIME)
                };
                let width = f.measure(cap, size);
                f.label(
                    cap,
                    x + (diameter - width) * 0.5,
                    y + diameter * 0.5,
                    size,
                    diameter,
                    WINDOW_INK,
                );
            }
        }
    }
    fn activate(&mut self, id: usize, i: &mut Input) {
        match id {
            ID_MODE => self.mode = self.mode.toggle(),
            ID_SCI => {
                self.sci = !self.sci;
                i.request_width(if self.sci { 560 } else { 380 });
            }
            ID_COPY => i.copy(self.copy_text()),
            ID_LEFT_PAREN => self.append("(", false),
            ID_RIGHT_PAREN => self.append(")", false),
            ID_PERCENT => self.append("%", true),
            ID_HIST => self.hist_open = !self.hist_open,
            ID_BKSP => self.backspace(),
            MC | MR | M_ADD | M_SUB => self.memory_action(id),
            NEWER if self.hist_open => self.offset = self.offset.saturating_sub(PAGE),
            OLDER if self.hist_open && self.offset + PAGE < self.history.len() => {
                self.offset += PAGE
            }
            id if (ID_STD_BASE..ID_STD_BASE + 20).contains(&id) => {
                let idx = id - ID_STD_BASE;
                match STD_KEYS[idx / 4][idx % 4] {
                    "AC" => self.clear(),
                    "=" => self.eval(),
                    "±" => self.toggle_sign(),
                    op @ ("÷" | "×" | "−" | "+") => self.append(op, true),
                    tok => self.append(tok, false),
                }
            }
            id if (ID_SCI_BASE..ID_SCI_BASE + SCI_KEYS.len() * 3).contains(&id) => {
                let (_, tok) = SCI_KEYS[(id - ID_SCI_BASE) / 3][(id - ID_SCI_BASE) % 3];
                if matches!(tok, "square" | "reciprocal") {
                    if self.error.is_some() {
                        return;
                    }
                    let value = if self.expr.is_empty() {
                        "0"
                    } else {
                        self.expr.as_str()
                    };
                    let next = if tok == "square" {
                        format!("({value})^2")
                    } else {
                        format!("1/({value})")
                    };
                    if next.chars().count() <= MAX_EXPR_CHARS {
                        self.expr = next;
                        self.cursor = None;
                        self.anchor = None;
                        self.just_eval = false;
                        self.eval();
                    }
                } else {
                    self.append(tok, matches!(tok, "^" | "!"));
                }
            }
            id if id >= ID_HIST_BASE => self.recall_history(id - ID_HIST_BASE),
            _ => {}
        }
    }
    fn key(&mut self, key: &Key, i: &mut Input) {
        if i.shift {
            match key {
                Key::Named(NamedKey::ArrowLeft) => return self.move_left(true),
                Key::Named(NamedKey::ArrowRight) => return self.move_right(true),
                Key::Named(NamedKey::Home) => return self.move_home(true),
                Key::Named(NamedKey::End) => return self.move_end(true),
                _ => {}
            }
        }
        if i.shortcut {
            if let Key::Character(c) = key {
                match c.to_ascii_lowercase().as_str() {
                    "a" => self.select_all(),
                    "c" => self.activate(ID_COPY, i),
                    "x" => self.cut(i),
                    "s" => self.activate(ID_SCI, i),
                    "h" => self.activate(ID_HIST, i),
                    _ => {}
                }
            }
            return;
        }
        match key {
            Key::Named(NamedKey::PageDown) => self.activate(OLDER, i),
            Key::Named(NamedKey::PageUp) => self.activate(NEWER, i),
            Key::Named(NamedKey::Enter) => self.eval(),
            Key::Named(NamedKey::Space) => {
                if let Action::Control(id) = i.focus {
                    self.activate(id, i);
                }
            }
            Key::Named(NamedKey::Backspace) => self.backspace(),
            Key::Named(NamedKey::Delete) => self.delete_forward(),
            Key::Named(NamedKey::Escape) => {
                self.clear();
                i.focus = Action::None;
            }
            Key::Named(NamedKey::ArrowLeft) => self.move_left(false),
            Key::Named(NamedKey::ArrowRight) => self.move_right(false),
            Key::Named(NamedKey::Home) => self.move_home(false),
            Key::Named(NamedKey::End) => self.move_end(false),
            Key::Named(NamedKey::ArrowUp) => i.traverse(true),
            Key::Named(NamedKey::ArrowDown) => i.traverse(false),
            Key::Character(s) => match s.as_str() {
                "=" => self.eval(),
                "+" => self.append("+", true),
                "-" | "−" => self.append("−", true),
                "*" | "×" => self.append("×", true),
                "/" | "÷" => self.append("÷", true),
                "π" => self.append("π", false),
                "√" => self.append("sqrt(", false),
                "^" | "%" | "!" => self.append(s, true),
                _ if s.len() == 1 => match s.chars().next().unwrap() {
                    c if c.is_ascii_digit() || matches!(c, '.' | '(' | ')' | ',') => {
                        self.append(s, false)
                    }
                    c if c.is_ascii_alphabetic() => {
                        self.append(&c.to_ascii_lowercase().to_string(), false)
                    }
                    _ => {}
                },
                _ => {}
            },
            _ => {}
        }
    }
}

pub fn run() -> Result<(), Box<dyn Error>> {
    window::run("Calculator", Calculator::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn failed_history_entries_are_visible_but_inert() {
        let mut c = Calculator::new();
        c.expr = "2+3".into();
        c.eval();
        c.append("1÷0", false);
        c.eval();
        c.eval();
        assert_eq!(c.history.len(), 2);
        assert_eq!(c.history[0].result, Err("Cannot divide by zero"));
        c.hist_open = true;
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(380, 540, 1., Theme::default()).unwrap();
        let mut i = Input::default();
        c.paint(&mut f, &mut i, 380., 540.);
        assert_eq!(i.hit(40., 230.), Action::None);
        assert_eq!(i.hit(40., 280.), Action::Control(ID_HIST_BASE + 1));
        c.activate(ID_HIST_BASE + 1, &mut i);
        c.activate(ID_HIST_BASE, &mut i);
        assert_eq!(c.expr, "5");
        assert_eq!(c.error, None);
    }

    #[test]
    fn equals_repeats_outer_binary_operation_and_resets_on_new_input() {
        let mut c = Calculator::new();
        for (text, expected) in [
            ("2+3×4", "26"),
            ("8÷2", "2"),
            ("2^3", "512"),
            ("9−(1+2)", "3"),
            ("2×-3", "18"),
            ("1+25%", "1.5"),
        ] {
            c.append(text, false);
            c.eval();
            c.eval();
            assert_eq!(c.expr, expected);
        }
        c.append("pow(2,3)", false);
        c.eval();
        let count = c.history.len();
        c.eval();
        assert_eq!(c.history.len(), count);
        c.append("1e200×1e100", false);
        c.eval();
        c.eval();
        assert_eq!(c.error, Some("Outside real number range"));
        c.clear();
        c.append("5", false);
        c.eval();
        c.eval();
        assert_eq!(c.expr, "5");
    }

    #[test]
    fn all_fifty_history_entries_are_reachable_and_shortcuts_do_not_type() {
        let mut calc = Calculator::new();
        let mut i = Input::default();
        for n in 1..=53 {
            calc.append(&n.to_string(), false);
            calc.eval();
        }
        i.shortcut = true;
        for key in ["s", "h", "c"] {
            calc.key(&Key::Character(key.into()), &mut i)
        }
        assert!(calc.sci && calc.hist_open);
        assert_eq!(calc.expr, "53");
        i.shortcut = false;
        for _ in 0..20 {
            calc.key(&Key::Named(NamedKey::PageDown), &mut i)
        }
        assert_eq!(calc.offset, 48);
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
        calc.paint(&mut f, &mut i, 360., 480.);
        assert_eq!(i.hit(40., 281.), Action::Control(ID_HIST_BASE + 49));
        calc.activate(ID_HIST_BASE + 49, &mut i);
        assert_eq!(calc.expr, "4");
        calc.key(&Key::Named(NamedKey::PageUp), &mut i);
        assert_eq!(calc.offset, 45);
        calc.eval();
        assert_eq!(calc.offset, 0);
    }

    #[test]
    fn compact_scientific_and_history_layouts_register_targets() {
        let mut r = Renderer::new().unwrap();
        let mut calc = Calculator::new();
        assert_eq!(calc.initial_size(), (380, 540));

        let mut i = Input::default();
        let mut f = r.frame(360, 480, 1., Theme::default()).unwrap();
        calc.paint(&mut f, &mut i, 360., 480.);
        assert_eq!(i.hit(175., 20.), Action::Control(ID_MODE));
        assert_eq!(i.hit(30., 55.), Action::Control(ID_SCI));
        assert_eq!(i.hit(120., 55.), Action::Control(ID_HIST));
        assert_eq!(i.hit(200., 55.), Action::Control(ID_LEFT_PAREN));
        assert_eq!(i.hit(310., 55.), Action::Control(ID_RIGHT_PAREN));
        assert_eq!(i.hit(40., 185.), Action::Control(MC));
        assert_eq!(i.hit(100., 230.), Action::Control(ID_BKSP));
        assert_eq!(i.hit(154., 230.), Action::Control(ID_STD_BASE + 1));
        assert_eq!(i.hit(207., 230.), Action::Control(ID_PERCENT));
        assert_eq!(i.hit(260., 440.), Action::Control(ID_STD_BASE + 19));
        assert_eq!(i.hit(40., 230.), Action::None);

        calc.activate(ID_SCI, &mut i);
        calc.paint(&mut f, &mut i, 360., 480.);
        assert_eq!(i.hit(20., 218.), Action::Control(ID_SCI_BASE));
        assert_eq!(i.hit(330., 440.), Action::Control(ID_STD_BASE + 19));
    }

    #[test]
    fn scientific_and_percent_buttons_preserve_precedence() {
        let mut c = Calculator::new();
        let mut i = Input::default();
        c.expr = "2+3".into();
        c.activate(ID_SCI_BASE + 16, &mut i);
        assert_eq!(c.expr, "25");
        c.activate(ID_SCI_BASE + 17, &mut i);
        assert_eq!(c.expr, "0.04");
        c.activate(ID_SCI_BASE + 15, &mut i);
        c.append("2,3)", false);
        c.eval();
        assert_eq!(c.expr, "8");
        c.activate(ID_PERCENT, &mut i);
        c.eval();
        assert_eq!(c.expr, "0.08");
        c.expr = "0".into();
        c.activate(ID_SCI_BASE + 17, &mut i);
        assert_eq!(c.error, Some("Cannot divide by zero"));
    }

    #[test]
    fn memory_persists_across_clear_and_rejects_errors_and_overflow() {
        let mut calc = Calculator::new();
        let mut input = Input::default();
        calc.expr = "2×3".into();
        calc.activate(M_ADD, &mut input);
        calc.clear();
        calc.expr = "8+".into();
        calc.activate(MR, &mut input);
        calc.eval();
        assert_eq!(calc.expr, "14");
        calc.activate(M_SUB, &mut input);
        assert_eq!(calc.memory, -8.);
        calc.append("1/0", false);
        calc.eval();
        calc.activate(M_ADD, &mut input);
        calc.activate(MR, &mut input);
        assert_eq!(calc.expr, "-8");
        calc.activate(MC, &mut input);
        assert_eq!(calc.memory, 0.);
        calc.append("1e308", false);
        calc.activate(M_ADD, &mut input);
        calc.activate(M_ADD, &mut input);
        assert_eq!(calc.memory, 1e308);
        assert_eq!(calc.subtitle, "Memory overflow");
        calc.activate(MR, &mut input);
        assert!(calc.expr.len() <= MAX_EXPR_CHARS);
        assert_eq!(evaluate(&calc.expr, calc.mode), Ok(1e308));
    }

    #[test]
    fn negation_preserves_precedence_and_input_bound() {
        let mut calc = Calculator::new();
        for text in ["-3+4", "-(2)+(3)", "2^3", "1e-4", "sin(2)×3"] {
            calc.expr = text.into();
            calc.toggle_sign();
            assert_eq!(
                evaluate(&calc.expr, calc.mode).unwrap(),
                -evaluate(text, calc.mode).unwrap()
            );
            calc.toggle_sign();
            assert_eq!(calc.expr, text);
        }
        let long = "1×".repeat(MAX_EXPR_CHARS / 2 - 1) + "42";
        calc.expr = long.clone();
        calc.toggle_sign();
        calc.append("3", false);
        assert_eq!(calc.expr, long);
        let mut r = Renderer::new().unwrap();
        let f = r.frame(360, 480, 1., Theme::default()).unwrap();
        let shown = Calculator::display_tail(&f, &long, LABEL, 120.);
        assert!(shown.starts_with('…') && shown.ends_with("42"));
        assert!(f.measure(&shown, LABEL) <= 120.);
    }

    #[test]
    fn degree_toggle_keyboard_history_and_errors_work() {
        let mut calc = Calculator::new();
        let mut i = Input::default();
        for ch in ["2", "+", "3", "*", "4"] {
            calc.key(&Key::Character(ch.into()), &mut i);
        }
        calc.key(&Key::Named(NamedKey::Enter), &mut i);
        assert_eq!(calc.expr, "14");
        calc.key(&Key::Character("+".into()), &mut i);
        calc.key(&Key::Character("1".into()), &mut i);
        calc.key(&Key::Character("=".into()), &mut i);
        assert_eq!((calc.expr.as_str(), calc.history.len()), ("15", 2));

        calc.activate(ID_HIST, &mut i);
        calc.activate(ID_HIST_BASE + 1, &mut i);
        assert_eq!(calc.expr, "14");

        calc.clear();
        calc.activate(ID_MODE, &mut i);
        assert_eq!(calc.mode, AngleMode::Degrees);
        calc.activate(ID_SCI_BASE, &mut i);
        for ch in ["3", "0", ")"] {
            calc.key(&Key::Character(ch.into()), &mut i);
        }
        calc.eval();
        assert_eq!(calc.expr, "0.5");

        calc.clear();
        for ch in ["1", "/", "0"] {
            calc.key(&Key::Character(ch.into()), &mut i);
        }
        calc.eval();
        assert!(calc.error.is_some());
        let prev_hist = calc.history.len();
        calc.key(&Key::Character("9".into()), &mut i);
        assert!(calc.error.is_none() && calc.expr == "9");
        calc.toggle_sign();
        assert_eq!(calc.expr, "-9");
        calc.backspace();
        assert_eq!(calc.expr, "-");
        calc.key(&Key::Named(NamedKey::Escape), &mut i);
        assert!(calc.expr.is_empty() && calc.history.len() == prev_hist);
    }

    #[test]
    fn keyboard_cursor_navigation_inserts_and_deletes_at_caret() {
        let mut calc = Calculator::new();
        let mut i = Input::default();
        let mut r = Renderer::new().unwrap();
        let mut f = r.frame(380, 540, 1., Theme::default()).unwrap();
        calc.paint(&mut f, &mut i, 380., 540.);

        for ch in ["2", "+", "3", "*", "4"] {
            calc.key(&Key::Character(ch.into()), &mut i);
        }
        assert_eq!((calc.expr.as_str(), calc.cursor_pos()), ("2+3×4", 5));

        calc.key(&Key::Named(NamedKey::ArrowLeft), &mut i);
        calc.key(&Key::Named(NamedKey::ArrowLeft), &mut i);
        assert_eq!(calc.cursor_pos(), 3);

        calc.key(&Key::Named(NamedKey::Backspace), &mut i);
        assert_eq!((calc.expr.as_str(), calc.cursor_pos()), ("2+×4", 2));

        calc.key(&Key::Character("5".into()), &mut i);
        assert_eq!((calc.expr.as_str(), calc.cursor_pos()), ("2+5×4", 3));

        calc.key(&Key::Named(NamedKey::Delete), &mut i);
        assert_eq!((calc.expr.as_str(), calc.cursor_pos()), ("2+54", 3));

        calc.key(&Key::Character("+".into()), &mut i);
        assert_eq!((calc.expr.as_str(), calc.cursor_pos()), ("2+5+4", 4));

        calc.key(&Key::Named(NamedKey::Home), &mut i);
        assert_eq!(calc.cursor_pos(), 0);
        calc.key(&Key::Character("(".into()), &mut i);
        assert_eq!((calc.expr.as_str(), calc.cursor_pos()), ("(2+5+4", 1));

        calc.key(&Key::Named(NamedKey::End), &mut i);
        assert_eq!(calc.cursor_pos(), 6);
        for ch in [")", "*", "2"] {
            calc.key(&Key::Character(ch.into()), &mut i);
        }
        assert_eq!((calc.expr.as_str(), calc.cursor_pos()), ("(2+5+4)×2", 9));

        // Up and Down continue traversing button focus without disturbing caret state.
        calc.key(&Key::Named(NamedKey::ArrowDown), &mut i);
        assert!(matches!(i.focus, Action::Control(_)));
        let first_focus = i.focus;
        calc.key(&Key::Named(NamedKey::ArrowUp), &mut i);
        assert_ne!(i.focus, first_focus);
        assert_eq!((calc.expr.as_str(), calc.cursor_pos()), ("(2+5+4)×2", 9));

        calc.key(&Key::Named(NamedKey::Enter), &mut i);
        assert_eq!((calc.expr.as_str(), calc.cursor_pos()), ("22", 2));
        assert_eq!(calc.selection(), None);
    }

    #[test]
    fn range_selection_replace_delete_and_collapse_match_gtk_entry() {
        let mut calc = Calculator::new();
        let mut i = Input::default();
        for ch in ["1", "2", "+", "3", "4", "*", "5", "6"] {
            calc.key(&Key::Character(ch.into()), &mut i);
        }
        assert_eq!(calc.expr, "12+34×56");
        assert_eq!(calc.copy_text(), "12+34×56");

        for _ in 0..3 {
            calc.key(&Key::Named(NamedKey::ArrowLeft), &mut i);
        }
        assert_eq!(calc.cursor_pos(), 5);

        i.shift = true;
        calc.key(&Key::Named(NamedKey::ArrowLeft), &mut i);
        calc.key(&Key::Named(NamedKey::ArrowLeft), &mut i);
        assert_eq!(calc.selection(), Some((3, 5)));
        assert_eq!(calc.selected_text(), Some("34"));
        assert_eq!(calc.copy_text(), "34");

        calc.key(&Key::Named(NamedKey::ArrowRight), &mut i);
        assert_eq!(calc.selected_text(), Some("4"));

        // Extending to End crosses the anchor at index 5, selecting from 5 to 8.
        calc.key(&Key::Named(NamedKey::End), &mut i);
        assert_eq!(calc.selected_text(), Some("×56"));

        i.shift = false;
        calc.key(&Key::Named(NamedKey::ArrowLeft), &mut i);
        assert_eq!((calc.selection(), calc.cursor_pos()), (None, 5));

        i.shift = true;
        calc.key(&Key::Named(NamedKey::Home), &mut i);
        assert_eq!(calc.selected_text(), Some("12+34"));

        i.shift = false;
        calc.key(&Key::Named(NamedKey::ArrowRight), &mut i);
        assert_eq!((calc.selection(), calc.cursor_pos()), (None, 5));

        // Replacing selected range via keypad digit and scientific token mirrors GTK Entry.
        calc.select_range(3, 5);
        calc.activate(ID_STD_BASE + 6, &mut i); // "9"
        assert_eq!((calc.expr.as_str(), calc.cursor_pos()), ("12+9×56", 4));
        assert_eq!(calc.selection(), None);

        calc.select_range(3, 4);
        calc.activate(ID_SCI_BASE + 6, &mut i); // "sqrt("
        assert_eq!((calc.expr.as_str(), calc.cursor_pos()), ("12+sqrt(×56", 8));
        for ch in ["1", "6", ")"] {
            calc.key(&Key::Character(ch.into()), &mut i);
        }
        assert_eq!(calc.expr, "12+sqrt(16)×56");
        calc.eval();
        assert_eq!(calc.expr, "236");

        // Ctrl+A selects all and Backspace / Delete button / Delete key / typing act on the range.
        i.shortcut = true;
        calc.key(&Key::Character("a".into()), &mut i);
        i.shortcut = false;
        assert_eq!(calc.selected_text(), Some("236"));
        assert_eq!(calc.copy_text(), "236");
        calc.activate(ID_BKSP, &mut i);
        assert_eq!((calc.expr.as_str(), calc.cursor_pos()), ("", 0));
        assert_eq!(calc.copy_text(), "0");

        for ch in ["7", "+", "8"] {
            calc.key(&Key::Character(ch.into()), &mut i);
        }
        i.shortcut = true;
        calc.key(&Key::Character("a".into()), &mut i);
        i.shortcut = false;
        calc.key(&Key::Named(NamedKey::Delete), &mut i);
        assert_eq!(calc.expr, "");

        for ch in ["7", "+", "8"] {
            calc.key(&Key::Character(ch.into()), &mut i);
        }
        i.shortcut = true;
        calc.key(&Key::Character("a".into()), &mut i);
        i.shortcut = false;
        calc.key(&Key::Character("3".into()), &mut i);
        assert_eq!((calc.expr.as_str(), calc.cursor_pos()), ("3", 1));
    }

    #[test]
    fn post_eval_editing_error_guards_and_unavailable_cut() {
        let mut calc = Calculator::new();
        let mut i = Input::default();
        calc.append("2+3", false);
        calc.eval();
        assert_eq!(calc.expr, "5");
        calc.eval();
        assert_eq!(calc.expr, "8");

        // Moving left after evaluation enters inline editing instead of overwriting.
        calc.key(&Key::Named(NamedKey::ArrowLeft), &mut i);
        assert_eq!(calc.cursor_pos(), 0);
        calc.key(&Key::Character("1".into()), &mut i);
        assert_eq!(calc.expr, "18");
        calc.eval();
        assert_eq!(calc.expr, "18");

        calc.key(&Key::Named(NamedKey::Home), &mut i);
        calc.key(&Key::Named(NamedKey::Delete), &mut i);
        assert_eq!(calc.expr, "8");

        calc.clear();
        calc.append("10+5", false);
        calc.eval();
        assert_eq!(calc.expr, "15");
        calc.key(&Key::Named(NamedKey::ArrowLeft), &mut i);
        calc.key(&Key::Named(NamedKey::ArrowRight), &mut i);
        calc.key(&Key::Named(NamedKey::Backspace), &mut i);
        assert_eq!(calc.expr, "1");

        // Error states remain inert to cursor navigation and selection until cleared.
        calc.clear();
        calc.append("1/0", false);
        calc.eval();
        assert_eq!(calc.copy_text(), "Cannot divide by zero");
        calc.key(&Key::Named(NamedKey::ArrowLeft), &mut i);
        i.shortcut = true;
        calc.key(&Key::Character("a".into()), &mut i);
        i.shortcut = false;
        assert_eq!(calc.selection(), None);
        assert_eq!(calc.copy_text(), "Cannot divide by zero");
        calc.key(&Key::Named(NamedKey::Delete), &mut i);
        assert!(calc.error.is_none() && calc.expr.is_empty());

        // Cut without clipboard capability preserves the selected text instead of dropping it.
        calc.append("4+5", false);
        calc.select_range(2, 3);
        i.shortcut = true;
        calc.key(&Key::Character("x".into()), &mut i);
        i.shortcut = false;
        assert_eq!(calc.expr, "4+5");
        assert_eq!(calc.selected_text(), Some("5"));
    }

    #[test]
    fn multibyte_selection_memory_recall_and_length_bound() {
        let mut calc = Calculator::new();
        let mut i = Input::default();
        calc.append("sin(", false);
        calc.key(&Key::Character("π".into()), &mut i);
        for ch in [")", "-", "2", "*", "3", "/", "4"] {
            calc.key(&Key::Character(ch.into()), &mut i);
        }
        assert_eq!(calc.expr, "sin(π)−2×3÷4");

        // Select "2×3" across multibyte characters and replace with "√4)" -> "sqrt(4)".
        calc.select_range(7, 10);
        assert_eq!(calc.selected_text(), Some("2×3"));
        calc.key(&Key::Character("√".into()), &mut i);
        calc.key(&Key::Character("4".into()), &mut i);
        calc.key(&Key::Character(")".into()), &mut i);
        assert_eq!(calc.expr, "sin(π)−sqrt(4)÷4");
        calc.eval();
        assert_eq!(calc.expr, "-0.5");

        // Memory recall replaces a selected range and parenthesizes negative values after operators.
        calc.clear();
        calc.append("6", false);
        calc.activate(M_ADD, &mut i);
        calc.clear();
        calc.append("10+2", false);
        calc.select_range(3, 4);
        calc.activate(MR, &mut i);
        assert_eq!(calc.expr, "10+6");
        calc.eval();
        assert_eq!(calc.expr, "16");

        calc.activate(MC, &mut i);
        calc.expr = "-4".into();
        calc.activate(M_ADD, &mut i);
        calc.clear();
        calc.append("10+2", false);
        calc.select_range(3, 4);
        calc.activate(MR, &mut i);
        assert_eq!(calc.expr, "10+(-4)");
        calc.eval();
        assert_eq!(calc.expr, "6");

        calc.clear();
        calc.append("10+2", false);
        calc.select_range(0, 2);
        calc.activate(MR, &mut i);
        assert_eq!(calc.expr, "-4+2");
        calc.eval();
        assert_eq!(calc.expr, "-2");

        // Replacing a selection respects MAX_EXPR_CHARS without truncating or dropping text.
        let full = "1×".repeat(MAX_EXPR_CHARS / 2);
        assert_eq!(full.chars().count(), MAX_EXPR_CHARS);
        calc.clear();
        calc.expr = full.clone();
        calc.select_range(2, 4);
        calc.append("sqrt(", false);
        assert_eq!(calc.expr, full);
        assert_eq!(calc.selection(), Some((2, 4)));
        calc.append("9", false);
        assert_eq!(calc.expr.chars().count(), MAX_EXPR_CHARS - 1);
        assert_eq!(calc.selection(), None);
    }

    #[test]
    fn display_window_and_paint_render_caret_and_selection_highlight() {
        let mut r = Renderer::new().unwrap();
        let long = "1×".repeat(MAX_EXPR_CHARS / 2 - 1) + "42";
        let n = long.chars().count();
        let f = r.frame(380, 540, 1., Theme::default()).unwrap();

        let head = Calculator::display_window(&f, &long, LABEL, 120., 0);
        assert!(!head.text.starts_with('…') && head.text.ends_with('…'));
        assert_eq!(head.char_start, 0);
        assert!(f.measure(&head.text, LABEL) <= 120.);

        let mid = Calculator::display_window(&f, &long, LABEL, 120., n / 2);
        assert!(mid.text.starts_with('…') && mid.text.ends_with('…'));
        assert!(mid.char_start <= n / 2 && n / 2 <= mid.char_end);
        assert!(f.measure(&mid.text, LABEL) <= 120.);

        let tail = Calculator::display_window(&f, &long, LABEL, 120., n);
        assert_eq!(
            tail.text.as_str(),
            Calculator::display_tail(&f, &long, LABEL, 120.).as_ref()
        );
        assert!(f.measure(&tail.text, LABEL) <= 120.);

        for dark in [false, true] {
            let theme = Theme {
                dark,
                ..Theme::default()
            };
            let render_display = |calc: &mut Calculator, r: &mut Renderer| -> Vec<u8> {
                let mut f = r.frame(380, 540, 1., theme).unwrap();
                let mut i = Input::default();
                calc.paint(&mut f, &mut i, 380., 540.);
                // Capture the display card band (y = 78..162).
                f.pixels.data()[78 * 380 * 4..162 * 380 * 4].to_vec()
            };

            let mut calc = Calculator::new();
            calc.expr = "12+34".into();
            let caret_end = render_display(&mut calc, &mut r);
            calc.move_cursor(2, false);
            let caret_mid = render_display(&mut calc, &mut r);
            assert_ne!(caret_end, caret_mid);

            calc.select_range(0, 5);
            let selected = render_display(&mut calc, &mut r);
            assert_ne!(caret_mid, selected);
            assert_ne!(caret_end, selected);
        }
    }
}
