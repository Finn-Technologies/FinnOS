# Finn Store

Standalone GTK 3 + FinnOS-SDK (`finn-ui`) software catalogue and Flatpak manager for FinnOS.

## Features

- `920×580` frosted `GlassWindow` (`r=12`) with `220px` `GlassSidebar` and `WindowControlsPill`
- Live dark/light, accent color, and reduced-motion theme updates
- Real session catalogue loaded from `finn-session-client` (`APP.LIST` / `APP.LAUNCH`), falling back to reading `finn_session_client::CATALOGUE` on disk when the broker is unavailable
- Featured `GlassHeroCard` showing the actual count of installed FinnOS apps
- Inline app detail drawer with Launch (installed apps) and confirmed per-user Flatpak install / uninstall via `flatpak` CLI
- Honest empty and error states whenever `flatpak` or user remotes are unavailable
- Zero `glycin` subprocess SVG calls (uses `finn_ui::app_icon_at`, `finn_ui::tile_icon`, and `finn_ui::media`)

## Standalone Build

Exportable as `Finn-Store` by updating the `finn-ui` and `finn-session-client` paths in `Cargo.toml`:

```sh
cargo test -p finn-store
cargo run -p finn-store
```
