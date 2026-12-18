# FinnOS SDK for Rust

Install Rust, pkg-config, GTK 3 development files and the GdkPixbuf SVG loader.
Run `cargo run --locked -p finn-ui --example hello` on a graphical desktop.
The [example](rust/ui/examples/hello.rs) builds a native window using pages,
sidebar, cards, rows, text entry, switch and button components.

Add the following under `[dependencies]` in your Cargo.toml and commit Cargo.lock.

```toml
finn-ui = { git = "https://github.com/Finn-Technologies/FinnOS-SDK" }
```

Import `finn_ui::gtk` and `finn_ui::components::*`. Use `cargo doc --workspace --no-deps`
to browse the API. Run `cargo test --locked --workspace` for headless tests.
The session client needs a running FinnOS session for app launch and power requests.
This SDK is a development preview. The [OS](https://github.com/Finn-Technologies/FinnOS)
provides the integrated Qt SDK and app packaging tools.

Use `finn_ui::app_icon_at("files.svg", 32)` for a dock icon. Supported sizes
are 24, 32, 40, 42 and 64 pixels. The helper returns `None` if the size or
registry filename is unknown. To check all registry icons on a graphical
desktop run `cargo test -p finn-ui --example hello -- --ignored`.

For launcher and dock layouts that specify the visible tile size, use
`finn_ui::tile_icon("files.svg", 64)` or the 32-pixel variant. These omit
the export gutter around registry artwork. Use `app_icon_at` for padded icons.
