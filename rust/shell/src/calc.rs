//! Pure-Rust recursive-descent arithmetic evaluator for Search Spotlight inline calculation.

/// Evaluates simple arithmetic expressions (`+`, `-`, `*`, `/`, `%`, parentheses, unary signs).
/// Returns `None` for plain text queries, empty inputs, non-finite results, or invalid syntax.
pub fn eval_expr(input: &str) -> Option<f64> {
    let trimmed = input.trim();
    if trimmed.is_empty() || !trimmed.bytes().any(|b| b.is_ascii_digit()) {
        return None;
    }
    // Require at least one operator so plain numbers like "42" don't pop a redundant result.
    if !trimmed
        .bytes()
        .any(|b| matches!(b, b'+' | b'-' | b'*' | b'/' | b'%' | b'x' | b'X'))
        && !trimmed.contains('×')
        && !trimmed.contains('÷')
    {
        return None;
    }
    let normalized = trimmed
        .replace('×', "*")
        .replace('÷', "/")
        .replace(['x', 'X'], "*");
    let mut parser = Parser {
        bytes: normalized.as_bytes(),
        pos: 0,
    };
    let val = parser.parse_add()?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() || !val.is_finite() {
        return None;
    }
    Some(val)
}

pub fn format_result(value: f64) -> String {
    if value.abs() < 1e12 && (value - value.round()).abs() < 1e-10 {
        format!("{}", value.round() as i64)
    } else {
        let s = format!("{value:.6}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn parse_add(&mut self) -> Option<f64> {
        let mut lhs = self.parse_mul()?;
        while let Some(op @ (b'+' | b'-')) = self.peek() {
            self.pos += 1;
            let rhs = self.parse_mul()?;
            lhs = if op == b'+' { lhs + rhs } else { lhs - rhs };
        }
        Some(lhs)
    }

    fn parse_mul(&mut self) -> Option<f64> {
        let mut lhs = self.parse_unary()?;
        while let Some(op @ (b'*' | b'/' | b'%')) = self.peek() {
            self.pos += 1;
            let rhs = self.parse_unary()?;
            lhs = match op {
                b'*' => lhs * rhs,
                b'/' => {
                    if rhs.abs() < f64::EPSILON {
                        return None;
                    }
                    lhs / rhs
                }
                _ => {
                    if rhs.abs() < f64::EPSILON {
                        return None;
                    }
                    lhs % rhs
                }
            };
        }
        Some(lhs)
    }

    fn parse_unary(&mut self) -> Option<f64> {
        match self.peek()? {
            b'+' => {
                self.pos += 1;
                self.parse_unary()
            }
            b'-' => {
                self.pos += 1;
                Some(-self.parse_unary()?)
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        if self.peek()? == b'(' {
            self.pos += 1;
            let val = self.parse_add()?;
            if self.peek()? != b')' {
                return None;
            }
            self.pos += 1;
            return Some(val);
        }
        let start = self.pos;
        let mut saw_dot = false;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_digit() {
                self.pos += 1;
            } else if b == b'.' && !saw_dot {
                saw_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if self.pos == start {
            return None;
        }
        let s = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
        s.parse::<f64>().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_arithmetic_and_rejects_plain_text() {
        assert_eq!(eval_expr("2 + 3 * 4"), Some(14.0));
        assert_eq!(eval_expr("(10 - 3) × 6"), Some(42.0));
        assert_eq!(eval_expr("100 / 8"), Some(12.5));
        assert_eq!(eval_expr("42"), None);
        assert_eq!(eval_expr("settings"), None);
        assert_eq!(eval_expr("10 / 0"), None);
        assert_eq!(format_result(14.0), "14");
        assert_eq!(format_result(12.5), "12.5");
    }
}
