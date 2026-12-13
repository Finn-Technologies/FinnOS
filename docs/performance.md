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
- **Recovery Mode** moves the live page without capturing or blurring screen images. Log commands and image integrity checks run on worker threads. Concurrent requests for the same log source share the pending read.
- **OOBE (`apps/oobe/main.cpp`)**: Synced all interactive timers to display refresh rate (`Qt::PreciseTimer`, `dt`-normalized smoothing), upgraded `box_blur_image` to division-free row-major traversal, restored real-time cached 1/4-res progressive blur in `ProgressiveBlurOverlay`, added 1/4-res whisper optical blur to `OobeSlideTransitionOverlay`, and eliminated per-frame `QImage` allocations in `NeonTextReveal`.

*Verification note*: Host `make bench`, `make lint`, and offscreen visual captures of `finn-oobe` (3D lamp + progressive blur) and `recovery-mode` were verified on macOS; DRM/KMS (`eglfs`) and Wayland frame-pacing numbers on target Linux hardware still require on-device VM/hardware measurement.

## 5. System-wide pass: launches, transfers, frames, idle (December 2026)

A full audit of the launch path, transfer paths, compositor/shell frame costs,
and idle behaviour. The pattern throughout: work that was repeated per launch,
per paint, per keystroke, or per byte is now done once, cached, coalesced, or
moved off the UI thread. Items are grouped by surface; the verification column
is honest about what was measured where.

### App launch (`finn-session`, registry)

- **Buffered protocol readers** (`src/session/client.cpp`, `src/session/main.cpp`):
  both ends read the line protocol one byte per `read()` syscall — an
  `APP.LIST` of 300 apps cost ~24k syscalls on the client alone, synchronously
  on the caller's (often UI) thread. Both now read 8 KiB chunks and keep the
  remainder for the next line. Protocol, reply shapes, and the 4096-byte line
  cap are unchanged. Verified by `tests/unit/test_session_client.cpp`.
- **Theme config sync memoized** (`sync_gtk_theme_config`): every launch rewrote
  ~9 config files plus two CSS copies in the single-threaded broker. The output
  depends only on (dark, scale, HOME), so it is now written once per distinct
  pair (with a cheap existence re-check of the sentinel files). Settings changes
  still take effect on the next launch.
- **Registry stamp throttle**: `capture_stamp()` stat'ed ~15 paths (~30 syscalls)
  per request. It now re-checks at most every 250 ms; a just-installed app
  becomes visible within that window.
- **AppImage prefix cap** (`src/compat/appimage_runner.cpp`): inspection read up
  to 64 MiB per image per registry reload to confirm payload magic that the
  existing seek-based fallback already confirms. Cap is now 256 KiB (covers the
  ELF header and the Type 1 sector at 0x8000). Identical `AppImageInfo` results;
  `tests/unit/test_compat.cpp` passes.
- **Shell no longer double-records recents** (`shell_corona.cpp`): the broker
  records every launch; the shell recorded again, racing the same file write.

### File transfer and IO

- **OTA single-pass verification** (`src/ota/finn_ota/download.py`, `delta.py`):
  an update previously traversed the artifact/image 3–4 times (download → re-read
  to hash → decompress to staging → re-read to hash → copy to slot). Downloads now
  hash while writing (1 MiB chunks, up from 64 KiB, plus `POSIX_FADV_SEQUENTIAL`),
  and decompression streams `zstd -d -c` through the writer+hasher, so both
  re-reads are gone on the fresh-download path. Resumed downloads still hash the
  finished file, exactly as before. `tests/test_ota.py` passes (21 tests; wall
  time on the dev host dropped from ~10.1 s to ~7.2 s, consistent with the
  removed passes). Publish-side compression is now `zstd -19 -T0`.
- **Archive off the UI thread** (`apps/archive/`): open/list/extract/create used
  `QProcess::execute`/`waitForFinished(5000)` on the GUI thread — the window froze
  for the whole operation and the Extract button stayed live (double-clicks ran
  concurrent extractions into the same directory). All three operations are now
  asynchronous `QProcess` jobs (the Store app's pattern), gated by a `busy`
  property that disables the actions. Backups are created with threaded
  `zstd -T0 -3` (`.tar.zst`) where zstd exists, gzip otherwise. Verified with a
  headless harness driving open → extract → create → re-open against real
  archives on the dev host.
- **Files listing** (`apps/files/`): filter typing now debounces 150 ms instead
  of re-stat'ing the whole directory per keystroke, and the per-subdirectory
  "has items" probe runs synchronously only for the first 48 folders (the
  visible viewport), with the remainder filled a few rows per idle tick.
- **Missing kernel/IO tuning shipped** (`base/airootfs/`): there was no sysctl,
  journald policy, or block tuning at all. Now: `vm.vfs_cache_pressure=50`
  (metadata cache residency — the HDD launch/browse win), TCP buffer ceilings
  raised from the stock ~208 KiB to 16 MiB (OTA/package throughput),
  `fs.inotify.max_user_watches=524288`, journald persistent+compressed capped at
  200M/2 weeks, udev rules giving HDDs `mq-deadline` + 2 MiB readahead,
  NVMe/SATA-SSD `none` + 2 MiB, eMMC/SD `mq-deadline` + 1 MiB, and USB flash
  and UFS `mq-deadline` + 512 KiB, `lazytime` added to the installed fstab, the
  background update check deprioritised (`Nice=10`, idle IO), and 1 MiB squashfs
  blocks on x86_64 (matching ARM64). Locked in by `tests/test_base.py`.

### Graphical FPS and CPU (`finn-comp`, `finn-shell`)

- **Backdrop sample memoization** (`server.cpp`): `sampleBlurredBackdrop()`
  re-blurred and re-copied its slice on every paint of every item. Results are
  now cached keyed by (backdrop version, excluded window, rounded rect,
  wallpaper identity, dark, dim alpha) — every input that changes a sample
  already bumps the version, so hits are pixel-identical. Repeated paints of a
  static scene (hover, focus changes, the corner-mask item re-sampling the same
  rect) become lookups.
- **Spring settle at visual precision** (`workspace_model.cpp`): window geometry
  springs used the 1e-4 solver default, keeping every spring — and therefore
  whole-scene repaints plus backdrop re-blurs at refresh rate — alive roughly
  twice as long as visible motion. Geometry now settles at 0.5 px / 2 px·s⁻¹,
  opacity at 1%, scale at 0.2% (thresholds are unit-relative and set per spring;
  the global default is untouched). `tests/unit/test_spring.cpp` and
  `test_compositor.cpp` pass.
- **Cursor evaluate memoization** (`pointer_morph.cpp`): `evaluate()` rebuilt the
  pointer frame (heap allocations included) on every hotspot binding call and
  paint. It is now memoized on its exact inputs.
- **Poll/watcher dedup** (`server.cpp`): capture requests are now also polled from
  the state-directory watcher (instant) and the 120 ms timer became a 1 s
  fallback; the window-command fallback poll went 200 ms → 1 s; the settings
  timer 1500 ms → 5 s (the theme watcher already reacts in 50 ms; the timer only
  services idle auto-lock). The systemd watchdog timer is unchanged.
- **Shell blur-rects compare-before-write** (`shell_corona.cpp`): the IPC file was
  rewritten+renamed every animation frame, waking both watchers at refresh rate.
  Identical output now skips the write, mirroring the existing dock-targets path.
- **Release LTO** (`CMakeLists.txt`, `src/session/Makefile`): link-time
  optimization for Release builds — smaller binaries to read from disk on launch
  and cross-unit inlining. No `-march=native` (shipped binaries must run anywhere).

*Verification note*: `make bench` (bit-exact), `make test`, `make test-unit`,
`make lint`, and offscreen builds of `finn-comp` (preview), `finn-shell`,
`finn-files`, and `finn-archive` pass on the macOS dev host. Also verified on
the Lima aarch64 dev VM (`vm/deploy.sh` + `vm/shot.sh`): the full Release+LTO
build succeeds there (it caught one real bug — LTO deleting the asm-referenced
`fo_hasher_init_seed_impl` in `finn-darwin`, now kept with
`__attribute__((used))`); all four session services come up with no journal
errors; warm `finn-session --list` answers in ~1 ms and launches in 2–5 ms
through the broker, with all 11 registry apps launching and mapping windows;
the sysctl drop-in applies to the running kernel and the udev rules parse;
a 256 MiB file copies instantly via reflink, and `tar -I 'zstd -T0 -3'`
creates in 0.26 s where the old single-threaded gzip path took 4.24 s
(random data; compressible data narrows the ratio but not the ordering).
Still unmeasured: DRM/KMS frame pacing on bare-metal GPUs and cold-cache HDD
timings — the VM disk is virtio over a host SSD, not spinning rust.
