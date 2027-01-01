# Rust compositor (`finn-comp-core` + `finn-comp-rs`)

This directory contains two Rust crates with zero app IDs:

1. **`finn-comp-core`** (`rust/comp/`): `#![no_std]`, `#![forbid(unsafe_code)]`
   policy and rendering-math crate with zero external dependencies:
   - Eight-layer `SceneLayer` stack and `hit_test` matching
     `src/comp/core/scene_stack.hpp` and `CompositorServer::hitTestWindowAt`.
   - `spring`: critically damped closed-form motion with a rational approximation
     for exponential decay, plus a substepped integrator for custom springs
     (`SpringConfig::WINDOW`, `SNAPPY`, `WORKSPACE`) and `WindowMotion` for
     open/close/minimize/restore/move/resize/workspace-slide animations.
   - `blur`: slice-based quarter-res 3-pass radius-4 box blur (matching Figma
     `blur_glass = 35`, `sigma ~= 4.47` sampled px / `17.9` screen px),
     fixed-point premultiplied saturation boost (`312 / 256 ~= 1.22x`), 4x4
     downsampler, and antialiased rounded-rect frosted glass compositing.
2. **`finn-comp-rs`** (`rust/comp/daemon/`): pure-Rust headless / UNIX-socket
   Wayland compositor daemon:
   - Uses `finn-comp-core::SceneLayer` as the single Z-order and hit-test stack.
   - Implements pure-Rust Wayland wire framing (including `SCM_RIGHTS` fd passing
     and `SO_PEERCRED` peer checks) with zero C-header dependencies.
   - Advertises `wl_compositor`, `wl_shm`, `wl_seat`, `wl_output`,
     `xdg_wm_base`, `zwlr_layer_shell_v1`, and `finn_desktop_v1` (matching
     `src/protocol/finn-desktop-v1.xml`, including `memfd_create` RGB32
     frame capture and `/run/finn/login-user` authorization checks).
   - Copies committed ARGB8888 and XRGB8888 shared-memory buffers before
     sending `wl_buffer.release`. The headless renderer scales the copied pixels
     to the animated window rectangle. Buffer transforms, damage tracking and
     hardware scanout remain unsupported.
   - Reads `/run/finn/state/blur-rects.tsv` and `/run/finn/state/window-cmd`
     (plus `session-lock`/`unlock`), writes `/run/finn/state/windows.tsv`
     atomically. `workspace N` selects a zero-based workspace. `close ID`
     requests xdg_toplevel.close and leaves unsaved data decisions to the client.
     See [desktop verification](../../docs/desktop-motion.md).
   - Wraps `finn_comp_core::blur` in `BlurCache` keyed by scene version and
     crop bounds so static frames hit cache with ~0% extra CPU.

## Running tests

From the repository root:

```sh
cargo test --offline --manifest-path rust/Cargo.toml -p finn-comp-core -p finn-comp-rs
```

## Backend status (honest host vs target hardware matrix)

| Capability | Status |
| :--- | :--- |
| `finn-comp-core` (`SceneLayer`, `hit_test`, `spring`, `blur`) | Compiled & unit-tested on host (`#![no_std]`) |
| `finn-comp-rs` headless / UNIX-socket Wayland wire server | Compiled & integration-tested on host |
| `finn_desktop_v1` (`check`, `state`, `capture`, `focus`, `pointer`, `key`) | Compiled & integration-tested over `UnixStream` + `SCM_RIGHTS` |
| `blur-rects.tsv`, `window-cmd`, `windows.tsv`, `session-lock`/`unlock` | Compiled & unit-tested on host |
| Bare-metal DRM/KMS/GBM presentation, `libseat`, `libinput` hardware input | **Not yet implemented / gated behind `drm-backend`**: host lacks `libdrm-devel`, `libgbm-devel`, `libseat-devel`, and `libinput-devel` headers; passing `--drm` returns an explicit `Unsupported` error |
| EGL/GLESv2 hardware shader blur, `xdg_popup`, `wl_subcompositor`, XWayland, `ext-session-lock-v1` wire interface | **Not yet implemented** (C++ `finn-comp` remains the active graphical compositor) |

## Scene invariants

Supply a bottom-to-top snapshot in logical output coordinates. Resolve the
fullscreen frame from the actual output, and supply the resolved xdg window
geometry or destination rectangle as content. The title height uses frame
units. Input rectangles use surface-local units. An empty mask passes all
client-area clicks through. A missing mask accepts the whole client area.

Only the compositor may assign a verified session lock surface or set lock
state. While locked, a miss must discard the event. Remove lock surfaces on
unlock. Drawing and hit testing compare layer, focus and stack position in
that order. Focused toplevels move to the front of their layer. Closing,
minimizing or switching desktops restores the last visible toplevel on
the destination desktop. Overlay input masks remain independent of focus.

### Comparing glass performance

From the repository root, run `tests/bench-rust-glass.sh [baseline-revision]`.
The default baseline is 2be9c33. It compiles both implementations into one
optimized test program, asserts identical pixels and alternates execution
order over 15 rounds. The measurements cover CPU math only. They exclude
Wayland transport, presentation, input and scheduling delays in a real desktop.

### CPU backdrop cache

Run `tests/bench-backdrop.sh [baseline-revision]` to compare the Rust daemon's
cache on the same core blur functions. A new scene version forces each miss.
The script times sampling and blending separately on a 1920×1080 frame, prints
the median of 64 iterations and compares the resulting pixel files byte for byte.
The daemon downsamples only the crop and its blur margin, blends directly into
strided output rows and evicts the least recently used entry at capacity.
Recycled pixels outside the active cache are bounded to 2 MiB.

The headless compositor embeds both WebP desktop fills. On a size or theme
change it centre-crops the selected fill, keeps the full-resolution desktop
for presentation and downsamples the same pixels for the blur cache.
A decode failure reports an error and falls back to the original gradient.
Single-panel and wallpaper-only captures skip the extra scene copy. Multiple
panels over windows sample the same unmodified scene.

### Shared memory snapshots

Run `tests/bench-rust-shm.sh e375b8c` with the locked bytemuck crate cached.
The script compares the same packed ARGB and padded XRGB inputs, verifies
pixel equality and reports median time per snapshot over 21 alternating
rounds of 20 operations after warm-up. It uses a cached file and positional
reads. It excludes drawing, presentation and GPU upload.
