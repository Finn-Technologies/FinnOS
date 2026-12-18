# FinnOS Rust Workspace

This workspace hosts the pure-Rust UI SDK (`finn-ui`), session client (`finn-session-client`), system/recovery crates (`finn-system`, `finn-recovery`), 1:1 Figma glass shell (`finn-shell-rs`), and all 12 standalone redesigned system applications. Each component and app is also published as its own repository under [Finn-Technologies](https://github.com/Finn-Technologies) — see [docs/repositories.md](../docs/repositories.md) for the full 16-repo map and `components.lock` pinning model.

![Dark iridescent desktop with 4-pill blurred dock](../docs/rust-preview/desktop.jpg)

## Build and Run

From the repository root, use a recent stable Rust toolchain, `pkg-config`, GTK 3 development files, and the bundled Fixel Display font installed for Fontconfig. SVG and raster decoding runs purely in-process via `resvg`, `usvg`, `tiny-skia`, and `image` — **zero `glycin` or `bwrap` subprocesses** are spawned at build or runtime.

```sh
make rust-test
make rust-shell
make rust-apps
make rust-tools
cargo build --manifest-path rust/Cargo.toml --locked --release --workspace
cargo test --manifest-path rust/Cargo.toml --locked --workspace
```

The optional `browser` feature in `finn-flourish` (and legacy `finn-desktop-rs`) requires WebKitGTK 4.1. Default workspace members for plain Cargo commands are the [boot inspector](boot/README.md), [scene library](comp/README.md), and [session client](session/README.md), which build without GTK. The ISO, installer, and VM source archives exclude Cargo build output.

## Shell Screens (`finn-shell-rs`)

The [design file](https://www.figma.com/design/mcYHWcWRQEKwbXC7H6wFhb/FinnOS---Abhi?node-id=20-63) defines Settings, Desktop, Control Center, Search Spotlight, Notifications, Lock, Boot, and First Time Setup. `finn-shell-rs` renders all shell surfaces as transparent frosted-glass Wayland overlays on `finn-comp`, using `BlurPublisher` (`/run/finn/state/blur-rects.tsv`) for real behind-window blur and `input_shape_combine_region` so pointer input passes straight through to apps when overlays are closed.

| Screen / Mode | Preview | Notes |
| --- | --- | --- |
| Desktop (`shell`) | [desktop.jpg](../docs/rust-preview/desktop.jpg) | 4-pill blurred dock (`254×44`, `130×44`, `130×44`, `154×44`), live running dots, live clock & hardware glyphs |
| Apps Launcher (`144:169`) | [apps.jpg](../docs/rust-preview/apps.jpg) | 9-column grid, blurred backdrop, live search filter, `22ms` staggered spring entrance, power controls |
| Control Center (`11:19`) | [control-center.jpg](../docs/rust-preview/control-center.jpg) | `444×300` frosted card, Wi-Fi/Bluetooth tiles, Now Playing, pill sliders for Brightness & Volume |
| Search Spotlight (`4:226`) | [search.jpg](../docs/rust-preview/search.jpg) | `300×44` pill + `350×228` Recommendations card, live app filter, inline calculator |
| Notifications | [notifications.jpg](../docs/rust-preview/notifications.jpg) | Top-right `340×80` / `340×101` stacked `NotificationCard` with spring slide-in and click-to-dismiss |
| Calendar Flyout | [calendar.jpg](../docs/rust-preview/calendar.jpg) | Frosted Cairo glass calendar popover with `#0066db` active day pill |
| Lock Screen (`84:389`) | [lock-preview.jpg](../docs/rust-preview/lock-preview.jpg) | `lock-preview` is visual-only; `lock` speaks `finn-system::login_protocol` over `/run/finn/login.sock` |
| Boot Splash (`84:372`) | [boot-preview.jpg](../docs/rust-preview/boot-preview.jpg) | Black splash with FinnOS mark and 60fps `ease_out_cubic` progress bar (visual preview only) |
| First Time Setup (`36:2`) | [setup-preview.jpg](../docs/rust-preview/setup-preview.jpg) | Welcome, Language, Country, and Appearance (with interactive desk-lamp pull-cord theme switch) |

Additional historical captures in `docs/rust-preview/`: [country.jpg](../docs/rust-preview/country.jpg), [dark.jpg](../docs/rust-preview/dark.jpg), [devices.jpg](../docs/rust-preview/devices.jpg), [language.jpg](../docs/rust-preview/language.jpg), [qt-launcher.jpg](../docs/rust-preview/qt-launcher.jpg), and [recovery.jpg](../docs/rust-preview/recovery.jpg).

## Standalone System Applications (12)

Each app is a standalone crate under `rust/apps/<id>` and published as its own repository under `Finn-Technologies`. All 12 render pure-Rust icons/media via `finn_ui::media` (zero `glycin` subprocesses) and subscribe to live dark/light, accent, and reduced-motion changes.

| App | Repo | Preview | Implemented Behavior & Limits |
| --- | --- | --- | --- |
| Settings | `Finn-Settings` | [about.jpg](../docs/rust-preview/about.jpg), [sound.jpg](../docs/rust-preview/sound.jpg) | `800×500` `GlassWindow` matching Figma `20:64` (About) and `71:54` (Sound); live `wpctl` volume/mute, Appearance dark/accent/reduced-motion/wallpaper, Display/Wi-Fi/BT/Network/General live telemetry |
| Files | `Finn-Files` | [files.jpg](../docs/rust-preview/files.jpg) | `920×580` `GlassWindow`, `220px` sidebar, breadcrumbs, Grid/List toggle, vector folder SVG icons, create/rename/duplicate/delete, `statvfs` free space |
| Terminal | `Finn-Terminal` | [terminal.jpg](../docs/rust-preview/terminal.jpg) | `820×520` translucent `GlassWindow`, pure-Rust `libc::openpty` + VT100/ANSI/truecolor renderer (zero `libvte`), tabs, scrollback, zoom, clipboard |
| Monitor | `Finn-Monitor` | [monitor.jpg](../docs/rust-preview/monitor.jpg) | `860×540` `GlassWindow`, 1s `/proc` sampling, smooth Cairo spline/area graphs, sortable/searchable process list, confirmed `SIGTERM` (`PID > 1`) |
| Notes | `Finn-Notes` | [notes.jpg](../docs/rust-preview/notes.jpg) | `860×540` `GlassWindow`, atomic version-checked saves (`FileVersion` + guards), unsaved/conflict prompts, search, export, word/char counter |
| Calculator | `Finn-Calculator` | [calculator.jpg](../docs/rust-preview/calculator.jpg) | `380×540` (expands to `560×540` Scientific), recursive-descent parser, spring-animated tactile keys, history drawer |
| Viewer | `Finn-Viewer` | [viewer.jpg](../docs/rust-preview/viewer.jpg) | `900×600` `GlassWindow`, pure-Rust image decoding (`finn_ui::media`), spring zoom, drag pan, rotate, sibling nav; PDF remains in the Qt app |
| Archive | `Finn-Archive` | [archive.jpg](../docs/rust-preview/archive.jpg) | `820×520` `GlassWindow`, pure-Rust `flate2`/`tar`/`zip` (deflate only), zip-slip/symlink/overwrite guards |
| Store | `Finn-Store` | [store.jpg](../docs/rust-preview/store.jpg) | `920×580` `GlassWindow`, live `finn-session-client` catalogue/launch, confirmed per-user Flatpak install/uninstall |
| Capture | `Finn-Capture` | [capture.jpg](../docs/rust-preview/capture.jpg) | Compact `620×152` floating toolbar (expands to `620×480` preview), delayed 3s/5s grabs via `finn_desktop_v1` `OP_CAPTURE`, save PNG, copy, open in Viewer |
| DeepSystem | `Finn-DeepSystem` | [deepsystem.jpg](../docs/rust-preview/deepsystem.jpg) | `880×560` `GlassWindow`, opt-in loopback-only (`127.0.0.1:<port>`) HTTP/1.1 chat client; zero weights, zero automatic inference |
| Flourish | `Finn-Flourish` | [flourish.jpg](../docs/rust-preview/flourish.jpg) | `1020×660` vertical-tab `GlassWindow`, URL allow-list validator; real WebKitGTK 4.1 behind `--features browser` |

## Verified ARM64 VM Footprint

Measured live inside the `FinnOS-Rust` ARM64 QEMU/KVM VM (virtio GPU, `finn-comp`, `finn-session`, `finn-shell-rs`) with `settings`, `files`, `terminal`, and `monitor` open simultaneously:

| Process | RSS (KB) | RSS (MB) |
| --- | ---: | ---: |
| `finn-session` | 4,736 | 4.6 |
| `finn-comp` | 246,816 | 241.0 |
| `finn-shell-rs` | 46,688 | 45.6 |
| `finn-settings` | 38,304 | 37.4 |
| `finn-files` | 36,720 | 35.9 |
| `finn-terminal` | 34,672 | 33.9 |
| `finn-monitor` | 38,400 | 37.5 |
| `glycin-svg` / `glycin-image-rs` / `bwrap` | 0 | 0 subprocesses |

Idle RSS after closing test apps: `finn-session` 4.6 MB, `finn-comp` 211.4 MB, `finn-shell-rs` 45.1 MB, `glycin`/`bwrap` count: **0**.

## Verification and Release Limits

All 22 preview JPEGs were captured from the live `FinnOS-Rust` ARM64 QEMU/KVM VM via `shot`. All 14 transferred binaries (`finn-shell-rs`, `finn-session-rs`, and the 12 standalone apps) resolved every shared library cleanly (`0` missing `.so` files, including `libwebkit2gtk-4.1.so.0` for `finn-flourish --features browser`). The guest had no Wi-Fi, Bluetooth, audio sink, or battery hardware, so Control Center, dock pill 3, and Sound/Wi-Fi Settings honestly display `Unavailable` / dimmed indicators. `eye_schedule` was disabled during capture to match Figma colors. The only guest log line was headless VM `IBUS-WARNING: Unable to load /var/lib/dbus/machine-id`. Production firmware boot, compositor, greeter, security boundaries, and installer remain authoritative.
