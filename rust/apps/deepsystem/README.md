# Finn DeepSystem

Opt-in local AI chat client for FinnOS built with GTK 3 and FinnOS-SDK (`finn-ui`).

## Principles

- **Opt-in only**: ships zero model weights and never starts inference automatically
- **Strict loopback only**: pure-Rust `std::net::TcpStream` HTTP/1.1 client hard-bound to `127.0.0.1:<port>` (never sends prompts to remote hosts or proxies)
- **Zero fake responses**: reports connection status and server errors honestly

## Features

- `880×560` frosted `GlassWindow` (`r=12`) with `230px` `GlassSidebar` and `WindowControlsPill`
- Multi-conversation sidebar with `+ New Chat`, conversation switching, and delete
- Local endpoint selector (`http://127.0.0.1:<port>`), optional `/v1/models` probe, and live status badge
- Accent-tinted user message pills, translucent `GlassCard` assistant bubbles with Copy button
- Multiline input bar with Send (`Ctrl+Enter`) and Cancel (aborts active loopback request)
- Live dark/light, accent, and reduced-motion updates

## Standalone Build

Exportable as `Finn-DeepSystem` by updating the `finn-ui` and `finn-session-client` paths in `Cargo.toml`:

```sh
cargo test -p finn-deepsystem
cargo run -p finn-deepsystem
```
