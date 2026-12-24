# Rust migration and verification

The integration base is FinnOS main `2be9c33`. Keep shipping binaries and registry entries in place until the corresponding runtime passes feature and visual tests. Branch work stays local pending component review.

## Session

- [x] Run all 14 Rust session tests on macOS, including kernel peer identity, rejected UIDs, socket ownership, framing, registry and launch validation. Use `cargo test --locked --manifest-path rust/Cargo.toml -p finn-session-client`. The host broker uses getpeereid. Linux retains SO_PEERCRED.
- [ ] Repeat on Linux for both target architectures. Compare the registry, Store, Android and file-open behavior with the installed broker before switching services.
