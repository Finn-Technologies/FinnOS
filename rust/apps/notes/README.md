# Notes (`finn-notes`)

Standalone FinnOS glass note editor built on `finn-ui` (`GlassWindow`, `GlassSidebar`, `WindowControlsPill`, live light/dark + accent + reduced-motion updates) and `gtk 0.18`.

## Features

- `860×540` undecorated frosted RGBA `GlassWindow` (`r=12`) with `WindowControlsPill`
- `240px` translucent `GlassSidebar` with search pill, `+` New Note button, note cards (title, snippet, modified time, confirmable delete)
- Persistent note library under `~/.local/share/finn/notes/` plus direct CLI file opening (`finn-notes /path/to/note.md`)
- Guarded atomic version-checked saves (detects external modification instead of silently clobbering, rejects symlinks, binary files, and notes > 16 MiB)
- Inline unsaved-changes confirmation bar (`Save`, `Discard`, `Keep editing`)
- Save / Open / Export actions and live word/character count footer
- Zero subprocess icon rendering via `finn_ui::media`

## Build & Test

```sh
cargo test --manifest-path Cargo.toml
cargo build --release
```
