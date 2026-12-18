# Archive (`finn-archive`)

Standalone FinnOS glass archive manager built on `finn-ui` (`GlassWindow`, `GlassCard`, `WindowControlsPill`, live dark/light + accent + reduced-motion updates), `gtk 0.18`, and pure-Rust `flate2` + `tar` + `zip` (deflate only, zero subprocesses).

## Features

- `820×520` undecorated frosted RGBA `GlassWindow` (`r=12`) with `WindowControlsPill`
- Frosted top toolbar: Open Archive, Extract Here, Extract To, Create Archive, Search pill
- Summary `GlassCard`s: archive name, entry count, total uncompressed size, compression ratio
- Pure-Rust inspection, creation (`.zip`, `.tar.gz`), and safe extraction (`.zip`, `.tar.gz`/`.tgz`, `.tar`)
- Strict extraction guards: rejects path traversal (`..`), absolute paths, drive prefixes, backslashes, symlinks, hardlinks, device nodes, and decompression bombs
- Overwrite protection on both extraction and archive creation

## Build & Test

```sh
cargo test --manifest-path Cargo.toml
cargo build --release
```
