//! Pure-Rust VT100/ANSI terminal state machine, scrollback buffer, and parser.
//!
//! Ported and extended from the FinnOS terminal model: complete CSI handling
//! (ED/ECH/ICH/DCH/IL/DL/DECSTBM/DECSC/DECRC), 16/256/24-bit colour,
//! deferred wrap, stateful UTF-8, alternate screen, bracketed paste,
//! scrollback limit, OSC 10/11 colour queries and OSC 52 clipboard writes.

use std::collections::VecDeque;

pub const DEFAULT_SCROLLBACK: usize = 5000;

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
    EscapeIntermediate,
    Csi,
    Osc,
    OscEsc,
    Apc,
    ApcEsc,
}

pub struct TerminalGrid {
    pub cols: usize,
    pub rows: usize,
    cells: Vec<Vec<Cell>>,
    alt_cells: Option<Vec<Vec<Cell>>>,
    scrollback: VecDeque<Vec<Cell>>,
    pub scrollback_limit: usize,
    pub scroll_offset: usize,
    pub cursor_x: usize,
    pub cursor_y: usize,
    saved_cursor: (usize, usize, Style),
    alt_saved_cursor: (usize, usize, Style),
    pub cursor_visible: bool,
    pub app_cursor_keys: bool,
    pub bracketed_paste: bool,
    pub autowrap: bool,
    scroll_top: usize,
    scroll_bottom: usize,
    cur_style: Style,
    state: ParserState,
    csi_buf: String,
    osc_buf: String,
    utf8_buf: Vec<u8>,
    wrap_pending: bool,
    pub title: String,
    pub dirty: bool,
    pub clear_count: u64,
    pending_color_query: Option<u8>,
    pending_clipboard: Option<String>,
}

fn resize_matrix(cells: &[Vec<Cell>], old_cols: usize, old_rows: usize, new_cols: usize, new_rows: usize) -> Vec<Vec<Cell>> {
    let mut next = vec![vec![Cell::default(); new_cols]; new_rows];
    let copy_rows = old_rows.min(cells.len()).min(new_rows);
    let row_offset = old_rows.saturating_sub(new_rows);
    for y in 0..copy_rows {
        let src_y = y + row_offset;
        let Some(src) = cells.get(src_y) else { continue };
        let copy_cols = old_cols.min(new_cols).min(src.len());
        if copy_cols > 0 {
            next[y][..copy_cols].copy_from_slice(&src[..copy_cols]);
        }
    }
    next
}

fn normalize_matrix(mut cells: Vec<Vec<Cell>>, cols: usize, rows: usize) -> Vec<Vec<Cell>> {
    cells.resize_with(rows, || vec![Cell::default(); cols]);
    for row in &mut cells {
        if row.len() < cols { row.resize(cols, Cell::default()); }
        else { row.truncate(cols); }
    }
    cells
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
            scrollback_limit: DEFAULT_SCROLLBACK,
            scroll_offset: 0,
            cursor_x: 0,
            cursor_y: 0,
            saved_cursor: (0, 0, Style::default()),
            alt_saved_cursor: (0, 0, Style::default()),
            cursor_visible: true,
            app_cursor_keys: false,
            bracketed_paste: false,
            autowrap: true,
            scroll_top: 0,
            scroll_bottom: r - 1,
            cur_style: Style::default(),
            state: ParserState::Ground,
            csi_buf: String::new(),
            osc_buf: String::new(),
            utf8_buf: Vec::new(),
            wrap_pending: false,
            title: "Terminal".into(),
            dirty: true,
            clear_count: 0,
            pending_color_query: None,
            pending_clipboard: None,
        }
    }

    pub fn set_scrollback_limit(&mut self, limit: usize) {
        self.scrollback_limit = limit.clamp(500, 50_000);
        while self.scrollback.len() > self.scrollback_limit {
            self.scrollback.pop_front();
            self.scroll_offset = self.scroll_offset.saturating_sub(1);
        }
        self.dirty = true;
    }

    pub fn resize(&mut self, new_cols: usize, new_rows: usize) {
        let c = new_cols.max(2);
        let r = new_rows.max(2);
        if c == self.cols && r == self.rows {
            return;
        }
        let old_cols = self.cols;
        let old_rows = self.rows;
        let next = resize_matrix(&self.cells, old_cols, old_rows, c, r);
        if let Some(alt) = self.alt_cells.as_mut() {
            *alt = resize_matrix(alt, old_cols, old_rows, c, r);
        }
        let row_offset = self.rows.saturating_sub(r);
        self.cells = next;
        self.cols = c;
        self.rows = r;
        self.cursor_x = self.cursor_x.min(c - 1);
        self.cursor_y = self.cursor_y.saturating_sub(row_offset).min(r - 1);
        self.scroll_top = 0;
        self.scroll_bottom = r - 1;
        self.wrap_pending = false;
        self.scroll_offset = self.scroll_offset.min(self.scrollback.len());
        self.dirty = true;
    }

    pub fn scrollback_len(&self) -> usize {
        self.scrollback.len()
    }

    pub fn alt_screen_active(&self) -> bool {
        self.alt_cells.is_some()
    }

    pub fn scrollback_line(&self, idx: usize) -> Option<&[Cell]> {
        self.scrollback.get(idx).map(Vec::as_slice)
    }

    pub fn row(&self, y: usize) -> &[Cell] {
        self.cells
            .get(y)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Total virtual lines: scrollback followed by the live screen.
    pub fn total_lines(&self) -> usize {
        self.scrollback.len() + self.rows
    }

    /// Absolute virtual row (ignores current scroll offset).
    pub fn virtual_row(&self, abs: usize) -> Option<&[Cell]> {
        let sb = self.scrollback.len();
        if abs < sb {
            self.scrollback.get(abs).map(Vec::as_slice)
        } else {
            self.cells.get(abs - sb).map(Vec::as_slice)
        }
    }

    /// Returns the row visible at viewport line `vy` (`0..self.rows`).
    pub fn visible_row(&self, vy: usize) -> &[Cell] {
        let sb_len = self.scrollback.len();
        let start = sb_len.saturating_sub(self.scroll_offset);
        self.virtual_row(start + vy).unwrap_or(&[])
    }

    pub fn line_text(&self, abs: usize) -> String {
        self.virtual_row(abs)
            .map(|row| row.iter().map(|c| if c.ch == '\0' { ' ' } else { c.ch }).collect())
            .unwrap_or_default()
    }

    /// Exports the current visible screen as trimmed plain text.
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

    /// Exports scrollback + screen as trimmed plain text.
    pub fn all_text(&self) -> String {
        let mut lines = Vec::with_capacity(self.total_lines());
        for abs in 0..self.total_lines() {
            let s = self.line_text(abs);
            lines.push(s.trim_end().to_owned());
        }
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }

    pub fn scroll_by(&mut self, delta_lines: isize) {
        let max = self.scrollback.len() as isize;
        let next = (self.scroll_offset as isize + delta_lines).clamp(0, max) as usize;
        if next != self.scroll_offset {
            self.scroll_offset = next;
            self.dirty = true;
        }
    }

    pub fn set_scroll_offset(&mut self, offset: usize) {
        let next = offset.min(self.scrollback.len());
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

    pub fn clear_screen(&mut self) {
        let blank = vec![vec![Cell::default(); self.cols]; self.rows];
        self.cells = blank;
        self.cursor_x = 0;
        self.cursor_y = 0;
        self.saved_cursor = (0, 0, Style::default());
        self.cur_style = Style::default();
        self.scroll_top = 0;
        self.scroll_bottom = self.rows - 1;
        self.wrap_pending = false;
        self.dirty = true;
    }

    pub fn clear_scrollback(&mut self) {
        self.scrollback.clear();
        self.scroll_offset = 0;
        self.dirty = true;
    }

    pub fn take_color_query(&mut self) -> Option<u8> {
        self.pending_color_query.take()
    }

    pub fn take_clipboard_write(&mut self) -> Option<String> {
        self.pending_clipboard.take()
    }

    pub fn take_title(&mut self) -> Option<String> {
        if self.dirty {
            Some(self.title.clone())
        } else {
            None
        }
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
                b'\r' => {
                    self.cursor_x = 0;
                    self.wrap_pending = false;
                }
                b'\n' | 0x0b | 0x0c => self.line_feed(),
                0x08 => {
                    self.wrap_pending = false;
                    if self.cursor_x > 0 {
                        self.cursor_x -= 1;
                    }
                }
                b'\t' => {
                    self.wrap_pending = false;
                    let next = ((self.cursor_x / 8) + 1) * 8;
                    self.cursor_x = next.min(self.cols - 1);
                }
                0x07 => {}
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
                b'P' | b'_' | b'^' => {
                    self.state = ParserState::Apc;
                }
                b'(' | b')' | b'*' | b'+' | b'#' | b'%' => {
                    self.state = ParserState::EscapeIntermediate;
                }
                b'7' => {
                    self.save_cursor();
                    self.state = ParserState::Ground;
                }
                b'8' => {
                    self.restore_cursor();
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
                    let limit = self.scrollback_limit;
                    *self = Self::new(c, r);
                    self.scrollback_limit = limit;
                }
                _ => self.state = ParserState::Ground,
            },
            ParserState::EscapeIntermediate => {
                self.state = ParserState::Ground;
            }
            ParserState::Csi => {
                if (0x40..=0x7e).contains(&b) {
                    let seq = std::mem::take(&mut self.csi_buf);
                    self.handle_csi(&seq, b as char);
                    self.state = ParserState::Ground;
                } else if self.csi_buf.len() < 256 {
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
                _ if self.osc_buf.len() < 8192 => self.osc_buf.push(b as char),
                _ => {}
            },
            ParserState::OscEsc => {
                if b == b'\\' {
                    let seq = std::mem::take(&mut self.osc_buf);
                    self.handle_osc(&seq);
                }
                self.state = ParserState::Ground;
            }
            ParserState::Apc => {
                if b == 0x1b {
                    self.state = ParserState::ApcEsc;
                }
            }
            ParserState::ApcEsc => {
                self.state = if b == b'\\' {
                    ParserState::Ground
                } else {
                    ParserState::Apc
                };
            }
        }
    }

    fn save_cursor(&mut self) {
        self.saved_cursor = (self.cursor_x, self.cursor_y, self.cur_style);
    }

    fn restore_cursor(&mut self) {
        let (x, y, st) = self.saved_cursor;
        self.cursor_x = x.min(self.cols - 1);
        self.cursor_y = y.min(self.rows - 1);
        self.cur_style = st;
        self.wrap_pending = false;
    }

    fn put_char(&mut self, ch: char) {
        if self.wrap_pending {
            self.cursor_x = 0;
            self.line_feed();
            self.wrap_pending = false;
        }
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
        if self.cursor_x + 1 >= self.cols {
            if self.autowrap {
                self.wrap_pending = true;
            }
            self.cursor_x = self.cols - 1;
        } else {
            self.cursor_x += 1;
        }
    }

    fn line_feed(&mut self) {
        self.wrap_pending = false;
        if self.cursor_y == self.scroll_bottom {
            self.scroll_up(1);
        } else if self.cursor_y + 1 < self.rows {
            self.cursor_y += 1;
        }
    }

    fn reverse_index(&mut self) {
        self.wrap_pending = false;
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
                while self.scrollback.len() >= self.scrollback_limit {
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
        let (code, val) = seq.split_once(';').unwrap_or((seq, ""));
        match code {
            "0" | "2" if !val.trim().is_empty() => {
                self.title = val.trim().to_owned();
            }
            "10" | "11" if val.trim() == "?" => {
                self.pending_color_query = Some(code.parse().unwrap_or(11));
            }
            "52" => {
                // OSC 52;c;<base64> — write clipboard (ignore read queries "?").
                let payload = val.split_once(';').map(|(_, p)| p).unwrap_or(val);
                if payload != "?" {
                    if let Some(decoded) = decode_base64(payload.trim()) {
                        if let Ok(text) = String::from_utf8(decoded) {
                            if !text.is_empty() {
                                self.pending_clipboard = Some(text);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn parse_params(raw: &str) -> Vec<usize> {
        if raw.is_empty() {
            return Vec::new();
        }
        raw.split(';')
            .map(|p| p.trim_matches(|c: char| !c.is_ascii_digit()).parse::<usize>().unwrap_or(0))
            .collect()
    }

    fn handle_csi(&mut self, raw: &str, final_ch: char) {
        if let Some(priv_seq) = raw.strip_prefix('?') {
            let params = Self::parse_params(priv_seq);
            let enable = final_ch == 'h';
            for p in params {
                match p {
                    1 => self.app_cursor_keys = enable,
                    7 => self.autowrap = enable,
                    25 => self.cursor_visible = enable,
                    47 | 1047 | 1049 => self.set_alt_screen(enable),
                    2004 => self.bracketed_paste = enable,
                    _ => {}
                }
            }
            return;
        }

        let params = Self::parse_params(raw);
        let p0 = params.first().copied().unwrap_or(0);
        let n1 = if p0 == 0 { 1 } else { p0 };
        self.wrap_pending = false;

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
                    self.clear_count = self.clear_count.wrapping_add(1);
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
            's' => self.save_cursor(),
            'u' => self.restore_cursor(),
            'm' => self.apply_sgr(&params),
            _ => {}
        }
    }

    fn set_alt_screen(&mut self, enable: bool) {
        if enable && self.alt_cells.is_none() {
            self.alt_saved_cursor = (self.cursor_x, self.cursor_y, self.cur_style);
            let blank = vec![vec![Cell::default(); self.cols]; self.rows];
            let prev = std::mem::replace(&mut self.cells, blank);
            self.alt_cells = Some(prev);
            self.cursor_x = 0;
            self.cursor_y = 0;
            self.scroll_offset = 0;
            self.wrap_pending = false;
        } else if !enable {
            if let Some(main) = self.alt_cells.take() {
                self.cells = normalize_matrix(main, self.cols, self.rows);
                let (x, y, st) = self.alt_saved_cursor;
                self.cursor_x = x.min(self.cols - 1);
                self.cursor_y = y.min(self.rows - 1);
                self.cur_style = st;
                self.wrap_pending = false;
            }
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

fn b64_val(c: u8) -> Option<u8> {
    match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

pub fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    for &b in input.as_bytes() {
        if b == b'=' { break; }
        if b.is_ascii_whitespace() { continue; }
        let v = b64_val(b)?;
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    Some(out)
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

    #[test]
    fn deferred_wrap_keeps_last_column() {
        let mut g = TerminalGrid::new(5, 3);
        g.feed_bytes(b"abcdef");
        assert_eq!(g.line_text(0), "abcde");
        assert_eq!(g.line_text(1).trim_end(), "f");
        assert_eq!(g.cursor_y, 1);
        assert_eq!(g.cursor_x, 1);
    }

    #[test]
    fn bracketed_paste_and_color_queries() {
        let mut g = TerminalGrid::new(20, 4);
        g.feed_bytes(b"\x1b[?2004h\x1b]11;?\x07");
        assert!(g.bracketed_paste);
        assert_eq!(g.take_color_query(), Some(11));
        g.feed_bytes(b"\x1b]52;c;aGVsbG8=\x07");
        assert_eq!(g.take_clipboard_write().as_deref(), Some("hello"));
    }

    #[test]
    fn scrollback_limit_is_respected() {
        let mut g = TerminalGrid::new(10, 2);
        g.set_scrollback_limit(500);
        for i in 0..510 {
            g.feed_bytes(format!("{i}\r\n").as_bytes());
        }
        assert_eq!(g.scrollback_len(), 500);
        assert_eq!(g.line_text(0).trim_end(), "9");
    }

    #[test]
    fn clear_screen_and_scrollback() {
        let mut g = TerminalGrid::new(10, 2);
        g.feed_bytes(b"one\r\ntwo\r\nthree");
        g.clear_screen();
        assert_eq!(g.screen_text(), "");
        g.clear_scrollback();
        assert_eq!(g.scrollback_len(), 0);
    }

    #[test]
    fn virtual_rows_span_scrollback_and_screen() {
        let mut g = TerminalGrid::new(10, 2);
        g.feed_bytes(b"a\r\nb\r\nc\r\nd");
        assert_eq!(g.scrollback_len(), 2);
        assert_eq!(g.line_text(0).trim_end(), "a");
        assert_eq!(g.line_text(2).trim_end(), "c");
    }

    #[test]
    fn resize_keeps_alt_screen_consistent() {
        let mut g = TerminalGrid::new(10, 5);
        g.feed_bytes(b"main");
        g.feed_bytes(b"\x1b[?1049h");
        g.feed_bytes(b"alt");
        g.resize(20, 10);
        g.feed_bytes(b"\x1b[?1049l");
        assert_eq!(g.cols, 20);
        assert_eq!(g.rows, 10);
        assert_eq!(g.cells.len(), 10);
        assert!(g.cells.iter().all(|row| row.len() == 20));
        g.feed_bytes(b"\x1b[?1049h");
        g.resize(8, 4);
        g.feed_bytes(b"\x1b[?1049l");
        assert_eq!(g.cells.len(), 4);
        assert!(g.cells.iter().all(|row| row.len() == 8));
    }
}
