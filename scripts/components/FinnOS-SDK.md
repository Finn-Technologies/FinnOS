# FinnOS SDK for Rust

Rust UI libraries, session client, system telemetry, and recovery library for [FinnOS](https://github.com/Finn-Technologies/FinnOS).

## Workspace Crates

| Crate | Path | Role |
| --- | --- | --- |
| `finn-native` | `rust/native` | Experimental GTK-free Wayland clients with Fixel Display text shaping, token-based cards, input and window controls |
| `finn-printing` | `rust/printing` | CUPS command-line client, job tickets, page ranges and printer capabilities |
| `finn-ui` | `rust/ui` | Glass widgets (`GlassWindow`, `GlassSidebar`, `GlassHeroCard`, `GlassCard`, `GlassRowGroup`, `GlassSwitch`, `GlassSlider`, `NotificationCard`, `WindowControlsPill`, `BlurPublisher`), 60fps spring physics, pure-Rust `resvg`/`image` media decoding (zero `glycin`/`bwrap` subprocesses), Figma tokens, and live theme watching |
| `finn-session-client` | `rust/session` | Session broker client (`list`, `launch`, `power`) and `finn-session-rs` binary |
| `finn-system` | `rust/system` | Hardware, display/EDID, backlight, battery, loadavg, account, and login protocol helpers |
| `finn-recovery` | `rust/recovery` | Pure-Rust read-only disk inventory (`lsblk` JSON parser), OS detection, and SHA-512 verification |

Run `cargo test --locked -p finn-native -p finn-printing` to check the native controls and printing logic without GTK. The existing `finn-ui` crate still requires GTK. Rust recovery plans are for review only. Use the installed recovery program for disk changes.

## Requirements

Install Rust, `pkg-config`, and GTK 3 development files. SVG and raster images are rasterized in-process with `resvg`, `usvg`, `tiny-skia`, and `image` — no `gdk-pixbuf` SVG loader or `glycin` subprocess is required.

```sh
cargo test --locked --workspace
cargo run --locked -p finn-ui --example hello
```

## Using in Downstream Crates

Pin to a specific commit SHA from `components.lock` in [FinnOS](https://github.com/Finn-Technologies/FinnOS):

```toml
[dependencies]
finn-ui = { git = "https://github.com/Finn-Technologies/FinnOS-SDK", rev = "<COMMIT_SHA>" }
finn-session-client = { git = "https://github.com/Finn-Technologies/FinnOS-SDK", rev = "<COMMIT_SHA>" }
finn-system = { git = "https://github.com/Finn-Technologies/FinnOS-SDK", rev = "<COMMIT_SHA>" }
finn-recovery = { git = "https://github.com/Finn-Technologies/FinnOS-SDK", rev = "<COMMIT_SHA>" }
```

Use `finn_ui::media::{render_svg_bytes, render_svg_file, load_image_file, load_image_bytes}` for in-process media decoding, `finn_ui::app_icon_at("files.svg", 32)` for padded registry icons (`24`, `32`, `40`, `42`, `64`), and `finn_ui::tile_icon("files.svg", 64)` (or `32`) for unpadded launcher/dock tile artwork.

The review crate `finn-native` presents Linux windows through Wayland shared
memory. It requests a rounded blur region when the compositor supports
ext-background-effect-v1. Other compositors get solid interiors. Motion uses
the shared hover and press durations and follows the reduced-motion setting.
Run `cargo test --locked -p finn-native` before testing a downstream client.

Clients can opt into text selection offers with `Client::wants_clipboard`.
Check `Input::can_copy` before exposing Copy and use `Input::copy` from the
corresponding user action. The Linux backend needs a Wayland seat and data
device manager. A queued offer does not prove a paste occurred. A client
may request a logical width using `Input::request_width`. Maximized and
fullscreen windows retain compositor sizing.

Use `finn_native::preferences::Preference` to change dark mode, reduced
motion or the RGB accent from a user action. Call `save` off the UI thread.
It replaces a regular file atomically and preserves unrelated preferences.
If the directory is locked, the source is unreadable or a concurrent
change is detected, surface the error to the user. Native buttons use the
live accent with contrasting text. Resting clients poll once per second.

Use `Input::shift` to extend text selections. It follows the same modifier
state as reverse Tab traversal. Focus loss clears both Shift and the
Control/Super shortcut flag.
