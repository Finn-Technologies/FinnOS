# FinnOS System UI

Adaptive shell, desktop overlay, and shared UI sources for [FinnOS](https://github.com/Finn-Technologies/FinnOS), pinned to a verified [FinnOS-SDK](https://github.com/Finn-Technologies/FinnOS-SDK) commit.

## Workspace Crates

| Crate | Path | Role |
| --- | --- | --- |
| `finn-shell-rs` | `rust/shell` | 1:1 Figma translucent glass Wayland overlay: 4-pill dock, Apps Launcher (`144:169`), Control Center (`11:19`), Search Spotlight (`4:226`), Calendar & Window Switcher flyouts, Notification Center stack, Lock Screen (`84:389`), Boot Splash (`84:372`), First Time Setup (`36:2`), and read-only Recovery view |
| `finn-desktop-rs` | `rust/desktop` | Legacy standalone Rust desktop preview crate (optional `browser` feature requires WebKitGTK 4.1) |
| `finn-settings-rs` | `rust/settings` | Legacy standalone Rust settings preview crate |

Also includes the production Qt Quick shell sources under `src/shell/`, shell SVG assets under `assets/icons/shell/`, `assets/apps.registry`, and `src/common/paths.hpp`.

## Build and Run

Install Rust, `pkg-config`, and GTK 3 development files.

```sh
cargo test --workspace --locked
cargo build --release --workspace --locked
```

In a disposable signed-in FinnOS session running `finn-comp` and `finn-session` (with the production shell absent), run `cargo run -p finn-shell-rs -- shell` to launch the transparent 4-pill dock, launcher, Control Center, Search Spotlight, flyouts, and notification stack. See the [FinnOS Rust preview guide](https://github.com/Finn-Technologies/FinnOS/blob/main/rust/README.md) for current limitations and verified ARM64 VM screenshots.
