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
const ID_BKSP: usize = 3;
const MC: usize = 6;
const MR: usize = 7;
const M_ADD: usize = 8;
const M_SUB: usize = 9;
const ID_STD_BASE: usize = 10;
const ID_COPY: usize = 30;
const ID_PERCENT: usize = 31;
const ID_SCI_BASE: usize = 40;
const ID_HIST_BASE: usize = 100;

const STD_KEYS: [[&str; 4]; 5] = [
    ["AC", "(", ")", "÷"],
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

struct Calculator {
    expr: String,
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
    fn clear(&mut self) {
        self.expr.clear();
        self.subtitle.clear();
        self.error = None;
        self.repeat = None;
        self.just_eval = false;
    }
    fn backspace(&mut self) {
        if self.error.is_some() || self.just_eval {
            self.clear();
        } else {
            self.expr.pop();
        }
    }
    fn append(&mut self, token: &str, is_op: bool) {
        if self.error.is_some() {
            self.clear();
        }
        if self.just_eval {
            if !is_op {
                self.expr.clear();
            }
            self.subtitle.clear();
            self.just_eval = false;
        }
        if self.expr.chars().count() + token.chars().count() <= MAX_EXPR_CHARS {
            self.expr.push_str(token);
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
                if self.error.is_none()
                    && self
                        .expr
                        .ends_with(['+', '-', '−', '×', '÷', '*', '/', '^', '(', ','])
                {
                    let token = if self.memory < 0. {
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
        let (text, color, sizes): (&str, Pair, &[f32]) = if let Some(msg) = self.error {
            (msg, DANGER, &[BODY, LABEL])
        } else {
            let r = if self.expr.is_empty() {
                "0"
            } else {
                &self.expr
            };
            (r, WINDOW_INK, &[TIME, 26., CLOCK, BODY, LABEL])
        };
        let size = sizes
            .iter()
            .copied()
            .find(|&s| f.measure(text, s) <= inner_w)
            .unwrap_or(LABEL);
        let text = Self::display_tail(f, text, size, inner_w);
        let tw = f.measure(&text, size).min(inner_w);
        f.label(&text, right - tw, area.1 + 56., size, inner_w, color);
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

        i.button(f, Area(w - 202., 6., 40., 28.), ID_PERCENT, "%", false);
        if i.can_copy() {
            i.button(f, Area(w - 156., 6., 56., 28.), ID_COPY, "Copy", false);
        } else {
            f.label("Copy", w - 142., 20., LABEL, 42., WINDOW_HINT);
        }

        let content_w = (w - 2. * SP_3).max(200.);
        let btn_w = (content_w - 18.) / 4.;
        let toolbar = [
            (ID_MODE, self.mode.label(), self.mode == AngleMode::Degrees),
            (ID_SCI, "Sci", self.sci),
            (ID_HIST, "History", self.hist_open),
            (ID_BKSP, "Delete", false),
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
        let std_x = if self.sci {
            SP_3 + 3. * (col_w + gap)
        } else {
            SP_3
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
                let a = Area(
                    std_x + c as f32 * (col_w + gap),
                    top + r as f32 * (row_h + gap),
                    col_w,
                    row_h,
                );
                i.button(f, a, ID_STD_BASE + r * 4 + c, cap, cap == "=");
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
            ID_COPY => i.copy(self.error.map_or_else(
                || {
                    if self.expr.is_empty() {
                        "0"
                    } else {
                        self.expr.as_str()
                    }
                },
                |message| message,
            )),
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
        if i.shortcut {
            if let Key::Character(c) = key {
                match c.to_ascii_lowercase().as_str() {
                    "c" => self.activate(ID_COPY, i),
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
            Key::Named(NamedKey::Escape | NamedKey::Delete) => {
                self.clear();
                i.focus = Action::None;
            }
            Key::Named(NamedKey::ArrowUp | NamedKey::ArrowLeft) => i.traverse(true),
            Key::Named(NamedKey::ArrowDown | NamedKey::ArrowRight) => i.traverse(false),
            Key::Character(s) => match s.as_str() {
                "=" => self.eval(),
                "+" => self.append("+", true),
                "-" | "−" => self.append("−", true),
                "*" | "×" => self.append("×", true),
                "/" | "÷" => self.append("÷", true),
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
        assert_eq!(i.hit(30., 55.), Action::Control(ID_MODE));
        assert_eq!(i.hit(120., 55.), Action::Control(ID_SCI));
        assert_eq!(i.hit(200., 55.), Action::Control(ID_HIST));
        assert_eq!(i.hit(310., 55.), Action::Control(ID_BKSP));
        assert_eq!(i.hit(40., 185.), Action::Control(MC));
        assert_eq!(i.hit(40., 218.), Action::Control(ID_STD_BASE));
        assert_eq!(i.hit(320., 440.), Action::Control(ID_STD_BASE + 19));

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
}
