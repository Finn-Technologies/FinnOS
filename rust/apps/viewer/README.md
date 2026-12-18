# Viewer (`finn-viewer`)

Standalone FinnOS glass image viewer built on `finn-ui` (`GlassWindow`, `WindowControlsPill`, `finn_ui::media`, `finn_ui::spring`, live dark/light + accent + reduced-motion updates) and `gtk 0.18`.

## Features

- `900×600` edge-to-edge `GlassWindow` (`r=12`) with floating frosted top bar and floating bottom HUD pill
- Pure-Rust in-process decoding for SVG, SVGZ, PNG, JPEG, WebP, and GIF via `finn_ui::media` (zero `glycin` subprocesses)
- Spring-animated zoom (`Fit`, `100%`, `−`, `+`, mouse wheel), drag-to-pan, 90° rotation left/right, and toggleable Info card
- Automatic directory sibling discovery for Prev/Next image browsing
- Honest notice state for PDFs and unsupported formats (no fake rendering)

## Build & Test

```sh
cargo test --manifest-path Cargo.toml
cargo build --release
```
