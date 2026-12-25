# Calculator

The standalone Calculator uses the native Rust SDK and Wayland. The
`finn-calculator` and `finn-calculator-native` binaries call the same library.
The latter keeps the separate review name for machines with the existing
system Calculator installed.

## Features

- Type an expression or use the keypad. Use Enter to calculate and Escape to clear.
- Ctrl+S toggles scientific controls with radians or degrees. The window requests
  560 logical pixels in scientific mode and 380 in standard mode. A compositor
  can retain the current size.
- Press equals again to reuse the outermost binary operation and its evaluated
  right operand. For example, 2 + 3 × 4 gives 14, then 26.
- Ctrl+H shows the last 50 calculations. Page Up and Page Down move through
  the list. Select a successful result to recall it. Error rows are read-only.
- MC, MR, M+ and M− operate on an in-memory register. AC preserves memory.
- Use Left, Right, Home and End to position the caret. Hold Shift to select
  a range. Ctrl+A selects all. Backspace and
  Delete remove the selection or the adjacent character.
- Ctrl+C or Copy offers selected text or the entire readout on a Wayland
  seat with a data device. Ctrl+X cuts selected text when Copy is available. The control is inactive without that capability.

## Build and test

```sh
cargo test --locked -p finn-calculator
cargo run --locked -p finn-calculator
```

The main FinnOS repository includes `tests/check-native-calculator.sh`.
Use a non-root Linux account with Sway, wtype, grim and wl-paste installed.
The test owns a private headless seat and checks actual clipboard transfers.
The separate production calculator still needs parity checks for arithmetic
semantics, localization, accessibility and desktop integration.

Both workspaces pin the published FinnOS-SDK revision in Cargo.
Run `cargo build --locked --manifest-path rust/native-calculator/Cargo.toml`
for the review binary. After fetching dependencies, add `--offline` to build
without network access.
