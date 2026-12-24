//! Native CPU-rendered Calculator client built on `finn_native`.
#![forbid(unsafe_code)]

// The shared parser uses a mode-dependent conversion and tests decimal formatting.
#[allow(clippy::wrong_self_convention, clippy::approx_constant)]
#[path = "../../apps/calculator/src/expr.rs"]
mod expr;

use expr::{evaluate, format_result, AngleMode};
use finn_native::{
    tokens::*,
    window::{self, Action, Client, Input, Key, NamedKey},
    Area, Frame,
};
use std::error::Error;

const MAX_EXPR_CHARS: usize = 128;
const MAX_HISTORY: usize = 50;
const ID_MODE: usize = 0;
const ID_SCI: usize = 1;
const ID_HIST: usize = 2;
const NEWER: usize = 4;
const OLDER: usize = 5;
const PAGE: usize = 3;
const ID_BKSP: usize = 3;
const ID_STD_BASE: usize = 10;
const ID_SCI_BASE: usize = 40;
const ID_HIST_BASE: usize = 100;

const STD_KEYS: [[&str; 4]; 5] = [
    ["AC", "(", ")", "÷"],
    ["7", "8", "9", "×"],
    ["4", "5", "6", "−"],
    ["1", "2", "3", "+"],
    ["±", "0", ".", "="],
];
const SCI_KEYS: [[(&str, &str); 3]; 5] = [
    [("sin", "sin("), ("cos", "cos("), ("tan", "tan(")],
    [("asin", "asin("), ("acos", "acos("), ("atan", "atan(")],
    [("sqrt", "sqrt("), ("ln", "ln("), ("log", "log(")],
    [(",", ","), ("abs", "abs("), ("^", "^")],
    [("π", "pi"), ("e", "e"), ("n!", "!")],
];

#[derive(Clone, Debug, PartialEq, Eq)]
struct HistoryEntry {
    expr: String,
    result: String,
    mode: AngleMode,
}

struct Calculator {
    expr: String,
    subtitle: String,
    error: Option<&'static str>,
    just_eval: bool,
    mode: AngleMode,
    sci: bool,
    hist_open: bool,
    history: Vec<HistoryEntry>,
    offset: usize,
}

impl Calculator {
    fn new() -> Self {
        Self {
            expr: String::new(),
            subtitle: String::new(),
            error: None,
            just_eval: false,
            mode: AngleMode::Radians,
            sci: false,
            hist_open: false,
            history: Vec::new(),
            offset: 0,
        }
    }
    fn clear(&mut self) {
        self.expr.clear();
        self.subtitle.clear();
        self.error = None;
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
        if self.expr.is_empty() {
            self.expr.push('-');
        } else if let Some(inner) = self
            .expr
            .strip_prefix("-(")
            .and_then(|s| s.strip_suffix(')'))
        {
            self.expr = inner.to_owned();
        } else if let Some(rest) = self.expr.strip_prefix('-') {
            self.expr = rest.to_owned();
        } else if self.expr.contains(['+', '-', '*', '/', '×', '÷', '−', '^']) {
            self.expr = format!("-({})", self.expr);
        } else {
            self.expr.insert(0, '-');
        }
        self.just_eval = false;
    }
    fn eval(&mut self) {
        if self.error.is_some() {
            return;
        }
        let raw = self.expr.trim().to_owned();
        if raw.is_empty() {
            return;
        }
        match evaluate(&raw, self.mode) {
            Ok(val) => {
                let result = format_result(val);
                self.subtitle = format!("{raw} =");
                self.expr = result.clone();
                self.error = None;
                self.just_eval = true;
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
            Err(msg) => {
                self.subtitle = raw;
                self.error = Some(msg);
                self.just_eval = false;
            }
        }
    }
    fn recall_history(&mut self, idx: usize) {
        if let Some(entry) = self.history.get(idx) {
            self.expr = entry.result.clone();
            self.subtitle = format!("{} ({})", entry.expr, entry.mode.label());
            self.error = None;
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
        let sub_w = f.measure(sub, LABEL).min(inner_w);
        f.label(
            sub,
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
        let tw = f.measure(text, size).min(inner_w);
        f.label(text, right - tw, area.1 + 56., size, inner_w, color);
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
            i.button(
                f,
                row,
                ID_HIST_BASE + self.offset + idx,
                &format!("{} = {}", e.expr, e.result),
                false,
            );
        }
    }
}

impl Client for Calculator {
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
            (w - 116.).max(80.),
            WINDOW_INK,
        );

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

        let mut top = 170.;
        if self.hist_open {
            self.paint_history(f, i, Area(SP_3, top, content_w, 108.));
            top += 108. + SP_2;
        }
        let gap = if self.sci && content_w < 460. { 4. } else { 6. };
        let row_h = ((h - top - SP_3).max(160.) - 4. * gap) / 5.;
        let cols = if self.sci { 7 } else { 4 };
        let col_w = (content_w - (cols - 1) as f32 * gap) / cols as f32;
        let std_x = if self.sci {
            SP_3 + 3. * (col_w + gap)
        } else {
            SP_3
        };

        if self.sci {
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
    fn activate(&mut self, id: usize, _i: &mut Input) {
        match id {
            ID_MODE => self.mode = self.mode.toggle(),
            ID_SCI => self.sci = !self.sci,
            ID_HIST => self.hist_open = !self.hist_open,
            ID_BKSP => self.backspace(),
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
            id if (ID_SCI_BASE..ID_SCI_BASE + 15).contains(&id) => {
                let (_, tok) = SCI_KEYS[(id - ID_SCI_BASE) / 3][(id - ID_SCI_BASE) % 3];
                self.append(tok, matches!(tok, "^" | "!"));
            }
            id if id >= ID_HIST_BASE => self.recall_history(id - ID_HIST_BASE),
            _ => {}
        }
    }
    fn key(&mut self, key: &Key, i: &mut Input) {
        if i.shortcut {
            if let Key::Character(c) = key {
                match c.to_ascii_lowercase().as_str() {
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

fn main() -> Result<(), Box<dyn Error>> {
    window::run("Calculator", Calculator::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    use finn_native::{Renderer, Theme};

    #[test]
    fn all_fifty_history_entries_are_reachable_and_shortcuts_do_not_type() {
        let mut calc = Calculator::new();
        let mut i = Input::default();
        for n in 1..=53 {
            calc.expr = n.to_string();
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
        assert_eq!(i.hit(40., 245.), Action::Control(ID_HIST_BASE + 49));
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
        assert_eq!(i.hit(40., 200.), Action::Control(ID_STD_BASE));
        assert_eq!(i.hit(320., 440.), Action::Control(ID_STD_BASE + 19));

        calc.activate(ID_SCI, &mut i);
        calc.paint(&mut f, &mut i, 360., 480.);
        assert_eq!(i.hit(20., 200.), Action::Control(ID_SCI_BASE));
        assert_eq!(i.hit(330., 440.), Action::Control(ID_STD_BASE + 19));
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
