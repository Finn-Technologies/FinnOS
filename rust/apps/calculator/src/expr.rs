//! Safe recursive-descent scientific expression parser (no `eval`).

use std::f64::consts::{E, PI};

pub type EvalResult<T> = Result<T, &'static str>;

/// Angle unit used by trigonometric and inverse-trigonometric functions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AngleMode {
    Radians,
    Degrees,
}

impl AngleMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Radians => "RAD",
            Self::Degrees => "DEG",
        }
    }

    pub fn toggle(self) -> Self {
        match self {
            Self::Radians => Self::Degrees,
            Self::Degrees => Self::Radians,
        }
    }

    fn to_radians(self, x: f64) -> f64 {
        match self {
            Self::Radians => x,
            Self::Degrees => x.to_radians(),
        }
    }

    fn from_radians(self, x: f64) -> f64 {
        match self {
            Self::Radians => x,
            Self::Degrees => x.to_degrees(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Binary {
    pub op: char,
    pub rhs: f64,
}

impl Binary {
    pub fn apply(self, lhs: f64) -> EvalResult<f64> {
        let value = match self.op {
            '+' => lhs + self.rhs,
            '-' => lhs - self.rhs,
            '*' => lhs * self.rhs,
            '/' if self.rhs == 0. => return Err("Cannot divide by zero"),
            '/' => lhs / self.rhs,
            '^' => lhs.powf(self.rhs),
            _ => return Err("Unknown operator"),
        };
        if !value.is_finite() {
            return Err("Outside real number range");
        }
        Ok(value)
    }
}

struct Parser<'a> {
    repeat: Option<Binary>,
    rest: &'a str,
    mode: AngleMode,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        self.rest = self.rest.trim_start();
    }

    fn take(&mut self, token: &str) -> bool {
        self.skip_ws();
        if let Some(after) = self.rest.strip_prefix(token) {
            self.rest = after;
            true
        } else {
            false
        }
    }

    fn peek_char(&mut self) -> Option<char> {
        self.skip_ws();
        self.rest.chars().next()
    }

    fn parse_number(&mut self) -> EvalResult<f64> {
        self.skip_ws();
        let bytes = self.rest.as_bytes();
        let mut end = 0usize;
        let mut has_digit = false;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            has_digit = true;
            end += 1;
        }
        if end < bytes.len() && bytes[end] == b'.' {
            end += 1;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                has_digit = true;
                end += 1;
            }
        }
        if !has_digit {
            return Err("Expected a number");
        }
        // Only consume scientific-notation exponent when followed by digits (or sign + digits)
        // so standalone constant `e` isn't eaten erroneously.
        if end < bytes.len() && matches!(bytes[end], b'e' | b'E') {
            let mut exp_end = end + 1;
            if exp_end < bytes.len() && matches!(bytes[exp_end], b'+' | b'-') {
                exp_end += 1;
            }
            let digits_start = exp_end;
            while exp_end < bytes.len() && bytes[exp_end].is_ascii_digit() {
                exp_end += 1;
            }
            if exp_end == digits_start {
                return Err("Invalid exponent");
            }
            end = exp_end;
        }
        let val: f64 = self.rest[..end].parse().map_err(|_| "Invalid number")?;
        if !val.is_finite() {
            return Err("Outside real number range");
        }
        self.rest = &self.rest[end..];
        Ok(val)
    }

    fn parse_ident(&mut self) -> &'a str {
        self.skip_ws();
        let end = self
            .rest
            .find(|c: char| !c.is_ascii_alphabetic() && c != '_')
            .unwrap_or(self.rest.len());
        let name = &self.rest[..end];
        self.rest = &self.rest[end..];
        name
    }

    fn parse_expr(&mut self, min_prec: u8, depth: usize) -> EvalResult<f64> {
        if depth > 64 {
            return Err("Expression nested too deeply");
        }

        let mut value = self.parse_prefix(depth)?;

        // Postfix operators bind tighter than binary operators (`%`, `!`).
        loop {
            if !value.is_finite() {
                return Err("Outside real number range");
            }
            if self.take("%") {
                value /= 100.0;
                continue;
            }
            if self.take("!") {
                value = factorial(value)?;
                continue;
            }
            break;
        }

        // Binary operators with precedence climbing (`^` right-associative, higher than unary `-`).
        loop {
            if !value.is_finite() {
                return Err("Outside real number range");
            }
            let Some(op) = self.peek_char() else {
                break;
            };
            let prec = match op {
                '+' | '-' => 1,
                '*' | '/' => 2,
                '^' => 4,
                _ => break,
            };
            if prec < min_prec {
                break;
            }
            self.rest = &self.rest[op.len_utf8()..];
            let next_min = prec + u8::from(op != '^');
            let rhs = self.parse_expr(next_min, depth + 1)?;
            let operation = Binary { op, rhs };
            value = operation.apply(value)?;
            // Nested function arguments and exponent signs must not become repeat keys.
            if depth == 0 {
                self.repeat = Some(operation);
            }
        }

        if !value.is_finite() {
            return Err("Outside real number range");
        }
        Ok(value)
    }

    fn parse_prefix(&mut self, depth: usize) -> EvalResult<f64> {
        if self.take("-") {
            return Ok(-self.parse_expr(3, depth + 1)?);
        }
        if self.take("+") {
            return self.parse_expr(3, depth + 1);
        }
        if self.take("π") {
            return Ok(PI);
        }
        if self.take("(") {
            let inner = self.parse_expr(0, depth + 1)?;
            if !self.take(")") {
                return Err("Missing )");
            }
            return Ok(inner);
        }
        if self.peek_char().is_some_and(|c| c.is_ascii_alphabetic()) {
            let name = self.parse_ident().to_ascii_lowercase();
            match name.as_str() {
                "pi" => Ok(PI),
                "e" => Ok(E),
                "pow" => {
                    if !self.take("(") {
                        return Err("Expected (");
                    }
                    let base = self.parse_expr(0, depth + 1)?;
                    if !self.take(",") {
                        return Err("Expected , in pow(a, b)");
                    }
                    let exp = self.parse_expr(0, depth + 1)?;
                    if !self.take(")") {
                        return Err("Missing )");
                    }
                    let res = base.powf(exp);
                    if !res.is_finite() {
                        return Err("Outside real number range");
                    }
                    Ok(res)
                }
                func => {
                    if !self.take("(") {
                        return Err("Expected (");
                    }
                    let arg = self.parse_expr(0, depth + 1)?;
                    if !self.take(")") {
                        return Err("Missing )");
                    }
                    let res = match func {
                        "sin" => self.mode.to_radians(arg).sin(),
                        "cos" => self.mode.to_radians(arg).cos(),
                        "tan" => {
                            let rad = self.mode.to_radians(arg);
                            let c = rad.cos();
                            if c.abs() < 1e-12 {
                                return Err("Undefined tangent");
                            }
                            rad.sin() / c
                        }
                        "asin" => {
                            if !(-1.0..=1.0).contains(&arg) {
                                return Err("Domain error for asin");
                            }
                            self.mode.from_radians(arg.asin())
                        }
                        "acos" => {
                            if !(-1.0..=1.0).contains(&arg) {
                                return Err("Domain error for acos");
                            }
                            self.mode.from_radians(arg.acos())
                        }
                        "atan" => self.mode.from_radians(arg.atan()),
                        "sqrt" => {
                            if arg < 0.0 {
                                return Err("Domain error for sqrt");
                            }
                            arg.sqrt()
                        }
                        "ln" => {
                            if arg <= 0.0 {
                                return Err("Domain error for ln");
                            }
                            arg.ln()
                        }
                        "log" => {
                            if arg <= 0.0 {
                                return Err("Domain error for log");
                            }
                            arg.log10()
                        }
                        "abs" => arg.abs(),
                        _ => return Err("Unknown function"),
                    };
                    if !res.is_finite() {
                        return Err("Outside real number range");
                    }
                    Ok(res)
                }
            }
        } else {
            self.parse_number()
        }
    }
}

fn factorial(n: f64) -> EvalResult<f64> {
    if !n.is_finite() || n < 0.0 || (n.fract()).abs() > 1e-12 {
        return Err("Factorial requires a non-negative integer");
    }
    let k = n.round() as u64;
    if k > 170 {
        return Err("Factorial overflow");
    }
    let mut acc = 1.0_f64;
    for i in 2..=k {
        acc *= i as f64;
    }
    Ok(acc)
}

/// Evaluates an arithmetic or scientific expression safely without `eval`.
pub fn evaluate(input: &str, mode: AngleMode) -> EvalResult<f64> {
    evaluate_with_repeat(input, mode).map(|(value, _)| value)
}

pub fn evaluate_with_repeat(input: &str, mode: AngleMode) -> EvalResult<(f64, Option<Binary>)> {
    if input.trim().is_empty() {
        return Err("Empty expression");
    }
    let normalized = input
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-")
        .replace('√', "sqrt");
    let mut parser = Parser {
        rest: &normalized,
        repeat: None,
        mode,
    };
    let val = parser.parse_expr(0, 0)?;
    parser.skip_ws();
    if !parser.rest.is_empty() {
        return Err("Unexpected input");
    }
    // Snap near-zero floating noise like sin(pi) == 1.22e-16 to clean 0.
    let cleaned = if val.abs() < 1e-14 { 0.0 } else { val };
    Ok((cleaned, parser.repeat))
}

/// Formats a numeric result cleanly for the large display readout.
pub fn format_result(value: f64) -> String {
    if !value.is_finite() {
        return "Error".into();
    }
    let v = if value.abs() < 1e-14 { 0.0 } else { value };
    if v != 0.0 && (v.abs() >= 1e12 || v.abs() < 1e-7) {
        return format!("{v:.8e}");
    }
    let s = format!("{v:.10}");
    let trimmed = s.trim_end_matches('0').trim_end_matches('.');
    if trimmed.is_empty() || trimmed == "-0" {
        "0".into()
    } else {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx_eq(a: f64, b: f64, eps: f64) {
        assert!((a - b).abs() <= eps, "expected {b}, got {a}");
    }

    #[test]
    fn precedence_and_associativity() {
        assert_eq!(evaluate("-2^2 + 3 × (4 − 1)", AngleMode::Radians), Ok(5.0));
        assert_eq!(evaluate("2^3^2", AngleMode::Radians), Ok(512.0));
        assert_eq!(evaluate("2^-2", AngleMode::Radians), Ok(0.25));
        assert_eq!(evaluate("1e-2 + 25%", AngleMode::Radians), Ok(0.26));
        assert_eq!(evaluate("pow(2, 10)", AngleMode::Radians), Ok(1024.0));
        assert_eq!(evaluate("abs(-42.5)", AngleMode::Radians), Ok(42.5));
        assert_eq!(evaluate("5!", AngleMode::Radians), Ok(120.0));
        assert_eq!(evaluate("0!", AngleMode::Radians), Ok(1.0));
        assert_eq!(evaluate("(2+3)!", AngleMode::Radians), Ok(120.0));
        assert_eq!(evaluate("100%!", AngleMode::Radians), Ok(1.0));
        assert_eq!(evaluate("ln(e^3)", AngleMode::Radians), Ok(3.0));
        assert_eq!(evaluate("log(1000)", AngleMode::Radians), Ok(3.0));
        assert_eq!(evaluate("sin(π÷2) + sqrt(49)", AngleMode::Radians), Ok(8.0));
    }

    #[test]
    fn trig_radians_and_degrees() {
        approx_eq(evaluate("sin(30)", AngleMode::Degrees).unwrap(), 0.5, 1e-10);
        approx_eq(evaluate("cos(60)", AngleMode::Degrees).unwrap(), 0.5, 1e-10);
        approx_eq(evaluate("tan(45)", AngleMode::Degrees).unwrap(), 1.0, 1e-10);
        approx_eq(
            evaluate("asin(0.5)", AngleMode::Degrees).unwrap(),
            30.0,
            1e-10,
        );
        approx_eq(
            evaluate("acos(0.5)", AngleMode::Degrees).unwrap(),
            60.0,
            1e-10,
        );
        approx_eq(
            evaluate("atan(1)", AngleMode::Degrees).unwrap(),
            45.0,
            1e-10,
        );
        approx_eq(evaluate("sin(pi)", AngleMode::Radians).unwrap(), 0.0, 1e-12);
        approx_eq(
            evaluate("atan(1)", AngleMode::Radians).unwrap(),
            PI / 4.0,
            1e-10,
        );
    }

    #[test]
    fn rejects_invalid_and_domain_errors() {
        for expr in [
            "",
            "   ",
            "2 4",
            "1/0",
            "ln(0)",
            "ln(-2)",
            "log(0)",
            "sqrt(-1)",
            "asin(2)",
            "acos(-1.5)",
            "tan(90)",
            "(-1)!",
            "2.5!",
            "200!",
            "(2+3",
            "pow(2)",
            "unknown(1)",
            "1e",
            "1e999",
            "🤔",
        ] {
            let mode = if expr == "tan(90)" {
                AngleMode::Degrees
            } else {
                AngleMode::Radians
            };
            assert!(evaluate(expr, mode).is_err(), "expected error for {expr:?}");
        }
        assert!(evaluate(&"-".repeat(90), AngleMode::Radians).is_err());
    }

    #[test]
    fn formatting_stays_clean() {
        assert_eq!(format_result(0.0), "0");
        assert_eq!(format_result(-0.0), "0");
        assert_eq!(format_result(42.0), "42");
        assert_eq!(format_result(3.1400000000), "3.14");
        assert_eq!(format_result(0.1 + 0.2), "0.3");
        assert!(format_result(1e15).contains('e'));
    }
}
