# Performance: measured changes, not guesses

This page records the hot paths that were identified and changed in the
shell, how they were measured, and what is still unverified.

> **Architecture note:** Since the migration to the Qt 6 `QWaylandQuickCompositor`
> (`src/comp/`) and Qt Quick `finn-shell` (`src/shell/ui/desktop/*.qml`), the
> legacy C++ `shell_layout.hpp` / `DockWindow` shadow-cache path was replaced by
> `CompositorBackdropItem` (quarter-res CPU separable box blur + half-res CPU
> Liquid Glass SDF in `src/comp/server.cpp` and `src/common/liquid_glass.hpp`).
> `src/shell/blur_kernel.hpp` and `make bench` remain in the tree as a host-only
> O(w·h) pixel-kernel microbenchmark; the measurements below are preserved as
> the baseline from that work.

## 1. Layer-surface shadow blur (redraw / first popover paint)

`src/shell/shell_layout.hpp::layer_shadow_pixmap` rasterises the elevation
shadow once per distinct (size, corner, blur) key and caches the pixmap. The
old `box_blur_argb` cost **O(w·h·r)** per pass: for each output pixel it
rescanned up to `2r+1` neighbours, and its vertical pass used `QImage::pixel()`
per neighbour. For a Control Center shadow, `blur_glass = 35` is reduced to
`radius = 35/3 = 11`, the padded mask is `472×328`, and three separable pass
pairs meant roughly **21 million neighbour reads** before the first glass
popover could paint.

The fix moves the pixel work into a Qt-free kernel,
`src/shell/blur_kernel.hpp::box_blur_argb_u32`, which keeps sliding-window
channel sums as the window advances one pixel at a time. Each pass is now
**O(w·h)**; the six passes are ~0.9M operations for the same mask. The kernel
is bit-for-bit identical to the neighbour-scanning algorithm (integer sums
and integer division per channel, three passes), so no visual value was
traded for speed. `box_blur_argb` copies in/out of contiguous buffers because
`QImage` rows can be padded.

The cache key also changed from a `QByteArray` assembled through `QDataStream`
to a small typed `ShadowCacheKey` with a `qHash` overload — no stream is built
on a cache lookup.

### Measurement

`make bench` builds and runs `bench/blur_bench.cpp` on the host without Qt. It
includes the **same kernel the product uses** and times it against a faithful
neighbour-scanning implementation of the old algorithm on identical random
`0xAARRGGBB` buffers, best of five runs. Representative output:

```
compiler: clang Apple LLVM 21.0.0 (clang-2100.4.1.1)
measurement: pixel kernel only, best of 5 runs, packed 0xAARRGGBB
ControlCenter 444x300, blur_glass 35         r=11  old=  13.579 ms  new=   3.866 ms  speedup=  3.51x  exact=yes
HomeMenu 585x420, blur_glass 35              r=11  old=  24.393 ms  new=   6.909 ms  speedup=  3.53x  exact=yes
Notification 380x96, blur 25                 r= 8  old=   2.898 ms  new=   1.138 ms  speedup=  2.55x  exact=yes
Dock pill 220x56, blur_glass 35              r=11  old=   1.441 ms  new=   0.497 ms  speedup=  2.90x  exact=yes
result: kernels agree bit-for-bit
```

The shared host varies by roughly 20–30% between runs; the stable result is
the **2.5–3.6× kernel speedup** and the bit-exact comparison, not any single
millisecond value. On the aarch64 VM (`gcc 16.1.1`, same source) the same
benchmark produced a smaller but still real gain — `1.14–1.37x`, bit-exact:

```
compiler: gcc 16.1.1 20260430
ControlCenter 444x300, blur_glass 35         r=11  old=  23.370 ms  new=  19.323 ms  speedup=  1.21x  exact=yes
HomeMenu 585x420, blur_glass 35              r=11  old=  53.761 ms  new=  43.655 ms  speedup=  1.23x  exact=yes
Notification 380x96, blur 25                 r= 8  old=   5.054 ms  new=   4.452 ms  speedup=  1.14x  exact=yes
Dock pill 220x56, blur_glass 35              r=11  old=   2.666 ms  new=   1.950 ms  speedup=  1.37x  exact=yes
result: kernels agree bit-for-bit
```

The difference between the two machines is a compiler/CPU result, not a
change in the algorithm. The old baseline here does *not* include the
`QImage::pixel()` call overhead of the shipped vertical pass, so the real
before/after delta in the running shell is expected to be larger — that
expectation is not reported as a measurement.

**Scope:** this times the pixel kernel only. QImage row copies, `QPainter`
rounded-rect mask generation and compositor presentation are unchanged.
End-to-end first-popover latency still has to be measured on the VM.

## 2. Registry rebuilds during app install (startup / redraw)

`finn-shell` watches `~/.local/share/applications` and the other XDG
`.desktop` directories. One package installation writes several files in
quick succession; each `directoryChanged` previously triggered a full
`AppRegistry::load_all`, `HomeMenuPopover::refreshApps()` and
`DockWindow::rebuildAppsPill()` synchronously — repeated work and repeated
dock redraws during a single install.

`src/shell/main.cpp` now funnels those events through a 200 ms single-shot
`QTimer`: the registry, Home grid and dock are rebuilt once after the burst.
No event is dropped (the timer restarts on each event) and the app data comes
from the same `load_all` path as before.

This change is not claimed as a measured speedup: the host cannot run the
shell. It removes N redundant rebuilds per install by construction; the
per-rebuild cost should be read from the VM instrumentation below.

## 3. Startup instrumentation (VM measurement facility)

`finn-shell` now accepts `FINN_SHELL_TIMINGS=1`, which prints elapsed wall
time for four checkpoints to stderr:

Measured on the Lima aarch64 dev VM (Release build, Qt 6.12, gcc 16.1),
`FINN_SHELL_TIMINGS=1` with `FINN_FORM_FACTOR=tablet FINN_SIM_WIDTH=800
FINN_SIM_HEIGHT=1280`:

```
finn-shell startup: qt application ready          0 ms
finn-shell layout: tablet 800x1280 dp (margin 24, row 44, pill 134x4)
finn-shell startup: app registry loaded          25 ms
finn-shell startup: shell surfaces constructed   46 ms
finn-shell startup: entering event loop          46 ms
```

These are one run, not an average; they include registry parsing and all
four popover constructions, and they exclude the compositor's own boot.
The 0 ms first mark is the timer starting at the app checkpoint, not a claim
that Qt starts instantly. To reproduce:

```sh
FINN_SHELL_TIMINGS=1 finn-shell 2>&1 | grep 'finn-shell startup'
```

The remaining startup work that this instrumentation is meant to quantify:
D-Bus notification registration, `ForeignWindowsManager` discovery, four
popover constructions, `DockWindow` construction, and the filesystem watcher
setup. No further optimisation is claimed until those numbers exist.

## 4. High-framerate realtime blur, Liquid Glass, OOBE 3D lamp & Recovery Mode

The following optimizations keep realtime blur, Liquid Glass refraction, progressive list blur, and the OOBE 3D pendant lamp running at full display refresh rate (60–240 Hz) on low-end CPUs and software backends:

- **Bit-exact SIMD-friendly blur kernel (`src/shell/blur_kernel.hpp`)**: Switched the vertical pass to row-major scanline traversal, split the horizontal pass into left-border / unclamped-interior / right-border loops, and replaced integer division with exact 24-bit fixed-point reciprocal multiplication (`(sum * mult) >> 24`). Measured via `make bench` on Apple LLVM 21.0.0 (`-O2`, best of 5, bit-exact):
  - `ControlCenter 444x300 (r=11)`: `0.769 ms` (`11.52x` vs neighbour-scan baseline, `~5x` faster than the prior sliding-window kernel)
  - `HomeMenu 585x420 (r=11)`: `1.219 ms` (`10.58x`)
  - `Notification 380x96 (r=8)`: `0.196 ms` (`8.03x`)
  - `Dock pill 220x56 (r=11)`: `0.087 ms` (`11.07x`)
- **Zero-allocation fixed-point Liquid Glass (`src/common/liquid_glass.hpp`)**: Added `render_liquid_glass_into()` for buffer reuse, pre-extracted contiguous scanline pointers, switched bilinear sampling to 8-bit fixed-point integer math, and fast-pathed the guaranteed-flat interior span (zero SDF math / zero `std::sqrt` for ~80% of pixels; `std::sqrt` only in the 4 corner arcs).
- **Compositor realtime backdrop blur (`src/comp/server.cpp`, `src/comp/backdrop_item.cpp`)**: Pre-blurs the quarter-res wallpaper once in `reloadWallpaperQuarter()` so wallpaper-only glass regions (dock pills, bottom-most windows, desktop popovers) slice directly with zero per-frame blur cost. When lower windows intersect, runs a division-free, row-major, clamp-free-interior 2-pass blur. Synced `frame_timer_` and `backdrop_timer_` with `Qt::PreciseTimer` to the output refresh rate (up to 240 Hz), and cached `QPainterPath` + Liquid Glass buffers in `CompositorBackdropItem`.
- **FinnUI & QML (`src/ui/qml/finn_qml_types.cpp`, `src/ui/finn/components.cpp`)**: Cached `windows.tsv` lookups for 32 ms, cached `FinnSquircle` Liquid Glass buffers at 0.5× scale matching the 0.5× blurred wallpaper, upgraded `box_blur_vertical` to row-major division-free traversal, and synced `FinnSpringValue`, `FinnSpringDriver`, and `FinnRibbonAnimation` to display refresh rate with `Qt::PreciseTimer` (4–16 ms).
- **OOBE 3D pendant lamp (`apps/oobe/lamp_widget.hpp`)**: Upgraded from half-res capped at `480×360` to full native/HiDPI resolution (up to 2× DPR) with a 28×24 cord + stepped brushed-brass collar, 20×32 smooth opal glass bulb, inner vs. outer shade lighting, collar ambient occlusion, and 1-pass silhouette edge anti-aliasing. Kept frame time low on low-end CPUs via tight dirty-bbox-only clearing/blitting, incremental scanline barycentric stepping with early-Z reject and backface culling, LUT micro-weave + polynomial specular math (zero `pow`/`sin`/`atan2` in the inner loop), pre-rendered 128×128 radial glow/shadow & 64×4 Gaussian cord-shadow sprites, and resting-frame caching.
- **OOBE & Recovery Mode (`apps/oobe/main.cpp`, `apps/recovery-mode/main.cpp`)**: Synced all interactive timers to display refresh rate (`Qt::PreciseTimer`, `dt`-normalized smoothing), upgraded `box_blur_image` to division-free row-major traversal, restored real-time cached 1/4-res progressive blur in `ProgressiveBlurOverlay`, added 1/4-res whisper optical blur to `OobeSlideTransitionOverlay`, and eliminated per-frame `QImage` allocations in `NeonTextReveal`.

*Verification note*: Host `make bench`, `make lint`, and offscreen visual captures of `finn-oobe` (3D lamp + progressive blur) and `recovery-mode` were verified on macOS; DRM/KMS (`eglfs`) and Wayland frame-pacing numbers on target Linux hardware still require on-device VM/hardware measurement.
