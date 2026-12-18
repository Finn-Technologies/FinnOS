# Calculator (`finn-calculator`)

Standalone FinnOS glass calculator built on `finn-ui` (`GlassWindow`, `WindowControlsPill`, `finn_ui::spring`, live dark/light + accent + reduced-motion updates) and `gtk 0.18`.

## Features

- Compact `380×540` `GlassWindow` (`r=12`) expanding cleanly to `560×540` with the Scientific drawer
- Crisp Fixel Display readout (`36px–44px` auto-scaling), previous expression subtitle, Copy button, and collapsible History drawer
- Custom Cairo-drawn tactile rounded-12px buttons with spring press animation (`Spring::press`), clean white/slate digit tiles, and `#FF7A00` operator / `=` accents
- Safe recursive-descent expression parser (no `eval`) supporting `+`, `-`, `×`, `÷`, `^`, `%`, `!`, parentheses, `pi`/`π`, `e`, `sin`, `cos`, `tan`, `asin`, `acos`, `atan`, `sqrt`, `ln`, `log`, `abs`, and `pow(a, b)`
- Radians / Degrees toggle and full keyboard input

## Build & Test

```sh
cargo test --manifest-path Cargo.toml
cargo build --release
```
