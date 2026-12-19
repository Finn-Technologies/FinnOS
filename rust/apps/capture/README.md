# Finn Capture

Compact floating frosted `GlassWindow` screenshot utility for FinnOS.

## Features

- Floating translucent HUD with mode selector pills: **Full Screen**, **Delayed 3s**, **Delayed 5s**
- Live countdown timer and automatic HUD hide during capture
- Captures real frames via compositor `finn_desktop_v1` `OP_CAPTURE` over the Wayland UNIX socket (`FINN_WAYLAND_SOCK`, `$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY`, or `/run/finn/wayland-0`) with `SCM_RIGHTS` memfd read, falling back to `finn_ui::STATE_DIR/capture-request` IPC if present
- Pure-Rust BGRA-to-RGBA conversion and PNG encoding (`image`), previewed in-process via `finn_ui::media::load_image_bytes` (zero `glycin` subprocesses)
- Save PNG, Copy to Clipboard, Open in Viewer (`finn-session-client`), and Discard actions
- Honestly reports when compositor capture IPC is unavailable (never generates fake screenshots)

## Standalone Build

Exportable as `Finn-Capture` by updating the `finn-ui` and `finn-session-client` paths in `Cargo.toml`:

```sh
cargo test -p finn-capture
cargo run -p finn-capture
```
