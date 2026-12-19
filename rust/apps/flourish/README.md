# Flourish

The Rust preview uses GTK 3, the FinnOS SDK and an optional WebKitGTK 4.1
renderer. The horizontal strip takes inspiration from [Helium](https://helium.computer/).
It runs inside the SDK's `GlassWindow` with `WindowControlsPill`, theme
icons, an opaque tint behind page content and live appearance preferences.

## Tabs and navigation

Open a tab with **+** or **Ctrl+T**. Drag its title to reorder it. The
strip shortens long titles and scrolls when it runs out of space. Hover
for the full title. The gap between **+** and the window controls moves
the window. Each tab keeps its own address draft, errors and page history
while you work in other tabs.

| Action | Shortcut |
| --- | --- |
| Select the address | Ctrl+L |
| Revert an address edit | Escape in the address field |
| Next or previous tab | Ctrl+Tab or Ctrl+Shift+Tab, also Ctrl+Page Down or Ctrl+Page Up |
| Select by position | Ctrl+1 through Ctrl+8, or Ctrl+9 for the last tab |
| Close | Ctrl+W, middle-click the tab, or use its close button |
| Go back or forward | Alt+Left or Alt+Right |
| Reload | Ctrl+R or F5 |
| Stop loading | Stop button or Escape in the page |

Closing a background tab keeps the selection. Closing the last tab
opens a fresh one. The pin button opens four shared slots. Choose an
empty slot to save the current address, select a saved page to open it,
or use its remove button to free the slot. Existing links stay in
`~/.config/finn/flourish-pins.tsv`. With WebKit enabled, saved links
also appear on the new tab page.

The address field accepts HTTP, HTTPS and `about:blank`. Bare domains
default to HTTPS. Embedded credentials and other explicit schemes are
rejected. With WebKit enabled, the lock requires a matching loaded URI
and a TLS certificate with no reported errors. The default build displays
the validated target and a notice that rendering is disabled. It allows
tabs and pins, marks HTTPS addresses only, and keeps history and reload
controls disabled.

## Build and test

From the Rust workspace on Linux, install the GTK 3 development libraries.
The `browser` feature also requires the WebKitGTK 4.1 development libraries.

```sh
cargo test --locked -p finn-flourish
cargo test --locked -p finn-flourish --features browser
cargo run --locked -p finn-flourish --features browser
```

Exercise native layout, selection, page disposal and WebKit callbacks
offline with a display, Xvfb and a session bus.

```sh
xvfb-run -a dbus-run-session -- cargo test --locked -p finn-flourish -- --ignored --test-threads=1
xvfb-run -a dbus-run-session -- cargo test --locked -p finn-flourish --features browser -- --ignored --test-threads=1
```
