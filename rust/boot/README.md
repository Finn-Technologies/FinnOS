# Boot entry inspection

Run `cargo run --manifest-path rust/boot/Cargo.toml -- /path/to/esp` from the repository root. The read-only command lists recognized entries and marks its selection with an asterisk. Optional positional arguments supply a firmware default pattern and then a one-shot pattern. Quote wildcards to prevent shell expansion.

The Rust library uses `no_std` with an allocator. It parses Type 1 entries and Type 2 PE metadata, ranks them, and applies one-shot and default patterns. Test with `cargo test --manifest-path rust/boot/Cargo.toml`.

The shipping firmware remains in `src/boot`. The inspector reads UTF-8 metadata and rejects entries exceeding four initrds. It does not emulate firmware entry limits, scan other OS paths, read or consume firmware variables, count attempts, verify payloads, draw a menu or boot an image. Use a trusted ESP copy. Selection alone cannot establish bootability.
