# Files (`finn-files`)

Standalone FinnOS glass file manager built on `finn-ui` (`GlassWindow`, `GlassSidebar`, `WindowControlsPill`, `finn_ui::media`).

## Features
- Translucent `920x580` frosted glass window (`r=12`) with `220px` sidebar (Home, XDG folders, Root `/`, and live mounted drives from `/proc/mounts`).
- Back / Forward / Up navigation, interactive clickable breadcrumbs, live search filter, and Grid / List view toggle.
- Pure-Rust in-process SVG vector icons for folders and file categories (zero `glycin` subprocesses).
- Real filesystem actions: Create Folder, Rename, Duplicate, Delete (with inline confirmation bar), and open files via `finn-open` / `xdg-open`.
- Live item count, selection summary, and free disk space (`statvfs`) status bar.

## Build & Test
```sh
cargo test -p finn-files
cargo build --release -p finn-files
```
