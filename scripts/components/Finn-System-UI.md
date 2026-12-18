# FinnOS System UI

The Rust preview pins [FinnOS SDK](https://github.com/Finn-Technologies/FinnOS-SDK) in both manifests.
Install Rust, pkg-config, GTK 3 development files and the GdkPixbuf SVG loader.
Run `cargo test --workspace --locked`, then `cargo run -p finn-desktop-rs -- desktop`
or `cargo run -p finn-settings-rs`. App launching requires the FinnOS session broker.
The optional browser feature requires WebKitGTK 4.1.
Build the production Qt shell under src/shell from the complete
[FinnOS checkout](https://github.com/Finn-Technologies/FinnOS) with its system libraries.

In a disposable FinnOS session without the production shell, run
`cargo run -p finn-desktop-rs -- shell` to test the transparent Rust dock,
launcher and window switcher with finn-comp. The compositor supplies the
wallpaper. This development shell does not implement session locking.
