# Terminal (`finn-terminal`)

Standalone FinnOS translucent glass terminal emulator built on `finn-ui` (`GlassWindow`, `WindowControlsPill`), pure-Rust `libc::openpty`, and a built-in VT100/ANSI screen & color renderer (zero `libvte` dependency).

## Features
- `820x520` frosted glass window (`r=12`) with compositor backdrop blur through translucent dark/light palettes.
- Top glass tab bar with multiple tabs, `+` new tab, OSC title updates, font zoom (`-` / `+`), Copy / Paste, and `WindowControlsPill`.
- Real PTY shell via `libc::openpty` with `TIOCSWINSZ` resize, `TERM=xterm-256color`, and clean child reaping.
- VT100/ANSI parser supporting 16/256/24-bit truecolor SGR, bold/italic/underline/inverse, cursor movement, erase/insert/delete, alternate screen buffer (`?1049h`/`?1049l`), and 2000-line scrollback.
- Full keyboard support (arrows, Home/End/PgUp/PgDn, Ctrl+C/D/L/etc., Ctrl+Shift+C/V/T, mouse wheel scroll).

## Build & Test
```sh
cargo test -p finn-terminal
cargo build --release -p finn-terminal
```
