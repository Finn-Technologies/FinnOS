use gtk::{prelude::*, Box, Button, Entry, Grid, Label, Orientation};

type Result<T> = std::result::Result<T, &'static str>;

struct Expression<'a>(&'a str);

impl Expression<'_> {
    fn take(&mut self, token: &str) -> bool {
        self.0 = self.0.trim_start();
        if let Some(rest) = self.0.strip_prefix(token) {
            self.0 = rest;
            return true;
        }
        false
    }

    fn number(&mut self) -> Result<f64> {
        let mut end = self
            .0
            .bytes()
            .take_while(|b| b.is_ascii_digit() || *b == b'.')
            .count();
        if self.0[end..].starts_with(['e', 'E']) {
            end += 1;
            if self.0[end..].starts_with(['+', '-']) {
                end += 1;
            }
            end += self.0[end..].bytes().take_while(u8::is_ascii_digit).count();
        }
        let value = self.0[..end].parse().map_err(|_| "Expected a number")?;
        self.0 = &self.0[end..];
        Ok(value)
    }

    fn parse(&mut self, min: u8, depth: usize) -> Result<f64> {
        if depth > 64 {
            return Err("Expression nested too deeply");
        }
        let mut value = if self.take("-") {
            -self.parse(3, depth + 1)?
        } else if self.take("+") {
            self.parse(3, depth + 1)?
        } else if self.take("π") || self.take("pi") {
            std::f64::consts::PI
        } else if self.0.starts_with('(') || self.0.starts_with(char::is_alphabetic) {
            let end = self
                .0
                .find(|c: char| !c.is_alphabetic())
                .unwrap_or(self.0.len());
            let function = &self.0[..end];
            self.0 = &self.0[end..];
            if !self.take("(") {
                return Err("Expected (");
            }
            let arg = self.parse(0, depth + 1)?;
            if !self.take(")") {
                return Err("Missing )");
            }
            match function {
                "" => arg,
                "sqrt" => arg.sqrt(),
                "sin" => arg.sin(),
                "cos" => arg.cos(),
                "tan" => arg.tan(),
                "ln" => arg.ln(),
                "log" => arg.log10(),
                _ => return Err("Unknown function"),
            }
        } else {
            self.number()?
        };
        loop {
            if !value.is_finite() {
                return Err("Outside real number range");
            }
            if self.take("%") {
                value /= 100.;
                continue;
            }
            let Some(op) = self.0.chars().next() else {
                break;
            };
            let precedence = match op {
                '+' | '-' => 1,
                '*' | '/' => 2,
                '^' => 4,
                _ => break,
            };
            if precedence < min {
                break;
            }
            self.0 = &self.0[1..];
            let rhs = self.parse(precedence + u8::from(op != '^'), depth + 1)?;
            value = match op {
                '+' => value + rhs,
                '-' => value - rhs,
                '*' => value * rhs,
                '/' if rhs == 0. => return Err("Cannot divide by zero"),
                '/' => value / rhs,
                '^' => value.powf(rhs),
                _ => unreachable!(),
            };
        }
        Ok(value)
    }
}

fn evaluate(input: &str) -> Result<f64> {
    let normalized = input.replace('×', "*").replace('÷', "/").replace('−', "-");
    let mut expr = Expression(&normalized);
    let result = expr.parse(0, 0)?;
    if !expr.0.is_empty() {
        return Err("Unexpected input");
    }
    Ok(result)
}

pub fn page() -> Box {
    let page = Box::new(Orientation::Vertical, 8);
    let status = Label::new(Some("Radians"));
    status.set_xalign(1.);
    status.set_margin_end(12);
    status.set_ellipsize(gtk::pango::EllipsizeMode::Start);
    let input = Entry::new();
    input.set_max_length(1024);
    input.set_placeholder_text(Some("0"));
    gtk::prelude::EntryExt::set_alignment(&input, 1.);
    page.pack_start(&status, false, false, 0);
    page.pack_start(&input, false, false, 0);
    let grid = Grid::new();
    grid.set_column_spacing(6);
    grid.set_row_spacing(6);
    grid.set_column_homogeneous(true);
    grid.set_row_homogeneous(true);
    page.pack_start(&grid, true, true, 0);
    let message = status.clone();
    input.connect_activate(move |entry| {
        let text = entry.text();
        match evaluate(&text) {
            Ok(answer) => {
                message.set_text(&format!("{text} ="));
                entry.set_text(&answer.to_string());
                entry.set_position(-1);
            }
            Err(error) => message.set_text(error),
        }
    });
    let keys = [
        ["sin", "cos", "tan", "ln", "log"],
        ["(", ")", "%", "AC", "⌫"],
        ["√", "7", "8", "9", "÷"],
        ["^", "4", "5", "6", "×"],
        ["π", "1", "2", "3", "−"],
        ["0", ".", "+", "=", ""],
    ];
    for (y, row) in keys.into_iter().enumerate() {
        for (x, key) in row.into_iter().enumerate() {
            if key.is_empty() {
                continue;
            }
            let button = Button::with_label(key);
            button.set_focus_on_click(false);
            if y == 0 {
                finn_ui::style(&button, "function");
            }
            if matches!(key, "+" | "−" | "×" | "÷") {
                finn_ui::style(&button, "operator");
            }
            if key == "=" {
                button.style_context().add_class("suggested-action");
            }
            let input = input.clone();
            let status = status.clone();
            button.connect_clicked(move |_| match key {
                "=" => input.emit_activate(),
                "AC" => {
                    input.set_text("");
                    status.set_text("Radians");
                }
                "⌫" => {
                    if input.selection_bounds().is_some() {
                        input.delete_selection();
                    } else {
                        let pos = input.position();
                        if pos > 0 {
                            input.delete_text(pos - 1, pos);
                        }
                    }
                }
                _ => {
                    let token = match key {
                        "√" => "sqrt(".to_owned(),
                        "sin" | "cos" | "tan" | "ln" | "log" => format!("{key}("),
                        _ => key.to_owned(),
                    };
                    input.delete_selection();
                    let mut pos = input.position();
                    input.insert_text(&token, &mut pos);
                    input.set_position(pos);
                }
            });
            grid.attach(
                &button,
                x as i32,
                y as i32,
                if key == "=" { 2 } else { 1 },
                1,
            );
        }
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn precedence() {
        assert_eq!(evaluate("-2^2 + 3 × (4 − 1)"), Ok(5.));
        assert_eq!(evaluate("2^3^2"), Ok(512.));
        assert_eq!(evaluate("2^-2"), Ok(0.25));
        assert_eq!(evaluate(" 1e-2 + 25% "), Ok(0.26));
        assert_eq!(evaluate("sin(π÷2) + sqrt(49)"), Ok(8.));
    }
    #[test]
    fn invalid_inputs() {
        for text in [
            "",
            "2 4",
            "1/0",
            "ln(0)",
            "sqrt(-1)",
            "(2+3",
            "1e",
            "1e999",
            "🤔",
            &"-".repeat(90),
        ] {
            assert!(evaluate(text).is_err(), "{text}");
        }
    }
}
