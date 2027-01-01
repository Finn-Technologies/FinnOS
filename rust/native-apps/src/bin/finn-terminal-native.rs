use finn_native_apps::*;
#[allow(dead_code)]
#[path = "../../../apps/terminal/src/pty.rs"]
mod pty;

struct Terminal {
    session: pty::PtySession,
    vt: vt100::Parser,
    exit: Option<i32>,
}

fn color(c: vt100::Color, default: Pair) -> Pair {
    const ANSI: [u32; 16] = [
        0x181818, 0xc34042, 0x469840, 0xcf9620, 0x417cd8, 0xaa54bb, 0x229eaa, 0xbbbbbb, 0x777777,
        0xff6666, 0x6adb56, 0xffd75f, 0x669dff, 0xd78ade, 0x54ddee, 0xffffff,
    ];
    let rgb = match c {
        vt100::Color::Default => return default,
        vt100::Color::Rgb(r, g, b) => u32::from_be_bytes([0, r, g, b]),
        vt100::Color::Idx(n @ 0..=15) => ANSI[n as usize],
        vt100::Color::Idx(n @ 232..=255) => u32::from(8 + (n - 232) * 10) * 0x10101,
        vt100::Color::Idx(n) => {
            let n = n - 16;
            let v = |index: u8| [0, 95, 135, 175, 215, 255][index as usize];
            u32::from_be_bytes([0, v(n / 36), v(n / 6 % 6), v(n % 6)])
        }
    } | 0xff000000;
    Pair(rgb, rgb)
}

fn sequence(key: &Key, ctrl: bool, application: bool) -> Option<String> {
    use NamedKey::*;
    Some(match key {
        Key::Character(c) if ctrl => {
            let c = c.as_bytes().first()?.to_ascii_uppercase();
            if !(b'@'..=b'_').contains(&c) {
                return None;
            }
            char::from(c & 31).to_string()
        }
        Key::Character(c) => c.to_string(),
        Key::Named(Space) => " ".into(),
        Key::Named(Enter) => "\r".into(),
        Key::Named(Backspace) => "\x7f".into(),
        Key::Named(Tab) => "\t".into(),
        Key::Named(Escape) => "\x1b".into(),
        Key::Named(Delete) => "\x1b[3~".into(),
        Key::Named(PageUp) => "\x1b[5~".into(),
        Key::Named(PageDown) => "\x1b[6~".into(),
        Key::Named(k @ (ArrowUp | ArrowDown | ArrowRight | ArrowLeft | Home | End)) => {
            let tail = match k {
                ArrowUp => 'A',
                ArrowDown => 'B',
                ArrowRight => 'C',
                ArrowLeft => 'D',
                Home => 'H',
                _ => 'F',
            };
            format!("\x1b{}{tail}", if application { 'O' } else { '[' })
        }
        _ => return None,
    })
}
impl Client for Terminal {
    fn handles_tab(&self) -> bool {
        true
    }
    fn paint(&mut self, f: &mut Frame, i: &mut Input, w: f32, h: f32) {
        let title = self.exit.map_or_else(
            || "Terminal".to_owned(),
            |code| format!("Terminal   ·   Exited ({code})"),
        );
        window_title(f, i, w, h, &title);
        let rows = ((h - 50.) / 19.) as u16;
        let cols = ((w - 24.) / 10.) as u16;
        if self.vt.screen().size() != (rows, cols) {
            self.vt.screen_mut().set_size(rows, cols);
            self.session.resize(cols, rows);
        }
        let s = self.vt.screen();
        for r in 0..rows {
            for c in 0..cols {
                let Some(cell) = s.cell(r, c) else { continue };
                if cell.is_wide_continuation() {
                    continue;
                }
                let (x, y) = (12. + 10. * c as f32, 42. + 19. * r as f32);
                let width = if cell.is_wide() { 20. } else { 10. };
                let mut fg = color(cell.fgcolor(), WINDOW_INK);
                let mut bg = color(cell.bgcolor(), Pair(0, 0));
                if cell.inverse() {
                    std::mem::swap(&mut fg, &mut bg);
                    if fg.is_transparent() {
                        fg = TILE;
                    }
                }
                if !bg.is_transparent() {
                    f.rect(Area(x, y, width, 19.), 0., bg, None)
                }
                if !cell.contents().is_empty() {
                    f.label(cell.contents(), x, y + 9.5, BODY, width + 4., fg);
                }
                if self.exit.is_none()
                    && !s.hide_cursor()
                    && s.scrollback() == 0
                    && s.cursor_position() == (r, c)
                {
                    f.rect(Area(x, y + 17., width, 2.), 0., WINDOW_INK, None);
                }
            }
        }
    }
    fn activate(&mut self, _: usize, _: &mut Input) {}
    fn key(&mut self, key: &Key, i: &mut Input) {
        if self.exit.is_some() {
            return;
        }
        if i.shift {
            if let Key::Named(k @ (NamedKey::PageUp | NamedKey::PageDown)) = key {
                self.scroll_page((0., 0.), *k, i);
                return;
            }
        }
        if let Some(text) = sequence(key, i.shortcut, self.vt.screen().application_cursor()) {
            self.vt.screen_mut().set_scrollback(0);
            self.session.write_all(text.as_bytes());
        }
    }
    fn scroll_page(&mut self, _: (f32, f32), key: NamedKey, _: &mut Input) {
        let s = self.vt.screen_mut();
        let offset = s.scrollback();
        let step = usize::from(s.size().0).saturating_sub(1);
        s.set_scrollback(if key == NamedKey::PageUp {
            offset + step
        } else {
            offset.saturating_sub(step)
        });
    }
    fn poll(&mut self) -> bool {
        if self.exit.is_some() {
            return false;
        }
        let mut buf = [0; 8192];
        let mut dirty = false;
        for _ in 0..16 {
            match self.session.read_available(&mut buf) {
                Ok(Some(n)) if n > 0 => {
                    self.vt.process(&buf[..n]);
                    dirty = true;
                }
                _ => {
                    self.exit = self.session.try_reap();
                    break;
                }
            }
        }
        dirty || self.exit.is_some()
    }
    fn work_pending(&self) -> bool {
        self.exit.is_none()
    }
}
fn main() -> Result {
    let session = pty::PtySession::spawn_in(77, 23, argument().filter(|p| p.is_dir()), "FinnOS")?;
    window::run(
        "Terminal",
        Terminal {
            session,
            vt: vt100::Parser::new(23, 77, 5000),
            exit: None,
        },
    )
}
#[test]
fn terminal_keys_preserve_modifiers_and_application_mode() {
    assert_eq!(
        sequence(&Key::Character("c".into()), true, false).as_deref(),
        Some("\x03")
    );
    assert_eq!(
        sequence(&Key::Named(NamedKey::ArrowUp), false, true).as_deref(),
        Some("\x1bOA")
    );
    assert_eq!(
        sequence(&Key::Named(NamedKey::Tab), false, false).as_deref(),
        Some("\t")
    );
}
