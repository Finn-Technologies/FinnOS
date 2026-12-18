# Rust scene policy

Run `cargo test --offline --manifest-path rust/comp/Cargo.toml` from the repository root.
This library ports the eight layers in `src/comp/core/scene_stack.hpp` and the
window selection logic in `CompositorServer::hitTestWindowAt`. The running
compositor still uses C++.

Supply a bottom-to-top snapshot in logical output coordinates. Resolve the
fullscreen frame from the actual output, and supply the resolved xdg window
geometry or destination rectangle as content. The title height uses frame
units. Input rectangles use surface-local units. An empty mask passes all
client-area clicks through. A missing mask accepts the whole client area.

Only the compositor may assign a verified session lock surface or set lock
state. While locked, a miss must discard the event. Remove lock surfaces on
unlock. Within each layer, focus adds 500 positions as in the original model.
Priority compares layers first so even a large stack cannot cross a layer
boundary. Rendering and input must share this order when the library is wired
into the compositor.
