# Finn Flourish

Arc-inspired vertical-tab frosted glass browser for FinnOS built with GTK 3 and FinnOS-SDK (`finn-ui`).

## Features

- `1020×660` frosted `GlassWindow` (`r=12`) with `220px` Arc-style vertical tab `GlassSidebar` and `WindowControlsPill`
- Navigation controls (`Back`, `Forward`, `Reload` / `Stop`), clean pill URL/omnibox with HTTPS lock indicator, `+ New Tab`, closeable vertical tab cards, and 4 quick-link pin slots (user-editable, persisted in `~/.config/finn/flourish-pins.tsv`)
- Strict URL normalization and validation (`http://`, `https://`, `about:blank`, auto-prepends `https://` for bare domains, blocks unsafe schemes and embedded credentials)
- Real WebKitGTK 4.1 engine behind `[features] browser = ["dep:webkit2gtk"]`
- Default build without `browser` compiles cleanly everywhere and displays an honest glass empty state explaining how to enable WebKitGTK 4.1
- Live dark/light, accent, and reduced-motion updates

With WebKit enabled the page fills the available space. Navigation releases the
tab state before WebKit sends load notifications, including during history
changes, reload and stop.

## Build & Test

```sh
# Default build (no WebKitGTK required)
cargo test -p finn-flourish

# With real WebKitGTK 4.1 rendering
cargo test -p finn-flourish --features browser
cargo run -p finn-flourish --features browser

# Exercise WebKit callbacks under a display without accessing the network
xvfb-run -a dbus-run-session -- cargo test -p finn-flourish --features browser -- --ignored --test-threads=1
```
