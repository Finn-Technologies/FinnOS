//! Pure-Rust VT100/ANSI terminal state machine, scrollback buffer, and color palette.

use std::collections::VecDeque;

const MAX_SCROLLBACK: usize = 2000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    DefaultFg,
    DefaultBg,
    Ansi(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
    pub strike: bool,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            fg: Color::DefaultFg,
            bg: Color::DefaultBg,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            inverse: false,
            strike: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub style: Style,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            style: Style::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParserState {
    Ground,
    Escape,
    Csi,
    Osc,
    OscEsc,
}

pub struct TerminalGrid {
    pub cols: usize,
    pub rows: usize,
    cells: Vec<Vec<Cell>>,
    alt_cells: Option<Vec<Vec<Cell>>>,
    scrollback: VecDeque<Vec<Cell>>,
    pub scroll_offset: usize,
    pub cursor_x: usize,
    pub cursor_y: usize,
    saved_cursor: (usize, usize, Style),
    alt_saved_cursor: (usize, usize, Style),
    pub cursor_visible: bool,
    pub app_cursor_keys: bool,
    scroll_top: usize,
    scroll_bottom: usize,
    cur_style: Style,
    state: ParserState,
    csi_buf: String,
    osc_buf: String,
    utf8_buf: Vec<u8>,
    pub title: String,
    pub dirty: bool,
}

impl TerminalGrid {
    pub fn new(cols: usize, rows: usize) -> Self {
        let c = cols.max(2);
        let r = rows.max(2);
        Self {
            cols: c,
            rows: r,
            cells: vec![vec![Cell::default(); c]; r],
            alt_cells: None,
            scrollback: VecDeque::new(),
            scroll_offset: 0,
            cursor_x: 0,
            cursor_y: 0,
            saved_cursor: (0, 0, Style::default()),
            alt_saved_cursor: (0, 0, Style::default()),
            cursor_visible: true,
            app_cursor_keys: false,
            scroll_top: 0,
            scroll_bottom: r - 1,
            cur_style: Style::default(),
            state: ParserState::Ground,
            csi_buf: String::new(),
            osc_buf: String::new(),
            utf8_buf: Vec::new(),
            title: "Terminal".into(),
            dirty: true,
        }
    }

    pub fn resize(&mut self, new_cols: usize, new_rows: usize) {
        let c = new_cols.max(2);
        let r = new_rows.max(2);
        if c == self.cols && r == self.rows {
            return;
        }
        let mut next = vec![vec![Cell::default(); c]; r];
        let copy_rows = self.rows.min(r);
        let copy_cols = self.cols.min(c);
        let row_offset = self.rows.saturating_sub(r);
        for y in 0..copy_rows {
            let src_y = y + row_offset;
            next[y][..copy_cols].copy_from_slice(&self.cells[src_y][..copy_cols]);
        }
        self.cells = next;
        self.cols = c;
        self.rows = r;
        self.cursor_x = self.cursor_x.min(c - 1);
        self.cursor_y = self.cursor_y.saturating_sub(row_offset).min(r - 1);
        self.scroll_top = 0;
        self.scroll_bottom = r - 1;
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
        self.dirty = true;
    }

    #[cfg(test)]
    pub fn scrollback_len(&self) -> usize {
        self.scrollback.len()
    }

    pub fn scroll_by(&mut self, delta_lines: isize) {
        let max = self.scrollback.len() as isize;
        let next = (self.scroll_offset as isize + delta_lines).clamp(0, max) as usize;
        if next != self.scroll_offset {
            self.scroll_offset = next;
            self.dirty = true;
        }
    }

    pub fn scroll_to_bottom(&mut self) {
        if self.scroll_offset != 0 {
            self.scroll_offset = 0;
            self.dirty = true;
        }
    }

    /// Returns the row slice visible at viewport line `vy` (`0..self.rows`).
    pub fn visible_row(&self, vy: usize) -> &[Cell] {
        let sb_len = self.scrollback.len();
        let start = sb_len.saturating_sub(self.scroll_offset);
        let abs = start + vy;
        if abs < sb_len {
            &self.scrollback[abs]
        } else {
            let row_idx = abs - sb_len;
            self.cells
                .get(row_idx)
                .map(Vec::as_slice)
                .unwrap_or(&[])
        }
    }

    /// Exports the current visible screen as trimmed plain text (for Copy).
    pub fn screen_text(&self) -> String {
        let mut lines = Vec::with_capacity(self.rows);
        for y in 0..self.rows {
            let s: String = self.visible_row(y).iter().map(|c| c.ch).collect();
            lines.push(s.trim_end().to_owned());
        }
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }

    pub fn feed_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if matches!(self.state, ParserState::Ground) && b >= 0x80 {
                self.utf8_buf.push(b);
                if let Ok(s) = std::str::from_utf8(&self.utf8_buf) {
                    let owned = s.to_owned();
                    self.utf8_buf.clear();
                    for ch in owned.chars() {
                        self.put_char(ch);
                    }
                } else if self.utf8_buf.len() >= 4 {
                    self.utf8_buf.clear();
                    self.put_char('\u{FFFD}');
                }
                continue;
            }
            if !self.utf8_buf.is_empty() && b < 0x80 {
                self.utf8_buf.clear();
                self.put_char('\u{FFFD}');
            }
            self.process_byte(b);
        }
        self.dirty = true;
    }

    fn process_byte(&mut self, b: u8) {
        match self.state {
            ParserState::Ground => match b {
                0x1b => self.state = ParserState::Escape,
                b'\r' => self.cursor_x = 0,
                b'\n' | 0x0b | 0x0c => self.line_feed(),
                0x08 => {
                    if self.cursor_x > 0 {
                        self.cursor_x -= 1;
                    }
                }
                b'\t' => {
                    let next = ((self.cursor_x / 8) + 1) * 8;
                    self.cursor_x = next.min(self.cols - 1);
                }
                0x07 => {} // BEL ignored cleanly
                0x20..=0x7e => self.put_char(b as char),
                _ => {}
            },
            ParserState::Escape => match b {
                b'[' => {
                    self.csi_buf.clear();
                    self.state = ParserState::Csi;
                }
                b']' => {
                    self.osc_buf.clear();
                    self.state = ParserState::Osc;
                }
                b'7' => {
                    self.saved_cursor = (self.cursor_x, self.cursor_y, self.cur_style);
                    self.state = ParserState::Ground;
                }
                b'8' => {
                    let (x, y, st) = self.saved_cursor;
                    self.cursor_x = x.min(self.cols - 1);
                    self.cursor_y = y.min(self.rows - 1);
                    self.cur_style = st;
                    self.state = ParserState::Ground;
                }
                b'M' => {
                    self.reverse_index();
                    self.state = ParserState::Ground;
                }
                b'D' => {
                    self.line_feed();
                    self.state = ParserState::Ground;
                }
                b'E' => {
                    self.cursor_x = 0;
                    self.line_feed();
                    self.state = ParserState::Ground;
                }
                b'c' => {
                    let (c, r) = (self.cols, self.rows);
                    *self = Self::new(c, r);
                }
                b'(' | b')' | b'*' | b'+' => {
                    // Charset selection sequences; consume safely back to ground on next byte.
                    self.state = ParserState::Ground;
                }
                _ => self.state = ParserState::Ground,
            },
            ParserState::Csi => {
                if (0x40..=0x7e).contains(&b) {
                    let seq = std::mem::take(&mut self.csi_buf);
                    self.handle_csi(&seq, b as char);
                    self.state = ParserState::Ground;
                } else if self.csi_buf.len() < 128 {
                    self.csi_buf.push(b as char);
                }
            }
            ParserState::Osc => match b {
                0x07 => {
                    let seq = std::mem::take(&mut self.osc_buf);
                    self.handle_osc(&seq);
                    self.state = ParserState::Ground;
                }
                0x1b => self.state = ParserState::OscEsc,
                _ if self.osc_buf.len() < 512 => self.osc_buf.push(b as char),
                _ => {}
            },
            ParserState::OscEsc => {
                if b == b'\\' {
                    let seq = std::mem::take(&mut self.osc_buf);
                    self.handle_osc(&seq);
                }
                self.state = ParserState::Ground;
            }
        }
    }

    fn put_char(&mut self, ch: char) {
        if self.cursor_x >= self.cols {
            self.cursor_x = 0;
            self.line_feed();
        }
        if let Some(cell) = self
            .cells
            .get_mut(self.cursor_y)
            .and_then(|r| r.get_mut(self.cursor_x))
        {
            cell.ch = ch;
            cell.style = self.cur_style;
        }
        self.cursor_x += 1;
    }

    fn line_feed(&mut self) {
        if self.cursor_y == self.scroll_bottom {
            self.scroll_up(1);
        } else if self.cursor_y + 1 < self.rows {
            self.cursor_y += 1;
        }
    }

    fn reverse_index(&mut self) {
        if self.cursor_y == self.scroll_top {
            self.scroll_down(1);
        } else if self.cursor_y > 0 {
            self.cursor_y -= 1;
        }
    }

    fn scroll_up(&mut self, n: usize) {
        let top = self.scroll_top.min(self.rows - 1);
        let bot = self.scroll_bottom.min(self.rows - 1);
        if top >= bot {
            return;
        }
        let count = n.min(bot - top + 1);
        for _ in 0..count {
            let line = self.cells.remove(top);
            if self.alt_cells.is_none() && top == 0 {
                if self.scrollback.len() >= MAX_SCROLLBACK {
                    self.scrollback.pop_front();
                }
                self.scrollback.push_back(line);
                if self.scroll_offset > 0 {
                    self.scroll_offset = (self.scroll_offset + 1).min(self.scrollback.len());
                }
            }
            self.cells.insert(bot, vec![Cell::default(); self.cols]);
        }
    }

    fn scroll_down(&mut self, n: usize) {
        let top = self.scroll_top.min(self.rows - 1);
        let bot = self.scroll_bottom.min(self.rows - 1);
        if top >= bot {
            return;
        }
        let count = n.min(bot - top + 1);
        for _ in 0..count {
            self.cells.remove(bot);
            self.cells.insert(top, vec![Cell::default(); self.cols]);
        }
    }

    fn handle_osc(&mut self, seq: &str) {
        if let Some((code, val)) = seq.split_once(';') {
            if matches!(code, "0" | "2") && !val.trim().is_empty() {
                self.title = val.trim().to_owned();
            }
        }
    }

    fn parse_params(raw: &str) -> Vec<usize> {
        if raw.is_empty() {
            return Vec::new();
        }
        raw.split(';')
            .map(|p| p.parse::<usize>().unwrap_or(0))
            .collect()
    }

    fn handle_csi(&mut self, raw: &str, final_ch: char) {
        if let Some(priv_seq) = raw.strip_prefix('?') {
            let params = Self::parse_params(priv_seq);
            let enable = final_ch == 'h';
            for p in params {
                match p {
                    1 => self.app_cursor_keys = enable,
                    25 => self.cursor_visible = enable,
                    1049 | 47 | 1047 => {
                        if enable && self.alt_cells.is_none() {
                            self.alt_saved_cursor = (self.cursor_x, self.cursor_y, self.cur_style);
                            let blank = vec![vec![Cell::default(); self.cols]; self.rows];
                            let prev = std::mem::replace(&mut self.cells, blank);
                            self.alt_cells = Some(prev);
                            self.cursor_x = 0;
                            self.cursor_y = 0;
                        } else if !enable {
                            if let Some(main) = self.alt_cells.take() {
                                self.cells = main;
                                let (x, y, st) = self.alt_saved_cursor;
                                self.cursor_x = x.min(self.cols - 1);
                                self.cursor_y = y.min(self.rows - 1);
                                self.cur_style = st;
                            }
                        }
                    }
                    _ => {}
                }
            }
            return;
        }

        let params = Self::parse_params(raw);
        let p0 = params.first().copied().unwrap_or(0);
        let n1 = if p0 == 0 { 1 } else { p0 };

        match final_ch {
            'A' => self.cursor_y = self.cursor_y.saturating_sub(n1),
            'B' | 'e' => self.cursor_y = (self.cursor_y + n1).min(self.rows - 1),
            'C' | 'a' => self.cursor_x = (self.cursor_x + n1).min(self.cols - 1),
            'D' => self.cursor_x = self.cursor_x.saturating_sub(n1),
            'E' => {
                self.cursor_y = (self.cursor_y + n1).min(self.rows - 1);
                self.cursor_x = 0;
            }
            'F' => {
                self.cursor_y = self.cursor_y.saturating_sub(n1);
                self.cursor_x = 0;
            }
            'G' | '`' => self.cursor_x = n1.saturating_sub(1).min(self.cols - 1),
            'd' => self.cursor_y = n1.saturating_sub(1).min(self.rows - 1),
            'H' | 'f' => {
                let row = params.first().copied().unwrap_or(1).max(1);
                let col = params.get(1).copied().unwrap_or(1).max(1);
                self.cursor_y = (row - 1).min(self.rows - 1);
                self.cursor_x = (col - 1).min(self.cols - 1);
            }
            'J' => match p0 {
                0 => {
                    self.clear_line_range(self.cursor_y, self.cursor_x, self.cols);
                    for y in (self.cursor_y + 1)..self.rows {
                        self.clear_line_range(y, 0, self.cols);
                    }
                }
                1 => {
                    for y in 0..self.cursor_y {
                        self.clear_line_range(y, 0, self.cols);
                    }
                    self.clear_line_range(self.cursor_y, 0, (self.cursor_x + 1).min(self.cols));
                }
                2 | 3 => {
                    for y in 0..self.rows {
                        self.clear_line_range(y, 0, self.cols);
                    }
                    if p0 == 3 {
                        self.scrollback.clear();
                        self.scroll_offset = 0;
                    }
                }
                _ => {}
            },
            'K' => match p0 {
                0 => self.clear_line_range(self.cursor_y, self.cursor_x, self.cols),
                1 => self.clear_line_range(self.cursor_y, 0, (self.cursor_x + 1).min(self.cols)),
                2 => self.clear_line_range(self.cursor_y, 0, self.cols),
                _ => {}
            },
            'P' => {
                let row = &mut self.cells[self.cursor_y];
                let del = n1.min(self.cols.saturating_sub(self.cursor_x));
                for _ in 0..del {
                    if self.cursor_x < row.len() {
                        row.remove(self.cursor_x);
                        row.push(Cell::default());
                    }
                }
            }
            '@' => {
                let row = &mut self.cells[self.cursor_y];
                let ins = n1.min(self.cols.saturating_sub(self.cursor_x));
                for _ in 0..ins {
                    if self.cursor_x < row.len() {
                        row.insert(self.cursor_x, Cell::default());
                        row.pop();
                    }
                }
            }
            'L' => {
                let saved_top = self.scroll_top;
                self.scroll_top = self.cursor_y;
                self.scroll_down(n1);
                self.scroll_top = saved_top;
            }
            'M' => {
                let saved_top = self.scroll_top;
                self.scroll_top = self.cursor_y;
                self.scroll_up(n1);
                self.scroll_top = saved_top;
            }
            'S' => self.scroll_up(n1),
            'T' => self.scroll_down(n1),
            'X' => {
                let end = (self.cursor_x + n1).min(self.cols);
                self.clear_line_range(self.cursor_y, self.cursor_x, end);
            }
            'r' => {
                let top = params.first().copied().unwrap_or(1).max(1) - 1;
                let bot = params
                    .get(1)
                    .copied()
                    .unwrap_or(self.rows)
                    .clamp(1, self.rows)
                    - 1;
                if top < bot {
                    self.scroll_top = top;
                    self.scroll_bottom = bot;
                }
                self.cursor_x = 0;
                self.cursor_y = 0;
            }
            's' => self.saved_cursor = (self.cursor_x, self.cursor_y, self.cur_style),
            'u' => {
                let (x, y, st) = self.saved_cursor;
                self.cursor_x = x.min(self.cols - 1);
                self.cursor_y = y.min(self.rows - 1);
                self.cur_style = st;
            }
            'm' => self.apply_sgr(&params),
            _ => {}
        }
    }

    fn clear_line_range(&mut self, y: usize, start: usize, end: usize) {
        if let Some(row) = self.cells.get_mut(y) {
            let fill = Cell {
                ch: ' ',
                style: Style {
                    bg: self.cur_style.bg,
                    ..Style::default()
                },
            };
            for x in start.min(self.cols)..end.min(self.cols) {
                row[x] = fill;
            }
        }
    }

    fn apply_sgr(&mut self, params: &[usize]) {
        if params.is_empty() {
            self.cur_style = Style::default();
            return;
        }
        let mut i = 0;
        while i < params.len() {
            match params[i] {
                0 => self.cur_style = Style::default(),
                1 => self.cur_style.bold = true,
                2 => self.cur_style.dim = true,
                3 => self.cur_style.italic = true,
                4 => self.cur_style.underline = true,
                7 => self.cur_style.inverse = true,
                9 => self.cur_style.strike = true,
                22 => {
                    self.cur_style.bold = false;
                    self.cur_style.dim = false;
                }
                23 => self.cur_style.italic = false,
                24 => self.cur_style.underline = false,
                27 => self.cur_style.inverse = false,
                29 => self.cur_style.strike = false,
                30..=37 => self.cur_style.fg = Color::Ansi((params[i] - 30) as u8),
                39 => self.cur_style.fg = Color::DefaultFg,
                40..=47 => self.cur_style.bg = Color::Ansi((params[i] - 40) as u8),
                49 => self.cur_style.bg = Color::DefaultBg,
                90..=97 => self.cur_style.fg = Color::Ansi((params[i] - 90 + 8) as u8),
                100..=107 => self.cur_style.bg = Color::Ansi((params[i] - 100 + 8) as u8),
                38 | 48 => {
                    let is_fg = params[i] == 38;
                    if let Some(&mode) = params.get(i + 1) {
                        if mode == 5 && i + 2 < params.len() {
                            let c = Color::Ansi(params[i + 2].min(255) as u8);
                            if is_fg {
                                self.cur_style.fg = c;
                            } else {
                                self.cur_style.bg = c;
                            }
                            i += 2;
                        } else if mode == 2 && i + 4 < params.len() {
                            let c = Color::Rgb(
                                params[i + 2].min(255) as u8,
                                params[i + 3].min(255) as u8,
                                params[i + 4].min(255) as u8,
                            );
                            if is_fg {
                                self.cur_style.fg = c;
                            } else {
                                self.cur_style.bg = c;
                            }
                            i += 4;
                        }
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }
}

/// Resolves a terminal `Color` to normalized `(r, g, b)` matching FinnOS dark/light glass themes.
pub fn resolve_rgb(color: Color, is_fg: bool, dark: bool) -> (f64, f64, f64) {
    match color {
        Color::DefaultFg => {
            if dark {
                (0.92, 0.94, 0.97)
            } else {
                (0.08, 0.10, 0.14)
            }
        }
        Color::DefaultBg => {
            if dark {
                (0.07, 0.08, 0.11)
            } else {
                (0.97, 0.98, 0.99)
            }
        }
        Color::Rgb(r, g, b) => (f64::from(r) / 255.0, f64::from(g) / 255.0, f64::from(b) / 255.0),
        Color::Ansi(idx) => {
            let (r, g, b) = ansi_256_rgb(idx, dark, is_fg);
            (f64::from(r) / 255.0, f64::from(g) / 255.0, f64::from(b) / 255.0)
        }
    }
}

fn ansi_256_rgb(idx: u8, dark: bool, _is_fg: bool) -> (u8, u8, u8) {
    const DARK_16: [(u8, u8, u8); 16] = [
        (30, 34, 42),
        (239, 83, 80),
        (102, 187, 106),
        (255, 202, 40),
        (66, 165, 245),
        (171, 71, 188),
        (38, 198, 218),
        (220, 224, 232),
        (110, 118, 132),
        (255, 112, 107),
        (129, 212, 133),
        (255, 220, 102),
        (100, 188, 255),
        (206, 118, 222),
        (96, 224, 240),
        (255, 255, 255),
    ];
    const LIGHT_16: [(u8, u8, u8); 16] = [
        (24, 28, 36),
        (211, 47, 47),
        (46, 125, 50),
        (180, 120, 0),
        (0, 102, 219),
        (123, 31, 162),
        (0, 131, 143),
        (190, 196, 206),
        (110, 118, 132),
        (229, 57, 53),
        (56, 142, 60),
        (210, 145, 0),
        (25, 118, 210),
        (156, 39, 176),
        (0, 151, 167),
        (250, 250, 252),
    ];
    match idx {
        0..=15 => {
            if dark {
                DARK_16[idx as usize]
            } else {
                LIGHT_16[idx as usize]
            }
        }
        16..=231 => {
            let n = idx - 16;
            let ri = n / 36;
            let gi = (n % 36) / 6;
            let bi = n % 6;
            let chan = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            (chan(ri), chan(gi), chan(bi))
        }
        _ => {
            let gray = 8 + (idx - 232) * 10;
            (gray, gray, gray)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_text_cursor_movement_and_erase() {
        let mut g = TerminalGrid::new(20, 5);
        g.feed_bytes(b"hello world\r\x1b[6C!\x1b[2K\rOK");
        assert_eq!(g.screen_text(), "OK");
    }

    #[test]
    fn parses_sgr_colors_and_truecolor() {
        let mut g = TerminalGrid::new(20, 4);
        g.feed_bytes(b"\x1b[1;31mR\x1b[38;2;10;20;30mT\x1b[0mN");
        let row = g.visible_row(0);
        assert_eq!(row[0].ch, 'R');
        assert!(row[0].style.bold);
        assert_eq!(row[0].style.fg, Color::Ansi(1));
        assert_eq!(row[1].ch, 'T');
        assert_eq!(row[1].style.fg, Color::Rgb(10, 20, 30));
        assert_eq!(row[2].ch, 'N');
        assert!(!row[2].style.bold);
        assert_eq!(row[2].style.fg, Color::DefaultFg);
    }

    #[test]
    fn scrollback_and_alt_screen_work() {
        let mut g = TerminalGrid::new(10, 3);
        g.feed_bytes(b"1\r\n2\r\n3\r\n4\r\n5");
        assert_eq!(g.scrollback_len(), 2);
        g.scroll_by(2);
        assert_eq!(g.visible_row(0)[0].ch, '1');
        g.scroll_to_bottom();

        g.feed_bytes(b"\x1b[?1049hALT\x1b[?1049l");
        assert_eq!(g.visible_row(2)[0].ch, '5');
    }

    #[test]
    fn osc_updates_title() {
        let mut g = TerminalGrid::new(20, 4);
        g.feed_bytes(b"\x1b]0;build@finnos\x07hi");
        assert_eq!(g.title, "build@finnos");
        assert_eq!(g.screen_text(), "hi");
    }

    #[test]
    fn streams_utf8_across_chunks() {
        let mut g = TerminalGrid::new(10, 2);
        let bytes = "é".as_bytes();
        g.feed_bytes(&bytes[..1]);
        g.feed_bytes(&bytes[1..]);
        assert_eq!(g.visible_row(0)[0].ch, 'é');
    }
}
