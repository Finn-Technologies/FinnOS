//! Terminal core boundary.
//!
//! All terminal emulation (VT parsing, scrollback, reflow, selection, search,
//! modes, unicode width and inline-image state) is provided by
//! `libghostty-vt` through the `ghostty-vt` Rust bindings. Nothing outside this
//! module depends on the bindings crate directly; the rest of Finn Terminal
//! talks to [`TerminalGrid`] and the small plain-data types below.

use std::{cell::Cell as StdCell, rc::Rc};

use ghostty_vt::kitty::graphics::{set_png_decoder, RustPngDecoder};
use ghostty_vt::render::{CellIteration, CellIterator, RenderState, RowIterator};
use ghostty_vt::screen::{CellContentTag, CellWide, Screen};
use ghostty_vt::selection::{FormatOptions, SelectWordOptions, Selection as GSelection};
use ghostty_vt::style::{Palette, PaletteIndex, RgbColor, StyleColor, Underline};
use ghostty_vt::terminal::{
    ClipboardLocation, Event, Mode, Point, PointCoordinate, PointSpace, ProgressState as GProgressState,
    ScrollViewport,
};
use ghostty_vt::{Terminal, TerminalOptions};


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

#[derive(Clone, Debug)]
pub struct Cell {
    pub ch: char,
    pub text: String,
    pub style: Style,
    pub wide: bool,
    pub hyperlink: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            text: " ".into(),
            style: Style::default(),
            wide: false,
            hyperlink: false,
        }
    }
}

impl Cell {
    fn from_ghostty(iter: &CellIteration<'_>) -> Cell {
        let gstyle = iter.style().unwrap_or_default();
        let style = Style {
            fg: color_from_style(gstyle.fg_color, true),
            bg: color_from_style(gstyle.bg_color, false),
            bold: gstyle.bold,
            dim: gstyle.faint,
            italic: gstyle.italic,
            underline: gstyle.underline != Underline::None,
            inverse: gstyle.inverse,
            strike: gstyle.strikethrough,
        };
        let mut text = String::new();
        iter.graphemes_utf8(&mut text).ok();
        let raw = iter.raw_cell().ok();
        let wide_tag = raw.and_then(|c| c.wide().ok());
        let spacer = matches!(wide_tag, Some(CellWide::SpacerTail) | Some(CellWide::SpacerHead));
        let hyperlink = raw.and_then(|c| c.has_hyperlink().ok()).unwrap_or(false);
        if text.is_empty() && raw.and_then(|c| c.content_tag().ok()) != Some(CellContentTag::Codepoint) {
            text.push(' ');
        }
        if text.is_empty() {
            text.push(' ');
        }
        let ch = text.chars().next().unwrap_or(' ');
        Cell {
            ch,
            text: if spacer { String::new() } else { text },
            style,
            wide: spacer,
            hyperlink,
        }
    }
}

fn color_from_style(c: StyleColor, is_fg: bool) -> Color {
    match c {
        StyleColor::None => {
            if is_fg { Color::DefaultFg } else { Color::DefaultBg }
        }
        StyleColor::Palette(p) => Color::Ansi(p.0),
        StyleColor::Rgb(rgb) => Color::Rgb(rgb.r, rgb.g, rgb.b),
    }
}

fn color_from_rgb(c: RgbColor) -> (u8, u8, u8) {
    (c.r, c.g, c.b)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressState {
    Remove,
    Set,
    Error,
    Indeterminate,
    Pause,
}

impl From<GProgressState> for ProgressState {
    fn from(value: GProgressState) -> Self {
        match value {
            GProgressState::Remove => ProgressState::Remove,
            GProgressState::Set => ProgressState::Set,
            GProgressState::Error => ProgressState::Error,
            GProgressState::Indeterminate => ProgressState::Indeterminate,
            GProgressState::Pause => ProgressState::Pause,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub vrow: usize,
    pub col: usize,
    pub len: usize,
}

pub struct MouseModes {
    pub x10: bool,
    pub normal: bool,
    pub button: bool,
    pub any: bool,
    pub sgr: bool,
    pub focus: bool,
}

struct Snapshot {
    rows: Vec<Vec<Cell>>,
    cursor_x: usize,
    cursor_y: usize,
    cursor_visible: bool,
    alt_screen: bool,
    app_cursor_keys: bool,
    bracketed_paste: bool,
}

fn map_style_from_cell() -> Style {
    Style::default()
}

/// The terminal emulator core. All VT parsing and state lives in libghostty-vt.
pub struct TerminalGrid {
    term: Terminal,
    pub cols: usize,
    pub rows: usize,
    pub scrollback_limit: usize,
    pub scroll_offset: usize,
    pub cursor_x: usize,
    pub cursor_y: usize,
    pub cursor_visible: bool,
    pub app_cursor_keys: bool,
    pub bracketed_paste: bool,
    pub title: String,
    pub pwd: String,
    pub dirty: bool,
    pub clear_count: u64,
    pub bell_count: u64,
    pub progress: Option<(ProgressState, Option<u8>)>,
    pub prompt_active: bool,
    view_rows: Vec<Vec<Cell>>,
    alt_active: bool,
    pending_pty: Vec<Vec<u8>>,
    pending_clipboard: Option<String>,
    notifications: Vec<Notification>,
    render_hold: Rc<StdCell<bool>>,
    hold_changed: bool,
    last_hold: bool,
    palette_scheme: String,
}

impl TerminalGrid {
    pub fn new(cols: usize, rows: usize) -> Self {
        let _ = set_png_decoder(Some(Box::new(RustPngDecoder::new())));
        let c = cols.max(2) as u16;
        let r = rows.max(2) as u16;
        let term = Terminal::new(TerminalOptions {
            cols: c,
            rows: r,
            max_scrollback: 10_000_000,
        })
        .expect("libghostty terminal instance");
        let hold = Rc::new(StdCell::new(false));
        let hold_cb = hold.clone();
        let mut term = term;
        term.set_render_hold(Some(Box::new(move |_terminal, held| {
            hold_cb.set(held);
        })));
        let mut grid = Self {
            term,
            cols: cols.max(2),
            rows: rows.max(2),
            scrollback_limit: DEFAULT_SCROLLBACK,
            scroll_offset: 0,
            cursor_x: 0,
            cursor_y: 0,
            cursor_visible: true,
            app_cursor_keys: false,
            bracketed_paste: false,
            title: "Terminal".into(),
            pwd: String::new(),
            dirty: true,
            clear_count: 0,
            bell_count: 0,
            progress: None,
            prompt_active: false,
            view_rows: vec![vec![Cell::default(); cols.max(2)]; rows.max(2)],
            alt_active: false,
            pending_pty: Vec::new(),
            pending_clipboard: None,
            notifications: Vec::new(),
            render_hold: hold,
            hold_changed: false,
            last_hold: false,
            palette_scheme: String::new(),
        };
        let _ = grid.term.set_scrollback_max_lines(Some(DEFAULT_SCROLLBACK));
        grid.sync_modes();
        grid.refresh_view();
        grid
    }

    pub fn set_scrollback_limit(&mut self, limit: usize) {
        self.scrollback_limit = limit.clamp(500, 50_000);
        let _ = self.term.set_scrollback_max_lines(Some(self.scrollback_limit));
        self.refresh_view();
        self.dirty = true;
    }

    pub fn set_scheme_colors(&mut self, scheme_name: &str, fg: (u8, u8, u8), bg: (u8, u8, u8), ansi: [((u8, u8, u8)); 16]) {
        if self.palette_scheme == scheme_name {
            return;
        }
        self.palette_scheme = scheme_name.to_owned();
        let _ = self.term.set_default_fg_color(Some(RgbColor { r: fg.0, g: fg.1, b: fg.2 }));
        let _ = self.term.set_default_bg_color(Some(RgbColor { r: bg.0, g: bg.1, b: bg.2 }));
        let mut palette = Palette::default();
        for (i, &(r, g, b)) in ansi.iter().enumerate() {
            palette.set(PaletteIndex(i as u8), RgbColor { r, g, b });
        }
        let _ = self.term.set_default_color_palette(Some(palette));
        self.refresh_view();
    }

    pub fn resize(&mut self, new_cols: usize, new_rows: usize) {
        let c = new_cols.max(2);
        let r = new_rows.max(2);
        if c == self.cols && r == self.rows {
            return;
        }
        let _ = self.term.resize(c as u16, r as u16, 0, 0);
        self.cols = c;
        self.rows = r;
        self.scroll_offset = 0;
        self.refresh_view();
        self.dirty = true;
    }

    pub fn scrollback_len(&self) -> usize {
        self.term.scrollback_rows().unwrap_or(0)
    }

    pub fn alt_screen_active(&self) -> bool {
        self.alt_active
    }

    pub fn total_lines(&self) -> usize {
        self.scrollback_len() + self.rows
    }

    pub fn visible_row(&self, vy: usize) -> &[Cell] {
        self.view_rows.get(vy).map(Vec::as_slice).unwrap_or(&[])
    }

    pub fn row(&self, y: usize) -> &[Cell] {
        self.visible_row(y)
    }

    /// Materializes one absolute row (scrollback + live screen) from libghostty.
    pub fn virtual_row(&self, abs: usize) -> Option<Vec<Cell>> {
        let total = self.total_lines();
        if abs >= total {
            return None;
        }
        let sb = self.scrollback_len();
        if abs >= sb && abs < sb + self.rows {
            return Some(self.view_rows.get(abs - sb).cloned().unwrap_or_else(|| vec![Cell::default(); self.cols]));
        }
        let mut row = Vec::with_capacity(self.cols);
        for x in 0..self.cols {
            let point = Point::Screen(PointCoordinate { x: x as u16, y: abs as u32 });
            let cell = self
                .term
                .grid_ref(point)
                .ok()
                .map(|gr| self.grid_ref_cell(&gr))
                .unwrap_or_default();
            row.push(cell);
        }
        Some(row)
    }

    fn grid_ref_cell(&self, gr: &ghostty_vt::screen::GridRef<'_>) -> Cell {
        let gstyle = gr.style().unwrap_or_default();
        let style = Style {
            fg: color_from_style(gstyle.fg_color, true),
            bg: color_from_style(gstyle.bg_color, false),
            bold: gstyle.bold,
            dim: gstyle.faint,
            italic: gstyle.italic,
            underline: gstyle.underline != Underline::None,
            inverse: gstyle.inverse,
            strike: gstyle.strikethrough,
        };
        let mut buf = [char::default(); 8];
        let n = gr.graphemes(&mut buf).unwrap_or(0);
        let mut text: String = buf[..n.min(buf.len())].iter().collect();
        if text.is_empty() {
            text.push(' ');
        }
        let ch = text.chars().next().unwrap_or(' ');
        let raw_cell = gr.cell().ok();
        let wide = raw_cell
            .and_then(|c| c.wide().ok())
            .map(|w| matches!(w, CellWide::SpacerTail | CellWide::SpacerHead))
            .unwrap_or(false);
        let hyperlink = raw_cell.and_then(|c| c.has_hyperlink().ok()).unwrap_or(false);
        Cell {
            ch,
            text: if wide { String::new() } else { text },
            style,
            wide,
            hyperlink,
        }
    }

    pub fn line_text(&self, abs: usize) -> String {
        self.virtual_row(abs)
            .map(|row| row.iter().map(|c| if c.ch == '\0' { ' ' } else { c.ch }).collect())
            .unwrap_or_default()
    }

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

    pub fn all_text(&self) -> String {
        let total = self.total_lines();
        let mut lines = Vec::with_capacity(total);
        for abs in 0..total {
            let s = self.line_text(abs);
            lines.push(s.trim_end().to_owned());
        }
        while lines.last().is_some_and(|l| l.is_empty()) {
            lines.pop();
        }
        lines.join("\n")
    }

    pub fn scroll_by(&mut self, delta_lines: isize) {
        let max = self.scrollback_len() as isize;
        let next = (self.scroll_offset as isize + delta_lines).clamp(0, max) as usize;
        if next != self.scroll_offset {
            self.scroll_offset = next;
            self.refresh_view();
            self.dirty = true;
        }
    }

    pub fn set_scroll_offset(&mut self, offset: usize) {
        let next = offset.min(self.scrollback_len());
        if next != self.scroll_offset {
            self.scroll_offset = next;
            self.refresh_view();
            self.dirty = true;
        }
    }

    pub fn scroll_to_bottom(&mut self) {
        if self.scroll_offset != 0 {
            self.scroll_offset = 0;
            self.refresh_view();
            self.dirty = true;
        } else {
            self.term.scroll_viewport(ScrollViewport::Bottom);
        }
    }

    pub fn clear_screen(&mut self) {
        self.term.vt_write(b"\x1b[2J\x1b[3J\x1b[H");
        self.scroll_offset = 0;
        self.clear_count = self.clear_count.wrapping_add(1);
        self.drain_events();
        self.refresh_view();
        self.dirty = true;
    }

    pub fn clear_scrollback(&mut self) {
        self.term.vt_write(b"\x1b[3J");
        self.scroll_offset = 0;
        self.drain_events();
        self.refresh_view();
        self.dirty = true;
    }

    pub fn feed_bytes(&mut self, bytes: &[u8]) {
        // Track explicit clear-screen requests for the fetch banner lifetime.
        if contains_clear_sequence(bytes) {
            self.clear_count = self.clear_count.wrapping_add(1);
        }
        self.term.vt_write(bytes);
        self.drain_events();
        self.refresh_view();
        self.dirty = true;
    }

    fn drain_events(&mut self) {
        let events: Vec<Event> = self.term.events().collect();
        for event in events {
            match event {
                Event::PtyWrite(bytes) => self.pending_pty.push(bytes),
                Event::Bell => self.bell_count = self.bell_count.wrapping_add(1),
                Event::TitleChanged(title) => {
                    self.title = title;
                }
                Event::PwdChanged(pwd) => {
                    self.pwd = pwd;
                }
                Event::ClipboardWrite(write) => {
                    if let Some(content) = write.contents.first() {
                        if write.location != ClipboardLocation::Primary {
                            if let Ok(text) = String::from_utf8(content.data.clone()) {
                                self.pending_clipboard = Some(text);
                            }
                        }
                    }
                }
                Event::DesktopNotification { title, body } => {
                    self.notifications.push(Notification { title, body });
                }
                Event::ProgressReport { state, progress } => {
                    let state = state.into();
                    if state == ProgressState::Remove {
                        self.progress = None;
                    } else {
                        self.progress = Some((state, progress));
                    }
                }
                Event::RenderHold(held) => {
                    self.render_hold.set(held);
                }
                _ => {}
            }
        }
    }

    pub fn take_color_query(&mut self) -> Option<u8> {
        None
    }

    pub fn take_clipboard_write(&mut self) -> Option<String> {
        self.pending_clipboard.take()
    }

    pub fn take_title(&mut self) -> Option<String> {
        if self.dirty { Some(self.title.clone()) } else { None }
    }

    pub fn take_pty_writes(&mut self) -> Vec<Vec<u8>> {
        std::mem::take(&mut self.pending_pty)
    }

    pub fn take_notifications(&mut self) -> Vec<Notification> {
        std::mem::take(&mut self.notifications)
    }

    pub fn render_held(&mut self) -> bool {
        let held = self.render_hold.get();
        if held != self.last_hold {
            self.last_hold = held;
            self.hold_changed = true;
        }
        held
    }

    pub fn take_hold_change(&mut self) -> bool {
        let changed = self.hold_changed;
        self.hold_changed = false;
        changed
    }

    pub fn cursor_at_prompt(&self) -> bool {
        self.term.is_cursor_at_prompt().unwrap_or(false)
    }

    pub fn pwd(&self) -> &str {
        &self.pwd
    }

    pub fn mouse_modes(&self) -> MouseModes {
        MouseModes {
            x10: self.mode(Mode::X10_MOUSE),
            normal: self.mode(Mode::NORMAL_MOUSE),
            button: self.mode(Mode::BUTTON_MOUSE),
            any: self.mode(Mode::ANY_MOUSE),
            sgr: self.mode(Mode::SGR_MOUSE),
            focus: self.mode(Mode::FOCUS_EVENT),
        }
    }

    fn mode(&self, mode: Mode) -> bool {
        self.term.mode(mode).unwrap_or(false)
    }

    pub fn selection_text(&self, r0: usize, c0: usize, r1: usize, c1: usize) -> String {
        let total = self.total_lines();
        if total == 0 {
            return String::new();
        }
        let (r0, r1) = (r0.min(total - 1), r1.min(total - 1));
        let a = self.term.grid_ref(Point::Screen(PointCoordinate { x: c0 as u16, y: r0 as u32 }));
        let b = self.term.grid_ref(Point::Screen(PointCoordinate { x: c1 as u16, y: r1 as u32 }));
        if let (Ok(a), Ok(b)) = (a, b) {
            let sel = GSelection::new(a, b, false);
            if let Ok(Some(bytes)) = self.term.format_selection_alloc(
                FormatOptions::new().with_selection(&sel).with_trim(true),
            ) {
                return String::from_utf8_lossy(&bytes).to_string();
            }
        }
        // Fallback only if ghostty rejects the coordinates.
        let mut out = Vec::new();
        for (idx, r) in (r0..=r1).enumerate() {
            let Some(row) = self.virtual_row(r) else { continue };
            let width = row.len();
            if width == 0 { continue; }
            let sc0 = if idx == 0 { c0.min(width - 1) } else { 0 };
            let sc1 = if r == r1 { c1.min(width - 1) } else { width - 1 };
            let mut line = String::new();
            for c in sc0..=sc1 {
                line.push(row.get(c).map(|x| x.ch).unwrap_or(' '));
            }
            out.push(line.trim_end().to_owned());
        }
        out.join("\n")
    }

    pub fn select_word(&self, vrow: usize, col: usize) -> Option<(usize, usize, usize, usize)> {
        let point = Point::Screen(PointCoordinate { x: col as u16, y: vrow as u32 });
        let gr = self.term.grid_ref(point).ok()?;
        let word = self.term.select_word(SelectWordOptions::new(gr)).ok()??;
        let start = self.term.point_from_grid_ref(&word.start(), PointSpace::Screen).ok()??;
        let end = self.term.point_from_grid_ref(&word.end(), PointSpace::Screen).ok()??;
        let (mut r0, mut c0, mut r1, mut c1) = (start.y as usize, start.x as usize, end.y as usize, end.x as usize);
        if (r0, c0) > (r1, c1) {
            std::mem::swap(&mut r0, &mut r1);
            std::mem::swap(&mut c0, &mut c1);
        }
        Some((r0, c0, r1, c1))
    }

    pub fn search(&self, needle: &str, _case_sensitive: bool) -> Vec<SearchHit> {
        if needle.is_empty() {
            return Vec::new();
        }
        let mut hits = Vec::new();
        let Ok(mut search) = ghostty_vt::search::Search::new(&self.term) else { return hits };
        if search.set_needle(&self.term, Some(needle)).is_err() {
            return hits;
        }
        if search.run(&self.term).is_err() {
            return hits;
        }
        if let Ok(matches) = search.matches(&self.term) {
            for m in matches {
                let (Ok(Some(start)), Ok(Some(end))) = (
                    self.term.point_from_grid_ref(&m.start(), PointSpace::Screen),
                    self.term.point_from_grid_ref(&m.end(), PointSpace::Screen),
                ) else {
                    continue;
                };
                let len = (end.x as usize).saturating_sub(start.x as usize) + 1;
                hits.push(SearchHit { vrow: start.y as usize, col: start.x as usize, len });
            }
        }
        hits
    }

    pub fn hyperlink_at(&self, vrow: usize, col: usize) -> Option<String> {
        let gr = self
            .term
            .grid_ref(Point::Screen(PointCoordinate { x: col as u16, y: vrow as u32 }))
            .ok()?;
        let has = gr.cell().ok().and_then(|c| c.has_hyperlink().ok()).unwrap_or(false);
        if !has {
            return None;
        }
        let mut buf = vec![0u8; 2048];
        let n = gr.hyperlink_uri(&mut buf).ok()?;
        if n == 0 {
            return None;
        }
        String::from_utf8(buf[..n].to_vec()).ok()
    }

    pub fn encode_key(
        &self,
        keyval: u32,
        text: Option<&str>,
        shift: bool,
        alt: bool,
        ctrl: bool,
        super_key: bool,
    ) -> Option<Vec<u8>> {
        use ghostty_vt::key::{Action, Encoder, Event as KeyEvent, Mods};
        let key = gdk_keyval_to_key(keyval)?;
        let mut encoder = Encoder::new().ok()?;
        encoder.set_options_from_terminal(&self.term);
        let mut ev = KeyEvent::new().ok()?;
        ev.set_action(Action::Press);
        ev.set_key(key);
        let mut mods = Mods::empty();
        if shift { mods |= Mods::SHIFT; }
        if alt { mods |= Mods::ALT; }
        if ctrl { mods |= Mods::CTRL; }
        if super_key { mods |= Mods::SUPER; }
        ev.set_mods(mods);
        if let Some(t) = text {
            ev.set_utf8(Some(t));
        }
        let mut out = Vec::new();
        encoder.encode_to_vec(&ev, &mut out).ok()?;
        if out.is_empty() { None } else { Some(out) }
    }

    fn sync_modes(&mut self) {
        self.cursor_x = self.term.cursor_x().unwrap_or(0) as usize;
        self.cursor_y = self.term.cursor_y().unwrap_or(0) as usize;
        self.cursor_visible = self.term.is_cursor_visible().unwrap_or(true);
        self.alt_active = matches!(self.term.active_screen().ok(), Some(Screen::Alternate));
        self.app_cursor_keys = self.mode(Mode::DECCKM);
        self.bracketed_paste = self.mode(Mode::BRACKETED_PASTE);
        self.prompt_active = self.term.is_cursor_at_prompt().unwrap_or(false);
    }

    fn refresh_view(&mut self) {
        let sb = self.scrollback_len();
        if self.scroll_offset > sb {
            self.scroll_offset = sb;
        }
        if self.scroll_offset == 0 {
            self.term.scroll_viewport(ScrollViewport::Bottom);
        } else {
            self.term.scroll_viewport(ScrollViewport::Row(sb - self.scroll_offset));
        }
        if let Ok(rs) = RenderState::new() {
            if let Some(rows) = snapshot_rows(&self.term, &rs, self.cols, self.rows) {
                self.view_rows = rows;
            }
        }
        self.sync_modes();
    }
}

fn snapshot_rows(term: &Terminal, _rs: &RenderState, cols: usize, rows: usize) -> Option<Vec<Vec<Cell>>> {
    let mut rs = RenderState::new().ok()?;
    let mut out = vec![vec![Cell::default(); cols]; rows];
    let snap = rs.update(term).ok()?;
    let mut ri = RowIterator::new().ok()?;
    let mut row_iter = ri.update(&snap).ok()?;
    while let Some(row) = row_iter.next() {
        let vy = row.viewport_y().ok()?;
        if vy < 0 || vy as usize >= rows {
            continue;
        }
        let mut ci = CellIterator::new().ok()?;
        let mut cells = ci.update(row).ok()?;
        let mut x = 0usize;
        while let Some(cell) = cells.next() {
            if x >= cols { break; }
            out[vy as usize][x] = Cell::from_ghostty(cell);
            x += 1;
        }
    }
    Some(out)
}

fn contains_clear_sequence(bytes: &[u8]) -> bool {
    bytes.windows(4).any(|w| w == b"\x1b[2J" || w == b"\x1b[3J")
}

/// Check that the linked libghostty-vt exposes kitty graphics and image placements.
pub fn supports_kitty_graphics() -> bool {
    ghostty_vt::build_info::supports_kitty_graphics().unwrap_or(false)
}

pub fn pinned_ghostty_version() -> &'static str {
    ghostty_vt::build_info::pinned_version()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_text_and_cursor_movement() {
        let mut g = TerminalGrid::new(20, 5);
        g.feed_bytes(b"hello world\r\x1b[6C!\x1b[2K\rOK");
        assert!(g.screen_text().starts_with("OK"));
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
    fn osc_updates_title_and_clipboard() {
        let mut g = TerminalGrid::new(20, 4);
        g.feed_bytes(b"\x1b]0;build@finnos\x07\x1b]52;c;aGVsbG8=\x07hi");
        assert_eq!(g.title, "build@finnos");
        assert_eq!(g.take_clipboard_write().as_deref(), Some("hello"));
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
        assert_eq!(g.line_text(0).trim_end(), "abcde");
        assert_eq!(g.line_text(1).trim_end(), "f");
        assert_eq!(g.cursor_y, 1);
        assert_eq!(g.cursor_x, 1);
    }

    #[test]
    fn bracketed_paste_is_tracked() {
        let mut g = TerminalGrid::new(20, 4);
        g.feed_bytes(b"\x1b[?2004h");
        assert!(g.bracketed_paste);
        g.feed_bytes(b"\x1b[?2004l");
        assert!(!g.bracketed_paste);
    }

    #[test]
    fn scrollback_limit_is_respected() {
        let mut g = TerminalGrid::new(10, 2);
        g.set_scrollback_limit(500);
        let mut payload = Vec::new();
        for i in 0..6000 {
            payload.extend_from_slice(format!("{i}\r\n").as_bytes());
        }
        g.feed_bytes(&payload);
        assert!(g.scrollback_len() < 6000, "scrollback {} was not pruned", g.scrollback_len());
    }

    #[test]
    fn resize_reflows_wrapped_lines() {
        let mut g = TerminalGrid::new(10, 4);
        g.feed_bytes(b"abcdefghij");
        assert_eq!(g.line_text(0).trim_end(), "abcdefghij");
        g.resize(5, 4);
        assert_eq!(g.line_text(0).trim_end(), "abcde");
        assert!(g.line_text(1).trim_end().starts_with("fghi"));
        g.resize(20, 4);
        assert_eq!(g.line_text(0).trim_end(), "abcdefghij");
    }

    #[test]
    fn search_finds_matches_in_scrollback() {
        let mut g = TerminalGrid::new(20, 3);
        g.feed_bytes(b"one two\r\nthree two\r\nfour two");
        let hits = g.search("two", false);
        assert_eq!(hits.len(), 3);
    }

    #[test]
    fn selection_text_uses_ghostty_formatter() {
        let mut g = TerminalGrid::new(20, 3);
        g.feed_bytes(b"hello world");
        let text = g.selection_text(0, 0, 0, 4);
        assert_eq!(text, "hello");
    }

    #[test]
    fn notifications_and_progress_are_reported() {
        let mut g = TerminalGrid::new(20, 3);
        g.feed_bytes(b"\x1b]9;hello body\x07\x1b]9;4;1;42\x07");
        let notes = g.take_notifications();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].body, "hello body");
        assert_eq!(g.progress, Some((ProgressState::Set, Some(42))));
    }

    #[test]
    fn synchronized_output_sets_render_hold() {
        let mut g = TerminalGrid::new(20, 3);
        g.feed_bytes(b"\x1b[?2026hhello");
        assert!(g.render_held());
        g.feed_bytes(b"\x1b[?2026l");
        assert!(!g.render_held());
    }

    #[test]
    fn osc8_hyperlink_is_detected() {
        let mut g = TerminalGrid::new(30, 3);
        g.feed_bytes(b"\x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\");
        assert_eq!(g.hyperlink_at(0, 0).as_deref(), Some("https://example.com"));
    }

    #[test]
    fn kitty_keyboard_flag_is_tracked() {
        let mut g = TerminalGrid::new(20, 3);
        g.feed_bytes(b"\x1b[>1u");
        assert_ne!(g.term.kitty_keyboard_flags().unwrap(), ghostty_vt::key::KittyKeyFlags::empty());
    }
}

fn gdk_keyval_to_key(keyval: u32) -> Option<ghostty_vt::key::Key> {
    use ghostty_vt::key::Key::*;
    Some(match keyval {
        0xff08 => Backspace,
        0xff09 => Tab,
        0xff0d | 0xff8d => Enter,
        0xff1b => Escape,
        0xff51 => ArrowLeft,
        0xff52 => ArrowUp,
        0xff53 => ArrowRight,
        0xff54 => ArrowDown,
        0xff55 => PageUp,
        0xff56 => PageDown,
        0xff50 => Home,
        0xff57 => End,
        0xffff => Delete,
        0xff63 => Insert,
        0xffbe => F1, 0xffbf => F2, 0xffc0 => F3, 0xffc1 => F4,
        0xffc2 => F5, 0xffc3 => F6, 0xffc4 => F7, 0xffc5 => F8,
        0xffc6 => F9, 0xffc7 => F10, 0xffc8 => F11, 0xffc9 => F12,
        0x20 => Space,
        0x30..=0x39 => [Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9][(keyval - 0x30) as usize],
        0x61..=0x7a => {
            const LETTERS: [ghostty_vt::key::Key; 26] = [
                A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
            ];
            LETTERS[(keyval - 0x61) as usize]
        }
        0x41..=0x5a => {
            const LETTERS: [ghostty_vt::key::Key; 26] = [
                A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
            ];
            LETTERS[(keyval - 0x41) as usize]
        }
        0x2d => Minus,
        0x3d => Equal,
        0x5b => BracketLeft,
        0x5d => BracketRight,
        0x5c => Backslash,
        0x3b => Semicolon,
        0x27 => Quote,
        0x60 => Backquote,
        0x2c => Comma,
        0x2e => Period,
        0x2f => Slash,
        _ => return None,
    })
}
