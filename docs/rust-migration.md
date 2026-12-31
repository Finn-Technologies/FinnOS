# Rust migration and verification

## Resume the ecosystem migration here

Read AGENTS.md first. Fetch each main and preserve newer changes. The companion
revisions are SDK `ccb9753`, Settings `5c80365`, Calculator `e878805` and
System UI `daab4de` (terminal only). Keep the production registry and
components.lock intact until each replacement passes installed tests.

- [x] Native Settings now shows read-only link state and addresses, refresh
  and paging. Calculator supports caret movement, Shift selection, replacement,
  cut and a revised keypad. The VTE preview uses Ctrl+Shift+C/V.
  Host locked client tests, strict targeted Clippy and frozen export builds
  passed. The earlier host suite ran 642 tests with 40 skips.
- [x] ARM64 Linux review build passed 283 Rust tests with one ignored.
  Separate GTK shell input passed with US and German layouts. Sway tests
  verified Calculator selection and clipboard transfers to an independent
  reader and focused VTE, including cleanup. Light and dark region checks
  passed. Repeat on the published revisions after the SDK pin change.
- [ ] First reproduce the installed ARM64 compositor fault below with symbols.
  Test each registry app alone and together, including Elaris and Xwayland.
  Check GPU initialization, fonts, automount, missing NetworkManager and
  interactive setup. Complete x86_64 builds and run clean installs on both
  architectures. Virtual outputs and firmware handoff checks cover only
  part of the installed system.
- [ ] Use the Desktop page in Figma as the shared visual reference. Compare
  each implemented screen with its corresponding frame at the same size
  and scale. Check spacing, type, icons, wallpaper, blur and colors side
  by side. Record the app, system, theme, state and any differences. Keep
  existing FinnOS features, SDK styling and motion. Where available, use
  the closest macOS application to check interactions and shortcuts.
  Verify launch paths as well as direct runs before declaring parity.
- [ ] Finish every row in [Remaining parity gates](#remaining-parity-gates),
  including the Rust compositor, shell, SDK, all Settings pages and apps,
  session, hardware, services, tools, boot and compatibility layers. Use
  disposable disks for installer, first boot, updates, rollback and recovery.
  Preserve security boundaries and regression fixes. Measure launch, frames,
  animations and memory against the previous runs. Sync standalone and
  integrated repos at each verified milestone. Switch production builds,
  packaging and registry one component at a time. Remove obsolete Finn-owned
  C++, Qt, QML and GTK code only after parity and regression tests on fresh
  ARM64 and x86_64 installations. Retain external runtime dependencies.

## Linux review after the SDK pin change

At `8a72b4c`, the default Rust members pass on Debian x86_64 with Rust
1.85.1, but a native build stops before compilation. The locked image and
libloading versions require at least 1.88 and wayland-protocols requires
1.86. Use current stable Rust for the full review. The native preference
writer also uses stable file locking. Keep Cargo.lock unchanged.

- [x] Rust 1.101.0 built the x86_64 debug bundle. The workspace excluding
  `finn-terminal` passed 250 tests with one ignored. Fetching the pinned
  libghostty-vt release for that separate app returned HTTP 403. The ignored
  GTK/VTE shell test passed separately with US and German layouts.
  Calculator transfers to the independent reader and focused VTE passed,
  as did selection, replacement, cut and scientific resizing under Sway.
- [x] On a busy debug build, the search field gained focus before the
  filtered list was presented. A changed JPEG alone accepted the wrong
  frame. The Wayland review now checks the affected regions with Pillow
  before saving the frames. On x86_64 the light and dark checks passed at
  1× in debug and at both 1× and 2× in release. These are virtual output
  checks. No direct macOS comparison was available on this host.
- [x] Under QEMU user mode on x86_64, 68 AArch64 tests passed across
  `finn-native`, `finn-settings-native`, `finn-calculator` and `finn-comp-rs`.
  These tests do not exercise an installed Qt session or a GPU.
- [ ] Separate x86_64 Release failures with Qt 6.8.2 and GCC 14.2 remain.
  `ninja -C build -k0 finn-store finn-darwin` fails at the QByteArray to
  string_view conversions in `apps/store/store_controller.cpp` (438, 461)
  and an inline assembly constraint at `src/darwin/swiftui/foundation_overlay.cpp`
  (54) during LTO. Both are outside the native review bundle.

### Native review package

Build with `bash vm/native-review.sh build/native-review release` in
a clean Linux checkout. For an independent check, give `CARGO_TARGET_DIR`
a fresh directory. The script builds the compositor, MCP and user broker first,
then Settings and Calculator together. Cargo otherwise enables the
tools' extra SVG text and embedded image features in the two clients.
Keep the SDK preferences feature on when comparing clients. Check the
icon inputs in both native `.d` files if the artwork changes.

On Linux x86_64 with Rust 1.101.0, both packaged clients matched a
separate client build byte for byte. The 36 distinct SVG inputs had
no SVG text or image elements. Settings went from 6,731,560 to
6,186,608 bytes and Calculator from 4,867,960 to 4,324,016. These
are release file sizes. Measure memory and frame timing separately.
The compositor matched exactly. MCP grew by 16 bytes and kept the
same diagnostic mismatch described below. A fresh ARM64 cross-build
reproduced both ARM64 clients and the compositor. The two ARM64 MCP
builds failed the same wording check under QEMU user mode.

Check the extracted package with `sha256sum -c SHA256SUMS` and the
light and dark commands in its README. The two x86_64 release
builds agreed on all 80 window records at 1× and 2×. Of 80 pairs, 48
matched exactly and 32 differed only around the live RAM and free
storage readings on About. The debug package passed the 1× checks.

For a live image, check the test environment first. The capture checks
need Pillow. For the separate GTK Terminal preview, check that GTK 3
VTE and its shared library dependencies load. Run as an ordinary user
with an interactive login shell such as `/bin/bash`. VTE looks up the
account's configured shell. A service account with `nologin` cannot
run the sentinel, even with `SHELL` set.

An independent ARM64 run on the FinnOS v0.0.3 live image under KVM
needed VTE 0.84.0 with `libsimdutf.so.24` and Pillow 12.1.1 supplied
separately. Settings and Calculator passed at 1× and 2× in both
themes. The GTK Terminal kept the shell after canceling Close All and
hovering Close. Those checks used the private software compositor.
Installed DRM and general popup behavior need separate tests.

## Qt shared-memory regression

The original native Settings and Calculator clients could exit during a
second presentation against Qt 6.8.2. A Wayland trace showed the client
growing a shared pool and immediately creating a buffer beyond its previous
end. Qt rejected the request with `invalid width, height or stride`. This
was a **client protocol error**. The compositor remained alive. The cause
of the installed ARM64 compositor crash remains unknown.

Each native buffer now has a fixed pool sized for one aligned slot. The
client waits for release before reusing a slot and checks the aligned size
against the Wayland signed size limit. To test with local Linux builds,
use an unprivileged account and the Qt compositor built from this source.

```sh
python3 tests/check-native-wayland.py rust/target/release \
    --qt-compositor build/src/comp/finn-comp --cycles 30
```

The test uses a temporary home, a private socket and Qt software rendering.
It alternates abrupt disconnects after submission with a theme change and
a check for new frame callbacks from both application surfaces. A fresh
Settings client must still receive its callback at the end. This exercises
teardown without signing in, starting Xwayland or using a physical GPU.

On x86_64 Linux and on AArch64 under QEMU user mode, the original
clients failed on the first cycle. Rebuilt clients and the matching
architecture's Qt compositor passed 30 cycles on x86_64 and 12 on
emulated AArch64, including the final callback. The packaged x86_64
review clients also passed 12 cycles. The focused Rust test sets passed
on both targets (46 on x86_64 and 69 including the AArch64 compositor
tests). A symbolized trace from an installed ARM64 session is still
needed to investigate the separate server failure.

### Concurrent Qt clients

For a larger teardown test, append `--qt-pairs 6 --live-scale` and
use `--cycles 2` in the Qt command above. Each cycle starts six
Settings and six Calculator processes on the same private socket.
The default remains one pair. Each process has its own trace.
On timeout the report identifies which clients are still missing
a fractional scale preference or a frame. With two silent stand-ins
and two real Settings windows, it identified both missing Calculator
frames and neither Settings window.

An early run passed, but under concurrent emulation the original
45-second group deadline expired on the last submission of cycle two.
Other runs timed out before the first group of callbacks or at 175%.
None recorded a server exit. The test now tracks each client's scale,
submission and callback separately. For multiple pairs it allows 45
seconds for the next client to finish each phase. A change in the log
alone cannot extend the deadline. The single-pair deadline is unchanged.
One loaded AArch64 run took 49.3 seconds to deliver the first twelve
frames. These are test timeouts and software timings. Measure display
latency on hardware.

On Linux x86_64 and QEMU user-mode AArch64, Qt 6.8.2 delivered all
120 callbacks following the ten scale changes in the first cycle.
All twelve clients repainted after the theme change. The second
cycle disconnected after submission, and a new Settings window
still received its first frame. Both targets also passed the default
pair count for two cycles. The extracted x86_64 review bundle passed
three twelve-client cycles with live scaling.

This covers concurrent surfaces from two native applications. The
installed crash involved a different mix of applications. Repeat
with the full registry, Xwayland, hardware rendering and a symbolized
compositor on the affected system.

### Wayland pixel order

The renderer supplies premultiplied RGBA bytes. An advertised
`wl_shm` ABGR8888 format lets little-endian clients copy those bytes
directly. Until that announcement, and on other byte orders, they
pack each pixel as a native ARGB word. Opaque formats would lose the
rounded corners. No extra round trip is required. A change of format
retires the old buffers just like a resize. Each new buffer still
has its own fixed pool and waits for release before reuse.

To compare builds, run Settings with `--page=appearance` and start
Calculator in a separate test window. Use `WAYLAND_DEBUG=client` on
the private display, with no personal input. Match the application's
`wl_shm_pool.create_buffer` calls to the advertised formats. Format
0 is ARGB8888 and 875708993 is ABGR8888. Compare the settled client
regions, including accent colors, rounded corners and translucent edges.
Exercise the fallback with
`python3 tests/check-native-wayland.py BIN_DIR OUT --contrast-fixture`
and repeat in a new directory with `--dark --scale 2`.

The release clients matched `de5666f` in 34 settled frame comparisons.
On x86_64 and emulated AArch64, Qt 6.8.2 offscreen and the private
Rust compositor advertised only ARGB8888 and XRGB8888. Traces showed
ARGB8888 on both. Qt captured light and dark Appearance and Calculator.
The Rust review captured five contrast states in light at 1× and dark
at 2×. Headless Sway advertised ABGR8888 and Settings used
it on both targets at 360×480, 645×480, 800×500 and 1152×720.

When running an uninstalled Qt compositor outside the source root,
set `FINN_ICON_DIR` to the checkout's absolute `assets/icons` path.
With the default lookup the offscreen process reported missing window
icons. Setting the path cleared those warnings. All six Qt captures
were unchanged, and the packaged x86_64 clients passed 12 paired
disconnects with live scaling. Qt used the software backend throughout.

Two early 2× captures showed why a successful save is insufficient.
Calculator could still show a scaled first buffer, and Settings could
still show the switch in its previous state after Space. The fixture
now waits for stable reference frames and checks the switch and palette
against the matching pointer result after Space and Enter.

For a separate Sway run, enable `FINN_TEST_PRIMARY=1`,
`FINN_TEST_IME=1`, `FINN_TEST_OUTPUT=1` and `FINN_TEST_NOTO=1` with
`bash tests/check-native-calculator.sh CALCULATOR OUT SETTINGS`.
The packaged x86_64 clients and emulated AArch64 builds each passed
26 interaction checks with `LANG=de_DE.UTF-8`. All 125 captured PNGs
matched across architectures. The tests use virtual seats and a
software renderer.

### Repainting a released ABGR buffer

A compositor can keep the front buffer until the next commit. Comparing
the new pixels with an arbitrary free slot can then miss changes. For
example, after drawing a hover in a second slot, drawing the original
view in the first slot must erase that hover on screen.

The integrated SDK tracks a bounding rectangle of pending changes for
each slot. Before drawing over the client's last image, it dispatches
queued releases without waiting. It prefers an up-to-date slot. If the
available slot is behind, it copies the pending part from the retained
image. It never reads or writes a busy buffer and keeps no extra frame.
On presentation it skips matching rows and trims matching 16-pixel
blocks from both ends of the remaining rows. It copies the intervening
bytes, reports one rectangle in buffer coordinates and records it
against the other slots.

New buffers, unconfirmed initial doubling, a change of size, pixel
format, scale or corner radius and any slot still behind take the full
path. ARGB and surfaces without buffer damage keep their previous full
updates. An unchanged image still commits with one pixel of damage to
keep frame callbacks running.

For a manual check, open Appearance with tracing on a private Wayland
display that advertises ABGR8888. Move across the sidebar, switch rows
and window controls and return to the original position. Repeat with
reduced motion. Look for a full first update, partial updates on hover
and a release before each buffer reuse. Resize through odd and even
widths, change scale while the app is open and toggle the theme twice.
Compare settled frames with the same sequence before this change.

On headless Sway both x86_64 and emulated AArch64 matched all 88 hover
captures per client at light 1× in German and dark 2× in Turkish. After
the initial frame the requested areas summed to 5.6–7.8% of the area
of the same number of full updates. With live resizing, themes and
scales of 1×, 1.25×, 1.5× and 2×, another 42 frames per client matched.
Every changed pixel in the settled captures fell inside the intervening
requests. All 74 new buffers started with full damage and all 327
reuses followed releases. These counts measure client requests.
Compositors can repaint a larger region.

With the x86_64 build, the unpacked x86_64 review and the emulated
AArch64 build, Qt 6.8.2 delivered another frame after six paired
disconnects. Both apps received callbacks at each of ten live scales
from 75% to 300%. The Rust compositor matched the previous ten
high-contrast captures and window lists with each build. All three
Sway runs passed the 29 interaction checks with the Qt, primary,
input method, output and font options enabled. All 150 PNGs matched
between the x86_64 builds. One differed across architectures. The
idle tiled Calculator frame showed a different hover on MR. Both
versions of that frame had already appeared before this SDK change.

Both targets passed 184 SDK, 333 integrated Settings and 17 Calculator
tests. The default Settings build passed 132 tests on x86_64. The host
suite ran 642 tests, including 26 skips.

### First buffer on a single 2× display

On a Wayland surface before version 6, the first output enter event
can arrive after the first buffer. Waiting for that event left both
clients drawing an 800×540 frame for a 1600×1080 area before
drawing again. Trace the first attached buffer on a single headless
Weston output with an 800×540 logical area. At 2×
the first frame should already have 1600×1080 pixels, a 6400-byte
stride and buffer scale 2. At 1× it should have 800×540 pixels, a
3200-byte stride and buffer scale 1.

Use the early scale only with surface versions 3 through 5, one
`wl_output`, no fractional scale manager and at least one monitor
handle. Every handle must agree on the output ID and the 2× scale.
Winit 0.30.13 sometimes lists the same monitor twice. Keep the
window's logical dimensions and fit. Start with the normal buffer
for a zero size, a dimension over 2048, a window scale other than 1
or a window already on an output. Apply the scale with the matching
buffer. At entry, use the actual display even after a change to 1×.

On x86_64 and emulated AArch64, all 16 before and after startup
traces passed the buffer and geometry checks on headless Weston.
The first full-size pixels of Calculator and Settings Appearance
matched their respective references at both scales. A separate
private Wayland server recorded each buffer's size, stride, scale
and viewport destination during five configurations per session.
The 120 sessions covered single and mixed outputs, 1× through 3×,
fractional scaling, preferred buffer scales and output changes
at entry. Across 600 frames, only the 24 expected first buffers
changed. Repeat on physical displays with live output changes,
including unplugging the launch display and moving between screens.

On scale confirmation, reuse the original pool if the compositor
has already released its buffer. Retire a busy pool as on resize.
The client can drop its mapping, and the toolkit waits for release
to destroy the Wayland buffer. Keeping that pool in the reuse list
held an extra 1600×1080 mapping in an early Calculator build.

A second test held the original buffer until the next attachment
with the same dimensions. It sampled the held pixels before release
and watched for destruction. Repeat with immediate release, then
change the logical size and scale together, keeping the pixel size
fixed. Compare the new client to the early build. For each build
the two clients, two architectures and three protocol versions
gave 12 cases per release order and 120 frames. In all 12 delayed
cases the new client retired the first buffer before the third
attachment. In all 12 early releases it reused the original.
The early build kept both pools after delayed release. On this
host a six-pair Calculator pilot at 2× found a median of 3334.5 KiB
more proportional memory than the original lower-resolution startup.
After retirement, the corresponding median difference was −2 KiB.
These pilots ran alongside other work. Use the isolated launch
measurements below to compare application timing.

On each target the integrated tests passed 175 SDK, 326 Settings
and 17 Calculator cases. The separate export passed 175 SDK and
131 Settings cases on x86_64. The private Qt compositor survived
six paired disconnects on x86_64 and four on emulated AArch64 and
returned a fresh frame on each target. The 29 interaction checks
passed on each. Each target matched 26 interaction images plus six
scheduled desktops, eight window states and 40 sidebar states
against their earlier references. The host suite passed 616 tests
and skipped 26. Installed desktop and physical GPU checks remain
open.

### Confirming a full-size first frame

At 2×, Settings and Calculator can receive the same size and scale
they already used to draw the first window. The SDK can now present
the first pixmap again once, without repeating the application paint.
The two Wayland attachments still follow the normal buffer release
rules. Reusing pixels never authorizes writing to a busy buffer.

A resize still removes all hit targets until the next paint. If the
size, mode or scale changes, the app needs output information, a read
is pending, or a separate redraw is due, the app draws a new frame.
Also check for active input, animation and menus. Check the input
at the original draw as well as at confirmation. Pointer retargeting
can clear a hover highlight while its pixels are still visible.
A quiet confirmation restores the original controls, text positions
and resize bounds, then checks the pointer and text input again.

A test server held the first buffer until the second attachment.
For surface versions 3, 4 and 5, compare the idle clients and a mode
change against `ec5d9a9`. A separate instrumented build also ran a
test client with a completed read, active controls, pending work and
display changes. It reused the first frame in nine of 36 sessions
and redrew in the other 27. All 180 frames matched a control built
in a separate target directory. An earlier shared build directory
returned a stale test executable and was excluded.

Each release target matched 60 frame and buffer comparisons against
`ec5d9a9` for the two apps. Repeat the scaling and early and delayed
release checks above. Test the first input at 800×540 and 2× with a
private Weston seat. Tap 7, click +, type 3, tap = and press Tab.
Check for 10 and visible focus. In Appearance switch to Dark, enable
high contrast, return to Light and turn high contrast off. Only the
focus outline on High contrast should differ from the initial image.
Both releases and the packaged x86_64 apps matched all 11 reference
frames and saved the same preferences as the earlier build.

For a delayed read, open Network with a test `ip` command that waits
for the initial frame. Return `enp2s0 UP 192.0.2.13/24` as soon as
the fixture receives the pixels. Waiting until PNG encoding finished
exceeded the fixture deadline on emulated AArch64. All four builds
showed the loading state and then the same address. Traces showed
three 1600×1080 attachments to one window in each run. This uses
the actual Settings client with simulated services.

The integrated suites passed 177 SDK, 326 Settings and 17 Calculator
tests per target. The default x86_64 Settings tests passed 131 cases.
The separate export passed 177 SDK and 131 Settings tests. Qt passed
six paired disconnects on x86_64 and four under AArch64 emulation
with live scaling. Both targets matched 80 earlier images. The first
emulated tiled run missed the last Calculator copy. The repeat passed
all 29 checks, as did x86_64, but both emulated runs accepted the
floating frame too early. A seat test with a delayed resize reproduced
the missed copy with both builds. The host suite passed 616 tests
and skipped 26. Installed systems, hardware presentation and mixed
displays still need testing.

### Live scaling and small windows

Offscreen Qt configured an 800×700 output at 200% as a 400×350 logical
window, below the clients' requested 360×480 minimum. General lost its last
controls, and Calculator's keys could shrink until their labels were
clipped. The SDK now fits the layout uniformly when either dimension falls
below that minimum. It keeps the compositor's buffer size and viewport,
adjusts the blur radius and maps pointer input back to the fitted controls.
The effective zoom inside a constrained window can therefore be smaller
than the preferred zoom. At or above the minimum the preference is unchanged.

Add `--live-scale` to the Qt command above to require a fractional scale
event and a subsequent frame callback from **each** client at all ten
presets from 75% to 300%. This passed on x86_64 and emulated AArch64
with 30 and 12 paired disconnects respectively after the pixel order
change. Separately, the Sway
review with Settings tiles each app at 400×350. It clicks Natural
scrolling in a temporary profile, then clicks 7 × 3 = and reads back
21 from the clipboard. Both targets passed with host Sway. Check real
multi-output moves, physical touch input and hardware presentation separately.

The clipboard can return 21 before the output has advanced past `7×`.
The idle center of the equals key looked the same in both frames.
Require the focus ring around that key and the restored fill in the
same 800×700 capture. Replaying 47 saved frames rejected the intermediate
operation and accepted the 46 completed captures.

In one later run the result was already correct and equals had focus,
but the 3 key was still highlighted. Compare the keypad rows used by
7 × 3 with their idle state as well. Replaying the paired tiled images
kept 136 settled results and rejected that extra hover frame. Six
starting frames were already invalid. Another 161 historical result
images lacked a matching idle capture and were excluded.

In the private Rust compositor, an ARM64 run at 2× captured the initial
zero before the calculation appeared. The title bar restore check
then waited for that stale image. At both scales, wait for the small
expression and the two-digit readout before taking the reference.
This tests presentation timing. The clipboard check still verifies the
value separately. Across light and dark modes at 1× and 2×, all 28
x86_64 and emulated ARM64 frame pairs matched. The initial zero and
all five intermediate inputs were rejected in each sequence.

The same review can return to About before the Sound row finishes
fading. Compare that row with its original appearance on About. When
maximizing Settings, check for the restore glyph and compare the fill
above it with the adjacent Minimize button. The pointer remains at its
original position, away from both buttons. Wait for a stable image in
both cases.

In 93 previous light and dark runs, the old checks had accepted one
Back image with a fading Sound highlight and two maximized images with
the old highlight still visible. Replaying the saved frames kept all
92 settled Back images and 91 settled maximized images. Holding any of
the three transitional frames indefinitely timed out without saving a
reference. Repeat the default Wayland review at both output scales.

Sway can report the tiled width before it presents the fitted keys.
One ARM64 run still showed a clipped equals sign at the edge of the
reference area after a second. Wait for both horizontal bars in the
center of the idle key, then keep the exact fill comparison and the
focus check after the result. Five resizes per architecture returned
21 with identical idle and restored fills. Four of the ten immediate
captures after the width change showed the wrong key. The check also
accepted the 63 saved completed references and rejected the clipped
sample and 645 earlier Settings frames.

At 2×, the floating Calculator can show a perfectly centered
equals key before the 400×350 tiled frame appears. Its 380-wide
window leaves 20 pixels of desktop on each side. Sway may already
report the new width. The seat test now checks the light background
all the way to both edges before clicking 7 × 3 =. The app ignores
presses during a resize until the new controls are painted.

To reproduce this, delay the transition from the floating window
to the tile on a private Sway seat. The checks used `ec5d9a9` and
`332433b` on x86_64 and emulated AArch64. Checking just the equals
key accepted a floating frame in 10 of 14 runs. Five runs missed
the expected result. Three recorded the clipboard after the failure
and all three read back 0. With the width check all 14 runs captured
the tile and copied 21. Replaying the saved frames rejected both
early images, accepted 33 tiled ones and kept the existing verdict
on 218 result captures. All 28 deliberately altered images failed.

The repackaged x86_64 review and the emulated AArch64 clients each
passed the 29 interactive checks. The new package contained the
same application binaries. The only changes were in the test
script and its checksum. The host suite passed 616 tests and
skipped 26.

A second race affected the idle screenshot. The last Settings pointer
position (140, 130) lands on MR in the tiled Calculator. The keypad
can appear before or after that hover. For the tiled 2× test, park the
pointer at (100, 250) before launching Calculator and return it there
after the clicks. Both captures then show the same neutral memory row.

Four x86_64 and three emulated AArch64 launches reproduced the two
earlier images. The updated seat check matched the idle image and
the result 21 on eight repeats per target. The complete interaction
test passed all 29 checks on both targets and in the x86_64 release
bundle. All 150 PNGs matched in all three runs. Against the prior
run on each target, 149 files were identical. The only changed
pixels were in the pointer and MR regions of the idle image.

### Touchscreens

On a seat that delivers direct touch events, the native SDK uses the
same painted targets as the mouse. A tap activates on release. The
pointer stays where it was. A second finger, compositor cancellation,
focus loss, resize or intervening mouse or keyboard input cancels the
gesture. After multiple contacts, lift every finger before trying again.
Changes to the active list can still invalidate a held control.

The first eight logical surface units allow for small movements. Drag
vertically to scroll the pane where the gesture began. A short first
step across the edge of a button must still let the list move. Drag a
slider horizontally to preview and release to apply. Moving vertically
instead drops the preview. On a registered text field a tap places the
caret at a grapheme boundary. Calculator has its own keyboard caret and
does not register its display as a pointer editor.

Run `cargo test --locked --manifest-path rust/Cargo.toml -p finn-native window::touch::`
for scaling, clipping, cancellation, field and slider checks.
For an end-to-end review, use a disposable preferences directory
and a Wayland compositor with touch support. Confirm `wl_touch` events
in the client trace. A touchpad sending pointer axis events exercises a
different path.

* Open Settings at 800×500 on General. Tap Language & Keyboard and
  wait for the rows. In Search, tap before and after typed letters,
  insert text and check both the caret and the new query.
* On Mouse & Touchpad, drag a sidebar row up 24 units and back.
  Search and the detail pane should stay fixed. Cancel a mouse-speed
  preview, then repeat with a second finger on Tap to click. Neither
  gesture should save. Apply one change, wait for the saved state
  and then tap the switch. Check both values and unrelated preferences.
* At 400×500 tap 7, +, 2 and = in Calculator. Check for 9. Repeat
  with a second contact, a sideways drag or cancellation while pressing
  7. The canceled press should leave the display unchanged.

Headless Weston 14.0.2 delivered touch down and up to both older Linux
clients, which left General and the Calculator display unchanged.
The new x86_64 and emulated ARM64 clients matched the mouse reference
after opening Language & Keyboard at both scales, editing Search and
calculating 9. At 400×350, tapping 7 × 3 = produced 21 in light mode at
1× and dark mode at 2×. All 40 release frame pairs matched, including
the alpha channel. Each trace set contained 36 touch presses and no
mouse button events.

Nine more pairs matched with a private Wi-Fi service. Holding Scan
across an adapter replacement and return, scrolling from the button
and pressing F5 while holding it all left discovery idle. One deliberate
tap made one scan request. With motion enabled, Calculator reached the
same five frames on both targets. Its surface stopped attaching new
buffers after the press, cancellation and calculation settled.

During a slower ARM64 debug run the preference file changed while
Settings was still drawing the slider preview. A tap during the save
did nothing. Waiting for the enabled controls and the focus ring
before tapping produced the two expected changes on both targets.
The test seat and its surface captures were virtual. Physical
touchscreens, installed seat support, on-screen keyboards and
multi-output moves still need separate checks.

#### Editing by touch

In the integrated client, hold a field with an edit menu for 550 ms.
The existing selection stays in place. Lift, then tap a command.
The finger that opened the menu cannot trigger Cut or place a caret
on release. Tapping outside dismisses the menu, even over Close.
Leaving a row, moving more than eight logical units or adding another
finger cancels a command. A field that moves or loses editing support
also loses its held press.

Test Search with a private clipboard. Type `at` and hold the field.
Tap the dimmed Cut, Copy and Paste rows. None should execute. Use
Select All, open the menu again, copy, type `f`, select it and paste.
Check for `at`. Select All again, cut, and paste into the empty field.
In a Wayland trace expect two clipboard offers and two reads. Opening
the menu alone should make no transfer. Repeat with a second contact
and compositor cancellation while pressing Select All.

If drawing takes longer than the hold delay, a short tap can appear
to be a hold. The SDK now waits for an input dispatch that started
at or after the deadline. On a private Weston seat, pausing just the
x86_64 client after touch down and sending up or cancel before resuming
used to open the menu in two of six trials. All six replays kept the
query and left the menu closed. An overlapping touch or a cancellation
before the opening finger lifts also dismisses the menu.

An emulated ARM64 debug run missed the final paste. The owner replied
in under two milliseconds but the next buffer took 2.06 seconds to
attach. The field stayed empty. With less CPU contention the same two
transfers and all 25 captured states matched the mouse reference. Keep
the two-second deadline and check latency on installed devices.

On the release builds, the x86_64 and emulated ARM64 Weston captures
matched in all 160 comparisons. These included light 1× and dark 2×
clipboard transfers, cancellation, dismissal, timing and a 320×420
window. In that window the right edge constrained the menu. Select All
and typing `f` still replaced the entire query. The 56 light clipboard
and cancellation comparisons passed with and without motion. With motion,
holding a stationary finger opened the menu without another input.
Lifting it caused no extra buffer attachment. These were virtual seats.

## Virtual seat and clipboard

- [x] On ARM64 the GTK preview now binds a keyboard after the compositor
  announces the data device manager before the seat. The isolated terminal
  test treats GTK criticals as fatal, types a command into VTE, checks a
  file created by that shell and reads Calculator's copied result (14)
  through the GTK clipboard. Launch as the test user with
  `python3 tests/check-native-terminal.py BIN_DIR --test-bin DESKTOP_TEST_BIN`.
  Use the executable from `cargo test --locked -p finn-desktop-rs --no-run`
  and optionally `--vte-lib-dir DIR` for an extracted VTE runtime.
- [x] The GTK terminal preview enables Copy for a selection and Paste
  for a running shell. Ctrl+Shift+A selects output. Ctrl+Shift+C and
  Ctrl+Shift+V use the same controls as the toolbar. On VTE 0.70 or
  newer the client offers selected text without GTK's clipboard-storage
  hint. In the earlier copy path GTK offered `SAVE_TARGETS` on an
  already-used source and the Rust compositor disconnected the terminal.
  Older VTE retains its original copy path and needs a separate check.
- [x] Run `tests/check-native-clipboard.py BIN_DIR --terminal-bin DESKTOP
  --require-terminal` on a private seat. Calculator's offer survives
  Copy without a selection. Ctrl+C interrupts a foreground job. After
  shell exit the preview sends no paste request and the independent reader
  receives selected output until the window closes. These checks passed
  on x86_64 and on AArch64 under QEMU user mode with GTK 3 and VTE 0.80.
  The shell and independent reader ran on the host. This exercises the
  desktop preview only. The separate production Terminal remains in place.
  Keep Terminal focused until its Wayland trace shows the compositor
  returning a new selection after the copy request. The GTK request
  can appear in the log before it reaches the compositor. On the
  final copy after shell exit, check one new offer, a send from
  Terminal and the expected UTF-8 text in the reader. A nonempty
  clipboard alone is insufficient.

  An emulated ARM64 run missed the printed text once. The unchanged
  full rerun passed. Checking the request more frequently in a short
  reproduction caught the reader receiving Calculator's earlier
  value `14` with no Terminal send or returned offer. With the new
  wait, six short runs on each architecture delivered the selected
  text, including `Café`. Eleven of those twelve runs observed the
  request before the compositor's response. The application and
  clipboard protocol are unchanged.

- [x] Keep Calculator and Settings focused until the review compositor
  returns a new offer after each copy or cut. The clipboard test checks
  this before starting the reader or moving focus. It still checks the
  text in the receiving process. A previous offer with the same bytes
  cannot confirm a new request.

  In one emulated ARM64 run, About logged the copy request, lost focus
  and received no corresponding offer. The unchanged rerun passed. A
  separate check of focus timing recorded four early switches in 17
  Settings transfers on each architecture. All four copies still
  arrived in each run. With the same clients and the new wait, two runs
  per target observed the offer before all 84 measured switches across
  Calculator and Settings. These checks used x86_64 and emulated ARM64
  on private Wayland seats.

- [x] The GTK preview now asks before pasting text with a line break,
  including a trailing return. Ctrl+Shift+V, the toolbar and the menu
  use the clipboard. Shift+Insert uses the primary selection on seats
  that support it. On VTE 0.68+ the application requests text once,
  defaults to Cancel, then passes the approved snapshot back through
  VTE for normal processing, including bracketed paste. Tab switches
  between the two buttons. Escape, leaving the window or exiting the
  shell discards the request. Input during a pending transfer invalidates
  the response. The sheet shows a warning without displaying the text.

  With `FINN_TEST_VTE_GUARD=1` and `--terminal-controls`, a private
  Wayland source exercises a delayed response, a trailing return, focus
  loss and explicit confirmation. A raw foreground reader checks the
  complete bracketed payload and the source checks transfer counts.
  On Sway with VTE 0.80, x86_64 and emulated AArch64 both delivered the
  original two lines after changing the clipboard during confirmation.
  The active split received only its own confirmed text. Closing the
  window while confirming a paste instead asked to close both sessions.
  Cancelling that close restored the previous input target.
- [x] Holding Ctrl+Shift+V in the GTK Terminal preview pastes once.
  Shift+Insert follows the same rule for the primary selection on VTE
  0.68 and newer. Releasing the key and pressing it again pastes a second
  time. A repeat cannot cancel a pending read. A separate keystroke still
  cancels it. The terminal also handles Copy and Select All once per press.

  On private Sway seats, a 1.1 second hold previously sent the test text
  14 times on x86_64 and emulated ARM64. Both now deliver it once. In
  the same runs a held Copy produced one offer instead of 14 and ordinary
  typing still repeated. For each delayed transfer, start a fresh owner.
  The second read of the same offer can return a cached value. After
  delaying a new offer beyond the repeat interval, the source recorded
  one read. Typing before delivery left only the typed key in the PTY.
  These checks also passed with the standalone System UI export.

  Run the private `--terminal-primary` check below. The foreground reader
  checks complete bracketed pastes from each selection. Release the
  test keyboard modifiers explicitly before the SGR mouse checks. Leaving
  Shift active requests a primary paste instead of a mouse report.
- [x] Middle-click in the GTK preview now uses the same primary selection
  and line-break confirmation as Shift+Insert on VTE 0.68+. VTE first
  gets the button press with its automatic primary read suppressed for
  that signal only. If it sends the click to a mouse-aware program,
  no paste is requested. When viewing scrollback, use Shift+middle-click
  to paste explicitly. VTE can ignore clicks on history rows even with
  mouse reporting enabled. Shift+middle-click also overrides mouse
  reporting on the live grid. The GTK primary-paste preference still
  applies to both gestures. Older libraries without
  `vte_terminal_paste_text` retain the original paste behavior.

  Run `python3 tests/check-native-clipboard.py BIN_DIR --terminal-primary NEW_DIR`
  with Sway, wtype, grim, wl-clipboard and a C compiler. Pass
  `--terminal-bin PATH` for a separate desktop build. The test uses
  a private headless seat and a raw reader. On GTK 3 with VTE 0.80.1,
  the prior x86_64 and emulated AArch64 builds both delivered two lines
  before confirmation. Both updated builds cancelled on Enter, preserved
  the approved selection after replacement, sent exactly one SGR mouse
  press and release per ordinary click and required Shift on history
  rows. Separate runs checked a disabled primary-paste preference and
  a 360 px window. The production Terminal and the review compositor's
  selection protocols are unchanged.
- [x] The GTK terminal preview handles Ctrl+=, Ctrl++ and Ctrl+- for
  one-pixel text steps. Ctrl+0 and the size button restore the window's
  initial size. With no valid `fontSize` in `finn/finn-terminal.conf`,
  the initial size is 13 px and the Qt zoom range of 10–24 px applies.
  A saved integer selects the Rust profile range of 10–28 px. Values
  outside that range clamp to the nearest end. The font request is
  JetBrains Mono with a monospace fallback. The review host resolved
  DejaVu Sans Mono.
  On a toolbar narrower than 560 px the zoom group is hidden and
  shortcuts remain active. It does not increase the minimum width.
  Clear and Ctrl+Shift+K erase the visible grid and home the cursor
  through VTE's display input. The shell and its foreground job stay
  live. This is separate from clearing terminal scrollback or history.

  Run `python3 tests/check-native-clipboard.py BIN_DIR --terminal-bin DESKTOP --terminal-controls NEW_DIR`
  with Pillow, a C compiler, GTK 3, VTE and an interactive shell with
  `stty` and `dd`. The test saves the PTY sizes and before/after images
  from the private Wayland session. An unmodified preview stayed at
  20×95 for every step. At 800×500 the updated x86_64 and emulated
  AArch64 clients both reported 20×95, 17×76, 26×127 and 20×95 rows
  by columns. A foreground reader in raw mode received only the typed
  marker after Clear. The separate Sway check used the toolbar at
  800×500 and the keyboard at 360×480. The narrow PTY changed from
  18×40 to 16×32 and returned to 18×40 on both architectures.
- [x] The GTK preview exposes Zoom out, Zoom in, Clear screen and the
  reset action by name. The reset name includes the current size, for
  example “Reset text size, 14 px”. The shortcut is in the description.
  The visible labels, tooltips and size limits stay the same.

  The main notebook identifies itself as Terminal tabs and lists
  Ctrl+Shift+T for a new tab and Ctrl+Shift+W to close a tab. GTK 3
  can omit the add and close buttons from its accessible tree. Both
  buttons have names in GTK and the display test checks them there.
  The second notebook identifies the split pane and its shortcut.

  Run the display test with `tests/check-native-terminal.py`, the
  desktop test binary and the US and German layouts. For a separate
  assistive technology check, start Terminal on a private Wayland
  display and session bus with the GTK accessibility bridge enabled.
  Without a profile, use AT-SPI to step from 13 px down to 10, reset,
  step up to 24 and reset again. Check the disabled state at each
  limit and at the default size. Open a tab, search scrollback,
  switch to a split pane and check both panes after changing size.

  On x86_64 and emulated AArch64 the 16 button actions per target
  preserved the previous size and sensitivity changes. Ten states
  per target covered 283 entries in the accessibility tree. Only
  the expected names and descriptions changed. In 20 toolbar
  captures the only changed pixels were a single column at the
  blinking caret in one ARM64 search field. Spoken feedback with an
  installed screen reader and the production Terminal remain open.
- [x] The GTK Terminal uses the live FinnUI window ink and background
  for the default grid. The cursor and selection follow the accent.
  If the cursor would nearly disappear against the background, it uses
  the window ink. The selection mix uses the Qt Terminal's 100/255
  coverage. Changing the defaults leaves program colors intact.
  The same `--terminal-controls` run now switches light and dark, changes
  the accent during Select All and checks a true-color strip from the
  foreground shell before and after. The test writes only to a temporary
  home and the specified capture directory.

  On x86_64 and emulated AArch64, Sway captures showed the previous grid
  was black in both modes. The updated default backgrounds matched the
  FinnUI bone colors on each target. Six of seven light, dark, accent
  and restored frames were identical. Only the blinking cursor differed
  in the seventh. Shared window controls and the production terminal
  were unchanged.
- [ ] Check the GTK window controls independently of the VTE grid
  with `FINN_TEST_VTE_WINDOW_ICONS=1` and `--terminal-controls`.
  The check reads the six existing 1× captures after switching back to
  light mode. It compares the median background in each button with
  its sixth strongest light and dark pixels. Each glyph must reach
  3:1 in the expected direction. This checks visibility in those
  regions. It does not verify the shape or operation of the controls.

  The check currently fails for Maximize, Minimize and Close in both
  dark captures on x86_64 and emulated AArch64. The GTK preview keeps
  dark ink on the dark background. Its JPEG samples measured 1.30:1,
  1.25:1 and 1.30:1. The four light samples passed, including the
  restored theme. Independent lossless Sway captures measured 1.31:1,
  1.28:1 and 1.31:1 on dark. The System UI overlay reproduced the
  same result. The separate native SDK window controls on About
  exceeded 9:1 in both themes. Recheck GTK after light versions of
  the three shared icons are available and follow the live theme.
- [x] The GTK preview opens a separate VTE and login shell for each
  tab. Use + or Ctrl+Shift+T, Ctrl+PageUp and Ctrl+PageDown, and
  × or Ctrl+Shift+W. A tab uses the shell's title when available and
  a numbered fallback otherwise. Titles are bounded plain text.
  Shell exit and launch errors stay on the affected page. Closing the
  window with multiple tabs requires confirmation. Escape or Cancel
  restores input to the current shell. Text size is shared, and opening
  another tab leaves the first PTY's dimensions unchanged.

  When a zoom command has not reached the foreground PTY yet, the
  check repeats only `stty size`. It allows five seconds for retries
  from the first mismatched reply. A slow shell could otherwise use
  the entire retry window on the first measurement. The shortcut is
  sent once per requested step. The first tab must have
  fewer rows and columns for larger text and more for smaller text.
  Reset must restore the starting grid. The second tab must reach the
  same enlarged grid as the first.

  On a busy emulated AArch64 host the first zoom reached 17×76 after
  2.047 seconds. At the old two-second check the grid was still 19×95.
  In a separate pair of runs, three zoom, shrink and reset sequences
  in each of two tabs produced 18 correct final grids on each target.
  This measures the host test environment. Check device latency on
  real hardware.

  `--terminal-controls` checks distinct shell PIDs, the PTY grid,
  foreground input after tab changes, confirmation cancellation and
  removal of the closed tab's shell on Linux. In a separate Sway test,
  x86_64 and emulated AArch64 clients handled the pointer controls,
  held shortcuts and explicit Close All at 360×480 and 800×500.
  Of 28 paired captures, 22 matched exactly and six differed at the
  blinking cursor. These checks use temporary shell homes and a host
  shell. They do not test an installed user profile or session restore.
- [x] With two tabs open, close the GTK Terminal window. The confirmation
  now dims the terminal area and marks **Close All** in the GTK error
  color. A left or right click outside the sheet in this area cancels
  and returns focus to the same shell. Clicking the message, dragging
  across the sheet or dragging on the background leaves it open. Enter
  still defaults to Cancel. Use Tab then Enter or click **Close All** to
  close the sessions. The message includes any hidden split.

  In the existing Qt Terminal on Sway, the close overlay covered the
  window, including the title bar. An outside click dismissed it, but
  the next test key did not reach the foreground reader. The GTK preview
  keeps the shared title bar separate. Its light grid changed from
  (251, 251, 253) to (160, 160, 162), consistent with Qt's 36% black
  overlay. The two applications retain different controls and spacing.

  `--terminal-controls` samples the dimmed and restored grid, checks the
  active shell following a click over an inactive tab and repeats the
  outside cancellation with a hidden split. Separate private Sway runs
  checked drags using virtual pointer motion, mouse-reporting shells,
  explicit closure, resizing and a live theme change. At 360×260, opening
  the split increased the height to 326. Across 25 GTK sheet captures at
  each of x86_64 and emulated AArch64, 17 sheet regions matched exactly.
  Eight compact pairs differed by two pixels at the upper left corner.
  All 25 matched the standalone x86_64 test build.
- [x] Drag a GTK Terminal tab along the strip to move it. Ctrl+Tab
  and Ctrl+Shift+Tab follow the visible order, as in the separate Rust
  Terminal. Ctrl+PageDown and Ctrl+PageUp remain available. With only
  one tab, these keys still go through VTE. Plain Tab and Shift+Tab
  retain their original behavior. Releasing a drag on the current tab
  returns input to its shell. GTK can otherwise leave focus on the
  label even when the page didn't change.

  Run `FINN_TEST_VTE_TABS=1 python3 tests/check-native-clipboard.py BIN_DIR --terminal-bin DESKTOP --terminal-primary NEW_DIR`
  under the same conditions as the middle-click test with Python 3.8
  or later on the shell path. At 800×500, the private Sway test uses
  relative pointer motion to move the third tab to the front. Three
  foreground readers check typing after release, both directions of
  cycling, wrapping and closing the last visible tab. The test waits
  for its reader to record input before closing that tab and compares
  all three byte streams after the close. With a 650 ms reader delay,
  the earlier test hung up the PTY before it recorded the key.
  On x86_64 and emulated AArch64 with VTE 0.80, all three readers
  returned the expected bytes. The three tab captures differed between targets
  only in the 8×17 cursor cell. The software compositor test with
  `--terminal-controls` also compares shell identifiers after cycling.

  In a separate Sway check, a fourth tab inherited the reordered
  shell's directory. Clicking its neighbor twice preserved input and
  closing another tab left the focused shell intact. Raw PTYs on both
  targets received Tab and Backtab for the single-tab chords. With
  multiple tabs the previous preview sent those bytes to the shell
  during Ctrl+Tab and Ctrl+Shift+Tab. At 360×480 on both targets,
  cycling through five tabs in each direction reached the expected
  shells. Ctrl+Tab from the stacked split returned to the first tab.
- [x] In the GTK Terminal preview, click the selected tab in
  either pane and type. Even when no tab changes, typing should
  reach that pane's shell. A double-click still opens Rename Tab.

  Before the fix, the split tab strip kept keyboard focus. In
  four private Wayland sessions on x86_64 and emulated ARM64,
  both clicks on the split label lost the next keystroke. After
  the fix, the split shell received all 24 markers in 12 sessions
  at 800×500 and 360×480, including the standalone System UI
  test build. With `FINN_TEST_VTE_TABS=1`, the `--terminal-primary`
  check also reads each shell's input after alternating between
  the two tab labels. Installed desktops still need this check.
- [x] In the GTK Terminal preview, right-click a tab name after
  dragging it. Escape or an outside click keeps the original session
  active. Rename Tab targets the clicked session. Split Pane starts
  in its directory and takes input immediately. Hide Split and Show
  Split preserve the existing job. Close Tab is disabled for the last
  main tab. The split's menu offers Rename Tab and Hide Split.

  With `FINN_TEST_VTE_TABS=1`, the private Sway test clicks Rename
  Tab, reads the selected title and sends input to four separate
  readers. It caught two early failures on both targets. Removing the
  menu could disconnect the pointer action, and a deferred tab switch
  could take focus back from a new split. The test now passes on
  x86_64, emulated ARM64 and the standalone System UI overlay. The
  exported x86_64 test also passed with the local Terminal binary.
  Separate runs checked the working directory, five tabs in a narrow
  strip and a stacked split at 360×480 in dark mode. Repeat on an
  installed system before switching clients.
- [x] In the GTK Terminal preview, hold Escape while dismissing
  Search or a pane menu. The running program should receive no bytes.
  Holding Enter or keypad Enter on Rename Tab should leave the name
  selected until the next action. Previously the first repeat could
  submit the name. Holding Enter on Clear also sent carriage returns
  to the job. These actions now ignore repeats of the same hardware
  key until release or loss of window focus.

  The `FINN_TEST_VTE_TABS=1` check below uses a raw foreground reader
  after a tab drag. On x86_64 and emulated ARM64, the previous preview
  sent 12 or 13 Escape bytes when closing Search. With the fix, no
  extra bytes reached the reader on either target. The same check
  passed with the standalone System UI source overlay and with the
  extracted x86_64 test kit. Each run checked both Enter keys,
  cancellation, fresh keystrokes and an ordinary repeating key.
  Separate private Sway tests kept other keys working during dismissal
  and checked the compact window at 360×480. Repeat on installed systems.
- [x] Double-click a GTK Terminal tab label or choose Rename Tab from
  the pane's menu (Shift+F10). Enter or Save sets a local name for
  that session, including a hidden split. Save an empty name to follow
  the latest shell title again. Escape or Cancel discards changes.
  F2 remains available to foreground programs. Both kinds of title
  are limited to 120 characters and displayed as plain text.

  The tab drag test now double-clicks an inactive tab, reads its
  selected name on the private seat, saves a new one and changes the
  shell title with OSC 2. Both clicks go through a single Sway
  request so starting four processes cannot consume the double-click
  interval. It checks that clearing the name restores
  the new title and editing sends no input to the job. In an earlier
  emulated AArch64 run, deferred focus after switching pages moved to
  Cancel and Enter lost the name. The sheet now keeps focus. Separate
  800×500 Sway runs on x86_64 and emulated AArch64 retained three
  distinct names when hiding and showing the split. At 360×480 both
  accepted a name with Turkish text and emoji and passed F2 to the job.
  All 19 input files matched across these checks and the drag and
  middle-click tests. Of 47 paired captures, 36 matched exactly and
  11 differed only in the blinking cursor cell.

  The Terminal controls review used to capture the previous shell
  title or just `Build` while the new name was being typed. It now
  selects `Build 12`, checks the exact bytes with another Wayland
  client and waits for a steady frame. It repeats the read after
  reopening the editor and compares the selected text region before
  saving the first image. In the split pane, the raw reader could
  start while the previous command was still on screen. The review
  waits for red output across multiple columns of the last rows
  before opening the copy menu. It takes the two-tab image after
  switching away and back, giving the shell time to redraw its prompt.

  Copy and Cut in the name and search fields share VTE's single
  clipboard offer. GTK 3's default entry action could reuse a Wayland
  source for clipboard persistence and disconnect the preview on the
  Rust review compositor. `--terminal-controls` checks the number of
  offers and reads each advertised text format in a separate process.
- [x] A new GTK Terminal tab or split starts in the active local shell's
  directory. The preview retains a handle to that VTE child in Linux
  procfs, follows renames and passes the path directly to VTE. It checks
  the device and inode before launch. Terminal output and OSC 7 hints
  cannot choose a directory. The first shell, an exited shell, a removed
  directory or an unavailable procfs uses the original launch directory.
  Hiding and showing a split leaves its working directory untouched.

  `--terminal-controls` compares physical directories in real shells
  with a private home. It checks a name containing spaces, independent
  changes in the two panes, a tab opened from the focused split and
  a context-menu tab after a rename with a conflicting OSC 7 hint.
  A Linux test also checks a non-UTF-8 name, shell exit and an unrelated
  directory named after the kernel's deleted-directory suffix. Under
  ARM64 user-mode emulation the test sometimes queried the child before
  it had entered its directory. Waiting for a one-byte echo from the
  child fixed the test race in 100 consecutive runs on each target.
  Verify any installed login scripts that change directory separately.
- [x] Split or Ctrl+Shift+D starts a second shell on demand in the GTK
  preview. It persists across tab changes. Hide Split and the shortcut
  preserve a running shell. Ctrl+Shift+W in the split hides that pane
  instead of closing an unrelated tab. The window confirms closing all
  sessions even if the split is hidden. After shell exit the output
  stays selectable until Close Split. Opening it again starts a new
  shell. Text size is shared, clipboard actions belong to each pane.

  The Split button follows the Qt toolbar's 480 px breakpoint. The
  shortcut also works below that width. Panes stack when the available
  width is below 640 px or cannot fit both toolbars. On Sway at 800×500,
  each PTY reported 19×47 with two panes and the first reverted to
  19×95 when the split was hidden. Resizing to 360×480 yielded two
  6×40 grids. Resizing back restored 19×47. Dragging the divider to
  the right preserved the second toolbar and 35 columns. These were
  measured with the tab strip present on x86_64 and emulated AArch64.
  The earlier zoom measurements predate the tab strip.

  `--terminal-controls` now checks independent split shell identifiers,
  PTY dimensions, pointer focus, hiding, close cancellation and exit.
  Input focus follows the VTE map event. Requesting it before the new
  pane was realized could trigger a GTK critical on key release.
- [x] GTK Terminal reads `splitRatio` from `finn/finn-terminal.conf`
  when it creates the second shell. The first pane gets the specified
  share, limited to 0.15 through 0.85. A missing, invalid or nonfinite
  value gives equal panes. The divider respects both toolbar widths.
  When the panes stack, each gets its minimum height before Terminal
  divides the rest. This keeps the smaller shell usable at either limit.

  Dragging the divider changes the current split. Resizing on the same
  axis keeps that adjustment. Changing axes or showing the split again
  restores the second shell's original preference. A new split after
  shell exit reads the latest file. The preview never writes it.

  On Sway at 1000×620, `stty size` reported 78 and 42 columns for 0.65
  and the reverse for 0.35. At 520×760 the two limits gave 5 and 25
  rows, in either order. The same measurements on x86_64 and emulated
  AArch64 covered resizing, dragging and reopening. At 800×500, 0.58
  yielded 55 and 40 columns. `--terminal-controls` checks this share
  with cell rounding and verifies the same shell and grid on reopening
  after a profile change.
- [x] Opening a split can leave the original shell focused until GTK
  displays the new terminal. Ignore key events during this gap. Wait
  for the new prompt before typing. The preview does not queue or replay
  input that arrives before the pane is ready.

  Use `FINN_TEST_VTE_TABS=1` with `--terminal-primary` on a private Sway
  seat. Choose Split Pane on an inactive tab and send Ctrl+U in the same
  burst. Both existing raw readers must stay unchanged. Wait for Paste
  to become available in the new pane, type there and click each tab
  label to verify focus. The test keeps a virtual keyboard for up to 15
  minutes and stops it at teardown. Losing that keyboard at three minutes
  interrupted longer emulated runs.

  Across x86_64 and emulated ARM64 the original shell received a marker
  sent with the activation key in all 12 trials before the change and
  none afterwards. In 16 more trials, a key sent as soon as the new
  prompt and focused cursor were visible reached the new shell every
  time. A process starting does not prove its terminal is ready.
- [x] Menu or Shift+F10 opens the GTK Terminal actions for the focused
  pane. VTE 0.76 and later also signal when a secondary click should
  open the menu. Copy, Paste, Select All and Clear reuse the toolbar
  controls. New Tab and Split work from either pane. The available
  split action reflects whether a second shell is visible, hidden or
  ended. Arrows, Home, End, Enter and Escape work in the menu. Clicking
  outside dismisses it. In a 360×260 window the menu scrolls to keep
  the focused action visible. Older VTE's keyboard fallback needs a
  separate run.

  The actions share the existing window. An earlier GtkPopover trial
  used a Wayland subsurface on Sway. On the Rust review compositor,
  which lacks `wl_subcompositor`, the GTK client received signal 11
  when opening that popover on x86_64 and emulated AArch64. This client
  failure was separate from the installed ARM compositor fault.
  `--terminal-controls` now opens and dismisses the menu with a raw
  foreground reader, checks that only plain F10 reaches it, then opens
  a new tab using a secondary click and the keyboard. On Sway, VTE 0.80
  also passed a secondary-button press and release through to a program
  that requested SGR mouse reporting. Both architectures produced the
  same event bytes and copied the selected output to `wl-paste`.
- [x] Select output in a GTK Terminal pane, open the context menu and
  choose **FinnIntelligence…** to review the selection. Enter defaults
  to Cancel. Escape or leaving the window also cancels. **Open Draft**
  sends the reviewed text to the chat composer on standard input with
  `--open chat --draft-stdin`. It does not submit the draft or request
  an action. Blank text and selections over 7,600 UTF-16 units are
  rejected to avoid a partial draft. The item requires VTE's selected
  text API (0.70+) and an executable at `kDeepSystemBinary`.

  With the app installed, set `FINN_TEST_VTE_DRAFT=1` for the
  `--terminal-primary` test to check review, cancellation, shell input
  and both clipboard selections. The test never confirms the draft.
  Separate Sway runs substituted a private receiver path in a temporary
  Terminal build. On x86_64 and emulated AArch64, a test receiver got
  only the focused pane's selection. The real Qt composer returned the
  same 44 bytes, including combining marks, command-like text and a
  trailing newline. Check the installed path separately.
- [x] **Summarize…** opens a separate review of the selected Terminal
  text. Check the preview before sending. Your configured model may be
  online. Enter defaults to Cancel. Only **Send for Summary** adds
  `--action summary` to the chat launch. FinnIntelligence trims the
  selection at both ends. Continue the conversation in its chat window.
  The GTK preview does not yet have the inline Qt reading bubble.

  The same `FINN_TEST_VTE_DRAFT=1` check opens both reviews and cancels
  them without starting chat. Isolated x86_64 and emulated AArch64
  tests used a temporary receiver path, private settings and synthetic
  shell text. The Qt app sent one summary request to a loopback fixture,
  then included the previous exchange in a follow-up with a streamed
  reply. Open Draft preserved the text and made no request. Other
  checks covered clicks, split focus, held Return, focus loss, Escape,
  failed launches and a slow receiver. Retest the installed path and
  model setup on a real system.
- [x] Right-click a web address or an OSC 8 link in the GTK Terminal
  preview. **Copy Link** offers the destination in the same three text
  formats as Copy and leaves the primary selection alone. **Open Link…**
  shows the address captured on the click, even if the program rewrites
  the line. Enter defaults to Cancel. Escape or leaving the window
  cancels. Use Page Up, Page Down, Home and End for a long address.
  Confirming passes one argument to `finn-open` or, if absent, `xdg-open`.
  Without either handler only copying is available.

  This follows the Rust Terminal's URL action for HTTP and HTTPS.
  Plain `www.` links use HTTPS. Explicit links take priority over their
  captions. Other schemes, user information, control characters and
  destinations over 4096 bytes are excluded. Plain text is matched on
  demand. VTE needs the GTK 3 event and context-menu APIs introduced by
  0.76. Keyboard menus and applications requesting mouse reports retain
  their usual behavior.

  Set `FINN_TEST_VTE_LINKS=1` for the `--terminal-primary` run. On Linux
  with VTE 0.80.1, x86_64 and emulated ARM64 passed the private recorder
  test. Separate Sway runs at 800×500 light and 360×260 dark checked
  changing targets, punctuation, scrolling and failure feedback. The
  grids stayed at 19×95 and 5×40 respectively. Both builds also passed
  fallback and missing-handler checks, focus loss and right-click
  reporting to a raw terminal reader. Check a real browser launch,
  older VTE and installed desktop integration separately.

  If you move off an OSC 8 link as its menu opens, the underline
  should clear when the menu closes. Leaving the pointer on the link
  should keep it underlined. The same test now compares the first
  part of the link before Copy Link, after dismissal, on re-entry and
  after leaving again. The comparison excludes the pointer and the
  blinking cursor.

  On private Wayland seats with VTE 0.80.1 the old build sometimes
  missed the pointer exit. The underline persisted after two of 16
  rapid copies on emulated ARM64, once each on the regular and
  alternate screens. After the fix, all 96 rapid copies across
  x86_64 and emulated ARM64 cleared the underline and offered the
  exact URL. No input reached the foreground reader. Separate checks
  covered light and dark themes, a stationary pointer and Escape.

- [x] New GTK Terminal panes use the Rust Terminal's default of
  5,000 rows, up from VTE's 512. To set a different limit, use
  `scrollbackLimit` in `finn/finn-terminal.conf` under the XDG
  configuration directory (normally `~/.config`). Each new tab or
  split reads that value once. It accepts 500 to 50,000 rows and
  clamps values outside the range. Missing or invalid settings use
  the default. The preview reads regular UTF-8 files up to 64 KiB.
  It never updates that file or shrinks an existing pane's history
  when you lower the preference.

  VTE counts visible and wrapped rows toward the limit. The alternate
  screen has no scrollback. In `--terminal-controls`, the marker on
  the oldest retained row must still be searchable and copyable.
  Older lines must be absent from the full copy. The main pane uses
  the default and the split reads a private limit of 777 rows.

  In Sway on x86_64 and emulated AArch64, the previous preview kept
  512 rows in all three panes. The updated preview kept exactly
  5,000, 777 and 1,234 rows in those panes. A separate test retained
  the original tab after lowering the limit to 500 for a new one.
  At the upper limit, the clipboard and primary selection matched
  across 50,000 retained rows. Wait for the selection offer before
  reading. One early read after a fixed delay missed the offer under
  emulation.
- [x] Set `scrollSpeed=2` in the same profile and open a new GTK
  Terminal pane. Use the wheel or slide two fingers over the history.
  Each step now travels twice as far until it reaches an edge. The
  setting accepts 0.2 to 4.0 and clamps values outside that range.
  A missing, malformed or nonfinite value leaves VTE at its normal
  speed. Hiding the indicator does not disable the preference.

  VTE still handles the original event. The pane scales movement in
  its own history before painting, including multiple steps in one
  frame. A step that reaches an edge stays there at any speed. This
  keeps the newest and oldest rows within reach. Keyboard paging,
  modified wheel events, mouse reports and alternate screen arrow
  keys keep their original behavior.

  To check this with Pillow and the private Sway seat, set
  `FINN_TEST_VTE_SPEED=1` on the `--terminal-primary` command. The
  extra runs print a different color on each row, compare one step
  at 2× with two at 1× for each input device, then check Shift+Page
  Down and Shift+Page Up. No bytes should reach the foreground reader.

  On Linux with VTE 0.80.1, two wheel steps in a 26-row pane previously
  moved nine rows at either speed. They now move nine at 1× and
  eighteen at 2× on x86_64 and emulated AArch64. Shift+Page Up moved
  26 rows in both cases. A separate check sent 120 wheel steps per
  architecture at five intervals. The 15 pairs of captures matched.
  Repeat with a physical wheel and touchpad on installed FinnOS.
- [x] To show the status bar in the GTK Terminal preview, save
  `showStatusBar=true` in the same profile and open a new window.
  Leave the key out or turn it off to keep the original grid.
  The seven switches below default to on when the bar is enabled.
  Turning all seven off gives the space back to the terminal.

  | Switch | Reading |
  | --- | --- |
  | `statusCpu` | Busy time between two Linux CPU readings, with a meter |
  | `statusRam` | Used and total memory in GiB, or the used percentage when space is tight |
  | `statusDisk` | Used percentage of the root filesystem |
  | `statusGpu` | GPU busy percentage from card0 or, if unavailable, card1 |
  | `statusCmd` | Active shell lifetime, followed by the actual exit code or signal |
  | `statusLoad` | One-minute load average |
  | `statusClock` | Local time in hours and minutes |

  The window requests only the enabled readings, about once a second
  while mapped. The file and driver reads run outside the GTK thread.
  A missing reading shows `n/a`. Hover over a shortened group to see
  the full values. The timer follows the active tab or split. A
  command returning to an interactive prompt leaves that shell
  running. The bar makes no inference about individual commands
  from the text in the terminal.

  With Pillow and `stty`, set `FINN_TEST_VTE_STATUS=1` on the
  `--terminal-primary` command. Compare the two private sessions in
  `status-off/` and `status-on/`. The timer should advance and then
  stay at `Exit 7`. In an 800×500 window, the grid went from 19 to
  18 rows and kept 95 columns on x86_64 and emulated AArch64. With
  no profile switch, an explicit off switch or all fields disabled,
  the 1000×620 captures matched the previous preview. Separate checks
  covered 360 to 1000 logical pixels, tooltips, a vertical tab rail
  at 2× and independent shells. The review host had no supported GPU
  reading. Check a reporting driver and physical displays on FinnOS.

  The Close All test now waits for the shaded frame after one click.
  In one x86_64 run, the old half-second delay captured the original
  grid. The same build passed on retry. The test still checks the
  36% shade against the background after cancellation.
- [x] Switching Terminal tabs clears the focus outline beside Zoom out.
  GTK can briefly focus that button while mapping the next page. Its
  outline extended beyond the toolbar overlay. The overlay now includes
  two logical pixels from the existing gap. The buttons keep their
  positions and the same minimum width for showing the zoom controls.

  Set `FINN_TEST_VTE_DARK_2X=1` for the vertical tab check below.
  Use a new output directory. The test opens a dark window at 2× and
  checks the zoom controls again after each selected shell receives
  input. Compare the 380×74 captures in `zoom/` with `wide.png`
  there. All eight should match. A 4×56 strip sometimes stayed blue
  before the change. The ordinary run still checks light mode at 1×.
  One dark run with the standalone System UI build timed out waiting
  for the third reader. The same build passed on retry. The cause of
  that timeout is unknown.
- [x] In the GTK Terminal preview, right-click a main tab and choose
  **Close Other Tabs…**. The sheet gives the position of the tab to
  keep and the number to close. Cancel has focus. Escape and a click
  outside also cancel. If the pages change while the sheet is open,
  the old confirmation cannot close their replacements.

  The preview tracks its split separately. Closing other tabs keeps
  that shell even if the split is hidden. The split menu has no bulk
  close action. Both close actions in the main tab menu are disabled
  with one tab.

  The vertical tab check below now opens a third main tab after the
  drag. It targets the inactive tab in the second position and checks
  that pressing Return keeps input on the third. After confirmation it
  waits for both other readers to exit, sends a key to the retained
  reader and verifies input on the reopened split.
- [x] The GTK Terminal preview reads `tabPosition=vertical` when
  opening a window. Otherwise tabs stay across the top. Allow 236
  logical pixels for the left strip plus 480 for the terminal or
  640 for a split. On narrower windows the same tabs move back to
  the top. The split ratio applies to the space left for the two
  grids. The preview does not change the profile.

  Run `python3 tests/check-native-clipboard.py rust/target/debug --terminal-vertical build/vertical`
  with a fresh output directory. This private Sway check starts two
  tabs and one split, sends a different key at each step and checks
  the reader and grid that received it. The test captures the window
  after the key reaches the intended reader. An earlier capture on
  emulated ARM64 still showed the previous tab during a switch.
  Try dragging the second tab
  above the first. Click both titles in their new positions. Try
  shrinking to 380×480 both directly and after hiding a bottom split.
  An early version stopped at 557 pixels. Another left the strip at
  the top until the next resize.

  On x86_64 and emulated ARM64 the 800×500 window showed 65 columns
  and 22 rows with the left strip. At 1000×620 a 60% split gave the
  two shells 54 and 36 columns. Both compact checks returned 43
  columns and 18 rows. All 17 windows matched between targets and
  with the x86_64 review scripts. Build the GTK executable separately.
- [x] The GTK Terminal preview reads `tabIcon` and `tabShowIcons`
  once per window from `finn/finn-terminal.conf`. Try the following
  profile in a private configuration directory.

  ```ini
  [Tabs]
  tabPosition=vertical
  tabShowIcons=true
  tabIcon=rocket
  ```

  A saved icon works on its own. Enabling icons without specifying
  one selects the terminal symbol. A missing pair, disabled icons,
  `none` or an unknown name keeps the original text-only tabs. Older
  profiles can use the emoji aliases. No icon files are loaded from
  the profile. The running preview does not edit the profile.

  The active tab uses the SDK accent. The icon follows the title
  when switching between the 15 px side and 14 px top layouts. On
  narrow windows GTK may show one tab with scroll arrows. In a
  separate Cairo check all 24 shapes matched the Rust Terminal's
  renderer at both sizes, both opacity levels and 1× and 2× on
  x86_64 and emulated ARM64. The compact windows differed between
  the two GTK environments in the shapes of their scroll arrows.

  Add `FINN_TEST_VTE_ICONS=1` to the vertical check with Pillow
  and wl-paste. Click the symbol on either tab to select it.
  Double-click to rename and press Escape to return to the shell.
  Drag by the icon and open the inactive tab's menu on its icon.
  An early implementation treated only the title text as a menu
  target, sending the menu keys to the foreground reader instead.
  Test other themes, scaling and physical input on an installed system.
- [x] The GTK Terminal preview reads an explicit `lineHeight` in
  `finn/finn-terminal.conf` when the window opens. It uses the same
  font size and row spacing in all tabs and split panes. The Rust
  Terminal profile clamps the multiplier to 1.0–2.4 and requests the
  nearest whole pixel with a 14 px minimum. VTE 0.52 or newer allows
  a row between one and two times the font's natural cell height.
  The preview respects both limits. Missing, non-finite or invalid
  values and runtimes without cell scaling retain VTE's usual spacing.
  Zoom remeasures the font. Ctrl+0 restores the initial size and spacing.
  These actions leave the profile unchanged.

  Set `FINN_TEST_VTE_SPACING=1` for the `--terminal-vertical` check
  above with the default 13 px monospace font. The test writes a
  private `lineHeight=2.0` profile and reads the live PTY dimensions.
  At 13 px, increasing window height by 260 logical pixels must add
  ten rows. At 14 px, removing 280 pixels must remove ten rows. In
  each case the column count stays fixed. Reset must restore the
  original grid before the tab and split tests. Repeat with
  `FINN_TEST_VTE_DARK_2X=1` for a 2× output.

  At 1000×620 with horizontal tabs and DejaVu Sans Mono, the previous
  x86_64 and emulated ARM64 previews both kept 26 rows of 120 columns
  even with `lineHeight=2.0`. At 13 px, the updated builds kept the
  120 columns and showed 17 rows at 2.0 or 22 rows at 1.54. Spacing
  between numbered lines measured 26 and 20 pixels respectively.
  With invalid values the original grid and pixels stayed unchanged.
  The same result needs checking with installed fonts.
- [x] The GTK Terminal preview reads `paddingX` once per window. The
  value sets the horizontal space on each side of the grid, in logical
  pixels. The profile accepts 0–80. Each pane of a visible split uses
  80% of that value with a four-pixel minimum. Both widths round to
  whole pixels. Hiding the split restores the full padding on every
  tab. Missing, invalid or non-finite values keep the GTK theme's
  spacing. VTE handles the inset, including mouse input and selection.

  Add `FINN_TEST_VTE_PADDING=1` to the `--terminal-vertical` check.
  It requests 40 px on each side, then widens the split window by
  48 px to compensate for four 32 px margins in place of two 40 px
  margins. The two grids together must match the original column
  count within two cells for the divider and rounding. The test also
  requests 360×480 immediately after hiding a bottom pane. Earlier
  builds could stop at 366 px on the first request because GTK still
  counted the width of the Show Split button. The window now reserves
  space for the pane contents when that button can disappear. It also
  measures the strip again so the New Tab button stays fully visible.
  The check compares that button with the one in the earlier compact
  window. This keeps icon theme differences between systems out of
  the comparison.

  Try combining this check with `FINN_TEST_VTE_SPACING=1` and
  `FINN_TEST_VTE_DARK_2X=1`. Check other font metrics, hardware
  scaling and physical pointer input on the installed system.
- [x] New GTK Terminal panes read `showScrollbar` from the same profile.
  The default is on. An indicator three logical pixels wide appears
  at the right edge when VTE has history. It brightens when you scroll
  up and disappears on the alternate screen or when the history is empty.
  It takes no space from the grid. Pointer input goes through it to the
  application.

  Run `--terminal-primary` with `FINN_TEST_VTE_SCROLLBAR` set to
  `default`, `1` or `0`. Compare the indicator at the bottom and one
  page up. With mouse reporting enabled, a middle click through the
  indicator must deliver one press and one release. On the 800×500
  seat both reached column 95, row 19 on x86_64 and emulated ARM64.
  A separate drawing window had swallowed those events on both targets.

  In 1000×620 Sway windows, 100 lines of text left the same 120 columns
  and 26 rows with the indicator enabled and disabled. Light and dark
  1× captures showed the same positions. At 2× in light mode the strip
  covered six buffer pixels. Compare the start, end, page up and
  alternate screen. Clear the screen before clearing history. Reversing
  those operations can move visible rows into the newly emptied history.
- [x] The GTK preview reads the initial text size once per window.
  Changing zoom leaves the profile untouched. Tabs and splits share
  the active size and reset point even after the file changes. Start
  another window to pick up a new setting.

  With `FINN_TEST_VTE_ZOOM=1`, `--terminal-controls` writes a private
  16 px profile and measures the foreground PTY. The earlier build
  started with 19 rows and 95 columns and reached the 10 px minimum
  after three steps down. On x86_64 and emulated ARM64 with VTE 0.80.1
  the updated build started at 17×76, reached 19×95 after three steps
  and 26×127 after six. Ctrl+0 restored 17×76. The exact dimensions
  depend on the font and available space.

  Separate Wayland tests covered the size button, tabs, a split, an
  invalid last assignment, both upper limits and shortcuts in a 360 px
  window. All 40 updated x86_64 and emulated ARM64 window pairs matched.
  Five more captures matched a standalone build on x86_64.
- [x] At window creation the GTK preview also reads `fontFamily`
  from the same profile. Give one installed monospace family name,
  for example `fontFamily=Liberation Mono`. The name can contain
  spaces and up to 80 characters. The preview asks Pango for the
  matching family on the display. An empty or unknown name, a
  proportional face or a list of names leaves the JetBrains Mono
  and generic monospace fallback in place. The preview does not
  register private font files. Tabs, splits and zoom share the
  original window's choice even after the profile changes.

  In a private 800×500 Wayland window at 16 px, the previous GTK
  client drew identical text with and without Liberation Mono
  selected. Both updated builds drew the selected face. At 13 px
  it fit 22 rows and 95 columns where the default fit 19 and 95.
  Ctrl+0 restored 17 rows and 76 columns. These measurements depend
  on the installed fonts. With VTE 0.80.1, 50 font and zoom captures
  matched across x86_64 and emulated ARM64, including a 360 px dark
  window. Four more matched a standalone System UI build on x86_64.
- [x] The GTK preview also reads `cursorBlink` when it creates a pane
  and `searchCaseSensitive` whenever Find opens. Set either to `true`
  or `false` in the same profile. Search ignores case by default. The
  Aa button changes the current search. Closing and reopening Find
  restores the profile setting without writing the file.

  A new pane follows GTK's cursor preference unless `cursorBlink=false`
  or Reduce Motion is on. Changing Reduce Motion applies to running
  panes too. Foreground programs can still request a specific cursor
  style through VTE.

  In `--terminal-controls`, the clipboard reader checked the case of
  the matched text after two profile changes on the same shell.
  With `FINN_TEST_VTE_TABS=1`, `--terminal-primary` now checks that
  the idle grid stays unchanged across 13 samples with blinking off.
  Both earlier builds changed during this check. On Sway with VTE
  0.80.1, x86_64 and emulated AArch64 matched across 16 samples per
  state in light and dark mode. Enabling Reduce Motion stopped the
  second pane's cursor. Turning it off restored blinking only there.
  At 360×480 with GTK blinking disabled, both panes stayed steady.
  Check GTK's effective value first. The desktop setting took priority
  over a private GTK settings file in this test. Of 29 updated window
  pairs, 26 matched exactly, one differed in the 8×17 cursor and two
  differed in the narrow tab strip's arrow glyphs.
- [x] Each new GTK Terminal pane reads `cursorStyle` from
  `finn/finn-terminal.conf` under the XDG configuration directory.
  Use `block`, `bar` or `underline`. The alias `beam` selects a bar.
  Case does not matter. Missing, empty and unknown values use a block.
  A foreground cursor command overrides the saved shape. Resetting the
  shape with DECSCUSR 0 restores that pane’s choice. Creating another
  pane or changing Reduce Motion leaves the current shape alone.

  Set `FINN_TEST_VTE_CURSOR=bar` with `--terminal-primary` on a private
  seat. Repeat with `beam`, `underline` and `block`. The check compares
  the idle grid at startup and after reset with each shape drawn by
  the foreground reader. The previous build used a block for `bar`.
  With GTK 3 and VTE 0.80.1, the fixed build matched across x86_64 and
  emulated ARM64 in 66 window captures, including separate settings for
  a split and a new tab. Eight more matched the standalone System UI
  test build on x86_64. Cursor dimensions depend on the font and scale.
  These checks cover VTE’s own shapes. Check the production renderer
  separately for stroke weight, corner rounding and focus behavior.
- [x] Each GTK Terminal pane also reads `cursorColor`,
  `selectionColor`, `cursorOpacity` and `selectionOpacity` from the
  same profile when it opens. Use six hex digits with an optional
  leading `#`. Opacity alone tints the current accent. The ranges
  are 0.1 to 1 for the cursor and 0.05 to 1 for a selection. A color
  without a valid opacity uses 0.95 and 0.24 respectively. With no
  valid preference for a control, it keeps its usual SDK style.

  VTE uses opaque colors, so the preview blends each tint with the
  current background again on a theme change. A cursor with less
  than 3:1 contrast against that background falls back to the usual
  cursor. A selection with less than 1.1:1 contrast against the
  background or cursor uses the standard overlay strength. This keeps
  a white cursor visible even when Select All would cover it in white.

  Run `--terminal-primary` with `FINN_TEST_VTE_COLORS=1` to check
  the cursor and selection pixels, clipboard and foreground input on
  a private seat. On GTK 3 with VTE 0.80.1, separate tests on x86_64
  and emulated ARM64 covered light and dark themes, a new accent,
  missing and invalid settings, matching colors, splits and tabs.
  The two builds matched in 143 window pairs with the updated code.
  These checks cover the preview's flat background. A foreground
  program drawing its own cell backgrounds can look different.
- [x] Set `colorScheme` in `finn/finn-terminal.conf` to choose a built-in
  grid palette when a GTK Terminal pane opens. In profile order,
  0 selects FinnOS, 1 Dracula, 2 Nord, 3 Gruvbox Dark, 4 Tokyo Night,
  5 Solarized Light and 6 Hacker. The selection supplies the paper,
  ink, accent and both ANSI banks. Title bars and controls still use
  the desktop theme. An absent, malformed or unknown index keeps
  the usual desktop colors and VTE palette.

  Set `FINN_TEST_VTE_SCHEME=1` with `--terminal-primary` and Pillow to
  check Solarized Light in reverse video and on the alternate screen.
  The earlier build ignored the index. Private x86_64 and emulated
  ARM64 checks compared all seven palettes to the Rust Terminal with
  contrast correction on and off at 1× and off at 2×. All 21 pairs of
  windows matched. Three shells retained separate profiles across
  a theme change, a tab switch and hiding and restoring a split.
- [x] On Linux x86_64 and ARM64, new GTK Terminal panes also read
  `finn/terminal-themes/*.conf` under the XDG configuration directory
  when `colorScheme` is set. Files load in filename order. A matching
  `name` replaces the colors at that index, including a built-in.
  New names start at 7. Names are case sensitive. A running shell
  keeps its colors if the file changes or disappears.

  Each file needs a nonempty `name`, six-digit `bg` and `fg` colors,
  plus `normal` and `bright` lists with eight valid comma-separated
  hexadecimal colors each. A leading `#` is optional. Without a valid
  `accent`, the fifth normal color supplies the cursor and selection
  tint. Inline overrides still take precedence.

  This lookup uses `/proc/self/fd`. It skips links, nonregular files,
  invalid UTF-8 and files larger than 64 KiB. To keep pane creation
  bounded, a directory with over 128 entries or over 1 MiB of eligible
  files falls back to the built-in list. Both limits were tested at
  the boundary and one entry or byte above it.

  Run the same `FINN_TEST_VTE_SCHEME=1` check to inspect Harbor in
  `local-scheme/`. The first local palette keeps its index after a
  later file replaces it. Private x86_64 and emulated ARM64 checks
  also compared a Nord replacement, two local names and fallback
  behavior at 1× and 2×. One restored split differed only in the
  tab arrows. Without the SVG loader, GTK drew triangles on both
  builds. Check the loader and arrows on installed systems.
- [x] With `customTheme=true`, each new GTK Terminal pane reads
  `customBg`, `customInk` and `customAccent` from `finn/finn-terminal.conf`.
  Use six hexadecimal digits with an optional leading `#`. Missing or
  invalid colors use the selected scheme, or FinnUI when no scheme
  is available. If the resulting text and background
  have less than 4.5:1 contrast, both use the live FinnUI colors.
  Switching the desktop theme checks that contrast again.

  The accent supplies the cursor and selection tint unless the pane
  has separate overrides. On a custom highlight, use black or white
  for a glyph if neither grid color reaches 4.5:1. These preferences
  apply to terminal cells. The title bar and controls keep the SDK
  style. A running shell keeps its profile when another tab opens.

  Set `FINN_TEST_VTE_THEME=1` with `--terminal-primary`. Repeat with
  `FINN_TEST_VTE_COLORS=1` as well to check tint precedence. On x86_64
  and emulated ARM64, three live shells retained two different profiles
  across a theme switch, horizontal and vertical splits, hiding and
  restoring the split. All eight pairs of windows matched. A true-color
  strip, palette index 172 and the two ANSI reds retained their colors.
  These checks used private Wayland sessions.
- [x] With `customTheme=true`, set `customNormal` for ANSI indices 0–7
  and `customBright` for 8–15. Each accepts eight comma-separated
  six-digit colors with optional leading `#` characters. A missing or
  malformed list uses that half of the selected scheme, or the GTK 3
  VTE defaults without a scheme. Open a new pane to read changes.

  By default, the GTK preview adjusts the saved colors against the
  pane background. It leaves normal black alone and targets 4.5:1
  for bright black and 3:1 for the remaining entries. Set
  `contrastGuard=false` to keep the exact values. Switching themes
  rechecks contrast when the effective background changes.

  Run `--terminal-primary` with `FINN_TEST_VTE_PALETTE=1` for an exact
  comparison with contrast correction disabled. Private x86_64 and
  emulated ARM64 runs also checked direct, indexed and inverted
  foreground bands in 42 states per target. Two temporary colors
  set by a running program survived the theme switch. Resetting them
  restored the profile colors for the current background. True color
  and index 172 were unchanged.
- [x] Set `copyOnSelect=true` in `finn/finn-terminal.conf` under the
  XDG configuration directory to copy a left-button drag on release.
  Each new GTK Terminal pane reads this preference once. The preview
  keeps its normal PRIMARY-only behavior when the setting is missing,
  malformed or off. On VTE before 0.70 use Copy explicitly. On newer
  versions the drag uses the same three UTF-8 offers as Copy.

  A click, a held drag, Find and Select All leave the regular clipboard
  alone. A key press or loss of focus cancels the pending copy. A
  foreground program handling the drag still receives its own mouse
  reports. The drag does not send clipboard text to the program.

  Run `--terminal-primary` with `FINN_TEST_VTE_SELECT=1`, then repeat
  with `0` and `default` for disabled and missing preferences. With
  GTK 3 and VTE 0.80.1, both previous builds placed the selection only
  in PRIMARY even with copying enabled. Updated x86_64 and emulated
  ARM64 builds matched across 83 window pairs. These included a new
  tab with a different preference, a 360 px dark window, Find, a key
  during a drag and a foreground reader with mouse reporting enabled.
  A separate System UI build and the extracted x86_64 review package
  each matched the 19 enabled captures.
- [x] In the GTK preview, open the pane menu and choose **Copy All
  Output** to copy the active screen and its retained scrollback.
  This works without selecting first. Switching to the alternate
  screen limits the copy to that screen. History that a program
  already erased or that VTE discarded is unavailable.

  The action uses VTE's synchronous text writer when present. It
  offers plain UTF-8 with soft wraps joined, cursor gaps filled with
  spaces and interior blank lines preserved. It trims padding on
  each line and empty lines at the end. The 4 MiB limit applies to
  VTE's output before trimming. Empty text and failed or oversized
  writes leave the current clipboard in place. An in-window message
  disappears after four seconds without resizing the terminal.

  Run `--terminal-controls` with a separate clipboard reader. The
  first example selects a word in scrollback, checks the full copy
  on all three text targets, then copies the original selection.
  The split pane repeats the full copy without a selection. A raw
  foreground reader should receive only the final test character.
  In separate Linux tests VTE 0.80.1 on x86_64 and emulated ARM64
  wrote a 541-byte sample into an exact fit and reported failure
  with one byte less. Both VTE libraries reported no SIXEL support.
  Image output needs a suitable runtime and separate verification.

  On Sway at 800×500 light and 360×260 dark, both builds kept the
  scrolled view and primary selection intact. A separate reader
  received the alternate screen alone, kept it after an empty copy
  and received the original rows again after leaving that screen.
  The PTYs stayed at 19×95 and 5×40 throughout. The fixture clears
  history only before the initial output. Clearing scrollback from
  the alternate screen also erased earlier normal rows in VTE 0.80.1.
- [x] GTK Terminal displays command progress on individual tab labels.
  The strip follows the existing Rust Terminal's two-pixel tab track.
  The GTK preview uses the live FinnUI accent and GTK warning and error
  colors. With VTE 0.80 or later, commands can send OSC 9;4 with the
  string terminator (ESC followed by backslash). VTE 0.80.1 ignored
  the BEL-terminated form on Linux. Missing properties leave the label
  unchanged. Clearing a report or exiting the shell clears its strip.
  The label exposes the state as an accessibility description. Check
  screen-reader announcements separately.

  Set `FINN_TEST_VTE_PROGRESS=1` for the `--terminal-controls` run
  above. At 800×500, the 25% and 75% examples filled 14 and 41 pixels
  of a 54-pixel track. Pause, error, indeterminate and clear reports
  left the 19×95 PTY unchanged. In separate Sway runs on x86_64 and
  emulated AArch64, two tabs and the split kept independent progress
  through shell exit and hide/show. At 360×480 a live accent change
  recolored the strip. Indeterminate progress moved with animation
  enabled and stayed centered with Reduce Motion on. Test older VTE
  builds separately.
- [x] In the GTK preview, use Ctrl+Shift+F or Search in the pane's
  action menu. Type part of a line to select a literal match in that
  pane's VTE scrollback. Aa toggles case sensitivity. Enter and
  Shift+Enter move between matching lines, wrapping even with one
  result. VTE 0.80 selects the first occurrence on a line. Repeated
  occurrences on that same line are not separate navigation stops.
  Escape clears the field and returns focus to the terminal. The
  selection remains available to Ctrl+Shift+C. The field accepts up
  to 512 characters. VTE provides no match count. Runtimes missing
  the search API keep their original keys and menu.

  With `--terminal-controls`, the independent reader checks both cases
  of a string containing `.[7]`, a single match and plain Ctrl+F delivered
  to a foreground job. The test also compares UTF-8 and plain text from
  the exited shell. GTK's text conversion previously changed é to a
  literal `\u00e9` for plain text readers. On VTE 0.80 at 800×500 light
  and 360×480 dark, the two Sway runs on x86_64 and emulated AArch64
  matched in 30 frame pairs, including a miss and searching 75 lines
  back through the menu. All three Wayland text targets returned
  identical UTF-8 for the selected history entry. In a split with
  different text in each pane, the match came from the focused pane.
- [x] For shells that emit OSC 133, GTK 3 VTE 0.80 tracks prompt
  positions in its own scrollback. Use Ctrl+Shift+Left and Right for
  previous and next prompt. VTE's Ctrl+Shift+Up and Down scroll one
  line. The separate Rust Terminal uses those vertical arrows for
  prompt navigation. The preview keeps VTE's vertical arrow behavior.

  Set `FINN_TEST_VTE_PROMPTS=1` with `--terminal-controls`. The test
  uses `seq` to print 550 lines before marking three prompts, past the
  512-line default on this build. On x86_64 and emulated AArch64 it
  checked the top visible row after three backward and two forward
  jumps. Unmarked prompts between the colored rows were skipped.
  The 19×95 grid stayed fixed and a raw foreground reader received
  only the subsequent Ctrl+F. Separate Sway runs used just OSC 133
  without shell-specific prompt hooks. Test the installed shell
  integration and older VTE builds separately.
- [x] GTK Terminal recognizes the physical Ctrl+Shift command keys on
  Linux when the active layout produces a non-Latin letter. This covers
  Copy, Paste, Select All, Clear, Search, New Tab, Split and Close.
  Latin layouts keep their logical letters. For terminal commands the
  fallback excludes plain Ctrl, Alt combinations, dead keys and
  punctuation. It leaves the GDK event intact for VTE if no action
  handles the key.

  Run `python3 tests/check-native-clipboard.py BIN_DIR --shortcut-layout ru --terminal-bin DESKTOP`
  with GTK 3 and VTE 0.80. Repeat with `gr`, `il`, `us`, `fr` and `de`.
  On a Russian-only seat the previous preview typed the shortcut letters
  at the shell prompt. No new shell appeared and the reader got no offer.
  On x86_64 and emulated AArch64 the updated preview passed all six
  layouts. Each run pasted distinct text into two tabs and a split,
  selected and copied it, then copied just the matched digits from
  Search. The test leaves the pasted text unsubmitted. A separate run
  on the Russian seat used three raw foreground readers. Clear erased
  the visible split contents. Ctrl+Shift+W hid the split and then
  closed the second tab. Restoring the split returned to its original
  reader. Only the intended input reached each reader. Check physical
  keyboards and live layout changes on installed systems.

  In Search and Rename Tab, Ctrl+A, C, X and V use the same layout
  rules to edit text. The input method gets the first chance to handle
  these keys. In the terminal grid Ctrl+C still reaches the job.
  Previously the Russian search field on both Linux targets produced
  no clipboard offer for Select All and Copy. The same check failed on
  a Greek x86_64 seat. The layout test now cuts a numeric search,
  pastes a different value after a digit and reads the combined text.
  On private Sway seats, changing virtual keymaps with wtype also
  dropped Ctrl+C in Rename Tab. The updated preview returned the shell
  title, saved name and restored title to wl-paste on both targets.
- [x] Keep the GTK Terminal preview connected when a tooltip closes.
  The Rust review compositor disconnected the client with `invalid object`
  after cancelling Close All, hovering Close and pressing a key. GTK
  uses a separate popup for tooltips. On a Wayland display advertising
  `finn_desktop_v1` without `wl_subcompositor`, the preview now shows
  delayed, pointer-transparent hints inside the window. This identifies
  the current review environment. Wayland has no separate popup global.
- [x] In `--terminal-controls`, hover Close after cancellation, dismiss the
  hint with Ctrl+U and check focus and shell identity. Move from the second
  tab to the window edge in one step and require the hint to disappear.
  GTK sometimes queried the old coordinates until the next motion.
  Both checks passed on x86_64 and emulated ARM64. Changing tab titles
  were checked in both themes and split-pane hints in light mode. On Sway
  GTK popups still worked at 800 and 420 pixels wide.
- [ ] The Rust review compositor still needs general `xdg_popup` support.
  Retest other clients and remove the Terminal workaround once popup
  configuration and dismissal are reliable.
- [ ] Reconcile the existing standalone System UI lockfile before export.
  At `daab4de` with SDK `d496f1f`, Cargo 1.101 rejects the unchanged
  workspace with `--frozen`. An offline resolution in a disposable copy
  removed unused bitflags 1.3.2 and added no packages. The preview built
  with this resolution and the updated terminal module. Neither checkout
  needs a lockfile change to run the integrated preview.
- [x] Forward the requested MIME type and pipe to the live source. Require
  a focused, authorized recipient and a current offer. Reject stale serials
  and retire ownership on disconnect, lock or logout. The ARM64 daemon
  suite passed 22 tests. Drag-and-drop, primary selection, persistent
  clipboard history and input methods remain outside this check.
- [ ] The installed ARM compositor crashed again after the application sweep.
  Core 459 faults during Qt posted event delivery. Core 23865 has no usable
  symbolic caller. Neither trace establishes a root cause. Keep the installed
  path and the virtual seat results separate.

## Native integration checkpoint (historical)

- [x] Start `codex/native-integration` at upstream FinnOS `89bcde3`, including
  `1b67577` and three subsequent firmware changes. The upstream
  [CI run](https://github.com/Finn-Technologies/FinnOS/actions/runs/51688705180)
  passed. The two Linux guests each ran 271 tests with one interactive test
  ignored on this base.
- [x] Local Settings `30d852d` and Calculator `b1eb945` pin published SDK
  `2160be198d3241ec7c64f97756c22450630818e1` for their native clients.
  Both entry points in Calculator and the independent Settings client
  build without a sibling SDK. The staged [export checks](repositories.md#independent-native-clients)
  passed host tests and frozen release builds, including SDK font and token inputs.
- [ ] Keep production registry and component pins unchanged pending review.
  Console `de49596` matches the integrated Rust source, with separate
  licensing and documentation differences. Review remaining differences in
  Hardware, System UI, legacy SDK, GTK Settings, Notes, DeepSystem and Viewer
  before synchronizing those exports.

## Previous published checkpoint

- [x] Use FinnOS with SDK `2160be1`, Settings `2222288` and Calculator
  `2fc44e0` on the same review branch. Place the SDK in a sibling
  `FinnOS-SDK` directory for the standalone path dependencies. FinnOS
  `6ea2832` includes the latest native Calculator work. The separate
  desktop commit preserves the pre-existing shell edits for review.
- [x] Host lint, unit tests and ISO tree checks passed. The Python suite
  ran 638 tests with 40 skipped. Strict Clippy passed for the native SDK,
  Settings and Calculator. The two Linux guests each passed 271 Rust
  workspace tests. The one ignored GTK terminal launch test passed separately
  with VTE extracted in a private directory. GDK warned about the keyboard
  seat in both runs. The Wayland traces show the seat advertised but no GTK
  bind request. Verify keyboard interaction separately.
- [x] Build with `bash vm/native-review.sh build/native-review release`
  on ARM64 and use `debug` on the emulated x86_64 builder. Two builds
  in each guest matched byte for byte. The packaging check rejects missing
  libraries and Qt or GTK linkage in the four review executables. Follow
  the extracted README as an unprivileged user. The review packages are
  Linux programs for a private virtual output. UEFI images only check
  bootloader handoff. Both handoff tests passed in QEMU.
- [x] Use `tests/check-native-wayland.py` and `tests/check-native-captures.py`
  to verify light and dark client captures at 1280×832 on both architectures
  and at 2560×1664 on ARM64. Local review files are under
  `build/native-review/` with the gallery in `captures.html`, checksums in
  `SHA256SUMS` and raw evidence under `build/continuation/`. Preserve these
  ignored directories before cleaning. The installed desktop captures are
  from the older Qt session.
- [x] Run `python3 tests/bench-native-windows.py PATH_TO_EXTRACTED_BIN`
  on ARM64. After warm-up, 30 Settings cycles exercised maximize, restore,
  minimize, refocus and close. The same server sampled every five cycles
  held 26,156 KiB RSS and five open descriptors after close. The wallpaper
  returned exactly. Median map observation was 86.81 ms including 80 ms
  polling. Over 20 seconds idle the server used 0.01 CPU seconds and
  Settings used less than one measured tick. Long-duration resource
  growth and physical frame latency remain open.
- [ ] Before production cutover, investigate the installed ARM desktop crash
  and the GTK seat warning. Complete the parity gates below. The x86_64
  guest is a generic Linux builder. Full installer media, branch CI, physical
  devices and whole-desktop Figma pixel comparisons remain unverified.

## Session

- [x] Run all 14 Rust session tests on macOS, including kernel peer identity, rejected UIDs, socket ownership, framing, registry and launch validation. Use `cargo test --locked --manifest-path rust/Cargo.toml -p finn-session-client`. The host broker uses getpeereid. Linux retains SO_PEERCRED.
- [x] Repeat the session tests on Linux in both disposable builders.
- [ ] Compare the registry, Store, Android and file-open behavior with the installed broker before switching services.

## Recovery

- [x] Reject live and nested mapped system volumes, read-only and busy media, unsafe repair targets, inappropriate ESP reuse and A/B shrinking in the Rust planning paths covered by the tests. Validate inclusive free-region bounds and overflow. Disk operations remain unapproved for execution.
- [x] Add 12 host regression tests to the original six. Exercise offline digest checks, firmware, capacity floors, target selection, repair and disk operation plans without invoking disk tools.
- [ ] Keep the shipping installer authoritative. The Rust planner still needs the current installer argument contract, disk identity revalidation, owner-signed media rules and filesystem-aware resize procedures. A successful plan alone does not establish that it is safe to execute.
- [x] Validate requested extents against aligned unallocated space, convert sector offsets to bytes and reject overlapping or stale deletion targets. Partition creation plans specify inclusive byte bounds.

## Printing

- [x] Test CUPS option discovery, default selection arguments, page range validation, title, copies, paper, colour, duplex, orientation and scaling in `finn-printing`. Seven tests pass without submitting a job.
- [ ] Verify printer discovery, defaults and submissions on real queues. Port the print sheet, PDF preview, page imposition and export before retiring the existing pipeline.

## Native clients

- [x] Build independent Settings and Calculator executables with shared Fixel Display shaping, vector assets, generated colour pairs, hit targets, window buttons, focus traversal and live theme polling. From `rust/` run `cargo run --locked -p finn-settings-native` or `cargo run --locked -p finn-calculator-native` on Wayland.
- [x] Test About at 800×500 logical pixels and scales 1, 1.25 and 2, compact search at 360×480, dark window buttons, hardware parsing and calculator input. The Settings option `--snapshot PATH [--dark]` writes an isolated client render for diagnostics.
- [x] The standalone and integrated Settings builds open Wi-Fi, Bluetooth,
  Network, General, Appearance, Display, Sound, About, Users and Power
  natively with `--page=KEY`, `--page KEY` or `-p KEY`. The integrated
  review adds four pages, for 14 of 15 sidebar destinations. Software
  Update and individual actions such as account changes still open full
  Settings. For any known page the build cannot open itself, the client
  asks the session to launch the registered Settings with a single
  normalized argument. Unknown pages and extra arguments fail before
  dispatch. Snapshot mode stays isolated from the session.
  See [Settings routing](#settings-routing) for the SDK requirements.
- [ ] The installed ARM64 Display handoff passed earlier. Recheck the other
  pages in a real session. Keep the existing app registered while any route
  delegates to it. Additional pages, full translation coverage, assistive
  technology and content scrolling remain open.
- [ ] The Linux CPU surface presents premultiplied ARGB or advertised ABGR. Verify shadows and hardware presentation timing before switching the registry. Dark and compact variants extend the light reference. Calculator uses the existing expression parser. Verify history, keyboard and scientific parity before switching the registry.

### About

Open `--page=about` and choose **Copy details** to share the system,
RAM, storage, CPU and GPU readings from the cards. Enter and Space
activate the focused button. F5 refreshes the readings. A click held
across a refresh is discarded. Search retains its own Copy command.
The button needs both a clipboard provider and a usable reading.

In the integrated client, **Copy requested** means Settings queued
a clipboard offer. Only a reader can verify delivery. The message
contains no machine details. It clears on refresh, a focus change or
navigation. Short windows keep the GPU reading visible. The pinned
standalone SDK still uses the original button without this notice.

On private Wayland seats, a separate reader checked the previous and
current releases on x86_64 and emulated ARM64. English, German and
Turkish runs covered clicks, Enter, Space and three resizes. All 72
reads matched the expected processor and retained the same snapshot
until refresh. The 36 new messages stayed within the notification
area. At 480 px high the shadow reaches the bottom edge. An initial
comparison mixed keyboard focus states after Tab. With the same
focus sequence, 54 pairs matched outside live RAM and storage values.

The report uses the full values behind the cards, including localized
capacity labels. It omits missing readings and fields over 512 bytes
or containing control characters. It excludes the device name, kernel and display metadata
from the Qt controller's larger system report. A clipboard offer does
not prove another application received the text.

The CPU card follows the Qt controller's model and clock formatting.
It removes literal `(R)` and `(TM)` marks and shows any clock after
` @ ` in the secondary text color. If no model can be read, the
integrated client pairs the running machine's architecture with
**Model unavailable** when the system reports an architecture.
The pinned standalone build can still show **Unavailable**.

When Linux provides ARM implementer and part codes instead of a
model name, each pair must come from a single processor record.
The card groups distinct parts by implementer and counts unique
logical processor IDs. Earlier builds could pair fields from different
records and label logical processors as physical cores. The count
reflects the IDs in `/proc/cpuinfo` and can exceed a process's CPU
quota. Copy details includes the full reading and localized count
within the existing length and character limits.

About lists graphics adapters in numeric DRM card order. The first
gets one line. Additional adapters share the second. The visible text
can shorten to fit, while Copy details keeps the identifiers from the
same snapshot. F5 reads the cards again. Changing the language updates
the captions without reading new devices.

Intel and NVIDIA use the FinnOS catalog labels from the Qt Settings
controller. The card preserves reported device IDs and shows AMD when
only the vendor is known. A vendor ID alone cannot establish a Radeon
model or which adapter draws the desktop. When no vendor can be read,
Settings looks for a device tree compatibility string, then a driver
name identified as such. Neither supplies a model name.

Separate Linux builds used temporary DRM trees on private Sway seats.
The checks covered numeric order, hot removal, connector and render
nodes, a malformed card name, unknown identifiers and driver fallback.
In English, German and Turkish, 180 clipboard reads matched the fixture
values before and after the change. All 90 pairs of GPU cards matched
between x86_64 and emulated ARM64. In 24 dual-adapter cases both rows
were visible at 360, 645, 700 and 800 px. Installed hybrid graphics
and physical hotplug still need a hardware check.

For a visual reference, the Qt 6.8.2 FinnStatCard ran offscreen on
x86_64 Linux in light and dark mode. At 258 pixels it clipped both
the second part code and the count. Native Settings keeps short values
on the same line and moves long ones above their suffix within the
70-pixel card. Very long names can still elide. Check the clipboard
for the complete value when it fits the report limits.

On Linux, all 60 rendered samples and 15 reports for five synthetic
CPU profiles matched on x86_64 and emulated ARM64. They covered
English, German and Turkish at 1×, 1.25× and 2×, including dark
mode and high contrast. Separate Sway runs checked 72 clipboard
reads across the previous and current clients. The first ARM64
check incorrectly expected the host's x86 model. Read the expected
model inside the emulator. Its virtual processor string is different
and does not establish what a physical ARM system will report.

Across 42 paired Sway captures at four sizes, changes outside live
capacity readings were confined to the x86 model. In the larger
Wayland review, all 160 window records matched. Of the frames, 96
were identical and the others differed only in these readings or
where they showed through the translucent Calculator window.

Run `python3 tests/check-native-clipboard.py BIN_DIR --settings-paste`
on Linux. A second client reads UTF-8 after a click, Enter and Space.
Each action must offer the same report exactly once. Ctrl+Space should
leave the clipboard alone. The check counts offers through the first
search cut so even a delayed extra offer fails the test. The search
and paste checks replace the selection. The x86_64 and emulated ARM64
builds passed with a private software compositor. This check skips
the optional GTK stage when the terminal preview is absent.

Separate Sway runs covered English, German and Turkish at 360×480,
645×480, 800×500 and 1152×720 on each architecture. Copying after
resize, Enter and Space preserved the original report. Refresh during
a press kept the previous clipboard contents. The 24 settled frames
matched the previous layout outside the new button and the live RAM
and storage readings. Wait for the title controls and two identical
frames after resizing. One earlier ARM64 capture still showed the old
surface centered inside the new bounds. A Search assertion also timed
out under load. The repeat checked for the selection itself.

### Window controls

Double-click the free title area in Settings or Calculator to maximize.
Double-click there again to restore the window. The button uses the
original FinnOS `collapse` glyph while the compositor reports maximized.
An SDK export without this asset keeps the expand glyph. The local
reference was the Qt 6.8.2 Settings window on Linux. A Qt Test double
click on either side of its sidebar divider maximized the offscreen
window and a second one restored its original 800×500 size.

Title and text clicks share a 400 ms interval and four logical units
of movement tolerance. A title drag asks the window system to move
only after crossing that threshold. An immediate move request on press
could hand the pointer to Sway before it delivered the second click.
The buttons, gaps in the controls and client actions take precedence.

Winit can deliver several clicks together after a slow frame. On a
single Wayland seat the SDK reads primary press times for this window
from the same seat used for paste. It keeps at most 32 timestamps in
memory, handles the protocol counter wrapping and consumes a time even
when another control takes the press. If either timestamp arrives late,
the pair uses local delivery times. The SDK discards late timestamps to
keep the remaining presses in order. With multiple seats or after a seat
change it falls back to local timing. Repeat slow-input checks in those
configurations on an installed desktop.

The default `check-native-wayland.py` review briefly pauses each test
client, queues two clicks 640 ms apart and checks that the normal size
survives. It also tests clicks too far apart spatially, a close pair
and the reverse gesture. It checks the restored sidebar, calculator
result, control buttons, focus and committed window bounds. A change
in maximized state invalidates the old surface coordinates. Reusing
them on restore used to highlight Minimize with the pointer outside
Calculator. Run the checks at both scales.

These checks use complementary Linux compositors. The private Rust
compositor applies maximize and restore. Under headless Sway the same
clients sent the maximize request but remained floating. Sway accepted
the interactive move and the test window moved 137 logical units to
the left. In both environments the test input is virtual. Repeat on
installed desktops with a real pointer, multiple seats and outputs.

Drag a side or a corner of a floating window to resize it. The native
SDK uses the five-unit sides and twelve-unit corners of the desktop
`FinnApplicationWindow`. Edges use surface coordinates even when the
content is scaled down to fit. Visible buttons and editors take priority
where they overlap a handle. A drag that started in a slider or field
stays with that control. Maximized and fullscreen windows have no resize
handles. The pointer follows the direction of the handle, uses a hand
on actions and an I-beam over text fields.

On Linux, Qt 6.8.2 reported the directional cursors on the four sides
and four corners of Settings and an arrow at the same edges when
maximized. Previously only the lower right corner resized in the native
clients. Under headless Sway, x86_64 and emulated ARM64 Settings resized
in all eight directions at both 1× and 2×. The virtual pointer moved
28 units right and 18 down. The test compared the resulting window
origin and dimensions and checked each Wayland resize direction.

Run `bash tests/check-native-calculator.sh BIN/finn-calculator-native OUT`
to repeat the eight drags in Calculator. The private Calculator trace
in `OUT/client.log` lets the test wait for Sway's pointer grab and the
client's frame callback, including on slower emulators. The original
pointer movement can otherwise precede the resize request. Inspect
`OUT/resize.txt` for the local grab coordinates, origin change and size.
The compositor must support interactive resize for this check.

As in the Qt 6.8.2 Settings reference, the corners become square when
maximized or fullscreen. The native SDK keeps its existing glass colors.
Both layers, the opaque fallback and the Wayland blur region now follow
the same radius. On returning to the desktop the controls and title
restore the rounded frame. Fullscreen uses the compositor's exit request
instead of asking to maximize an already expanded window.

On both Linux targets the private Rust compositor received one full
1280×832 logical blur rectangle when maximized and the original rounded
region after restore. Across 32 paired Settings and Calculator captures
at 1× and 2×, the only changes were in the four corners of maximized
windows. The rendering tests also cover a 1.25× buffer. The Sway test
checks Calculator's fallback without blur using `fullscreen.png`. In
Settings the restore button and title double-click both exited fullscreen
on a private 1× and 2× seat. Wait for a frame callback before sampling
the restored corners. On emulated ARM64 a configure could precede the
new buffer by more than two seconds. Physical outputs remain untested.

#### Rounded controls on a flat background

Settings and Calculator draw each control normally on first paint and
after a resize. On later repaints at 1× and 2× the integrated SDK can
reuse a rounded control over a solid background. It checks every pixel
in the target and the two-pixel border. A single different pixel, a
clipped edge, an unsupported size or a fractional scale sends the draw
through the original path.

The key includes the exact coordinates, size, radius, scale, resolved
fill, outline, contrast mode and background. Only runs of identical
pixels and identical rows are shortened. The SDK keeps the original
antialiasing. It never saves a nonuniform background. It discards
unused entries at the end of the paint. Each window holds at most
128 entries and 128 KiB of runs and rows, plus bookkeeping. Offscreen
frames and viewports still call the vector renderer.

Run `cargo test --locked --manifest-path rust/Cargo.toml -p finn-native panel::tests`
to check mixed backgrounds, changes to the palette, strokes, resizing
and both cache limits. Use the combined seat test for input and focus,
including the gallery, and `--contrast-fixture` for palette changes.

A separate comparison generated 48,000 shapes on x86_64 and
8,000 on emulated AArch64. All 50,400 cached draws and 8,001
additional trials on a resized surface matched the vector output
byte for byte. Each architecture matched all 88 settled pointer
captures and 42 scale, resize and theme captures in Sway. The
intervening repaint requests covered every observed pixel change.
The combined input test matched 159 earlier images for each
architecture and for the extracted x86_64 package. All three
also matched the ten contrast images and window lists.

### Native card outlines

- [x] The integrated SDK draws the half-pixel outline inside a card,
  after the solid fill or gradient. A centred stroke had spilled into
  the gap between cards, and the gradient covered its inner half on
  About. The window buttons use the same card outline. Ordinary button
  borders and the one-pixel high contrast outline retain their original
  geometry. Repaints distinguish solid cards, gradient cards and
  ordinary controls even when their bounds and colours match.

  At 1×, the top of the device card now matches the Desktop reference
  at #F8F8F8. Across its five About cards and the Sound alerts card,
  the sum of absolute RGB differences from the English light reference
  fell by 48.8% to 70.3% per card. Each measurement covers a band three
  pixels inside and two outside the card bounds, including the corners.
  The sidebar, disabled audio controls and dock still differ.

  The SDK checks light and dark edges at 1×, 1.25×, 1.5× and 2×.
  In headless Wayland, x86_64 and emulated ARM64 matched across 18
  Settings window pairs, excluding live CPU, memory and storage values.
  The only changes at 1× light and 2× dark were around the card edges
  and the window buttons. High contrast About and Sound stayed unchanged.
  Ten further capture pairs checked live contrast changes in Settings
  and Calculator, including keyboard focus and palette restoration.

### Sidebar search outline

- [x] Settings uses the SDK’s inset outline for the idle sidebar search
  field. The outline stays inside the 226 × 30 pill at the default
  window size. The hit area stays fixed. Focus and high contrast keep
  the stronger centred stroke. Inline search and builds against the
  earlier SDK keep their original borders.

  In both light English Desktop frames, measure a band two pixels
  inside and two outside the field at (252, 230), radius 15. At 1×,
  total absolute RGB error across those 1,940 pixels fell from 23,612
  to 17,036. The inside improved from 12,545 to 4,667. The outside rose
  from 11,067 to 12,369. The straight outer edge now matches the adjacent
  sidebar, whose flat background still differs from the reference glass.

  The border test covers light, dark, focus and high contrast at 1×,
  1.25×, 1.5× and 2×. On headless Wayland, 18 Settings window pairs
  matched across x86_64 and emulated ARM64 outside live About readings.
  The focused query, text selection, compact layout and high contrast
  captures were unchanged.

### Small SVG symbols

- [x] The native SDK samples seven Settings badges, the magnifier and
  three window symbols on a 3 × 3 grid through 2×. It keeps one
  rendering per symbol and interpolates adjacent coverage rows during
  vertical scrolling. A change of scale, horizontal pixel alignment or
  tint replaces that rendering. Larger scales keep the original path.
  The cache adds work on first use. Warm redraws alone cannot establish
  launch time or frame rate.

  Compare the English light About and Sound windows against their
  1280 × 832 Desktop frames at 1×. Centre a 22 × 22 pixel box on each
  of the first seven badges and a 20 × 20 box on the magnifier and
  each window symbol. All eleven boxes moved closer to the reference
  on both pages. Total absolute RGB error fell from 40,125 to 25,109
  in About and from 40,018 to 25,002 in Sound. The About information
  badge keeps its own artwork and is outside those measurements.

  The SDK tests cover fractional positions, clipping, tint changes
  and repeated scrolling at 1×, 1.25×, 1.5× and 2×. On headless
  Wayland, 18 Settings window pairs matched across x86_64 and emulated
  ARM64 outside live About readings. Check light English, high contrast
  and dark Turkish, including a selected query and the compact layout.
  Sway used the solid fallback. Repeat on the headless Finn compositor
  with its default wallpaper. Open About and Sound directly, maximize
  each page and restore the window. Check a light 1× output at 1280 × 832
  and a dark 2× output at 2560 × 1664. Both targets sent a rounded
  blur region, one full rectangle and the original rounded region.
  The twelve pairs of lossless output captures matched outside live CPU,
  memory and storage values. Restoring the window also restored those
  pixels outside the changing values.

  For the light 1× comparison, include all three channels of the
  250 × 500 sidebar starting at (240,166), including the extra scroll
  indicator and the information badge. Mean absolute channel differences
  from the Desktop frames were 1.32 for About and 1.32 for Sound on a
  0–255 scale. On the solid fallback they were 5.29 and 5.28. This
  compares two compositors with the same client. Check the blur,
  physical display and scroll feel on an installed system.

### Text rendering

- [x] Settings aligns its page and sidebar headings, search field, sidebar
  rows, About cards and Sound alert labels with the text baselines in the
  Desktop reference. The SDK positions labels by the centre of the capital
  letters. Settings rounds the distance from that centre to the baseline
  using Fixel Display's cap height. Fractional scroll offsets still apply.
  At 1× the sum of absolute differences in estimated ink coverage fell by
  79.2% for Settings, 75.9% for About this device and 75.5% for Sound. This
  compares the same title crops before and after alignment with the
  English reference. The sidebar material and disabled Sound controls
  still differ. In headless Wayland, English light at 1× and Turkish dark
  at 2× matched between x86_64 and emulated ARM64 across search, selection
  and resizing from 800 to 620 and 360 logical pixels. The About comparison
  excludes live CPU, memory and storage values.
- [x] The integrated native SDK keeps Fixel Display for existing text glyphs.
  It looks up missing clusters in the installed Noto families, including
  Arabic, Hebrew, Indic scripts, CJK, math and symbols. Neighbours using
  the same face are reshaped together. Measurement, ellipses, painting
  and pointer selection use the same advances and UTF-8 cluster offsets.
  A label at its exact measured width keeps the last glyph even when
  individual fractional advances round upwards.
  Font files are loaded on demand from fixed system directories. A missing
  family or unsupported character falls back to the visible Fixel placeholder.
  The client reports missing coverage once without logging the label contents.
  The outline cache holds at most 4,096 entries.
- [x] The SDK uses the installed Noto Color Emoji bitmap strikes for
  emoji presentation. A text selector keeps the outline font. A modifier
  can select colour even if the base symbol normally displays as text.
  Small labels average premultiplied pixels to keep fine detail. The SDK
  checks font and PNG dimensions before decoding and caches at most 64
  scaled glyphs, each up to 256×256. Fonts still load only on demand.
  Unsupported images retain the existing outline fallback. Noto Color Emoji is
  provided by both image package lists.
- [x] The integrated SDK and Settings use Unicode 15.1 extended grapheme
  boundaries for hit testing, selection, horizontal scrolling, movement
  and deletion. A shaped ligature can still contain several editing stops.
  A combining mark, a flag pair or a joined emoji stays with its base.
  This controls editing even when an emoji has no installed glyph.
  The pinned standalone Settings build still uses Unicode scalar offsets.
- [x] Integrated SDK labels and editable fields resolve single-line
  bidirectional text using Unicode 15.1 (UAX #9). The renderer shapes whole
  graphemes in directional runs, including fallback fonts and mirrored
  brackets. It keeps the underlying UTF-8 order for truncation and copying.
  Pointer hits follow the displayed glyphs. A logical selection or preedit
  can produce separate highlighted or underlined regions. At a shared edge,
  the caret favours the paragraph direction. Ordinary left-to-right labels
  keep the single-buffer path.
- Run `cargo test --locked --manifest-path rust/Cargo.toml -p finn-native -- --include-ignored`
  with Noto Sans, math, symbols, CJK and Noto Color Emoji (Emoji 15.1 or
  newer) present and Unicode 15.1 data at
  `/usr/share/unicode` (or set `FINN_UCD_DIR`). The conformance test checks
  all 1,187 lines of the official grapheme test cases. The bidirectional
  checks cover the resolved levels and order of 91,707 character cases
  and 770,241 class and paragraph direction combinations in
  `BidiCharacterTest.txt` and `BidiTest.txt`. Verify the generated ranges with
  `python3 rust/native/grapheme_tables.py /usr/share/unicode --check` and
  `python3 rust/native/bidi_tables.py /usr/share/unicode --check`.
  The emoji check shapes all 3,773 fully qualified sequences from
  `emoji/emoji-test.txt` as individual glyphs and checks example pixels,
  bounds and advances at 1×, 1.25× and 2×. Use `FINN_TEST_IME=1` on Sway
  to inspect the flag and joined emoji in the actual search field.
  Normal builds use the checked-in ranges and require no external data. Run
  `FINN_TEST_NOTO=1 bash tests/check-native-calculator.sh BIN/finn-calculator-native OUT BIN/finn-settings-native`
  for independent CJK selection, Arabic caret and mixed Hebrew and Latin
  selection checks on Sway. The latter checks both visual regions of a
  selection and reads the exact UTF-8 offer in both paragraph directions.
  In the earlier 40-frame runs, German and Turkish captures matched
  between x86_64 and emulated AArch64 on Linux. In the expanded German
  run with both flags and `FINN_TEST_OUTPUT=1`, all 56 frames matched
  between the extracted x86_64 archive and the emulated AArch64 build.
  Wait for the focused first row before testing End and Home. A delayed
  focus ring previously passed as a scroll during emulation. Clipboard
  offers can also precede presentation. Wait for the selection or switch
  to settle before comparing those frames.
  At a Hebrew boundary within a Latin line, the earlier build selected
  one extra letter. A separate Linux check used Qt 6.8.2 QTextLayout
  with Fixel Display and six short examples of numbers, brackets and
  mixed Latin, Arabic and Hebrew. The updated selection agreed with the
  reference at both interior Hebrew boundaries. The two Qt font fallback
  configurations varied slightly in width. No macOS session was available.
- [x] In integrated Settings fields, Left and Right follow the paragraph
  direction, even inside an embedded number. Shift extends the selection.
  Home, End, Backspace and Delete retain their logical meaning. A short
  right-to-left entry aligns against the right side of the available
  space, leaving the Clear control accessible. Long fields scroll the
  complete shaped line. Clipping a suffix before resolving direction
  previously reversed groups of digits once the preceding Hebrew text
  disappeared. Home and End reveal the corresponding edge as well as
  the caret, so the last digits stay visible after a round trip.
  The SDK clips glyphs, selection and preedit to the field. A pointer
  inside it uses the same scroll offset. A drag beyond the field can
  still reach the original logical endpoints.
  Linux offscreen checks on both architectures used the current Qt 6.8.2
  `SettingsTextField` and `FinnSearchField` components. The former yielded
  728 plain and Shift key positions across seven strings. The latter
  yielded 1,280 across nine strings. Left, Right, Home and End used the
  same logical rule on both targets. The integrated tests cover those
  examples and additional combining marks, isolates and emoji. The word
  shortcuts are checked separately. Run the Sway font check above to test
  the arrows, scroll restoration and an independent copy of the last digit.
  All 61 German frames matched between x86_64 and emulated AArch64 with
  the output, font and input method checks enabled. One earlier emulated
  run missed Copy after a double click. The test now waits for the word
  highlight first. In a separate Turkish dark window, eight frames and
  the copied last digit matched. Fixed delays captured two stale frames
  under emulation. Check for the new selection or scroll position before
  comparing captures.
- [ ] Check font coverage and regional forms in the installed images.
  Installed input methods and other colour font formats
  remain open. Standalone clients still use their previous SDK revision.

#### Repeated labels in a live window

The integrated SDK draws the first frame and every resized frame with
the original vector paths. On another paint at the same buffer size
it can reuse the alpha coverage of a glyph. The face, glyph ID and
exact scale and coordinates in the physical buffer must match. Ink,
opacity, selection and background come from the current paint. Emoji
bitmaps, viewports and offscreen renders keep their existing paths.

Keep the original coordinates when creating a mask. Translating some
Fixel cubic curves into a small tile first can change a pixel when
the curve is split. The test at (1103, 1092) covers such a curve.
The blend must match tiny-skia's premultiplied solid source-over
rounding on both opaque and transparent backgrounds. Rerun
`cargo test --locked --manifest-path rust/Cargo.toml -p finn-native glyph::tests`
when changing the rasterizer, colors or fonts.

Each cache retains at most 640 masks and 256 KiB of coverage plus
metadata. The SDK discards unused entries at the end of the paint.
A temporary one-byte-per-pixel plane lasts at most one paint, up to
4 MiB. Full caches, clipped or large glyphs and oversized windows take
the vector path. The allocator can retain memory after the SDK releases a mask.

Compare the release builds with the earlier frames in the live
scale, hover, high contrast and keyboard checks. The x86_64 and
emulated ARM64 clients each matched 88 pointer frames and 42 live
resize, scale and theme frames. Of 507 buffer attachments on Sway,
437 reused a slot after release. Both clients and the x86_64 review
package each matched the prior 150 Calculator and Settings captures
and 10 high contrast views. Qt 6.8.2 delivered a fresh frame after
six paired disconnects in each run. The installed ARM64 crash still
needs its own reproduction.

### Settings routing

#### Which Settings opens

The production catalogue maps `settings` to `/usr/local/bin/finn-settings`.
The default CMake install supplies the Qt app there. The GTK app under
`rust/apps/settings` also builds a binary named `finn-settings`. Check the
installed build before treating a window title or path as evidence. The
development catalogue from `rust/preview-registry.py` selects
`finn-settings-rs`. Neither catalogue selects the independent Wayland
client. To try it on a review desktop, verify the bundle checksums and
launch `bin/finn-settings-native` from the extracted directory.

Keep full Settings registered. The native client delegates some actions
to the session's `settings` entry. Mapping that entry back to the client
can reopen the preview or loop on a delegated page.

The Rust shell sends a single positional `display` argument from
**Search → Display settings**. The native client accepts this exact
shortcut and the explicit `--page=display` alias. Both open the same
page as `--page=displays`. The full Settings button still sends one
`--page=displays` argument.

The integrated native client accepts the nine lowercase page IDs
from GTK Settings in this tree. Pass exactly one of `wifi`, `bluetooth`,
`network`, `handshake`, `general`, `appearance`, `display`, `sound`
or `about`. Bare names open local views only. They never become
requests to full Settings. Other positional arguments and trailing
options are rejected. The integrated client also accepts
`--page=handshake`, `--page handshake` and `-p handshake`. These open
the Handshake panel in Network. Escape returns to Network. The
standalone client accepts the eight names used by GTK Settings at
`5c80365`. Its SDK lacks the panel, so it rejects Handshake.

Run `python3 tests/check-native-wayland.py BIN_DIR build/shortcuts --shortcut-broker BIN_DIR/finn-session-rs`.
Repeat in a fresh directory with `--dark --scale 2`. This uses a
private catalogue and a fixture for sharing. Each launch through
the test broker must match the direct page's sidebar and heading.
The Handshake checks also require a settings read and a return to
Network. Check installed launchers separately. Keep captures private
because About can show machine details.

In private Wayland sessions on x86_64 and emulated AArch64 the shortcut
previously exited before showing a window. With a disposable registry
for entry tests it opened Display. The dock, Control Center and the
Settings labels in Home and Search opened About. Clicking the image
above a label did not reliably launch the app. Recheck pointer and
keyboard activation with the installed shell. Test delegated actions
separately with a full Settings target.

Repeating the shortcut against the current Qt target of the production
registry opened About on both architectures. The broker delivered
`display` unchanged. The Qt client accepts `--page=displays`, which also
works with the native client. Retest that spelling from Search when
the shell is updated. Check the Wayland app ID as well as the page
heading. The Qt client uses `finn-settings` and the native preview uses
`finn-settings-native`. These tests used private registrations.

The Qt desktop also uses two separate arguments. Replaying
`--page display` and `--page notifications` against the Qt client on
x86_64 and emulated ARM64 produced a window with an empty content pane.
`--page displays` showed the display controls. The native client showed
the same Display page for both spellings and rejected Notifications
before opening a window. There is no native Notifications destination
yet. These checks replayed the arguments from the desktop menu and
notification centre. A full test still needs to click those controls
in the installed shell and verify the resulting window.

#### Available pages

Use `finn-settings-native --list-native-pages` to check a binary without
opening a window or contacting the session. The Linux review bundle enables
the integrated preference controls. To build these directly, add
`--features finn-settings-native/sdk-preferences` to the workspace build.
Leave the feature off for a standalone export against SDK `ccb9753`,
which predates the controls and runtime query. That build delegates
Language & Keyboard, Mouse & Touchpad, Compatibility and FinnIntelligence
to the existing Settings app.

With the integrated SDK, `--page=keyboard` opens Language & Keyboard
and `--page=privacy` opens General. Choose Security for auto-lock and
lock screen wallpaper. Searching for Privacy, Datenschutz or Gizlilik
in the corresponding language now opens Security when you select
the result under General. The shortcuts
do not add new entries to the sidebar or `--list-native-pages`.
The pinned SDK lacks the keyboard editor and Security button. That
build keeps forwarding the original shortcut keys to full Settings.

The Qt Settings application ran offscreen at 800×700 on x86_64 and
emulated ARM64. Each shortcut showed the same heading and content as
its corresponding page. Only the sidebar selection differed. The Rust
preview highlights the destination in both cases.

In the integrated build, choose the Network result labelled Network
Details, Proxy or VPN to open that panel. Network itself still opens
the overview. Typing a query does not read a profile or change the
connection. Selecting a panel refreshes the overview and makes
the same panel queries as its button. Searches for Import or DNS
do not select a file, profile or adapter.
Escape or Ctrl+[ returns to Network and focuses the corresponding
button. The next Back returns to the previous page. Forward opens
the overview without reopening an editor.

The previous client stopped at Network in all 36 keyboard cases.
The new client matched the button in every case, including the focus
ring on return. The headless Wayland checks covered 360×480 and
800×500 in English and German at 1× and Turkish dark at 2× on x86_64
and emulated ARM64. Clicking the result caption at 800×500 also
matched manual entry. All 90 content comparisons for those clicks
and subsequent Back and Forward actions passed. Nine initial ARM64
captures were early. Repeating the affected sequences waited for
the corresponding x86_64 frame.

The `--network-panels` and `--proxy-editor` checks exercise these
links with private helpers. The proxy check requires a single read
and no configuration file on return. These tests use simulated
connections. Verify installed service behavior separately.

#### Returning to a draft through search

If the active form is Proxy or Hostname, selecting that form again
through search returns to the unfinished edit. Previously, another read
replaced the draft. Returning to a form clears the search and leaves
no control focused. F5 still reloads saved values. Escape and Back
discard the draft. Choosing another page or a different editor starts
a new visit.

In private Wayland sessions, enter an unfinished hostname or choose
Manual and type a proxy address and bypass list. Search for the same
form by name, then repeat with an alternate caption or a partial name.
A separate clipboard client read the edited text. No extra read or
write reached either simulated service during these 56 returns.
All 28 explicit refreshes restored the original values. The 136 paired
captures matched at 360×480 and 800×500 across x86_64 and emulated
ARM64 in English and German at 1× and Turkish dark at 2×, with a
separate English check of the extracted x86_64 package.

The same rule applies to Auto-lock, daily schedules and display modes.
Two results can point to the same editor. For example, turn on Schedule
Eye Care, enter 19:41 and search for Schedule Dark Mode. Both schedules
share one editor. Returning to it leaves the time and switch unchanged
and removes keyboard focus from the time field.

The earlier preview lost the choice on all 36 returns in these three
editors. At the same sizes, languages and scales as the form checks,
the updated preview preserved all 42 choices including the packaged
runs. All 136 paired captures matched. The checks included a two-minute
lock delay and a 50 Hz selection at 1920×1080. F5 restored the saved
values in every case. The display helper received only list requests,
with no extra read on return. The fixtures left their preference files
unchanged. Lock timing and physical mode changes still need a device.

Wallpaper also keeps the gallery, Pictures chooser and preview open
when a search returns to the current editor. Choose Both and a photo,
change dimming and search for Dim wallpaper in Dark Mode. The photo,
target and switch should stay as selected. A reset or removal review
closes on return. The user must review the action again. Returning
during a gallery read keeps that read and clears deferred focus.

In private Wayland sessions the earlier preview lost all 12 choices.
The updated preview kept all 42 at the sizes and scales above. F5
left all 14 previews intact. After returning to the gallery, F5 restored
saved preferences in all 42 cases. The 200 paired frames matched after
waiting for 12 early Turkish ARM64 captures to settle. Preference and
photo fixtures were unchanged.

Run `--wallpaper-options` to check the draft, preview and link between
the desktop and lock screen. Run `--photo-trash --restore-photo` in a
private test home to check the interrupted review and recovery of the
test photo. These checks do not verify an installed lock screen.

#### About in the sidebar

The About row uses the information glyph from `assets/icons/shell/info.svg`
on the original blue badge. The pinned standalone SDK lacks the named
glyph, so that build draws the disc, dot and stem with SDK primitives.
The sidebar test checks the glyph and click target in both appearances
at 1×, 1.25× and 2×. The Wi-Fi row retains its own network icon.
As in the installed app, the Storage card shows filesystem capacity and
free space, separate from the RAM card. German and Turkish use decimal
commas for both cards. Processor, graphics and OS names remain literal.

#### Check launches in both directions

Use the broker from the same build as the clients. Run these commands
as a regular user from the extracted native review package.

```sh
sha256sum -c SHA256SUMS
python3 check-native-wayland.py bin launches --launch-broker bin/finn-session-rs
python3 check-native-wayland.py bin launches-dark --launch-broker bin/finn-session-rs --dark --scale 2
python3 check-native-wayland.py bin routes --session-broker bin/finn-session-rs
```

For a source build, run the same scripts under `tests/` with your
binary directory in place of `bin`. Build the broker with
`cargo build --release --locked --manifest-path rust/Cargo.toml -p finn-session-client --bin finn-session-rs`.

For incoming launches, MCP lists and opens the two clients by ID in
a private catalogue. MCP must omit uninstalled entries and refuse to
launch them. Settings must open About with the native Wayland app ID,
focus, sidebar, heading and OS card. Live hardware readings can vary.
The shell argument `display` and the alias `--page=display`
travel through the broker as single arguments. Each settled frame
must match a direct `--page=displays` launch. Calculator must accept
`2+3*4` and Enter and match the direct calculation. Both clients
must close from their title bars without changing preferences.

Only the MCP process and the test driver send launches to this broker.
The native clients have a separate, unserved session socket so a
full Settings request cannot start another preview. The installed
dock, Search and the production catalogue still need a separate test.

For outgoing requests, the Rust compositor and MCP drive the sidebar,
search and full-settings buttons. A temporary registry points to an
argument recorder. It checks
the missing-app error, keyboard navigation, retry, General links,
full-settings buttons, the positional Display shortcut, two page
aliases and invalid arguments.
For each native shortcut, the settled window must match its ordinary
launch and leave preferences unchanged. Opening it makes no broker
request. The full Settings button requests `displays`, `language` or
`general` according to the destination.
Under load, the recorder can receive a request while the app still
shows the old frame. Before leaving Wi-Fi or Bluetooth, the test waits
for the next sidebar row to highlight with the radio controls visible
and the pending message gone.
After F5 it checks that the full Settings button responds to a new
hover before clicking. A previous run clicked during “Reading
preferences…” and no request arrived.

On x86_64 and emulated ARM64, the English broker runs agreed on both
shortcut pairs, all arguments and 36 of 37 window captures. About showed
different processors. In German at 1× and Turkish at 2× dark, the
localized and English privacy searches led to the same Security result.
On private Weston seats, 14 pairs of frames matched across the two
languages and sizes. We opened the keyboard layout picker and pressed
Escape, then opened Security, selected Never and cancelled. Neither
action changed the preference file or its modification time. These
tests do not run an installed session lock.

The test returns from Power to General and forward again by keyboard,
checking page content and the exact launch list to catch replayed requests.
In the integrated build it also scrolls to the last sidebar item with End,
opens Power from the newly visible rows with the pointer and checks that
the same full-settings argument reaches the recorder.
The separate About and Sound history check compares the page title and
left column. Available memory and disk space can change between visits.
At 2× under emulation the first About buffer could be resampled before
the Sound click arrived. Compare the new heading and rows with the
hovered page. Wait for the enabled Refresh label on Sound and Network,
then check that Refresh regains focus after reading the interfaces.
A loading screen can otherwise pass as an unchanged list. For the title
double-click check, let the previous Maximize highlight clear before
saving the restored reference.

The separate session broker test also waits for both Refresh and the
full Settings link on Network. The link alone was already available
while the client was still reading interfaces.

At 1×, follow the focus ring to **Open full settings** on Network,
Appearance, Sound and Display. The exact label depends on the page.
Press Space to request that page. Repeat on Language & Keyboard,
Mouse & Touchpad, FinnIntelligence and Compatibility. At 2× the
same test clicks the links. Neither a pending Save nor a hidden link
should turn a key press into a launch. A list can still offer the link
while it reads or reports an error.

On FinnIntelligence, focus Refresh and press Space to check the
installed app again. The individual Open buttons work only if the app
is available. The unit check uses a temporary receiver to verify the
panel names without opening a personal chat.

The resulting `launches.json` and screenshots cover dispatch only. They
cannot verify which page a running copy of the installed app displays.
All 17 arguments matched in order on x86_64 and emulated AArch64 at
1× light and 2× dark. The recorder ran on the host. Both clients, MCP,
compositor and broker used target builds.

#### Dragging the Settings sidebar

In the integrated build, hold the primary mouse button over an overflowing
sidebar row or the gap between groups and drag vertically. The list follows
the pointer even if it crosses into the detail pane. Its offset stops at
the first and last rows. There is no momentum or elastic overscroll.
The existing Qt 6.8.2 sidebar used a drag threshold of 10 logical pixels on
both test targets. The native client uses the same threshold before taking
over a vertical drag. A small movement still lets a click through. A larger
sideways drag cancels the click even if the pointer returns to the row.

The SDK registers the viewport for one frame with
`Input::drag_scroll_area`. The client handles distances through
`scroll_pixels` at the original press location. Search, text selection,
sliders, resize borders and a list that fits keep their own interactions.
While Settings is busy the sidebar declines new drags. A lost target
before the threshold cancels the press. A wheel step, another button,
resize, key press or loss of focus interrupts the gesture.

On private Sway seats a 136-pixel pull previously left the list stationary
after release. The new clients moved it 136 pixels and kept General open.
`tests/check-native-calculator.sh` now compares a 24-pixel drag against a
touchpad step, reverses it and releases over the original row. The captured
rows and detail pane must return unchanged. Additional runs covered the
split and compact layouts at 1× and 2×, the top limit, a workspace switch,
search and resizing during a drag. The 70 pairs of captures agreed between
x86_64 and ARM64 under user-mode emulation. These are virtual pointer and
offscreen reference checks. Installed pointer hardware remains untested.

#### Dragging the Settings scrollbar

In the integrated build, use a short window so the sidebar overflows.
At the top of the list, the split view leaves the gutter clear when
the pointer and keyboard focus are outside the sidebar. The About and
Sound reference frames show this resting state. Move over the search
field, a row or a gap between groups to reveal the scrollbar. It stays
visible while scrolled, during a grab, with focus in the sidebar, in
compact navigation and in high contrast mode.

Point at the three-pixel scroll thumb. The cursor changes on press.
Drag it toward the bottom to reveal the last rows. A thumb grab starts
immediately, even when the pointer moves less than the row drag threshold.
Leaving the gutter during a grab keeps the same list under control.
Pressing the empty track does nothing.

The SDK registers the track and current thumb with
`Input::drag_scroll_thumb` on each paint. Travel is measured from the
press. If you pass the bottom, the list stays there until you reverse
past the end of the track. A key press, resize or replacement of the
track cancels the grab. The standalone export with the pinned SDK keeps
its passive scroll indicator.

At 360×480, open navigation with Ctrl+F and press Down. The previous
thumb center fell inside the window's five-pixel resize border. Its
compact position is four logical pixels farther in. Drag down 130 pixels,
return and release. Check the original rows and the resize cursor at
the right edge. The regular sidebar keeps its original placement.

At 800×500, `tests/check-native-calculator.sh` checks the integrated
client with both native apps. It pulls 220 pixels on a track with 162
pixels of travel, reverses by 28, then returns through the midpoint.
At the bottom, the list must show the same rows as the End key.
Compare the rows away from the cursor and focus ring.

Take the thumb comparison image before dragging any row. On one
emulated ARM64 run, the capture just after a row drag still showed
a hover on Appearance. The thumb returned to the correct position
and matched the original sidebar, but that later capture differed
in a single 36 px row. The test waits for the original rows both
before the thumb drag and after returning to the top.


On private Sway seats, the x86_64 and emulated ARM64 builds agreed on
the sampled rows in English at 1× and Turkish at 2×. The checks covered
grabbing partway down, crossing into the detail pane, pressing F5 during
a drag, resizing to hide the thumb and returning to a short window.
Physical input and the installed compositor still need testing.

#### Dragging a list in a Settings page

The same gesture works inside a list that has more rows than fit on
screen. Try Wi-Fi, saved networks, Network addresses or the Users
directory. In the display mode picker, brightness controls, sound
outputs and keyboard choices, the four-row viewport stays in place
even on a short last page. Pull down to bring earlier rows back.
Start on a device name to scroll past a brightness slider. Start on
the slider itself to adjust it. The signed-in user card and the search
field stay outside the directory's drag area.

The Qt 6.8.2 reference accepts a vertical drag in the General pane.
The native client scrolls the existing lists and keeps their touchpad
limits and selection rules. On both test targets the previous build
left Wi-Fi, saved networks and Network stationary under the mouse.
The Sway check now compares each list with a 24-pixel touchpad step,
reverses the gesture and releases the button. Starting on Scan or Open
must leave the original list intact without another request.

Additional 360×480 captures covered English at 1× and Turkish in dark
mode at 2×. All 170 pairs from the updated clients matched on x86_64
and emulated ARM64. These runs used private device fixtures and a
test-only Users build with eight synthetic accounts. One combined
x86_64 run passed the drag checks but missed a later search copy.
The same build passed the rerun and 14 separate copy checks with two
confirmed reads each. The original miss remains unexplained. Physical
devices and installed sessions remain unverified.

#### Scrollbars beside the detail cards

With the integrated SDK, open Network on a machine with more addresses
than fit in the list. A narrow scrollbar appears beside the cards.
Drag its handle to the bottom to see the last two addresses together.
Move past the bottom and back without releasing. The handle follows
when the pointer comes back inside its range. You can still resize the
window from the outer edge. Dragging the empty space below the handle
leaves the list in place.

Page Down can show the final address on its own. From there, pull the
handle up partway and then return to the bottom in the same drag.
The single last card should return to its original position. Page Up
during a drag ends the grab. Moving the pointer after that must leave
the new page in place. The summary and action buttons stay fixed.

The private Wayland checks use nine fixture addresses. On x86_64 and
emulated ARM64 the old build left the first two cards in place. The
updated build showed the same two rows as the bottom of page four
and the start of page five. Additional checks covered compact windows,
Wi-Fi and saved networks in English at 1× and dark Turkish at 2×.
These checks use synthetic device data. Installed sessions, physical
input and live radios still need testing.

#### Choosing from a long list

The four-row pickers use the same handle. Try keyboard layouts, language,
sound outputs, display modes, refresh rates or backlights. Open a list
with at least five choices and drag its scrollbar. Scrolling leaves the
active device and saved preferences alone. On the brightness page, drag
the handle beside the sliders to scroll. Dragging a slider still adjusts
its level.

In Keyboard layout, start moving the handle and type `azerty` into the
focused filter. The single French layout should appear without a
scrollbar. Finish the drag. The filtered result should stay put.
Clear the filter to restore the full list at the top. Choosing a
different layout still requires a separate Save.

The Wayland test gives Settings nine available locales on a private
seat. It waits for the old pane to disappear before comparing the four
visible rows. That wait matters on a slow client because the previous
pane can also have text in all four sample areas. The old build left
the first rows in place on x86_64 and emulated ARM64. The new build
showed the final four entries and could return from the ninth entry
alone. The render tests also cover both button layouts and both card
heights at 1×, 1.25× and 2×. Real device changes, installed display
modes and physical input still need verification.

### FinnIntelligence

With the integrated SDK, open `--page=deepsystem` or search for
“assistant”. Visiting the page and pressing Refresh or F5 only check the
installed executable. An explicit Open starts that user app with
`--open profile`, `--open models` or `--open providers`, matching the
existing FinnUI bridge. No draft, instruction, chat or model is requested.
Missing apps have no Open targets. A failed spawn or immediate unsuccessful
exit displays an error. Full Settings still uses the user session broker.

With integrated Settings focused, Ctrl+Shift+Space opens an unsent chat
draft. Like the Qt window shortcut, it requests `--open chat --draft-stdin`.
The body is the translated Settings title, a middle dot with a space
on each side, the current navigation ID and a newline. It never includes
search text, a selection, a field value or an action. The installed
executable receives it through a pipe. Settings drops any inherited
`FINN_DEEPSYSTEM_INSTRUCTION` for this launch.

Each press can open one draft. Holding the keys, adding Alt or Super,
or pressing the shortcut during another pending request must not launch
a second app. Opening a draft preserves the active field and selection.
The launch result has its own channel so that a late reply cannot
consume the next save result. Other SDK clients keep their key handling.

The shortcut test waits for both the launch reply and a fresh marker
from the temporary reader. A successful pipe write can arrive before
the reader finishes recording the draft. Delaying the reader by 650 ms
reproduced an incomplete log on x86_64 and emulated ARM64. With the
marker both runs matched all three translated drafts byte for byte.
The launch timeout and the installed app remain unchanged.

The Profile, On-device models and API providers rows use the same
user, CPU and globe symbols as the FinnOS Qt page. The SDK loads each
symbol on demand. It keeps the original text inset if the export lacks
the artwork or the translation needs the space. Only Open can launch
a panel. The text, icon and disabled label have no hit target.

The opt-in build tests use a temporary argument recorder for all three
targets, a missing interpreter, an early failure and removal between paint
and click. The broker review checks Refresh, the full-page handoff and
Back. A separate test harness used the Settings hit targets on x86_64
and emulated AArch64 to open the same locally built x86_64 Qt app
offscreen in disposable homes. It supplied screenshot options through a
test launcher. The production path has no launcher override. Verify the
installed app on each architecture and check global shortcuts separately.

To check the draft path, run the integrated native tests and open
`--page=about` in English, `--page=displays` in German and
`--page=deepsystem` in Turkish. In each case select a test string
in Search and hold Ctrl+Shift+Space for a second. Expect one chat
window containing only the corresponding line below and a new line.
Leave the draft unsent.

```text
Settings · about
Einstellungen · displays
Ayarlar · deepsystem
```

The host check used Weston with an isolated keyboard and a test-only
launcher. On both x86_64 and emulated AArch64, the 1× and 2× checks
recorded the exact arguments and bytes. The 2× launcher also forwarded
the draft to the x86_64 Qt app offscreen with the repository fonts
and icons. Each pair of chat captures matched. Replacing the selection
afterward left the same text as selecting all and typing one letter.
The earlier Settings client and Calculator produced no launch.
Check focus return, sandbox permissions and the installed chat app
separately on both architectures.

### Wi-Fi and Bluetooth

The offline broker test can lose its simulated radio service after
listing devices. If the hardware status read fails, the client tries
the older software status query. The test records each failed hardware
read and allows one subsequent fallback per failure. It still requires
the normal status queries and rejects unrequested radio changes.
Forcing the first hardware read to fail exercised the fallback with
the extracted x86_64 bundle and the emulated ARM64 client.

The network panel test follows the disabled radio into Saved networks
and back. It waits for a fresh adapter and power reading after Escape.
The earlier check could reject these passive reads on a slow frame.
Only that ordered sequence is allowed on return. The check still
compares the complete profile command history and saved preferences.
The earlier check failed on emulated AArch64 and with an added
4.25-second delay on x86_64. With the revised check the delayed test
passed, as did the full 127-frame scenario on both targets. The
extracted x86_64 review bundle reproduced the same captures and
command log as the local x86_64 client. These use simulated devices.

Wi-Fi uses `nmcli` to list adapters and profiles in use, the radio state
and cached networks. List reads pass `--rescan no`, never ask for credentials
and keep distinct security modes separate. Bluetooth reads the default
controller with `bluetoothctl` and separately requests paired and connected
devices. Unknown, off and unavailable states are distinct. Both pages use
the same Refresh and paging controls as Display. Bluetooth pairing, new
Wi-Fi profiles and credential entry remain outside the native preview.

If NetworkManager reports no Wi-Fi adapter and an active Ethernet link,
the Wi-Fi page shows the interface and its profile. **Network** opens
the existing interface overview. Back returns to Wi-Fi. Multiple active
links appear in device order, without inferring the default route or
Internet access. A Wi-Fi adapter takes precedence even if powered off.
This follows the wired shortcut in the Qt Settings page.

With unmanaged Ethernet and no active profile, the page checks the kernel
for an exact interface name, an UP link and an assigned unicast address.
An IPv6 link-local address alone is insufficient. A disconnected device,
a duplicate or a missing address gets no shortcut. The address parser is
shared with Network. Power and scan requests still require a fresh radio
reading from NetworkManager.

When NetworkManager is unavailable, the page keeps the error visible.
It can also show **Active interface** for a conventional Ethernet name
such as `enp2s0` or `eth0` if the same link checks pass and no `wl`
interface is present. The name does not establish the transport type.
Use the Network page for custom names. Invalid readings and timeouts
do not trigger this fallback.

The `--radio-fixture` check below includes a machine with only a wired
connection. Expect a device status read, no wireless queries and no
power control. Open Network, go back and unplug the simulated cable.
The link and button should disappear on the next passive update.
On a touch seat also hold the button while replacing the interface.
Releasing it should leave Wi-Fi open even if the first interface returns.

The wired check uses its own helpers and command log. A Bluetooth
sample from a closing window can finish after the next window opens.
With a deliberately delayed Bluetooth read, the wired client still
issued only the expected device, address and cached connectivity reads.
The four stages matched across x86_64 and emulated ARM64 in German
light mode at 1× and Turkish dark mode at 2× in the headless compositor.

On a private Weston seat, 53 frame pairs matched across those targets
for touch, Tab and Enter, history and device changes. At 2× wait for
the 1600×1000 buffer before comparing the return trip. The first buffer
can still be 800×500. The standalone export against SDK `ccb9753`
passed with pointer and keyboard. It received touch down and up but did
not open Network on a tap. That SDK predates native touch dispatch and
uses text buttons for radio power. The switch checks need the integrated
client. Use `--wired-only` to repeat the wired portion on either build.
It also covers unmanaged Ethernet, loss of NetworkManager and loss of
the last usable address. These are simulated inputs and interfaces.

The previous release client stayed on the empty message for unmanaged
Ethernet. In a separate Weston comparison at 800×500, seven of 29 states
changed. Missing addresses, wrong device names, conflicting reports,
down links and wireless adapters kept their previous appearance. All
29 states matched between x86_64 and emulated ARM64, as did 16 touch
frames covering loss and return of the service, address and profile.
The standalone export also passed the seven-stage wired check.

While the Wi-Fi or Bluetooth page is visible, Settings checks device
status every three seconds, following the Qt desktop service. It uses
the existing cache queries. Only an explicit Scan requests discovery.
The list keeps its page and partial scroll offset where possible. A
change in nearby networks leaves an unaffected adapter button alone.
A replaced controller, a different device in the same row or a busy
discovery service cancels input on the affected controls, even if a
release arrives before the next paint.

Opening compact navigation or a saved-network panel stops sampling.
Refresh, a switch change and a device request discard any pending sample.
An automatic update cannot clear a request warning. F5 starts a fresh
read and returns to the first page.

In Sway with private command helpers, the previous clients kept the old
power state until F5. The new clients tracked an external switch change,
updated the second page, moved back when the list shrank and recovered
from service loss without input. All 24 German light and Turkish dark
frame pairs matched on x86_64 and emulated ARM64 at 800×500. The initial
and manually refreshed states also matched the earlier clients.

At 360×480, 14 pairs matched. During 7.5 seconds with unchanged results,
the helpers ran without new buffer attachments. During another 7.5 seconds
in compact navigation, no queries ran. In longer tests with alternating
signal strength or discovery status, each client made 16 Wayland buffer
attachments for 16 changes. Thread counts stayed constant. RSS grew by
24–32 KiB on x86_64 and 40–48 KiB under ARM64 emulation. Check real
hardware wakeups, latency and memory separately.

The Wi-Fi switch shows the network name when exactly one adapter is
connected and the cache marks just one named access point in use.
Otherwise it keeps the NetworkManager description. A second active
entry, even a hidden name or another access point with the same name,
makes the summary ambiguous. The adapter still shows its connection
profile. Network names and profile names can differ. Read the
**Connected** badge, security report and signal together. A stronger
cached network does not displace an active one.

The Linux Qt 6.8.2 Settings reference at 800 × 500 showed the profile
beside the switch and a separate connected marker in the network list.
Checked with a private command fixture on x86_64 and emulated ARM64.
The native page keeps per-device information and puts the active name
at the top. The badge has no click action.

Choose **Scan** next to a connected or disconnected Wi-Fi adapter
to request discovery on that interface. The radio must be enabled
and unblocked. Settings checks the adapter names, power and selected
interface again before running `nmcli --wait 8 dev wifi rescan ifname DEVICE`
as the signed-in user. The name comes from device status. A profile
or cached network with the same name cannot request a scan.

Acceptance does not establish scan completion. Settings waits 1.5 seconds
and reads the cache before resuming periodic updates. Use Refresh or F5
for an immediate read. Neither requests another scan. If the service
refuses the request, the adapter list changes or the selected device
becomes unavailable, check the warning and refresh. Replacing a device
with the same name between separate queries may go undetected.

Run `python3 tests/check-native-wayland.py BIN_DIR build/wifi-scan --wifi-scan`
in a fresh directory. Repeat with `--dark --scale 2`. The private command
fixture covers two adapters, keyboard activation, a matching SSID,
the active badge, a second hidden connection, a refreshed cache,
revocation, late removal, blocked power and unmanaged devices.

With seven simulated adapters, the same row holds Scan for `wlan0`
on the first page and `wlan4` on the second. Previously, holding the
button across Page Down and releasing it could scan the other adapter.
Enter after a page change could do the same. Settings now rejects
queued row actions until it paints the new page. It clears held presses
and old keyboard focus on reused rows. After a requested change, the
client can still restore focus by device identity. The same rule covers
connection buttons, network links, interface switches and account rows.

The scan fixture checks Enter after paging, Page Up and Enter sent
together, and fresh clicks on both adapters. It waits for the cached
network to replace the active badge and checks which Scan button has
a focus ring. A fading ring used to reappear on the new adapter during
the next input event, even when no scan was sent. The integrated SDK
now discards hover, press and focus animations when a button ID is
reused for a different row or wallpaper tile. The Sway seat test holds
Scan across Page Up and compares the restored page and command log.
The trace can repeat the three status and cache queries. A rescan after
a page change fails the test. Neither exercise needs a real network.

In the integrated client, use a touchpad over the Wi-Fi or Bluetooth
list to move by the reported distance. The sidebar, heading and footer
stay in place. A continuous gesture stops at the last full set of rows.
Page Up, Page Down, the wheel and the footer buttons still move to page
boundaries. From a short last page, an upward gesture moves smoothly
back through the preceding rows.

At 800×500 on a private Sway seat, three quick 24-pixel finger events
moved the Linux Qt 6.8.2 Wi-Fi list 24 pixels on both x86_64 and
emulated AArch64. The earlier native list stayed still. The native
seat test checks the displacement from one 24-pixel event and compares
the entire list after reversing it. This checks logical movement,
without assuming identical gesture filtering between toolkits.

Only the visible part of an edge button accepts a click. Tab brings
its full row into view so the address can be checked before pressing
Enter. At 360×480, a partially revealed Connect button previously
showed only part of its caption and hid the address. To check this,
use the Bluetooth fixture with four identically named paired devices,
scroll 96 pixels and Tab to the last button. Confirm that the last
address is readable and that only that address reaches the recorder.
Real devices, momentum and installed input scaling still need checks.

With `nmcli` 1.52.1 on both architectures and a simulated service on a private
bus, `wifi list --rescan yes` returned cached rows and exit status zero
even after a rejected request. The separate `wifi rescan` command
reported the failure. Check actual discovery and completion timing on
radio hardware.

On Bluetooth, choose Connect or Disconnect on a paired device. A
connected device absent from the paired list stays read-only. The
address on each row distinguishes identical names. After a change,
keyboard focus follows that address even if the row moves to a different
page. Disconnecting a keyboard or mouse may leave you without input.

On a known powered controller, the page also reads the device cache.
**Not paired** identifies addresses present only in the unfiltered
`bluetoothctl devices` list. A cached name says nothing about current
proximity. These rows have no connection action. Paired and connected
readings take precedence even if a cached alias differs. An invalid or
missing cache leaves those readings intact. If the controller address
or power changes during a read, refresh before acting. Opening the page
and pressing F5 do not start discovery.

The existing Qt Settings page at 800×500 on Linux with Qt 6.8.2 showed
all three fixture devices as paired with Connect buttons, including a
disconnected, unpaired mouse. The native preview keeps the device list
under the adapter switch and reports each state from its own filter.
On x86_64 and emulated AArch64, real BlueZ 5.82 clients used a simulated
service over private buses. The duplicate name on the next page kept
its own address. Clicking the unpaired row sent no command. The eight
German light and Turkish dark Sway frame pairs matched across 360×480
and 800×500. No physical devices were queried.

Choose **Scan** to request Bluetooth discovery for five seconds. The
button requires a powered controller with an unambiguous idle state
and a readable cache. Settings checks the controller address, power
and discovery status again before starting the request. During the
scan, repeated clicks and F5 cannot start another read. The session
ends when the helper exits. Settings sends no request to stop another
scan, pair a device or change discoverability. If BlueZ reports
that discovery is still active, refresh to check again.

The command is `bluetoothctl --timeout 5 scan on`, with an eight-second
limit on the process. On a private bus, BlueZ 5.82 clients on both
architectures exited with status zero even when the service rejected
`StartDiscovery`. Settings checks for the explicit start response and
reads the lists again. A rejection, missing response or inconsistent
readback raises a warning. The list can contain older cached devices.
There is no claim that a scan found a particular device. Verify actual
radio timing, client disconnect cleanup, simultaneous discovery and
controller replacement during a request on installed systems.

Before sending a command, Settings checks the address, alias, pairing
and connection against `bluetoothctl info`. Connect also requires an
explicit unblocked status. Settings rechecks the powered controller,
allows up to 18 seconds for the command and then reads the lists again.
The new state must appear on the same device and adapter. F5 clears a
warning by reading the current state again. The checks and request are
separate operations. Test hotplug, changes from another client and
slow connections on a real radio before switching clients.

In integrated Settings, select the Wi-Fi result labelled Saved networks,
Gespeicherte Netzwerke or Kayıtlı ağlar to open the list. The client
waits for the Wi-Fi inventory. An active radio change, scan or warning
can keep the client on the overview. Escape, Back or moving focus while
the inventory loads cancels the jump. From the list, Escape or Ctrl+[
returns to the Saved networks button. A second Back goes to the previous
page. Forward opens the overview.

In private Wayland sessions on x86_64 and emulated ARM64, selecting
the result used to stop at Wi-Fi in all 12 baseline runs. After the
change 40 keyboard selections and 14 clicks matched manual entry in
English, German and Turkish at 360×480 and 800×500. The checks included
the x86_64 package and fixtures for an enabled or disabled radio, an empty
list and a failed read. None of the 42 cancelled jumps requested a
profile list. The navigation fixture allowed only inventory, power,
cached network and profile list reads. It never selected a profile,
requested a scan or changed a connection. Live radio behavior still
needs an installed test.

With `sdk-preferences`, **Wi-Fi → Saved networks** lists known profiles
even when the radio is off. Open uses the profile UUID, so profiles
can share a name or have a different SSID. The native page shows the
saved SSID, mode, hidden flag and configured key management. Page Down
shows autoconnect, numeric priority, metering and the MAC address
policy. Escape goes back to the same page and Open button. F5 re-reads
the current view. If the selected profile has changed identity, go back
and refresh the list before choosing it again.

The SSID row also shows the current connection state and the device
reported by NetworkManager. **Connected** requires an activated link,
a device name and the same UUID as the saved profile. Starting and
stopping are separate states. A mismatched UUID stops the detail read.
An inactive profile may omit the whole live section. The row then has
no status and still shows the saved SSID. Automatic connection alone
does not establish a live link.

Choose **Devices** next to an infrastructure profile to see its saved
name, SSID, radio power and adapters. **Connect** appears for a
disconnected adapter only when NetworkManager lists this exact saved
profile among its available connections and the profile is inactive.
**Disconnect** requires a single connected device, a matching live UUID
and an active connection object. Disconnect interrupts network access.
Keep an independent way to control the machine. Use full Settings to
switch away from a different active network.

The native page uses `nmcli` for the inventory and `busctl` on the system
bus for available profiles and the standard NetworkManager activation
and deactivation methods. Requests run as the signed-in user, with
interactive authorization disabled. NetworkManager enforces its own
policy. Settings never reads, supplies or stores a password. Existing
secret agents and authentication requirements still apply.

Each action checks the service owner, profile fields, UUID, radio and
device again. A request addresses the same service instance and object
paths. A link can still change between the checks and the request.
Settings checks the result once after a short delay. A slow transition
can show an unconfirmed change. Use F5 before deciding whether to retry.
Returning from Devices refreshes the profile, saved list and Wi-Fi
page in turn after a request.

Run `python3 tests/check-native-wayland.py BIN_DIR build/wifi-devices --wifi-devices`
as a normal user in a fresh directory. Repeat with `--dark --scale 2`.
The private helpers check same-name profiles, adapter replacement,
service restart, unavailable and blocked states, denied and unconfirmed
requests, and keyboard focus after the device order changes. Also check
on real hardware with multiple devices, a running secret agent, restricted
profiles, a roaming connection and a slow access point.

Separate 360×480 Sway runs on x86_64 and emulated ARM64 used real
`nmcli` 1.52.1 and `busctl` clients with a simulated NetworkManager
on a private bus. On each architecture the service received two
activation requests and one deactivation in the successful sequence,
and one activation in the denied sequence. These runs check the
client protocol. Authentication and association with a physical
access point still need an installed session.

On a fully reported infrastructure profile, choose **Options** to edit
automatic connection, priority, metering and MAC address policy. Check
the profile name and SSID at the top. The three priority ranks follow
the Qt controller's −10, 0 and 10 presets. Other numeric priorities
survive edits to other options. **Keep current** requests NetworkManager's
`preserve` policy. Random and Stable request `random` and `stable`.
An existing custom MAC address or other policy stays unchanged unless
you select a replacement. Left and Right move within a group. Use Space
or Enter to select. Cancel, Escape and F5 discard unsaved changes.

Save re-reads the selected UUID and compares all requested fields with
the original snapshot. It sends only changed properties through one
`nmcli connection modify uuid` request under the current user's permissions,
then checks readback. Save never requests secrets, scans, activation,
administrator credentials or profile deletion. NetworkManager may act
on a new automatic connection policy. Another client can still change
the profile during the request. On a warning, refresh and check the
actual values before retrying. Use full Settings for administrator-only
changes.

The `--network-panels` review below checks two networks with the same
display name, different SSIDs, empty and failed reads, keyboard return,
profile replacement and recovery. It also varies the live connection
state, removes the live section and supplies an unrelated UUID. The
test checks the command list with the radio disabled, including stale
SSID and priority changes, refusal, unconfirmed writes and the updated
row on return from the editor.
Before VPN actions were added, German 1× and Turkish 2× runs produced
130 matching frame pairs on x86_64 and emulated ARM64. All four runs
and the extracted x86_64 review bundle recorded the same 50 helper actions.

Separate compact runs used the real `nmcli` 1.52.1 command on a private
bus with a simulated NetworkManager service. The mock received a test
implementation of `Update2` for the positive case. Its original version
rejected updates. Across these cases, all 25 frame pairs matched between
x86_64 and emulated ARM64. Confirm device-specific policies, name handling
for non-UTF-8 SSIDs, simultaneous edits and profile access restrictions
on real hardware.

#### Forget an inactive Wi-Fi profile

In Saved networks, open the profile and choose **Options → Forget…**
to review a saved infrastructure profile. The action requires a profile without
a live connection or pending policy edits. Review the complete profile
name, SSID and UUID. Cancel has initial focus. Escape returns to Options
and F5 reloads the details. Confirming Forget removes the selected
profile. Joining again may require entering credentials.

Settings checks the profile, inactive state, writable flag, UUID and
service object path using `nmcli`. It repeats the checks on confirmation,
including the unique NetworkManager bus owner. A stale, active, ambiguous
or read-only selection cannot issue a request. The request uses the
standard `Settings.Connection.Delete` method on the reviewed object with
interactive authorization disabled. System policy still applies.
The client never reads secrets or asks for an administrator password.
Like other clients using these separate calls, it cannot prevent another
process from changing the connection between the check and the request.

Settings returns to a fresh list after an attempt. A successful method
reply must be followed by an inventory without the selected UUID, with
the other UUIDs retained and the same owner. An error or uncertain
result is never retried automatically. Refresh and check the list before
trying again. Use full Settings for profiles the native page cannot
review, including names with ambiguous direction controls or surrounding
whitespace.

Run `python3 tests/check-native-wayland.py BIN_DIR build/forget --forget-profile`
as a regular user. Repeat in another directory with `--dark --scale 2`.
The test supplies private commands and a nonexistent system bus. It
checks same-name profiles, keyboard cancellation, draft protection,
live changes, a restarted service, duplicate UUIDs, a changed object
path, permission denial and missing or inconsistent readback.
All 136 German 1× and Turkish 2× capture pairs matched on x86_64 and
emulated ARM64, as did the command logs. The extracted x86_64 package
matched the German run. The 28 device and 124 network panel regression
frames and both command logs also matched across architectures.

The reference was the existing Qt 6.8.2 Settings client running offscreen
at 800×820 on Linux x86_64 and emulated ARM64. Pointer input opened
Saved networks and then an inactive profile. Both displayed the profile,
connection options and disabled Forget button with a password prompt.
No administrator request was made. The native client keeps the profile
and options together and gives confirmation a separate view at 360×480.

On private Sway seats, German light and Turkish dark runs used the
matching architecture's real `nmcli` and `busctl` clients with a
simulated NetworkManager. Both processors produced the same 16 compact
frames and command logs. Enter cancelled the first review. After the
second review each service recorded one Delete and no remaining profiles.
Installed policy, multiple users, a live radio and simultaneous edits
still need separate checks.

#### Radio power

The first row has a power switch when the radio state and adapter are
known. The pinned standalone SDK uses Turn on and Turn off buttons.
Activate with a click, Enter or Space. Wi-Fi affects all adapters managed
by NetworkManager. Bluetooth acts on the BlueZ default controller.
Turning a radio off can disconnect a network, keyboard or mouse.
Settings rechecks adapter names or the controller address and power state
before the request. A blocked Wi-Fi adapter, missing hardware flag or
ambiguous controller has no power target. Status still comes from the
service. A denied command or unconfirmed change shows a warning.
Refresh with F5 to check the latest state. Device replacement between
the final check and the service call still needs hardware testing.

Run `python3 tests/check-native-wayland.py rust/target/release build/radios --radio-fixture`
as a regular user. The test supplies only private device helpers on
the client PATH. It checks command arguments, readback, keyboard focus,
service refusal, external power changes, stale adapters, blocked radios,
wired navigation and older tool output. Repeat with a fresh directory
and `--dark --scale 2`.

In separate Sway tests, holding a switch across controller replacement
sent no command. A held device button stayed with the same device when
only the cache changed. Moving a different paired device into its slot
canceled the press. External discovery canceled a held Scan even when
the button became available again before release. All 36 frame pairs
matched on x86_64 and emulated ARM64. Failed requests kept their
warnings during a passive read and F5 cleared them.

The same test exercises four identically named paired devices across
two pages, an unpaired connection, a cached namesake, a malformed or
unavailable cache, renamed and forgotten devices, external changes and
an unconfirmed request. The capture check waits for the active switch
as well as the rows when returning from a read-only controller.
In the scan check, a new unpaired device appears on page two.
Space repeats the scan. The fixture also exercises a rejected request
with a zero exit code, a missing acknowledgment, a process failure,
adapter changes before and after the command, an external discovery
and a controller with no discovery state. German 1× and Turkish 2× runs
on x86_64 and emulated AArch64 matched across 98 frame pairs and four
pairs of command traces.
Separately, Sway runs used both architectures' real BlueZ 5.82 clients
on private buses with simulated devices. One service fixture persisted
the connected flag across queries. The other reported success without
updating that flag, which produced the expected warning. All ten
compact and wide frame pairs matched, including keyboard activation.

For discovery, the simulated service accepted or rejected the actual
client's request. Test code added a new unpaired device during one
request. The service kept its active flag set until the fixture cleared
it. The page accepted no duplicate request during the scan or while
the service reported discovery in progress. Fourteen compact and wide
frame pairs matched on both targets. With a deliberately stalled scan
helper, the client ended the process, read the controller again and
accepted F5. Including that read, recovery took nine seconds on x86_64
and ten on emulated AArch64.

The broker review supplies temporary command fixtures. Images named
`fixture-*` show test data. The capture checks wait for the expected row
and button counts as devices disappear and return. A change from the
previous page can be an intermediate loading frame. This host lacks
the radio helpers and devices.
Check live services, hotplug, disabled radios and the full controls on a
real system. Device queries, including the existing network and volume
reads, have a three-second timeout per invocation and a 1 MiB output
bound. The client drains output while the helper runs.

### Display and Network

Display (`--page=displays`) lists reported backlight settings, connected
DRM connectors and available resolutions. Refresh rates appear only with
timing data. The order of available modes cannot establish the active
resolution or scale. The integrated build can request a reported mode
when the signed-in helper is available. Network and Display share
paginated cards, Page Up, Page Down and F5 for a fresh snapshot. A
language change redraws the same page from the current snapshot, without
starting a new query. Interface names, addresses, connector names and
reported device identifiers keep their original spelling.

The Network overview checks interfaces every three seconds while it is
visible, following the Qt desktop service. Power and Network have separate
workers. No new sample starts behind a panel, the compact menu or a
pending session request. Leaving the page or requesting a manual refresh
discards any late reply. Unchanged readings leave input alone. A changed
link retires a held notice button even when the next caption looks the
same. The list keeps the current position where possible and retreats to
the last available page if rows disappear.

Use `--wired-only` to remove and restore the active interface while
Network is open. The summary and address row should disappear together
and return without input. The earlier x86_64 and emulated ARM64 clients
kept the original address after 5.6 seconds and needed F5. On slow
clients an address query can finish while the old Wi-Fi page is still
visible. The check now waits for both cards and the interface row.
The two earlier pinned exports passed again with this condition.

On private Weston seats the 800×500 release clients agreed across
38 screenshots on x86_64 and emulated ARM64. Renumbering retained
the visible rows. A shorter list clamped to its final page and growing
it left that page in place. A delayed sample could not overwrite F5.
Opening Details stopped overview reads. Escape restored focus to
Details and resumed sampling. A held sign-in button was retired when
the interface, portal or available browser changed. An unchanged sample
left the press intact. One deliberate release reached a local argument
recorder in each run. These checks use simulated links and a private
session broker.

In integrated Settings, slide a finger over the address list to move
the rows while keeping the summary and footer in place. The same
gesture works on Power, Display and Compatibility when more rows are
available. With two summary cards, the list shows two rows. Without
them, Display and Compatibility fit four. Updating the active mode
keeps the scroll position. If the window loses its output, the new
page still includes the old first row. The wheel and page keys keep
their discrete steps. Network notices, saved Wi-Fi profiles, their
details and devices, Network Details, Wi-Fi interfaces and VPN lists
also support continuous movement. An open editor or review keeps the
underlying list still.

At 800×500 under Sway with nine fixture interfaces the previous
Network page changed on a wheel step but stayed still on a 24-pixel
finger step. The updated release moved the addresses by 24 pixels,
then by 96 in total after three more steps. Both window sizes
(800×500 and 360×480) kept the two counts fixed. Scrolling reached
the last two interfaces and stopped there. Page Up, Page Down and
the wheel still reached the same pages. Only launch and F5 queried
the fixture. All 60 image pairs matched across x86_64 and emulated
AArch64 in English, German and Turkish. In the Turkish dark review
one clipped border differed from the corresponding uncut border by
one blue level along a single scan line. The translated text moved
by the full distance on both targets. Check physical gestures and
output changes with real hardware.

Network shows **Active interface** and **Active IPv4 address** above
the address rows. The reference was the Connection and IPv4 address
section in the Linux Qt 6.8.2 Settings window at 800×500 on both
targets. The native view uses the same cards as Display and Power.
The cards stack in narrow windows and leave room for two rows per
page. Use the paging controls, Page Up or Page Down to read every
address. A sign-in or Apple Wi-Fi notice takes priority, retaining
the original four-row list and button positions.

One `ip -brief address show` result supplies the cards and rows. Only
interfaces marked UP contribute to the cards. A single value appears
in full where it fits. For multiple values the cards show distinct
counts. The IPv4 card excludes loopback, unspecified and multicast
addresses. The list keeps all reported addresses on non-loopback
interfaces, including IPv6 and addresses on down or unknown links.
If every link is down, the active count is zero. With no UP link and
an uncertain state, the card reads **Not reported**. The snapshot
does not establish a default route, a transport type or Internet access.

Run the Wayland check with `--translation-fixture` to page through a
synthetic snapshot, switch languages on its last row, reject a partial
read and recover on F5. All 20 captures matched between x86_64 and
emulated AArch64. A separate private Sway review covered duplicate
interface rows, multiple addresses, IPv6 only, unknown and down states,
empty lists, sign-in notices, failed reads and recovery. The 30 German
light and Turkish dark pairs at 800×500 and 360×480 matched, including
the command logs. Check real changes of link state on installed systems.

With `sdk-preferences`, **Network** adds a sign-in row above the
interface list when NetworkManager reports a captive portal. Each
overview sample, including Refresh and F5, reads the cached result of
`nmcli -t networking connectivity`. No HTTP probe runs in Settings.
An unavailable, invalid, unknown or limited reading leaves the
interface list alone. The cached answer can be out of date.

**Open** is available when the user session reports Elaris installed.
The row shows the fixed HTTP destination from the Qt controller's
fallback, `http://neverssl.com/`. Only activating Open requests a
browser. Settings checks installation and the cached status again,
then sends that single URL through the session broker. It never
accepts a destination from the network. A network may redirect the
request or let it reach the public site. Check the browser's actual
destination before entering information. A launch acknowledgement
does not establish that a login page loaded or that sign-in succeeded.

Run `python3 tests/check-native-wayland.py BIN_DIR build/sign-in --network-sign-in /path/to/finn-session-rs`
as a regular user. It uses command fixtures, a private registry and
an argument recorder. The test covers missing and malformed status,
inactive rows, paging, browser removal, a rejected request, a changed
network, repeated clicks, F5 and Refresh. It also waits for a newly
available browser and a cleared portal without refreshing. Each
overview has one address query and one cached status check. Only a
request with an installed handler gets an extra status check. The
test opens no site.

The original Qt 6.8.2 Network page ran offscreen at 800×700 on
x86_64 and emulated AArch64. With a simulated portal reply the sign-in
card above Status matched exactly. The native review kept this position,
showed the actual browser argument and used the existing SDK buttons.
The German 1× light and Turkish 2× dark checks matched across 36 frame
pairs and four command logs. The x86_64 archive reproduced the German run.
In a second review, real nmcli 1.52.1 clients read all five connectivity
states from a simulated NetworkManager on private buses. Neither called
`CheckConnectivity`. An early compact capture still showed a pending read.
After waiting for the completed page all eight 360×480 Sway frame pairs
matched. Each run recorded one broker launch and six cached reads.
Real browser startup, portal redirection and login need installed testing.

#### Apple Wi-Fi

The integrated Network page shows **Apple Wi-Fi → Details** below
any sign-in notice when a known Apple Broadcom card needs attention
or its driver or firmware status is uncertain. The notice can appear
even if the interface query fails. Refresh or F5 reads the card again.
Back rechecks the overview so a resolved notice can disappear.

Settings checks the DMI vendor or Mac model, then looks for the first
recognized Broadcom wireless PCI function in address order. Details
keeps the full chip name and distinguishes a driver binding from the
expected module. A bus bridge alone leaves the binding unknown.
For b43 and brcmsmac the firmware row reports matching files in the
standard directory, including compressed files. An unreadable path
gives an unknown result. Neither a binding nor a file establishes
that firmware loaded or a connection works. A BCM4360 without wl
shows the driver requirement and alternative adapters. Use **Open
full network settings** for the existing administration workflow.
Native Settings does not install, remove or license drivers.

**Copy report** offers a plain text snapshot to the seat clipboard.
It uses the values from the last completed read, even if the adapter
has changed since then. Refresh before copying to get a new reading.
The action keeps its place beside the link to full Settings but refuses
input during refresh, after a failed read, with no card or without a
clipboard provider. Other network pages cannot offer the report.

Pressing Enter or Space on **Copy report** also requests a copy.
The same brief notice as in About clears on refresh. A held click
belongs to the reading visible at press time. To check, hold the
button, change a fixture's firmware files, press F5 and release
after the new result appears. The previous build replaced the
selection on all 20 releases across x86_64 and emulated ARM64.
The new build preserved it in all 20 trials. A fresh press still
offered the new report. With simulated hardware, 32 deliberate
transfers matched the expected bytes and 88 frame pairs matched
between targets. Unplugging the fixture disabled the button.

Like the Qt Apple Wi-Fi page, the report uses English field names.
It includes a recognized Mac model identifier and kernel release when
available, chip, reported and expected drivers, the broadcom-wl
requirement and any firmware file observation. It omits custom product
strings, addresses, profile names and connection details. Only the
full Settings driver workflow checks its helper and installation steps.

The report checks used synthetic hardware roots in separate builds
and an independent clipboard reader on private Sway seats. On x86_64
and emulated AArch64, the 40 transfers matched the expected bytes
and 40 paired captures matched across targets. These covered German
light and Turkish dark at 360×480 and 800×540, keyboard and pointer
activation, driver changes, missing and compressed firmware, refresh
and unplug. After removal, clicking the disabled action created no
new clipboard offer. The translation generator now retains the four
active interface and IPv4 labels when refreshing the report caption.

Run `cargo test --locked --manifest-path rust/Cargo.toml -p finn-settings-native --features sdk-preferences network::apple`
for the 16 device IDs, unrelated hardware, driver bridges, missing and
compressed firmware, changed cards, paging and localized labels.
The reference was the German FinnOS [Network](apple-wifi/03-network-window.png),
[b43](apple-wifi/04-apple-wifi-window.png), [installed](apple-wifi/06-apple-wifi-installed-window.png)
and [BCM4360](apple-wifi/10-bcm4360-window.png) captures. The SDK
keeps its own sidebar, cards and bottom actions. Separate test builds
read synthetic DMI, PCI and firmware directories under private Sway
sessions. We compared 360×480 and 800×540 windows, simulated driver
and file changes, unplug, interface failure and simultaneous sign-in.
Four Turkish captures still showed a pending read. After waiting for
Refresh, all 34 German light and Turkish dark frame pairs matched
between x86_64 and emulated AArch64. Physical Macs, live firmware,
driver loading and installed network setup still need testing.

#### Handshake

In the integrated client, open Network → Handshake or search for
Nearby sharing, Quick Share, AirDrop or LocalSend. Settings reads
the device name, download folder and saved sharing preferences with
`finnshare settings` on entry and on Refresh (F5). Escape and Back
return to Network. Typing a search alone makes no request.

The client can read local settings when the service is offline. An
On value describes the saved preference. It cannot confirm that the
service is running or that anyone can see the device. A failed read
or an unexpected reply leaves the values unavailable until a
successful refresh.

Run `python3 tests/check-native-wayland.py BIN_DIR build/nearby --nearby-sharing`.
Repeat with a fresh output folder and `--dark --scale 2`. A private
command fixture checks the read requests and simulates a change, an
invalid response, a missing service and recovery. Check against the
installed client separately. Keep names and download paths private.

**Opening the Share window.** With a valid Handshake summary and
`finn-share-ui` installed, choose Share files. Actions switches the
methods list to Show pairing code, Enter pairing code and Open
AirPlay. Methods restores the list. Back or Escape returns to Network.
Settings passes just the selected action to the window. It never
passes the device name or download path, selects a file, enters
a pairing code or requests a transfer. Return activates the focused
button only when it is available in the form. Holding Ctrl or Shift
with Return leaves the button alone. The same modifiers with F5
preserve drafts.

An unavailable app leaves the controls disabled. Refresh after
installing the app. A launch failure leaves the panel open for retry.
The private `--nearby-sharing` check installs a temporary stand-in on
an isolated search path. It compares all four requests, modified
Space and Return, an immediate refusal, retry and removal. Check
the window on a real installation, including when it is already
running. A successful start alone cannot establish an active session.

Selecting Nearby sharing, Quick Share, AirDrop or LocalSend now
opens a review. Check the device name and the new value. Cancel has
the initial focus. Space there returns to the switches. F5 discards
the draft and reads the saved values again. Back or Escape closes
the panel. None of those actions requests a change. Ctrl or Shift
with F5 keeps the review open. Ctrl or Shift with Return on Apply
leaves the saved value alone.

When enabling sharing, read the receive rule before choosing Apply.
An automatic policy can allow all files or files from paired devices
without prompting. If the summary leaves that rule unclear, check
it in Handshake. A separate note warns about lock screen visibility.

Apply reads the summary again before changing one option with
`finnshare settings`. The name, directory, lock screen visibility,
receive rules and four switch values must still match. The client checks the
command reply and a separate read against the expected values.
The command has no atomic compare and set. Another client can still
write between requests. A failed confirmation leaves the result
unknown. Refresh to check what was saved. Settings never retries
the change automatically.

The private test uses a temporary command and four flags in its own
home directory. It checks cancellation, all four switches, a change
in lock screen visibility or the receive rules, refusal, a missing
write and an incomplete reply after a successful write.
Test real service behavior separately with a disposable profile.
Settings leaves the device’s receive rules unchanged.

#### Network Details

The integrated client uses the shell's Wi-Fi and Ethernet artwork in
the active profile row and the Wi-Fi symbol in the management list.
The profile type and the adapter inventory determine the icon. A name
that resembles another type has no effect. Selecting the symbol has
the same effect as selecting its row. In particular, an adapter that
is changing state remains read-only.

As in the Qt Settings rows, the 16 px symbol starts 14 px from the
edge and the text starts at 40 px. If the title, translated state or
second line would no longer fit, the row keeps its original text area
and skips the symbol. Exports without the optional artwork use the
same fallback. Neither case moves the switch or changes the tab order.

On Linux, four Qt 6.8.2 adapter lists with sample readings matched
between x86_64 and emulated ARM64 in light, dark, compact and dark
2× layouts. In the native client, the two targets agreed on 241
frames and all command logs across the English adapter, Network and
address checks and the Turkish dark 2× adapter check. Against the
previous client, 169 frames stayed identical. Changes in the other
72 were confined to symbols and the start of the text in those rows.
The x86_64 package reproduced the 38 English adapter frames. The
tests used private fixtures and did not change a physical link.

The Wi-Fi management list uses the Qt badge height of 22 px. Only a
managed device reporting a connected state gets the success color.
High contrast keeps an outlined surface and readable text for every
state. On narrow rows the badge can sit above a long address. It
falls back to the previous plain label if the name or translation
would be crowded. The switch still controls management, so it can be
on when a device is disconnected. A connecting device has no switch.

The English 1× and Turkish dark 2× adapter reviews matched across
x86_64 and emulated ARM64. Each ran 38 captures and 105 recorded
commands. Compared with the previous client, 20 frames in each
language changed only in the status area. Moving the first device
off the page left the next connecting row read-only.

To check scrolling on the private seat, run the Calculator seat test
with integrated Settings as its third argument. It supplies nine saved
Wi-Fi profiles. A single finger step must move the list by 24 pixels
and reversing it must restore the original rows. After a page change
and wheel return, Escape must restore the previous Wi-Fi page. Check
`saved-calls.txt` for one listing and no profile request. The test
waits for all four profile titles. On emulated AArch64 the cursor
previously changed while the old four adapter names were still visible.

Under Sway at 800×500, the Linux Qt 6.8.2 Saved networks list moved
about 24 pixels after four 24-pixel finger events. The earlier native
build stayed still. Integrated Settings now uses the same distances
as its other lists, moving 24 pixels after one event and 96 after
four. At 800×500 and 360×480, the English saved list and Turkish dark
VPN list stopped at the last full page. Page Down and wheel scrolling
agreed. F5 reread each list once. All 44 frame and command or preference
pairs matched on x86_64 and emulated AArch64. Comparing the translated
rows with their original positions showed a one-level dark border
difference and, in some 96-pixel moves, a single text pixel differing
by up to 11 levels near the clipped edge.

An Open or Edit button acts only within its visible portion. A Wi-Fi
management switch has the whole visible row as its target. Tab reveals
the full row before keyboard activation. Holding the fifth Open button
across Page Down and releasing issued no request. A fresh click on the
partly visible button queried the fifth profile by UUID. Back revealed
that same profile. In the German interface fixture, Escape then Space
reopened the review for the same fifth adapter without changing it.
These checks used private command fixtures. Physical input, devices
and live network changes remain untested here.

With `sdk-preferences`, **Network → Details** reads the first active
Ethernet or Wi-Fi profile. The interface overview remains available when
NetworkManager is missing. Details requests a small set of fields from
`nmcli`, then checks the profile ID, UUID, type and device before
displaying them. Refresh after switching connections. Live IPv4 addresses,
gateway, DNS and search domains take precedence. A value from the saved
profile is labelled as configured. The page also lists reported IPv6
addresses, gateway and DNS, autoconnect, configured MTU and the saved
MAC address policy. Live IPv6 address labels distinguish global
unicast in `2000::/3`, link-local in `fe80::/10` and unique local in
`fc00::/7`. Other values keep the IPv6 label. Each reported address
keeps its original spelling, zone and prefix. The labels describe
the address range. They do not establish Internet access.

The last cards show the driver, current MAC address, link speed and
current MTU. A second query checks the device name, type, connection
name and UUID again. If the connection has changed, refresh to see
the new values. Older tools may return just the profile. Missing
readings and zero speed or MTU show as **Not reported**. Link speed
uses the rate from NetworkManager. It does not measure throughput.

**Network → Details → Wi-Fi interfaces** opens the per-device switches
from the Qt Interfaces section. This list also works when there is no
active profile. Each switch controls NetworkManager management of one
adapter. The Wi-Fi page still has the radio switch. The name, MAC
address and link state identify the device. A managed interface can be
disconnected. Missing identity, conflicting readings, a connection in
progress or a changing device state leave the row read-only.

Click a switch or use Tab and Space to review the change. Cancel has
initial focus. Escape returns to the list. F5 discards the review and
reads the service again. Stopping management can drop the current
connection. Starting it can trigger scans and automatic connection to
a saved network. Use full Settings if administrator approval is needed.

The integrated preview reads the device list between two checks of the
NetworkManager bus owner. Confirming repeats the check and compares the
device object, name, address, state and active connection. A separate
property read verifies the Wi-Fi type, interface, management flag,
state and active object. The signed-in user requests just the device's
`Managed` property on the same bus owner, with interactive authorization
disabled. A successful request requires matching readback. A concurrent
change between the check and request is still possible. On a warning,
refresh before trying again. Settings never retries a change automatically.

Use `python3 tests/check-native-wayland.py BIN_DIR build/interfaces --wifi-interfaces`
to exercise the switches with private commands and an absent system bus.
The review covers cancellation, an in-progress connection, device and
service replacement, a changed active connection, a wrong device type,
denied writes, stale readback, a reordered list and a fresh overview on
return. The reference was the original Qt 6.8.2 Network Details page
rendered offscreen with Ethernet, managed Wi-Fi and unmanaged Wi-Fi rows.

On x86_64 and emulated AArch64 the German light and Turkish dark
reviews produced 76 matching pairs of frames and identical command
logs. A separate 360 × 480 run used real nmcli 1.52.1 and busctl
clients against a simulated NetworkManager on isolated buses. The 24
frame pairs matched. Only the two reviewed Wi-Fi adapters received
property writes. Ethernet stayed managed. Real radio transitions,
authorization policy and reconnection still need installed testing.

**Network → Details → Options** edits the saved Ethernet or Wi-Fi
profile. Change automatic connection, enter an MTU from 576 to 9000
or clear it for automatic sizing. Choose Keep current, Random or Stable
for the cloned address, enter a unicast MAC address, or clear the field
for the profile default. Existing permanent and per-SSID policies are
preserved. Tab moves between controls. Left and Right move between
presets and Space selects one. Escape cancels and F5 discards the draft
and refreshes the profile.

Options requires a second device identity check and supported profile
values. Save rereads the selected connection, compares saved fields
and addresses only the changed settings in one `nmcli connection modify`
request by UUID. The command runs as the signed-in user. Settings
checks the profile and device again before reporting success. A radio
change or concurrent profile edit can still race the service call.
Check any warning before retrying. The running interface stays up.
Reconnect to use the new link parameters. Use full Settings if an
administrator prompt or immediate reactivation is required.

**Network → Details → IPv4 or DNS → Edit** opens the saved values
for the selected profile, even when Details shows a live DHCP lease.
Use Automatic for DHCP, Manual for one address with a subnet mask
or prefix length from 1 to 32 and an optional gateway, or Disabled to
turn off IPv4 for that profile. Manual profiles open with a dotted
subnet mask. Entering `24` in place of `255.255.255.0` leaves the
profile unchanged. Set DNS to Automatic before disabling IPv4.
The DNS form accepts one or more IPv4 servers and optional
search domains in order, separated by commas or spaces. Automatic
clears the saved DNS entries and allows network-supplied values.
Reconnect to use changed settings.

Each form changes only its own fields. They use the same UUID, device
and readback checks as Options. Multi-address and mixed DHCP and
static configurations stay read-only in the affected form. The same
applies to route-only domains, unsupported resolver formats and values
too long for the fields. Use full Settings for advanced profiles. Only
the first IPv4 and DNS rows offer their respective controls. Paging
away hides those controls. A refresh after saving follows the edited
row even when the number of live addresses changes.

Run `python3 tests/check-native-wayland.py BIN_DIR build/profile-ip --address-editor`
to exercise these forms in an isolated home. The simulated client checks
UUID, method and property arguments for manual IPv4, custom DNS, automatic
DNS, disabling IPv4 and returning to DHCP. It also checks malformed
subnet masks and DNS input, cancel, keyboard selection and a concurrent
profile change. The form must appear before typing into newly revealed
fields.

The Qt 6.8.2 reference was the original FinnOS Network Details QML page
rendered offscreen on Linux x86_64 and emulated ARM64 with sample
controller values. It showed a dotted mask and separate global and
link-local addresses. The host lacks the controller's fixed
`/usr/bin/nmcli` path. These reference captures test the view only.

After the mask change, all 76 address editor frames matched between
x86_64 and emulated ARM64 in German at 1× and Turkish at 2×. The test
now waits for segment focus and verifies a valid DNS draft before
checking the domain warning. The 254 network panel frame pairs also
matched, including the three IPv6 labels and the MTU warning. On slow
emulators use `--settle 1`. Earlier runs captured the same DNS warning
twice or a partially typed domain. In the 360×480 Sway check, keep the virtual
keyboard attached through the last refresh. A timed keyboard ended
early during a slower emulated run. With the keyboard retained, the
43 Ethernet and Wi-Fi frame pairs matched. An independent clipboard
reader received `255.255.255.0` on both. Entering `24` and clicking Save
made no additional request in either 56-command sequence. These checks
used real NetworkManager 1.52.1 clients with a simulated service.

The earlier German 1× and Turkish 2× reviews produced 66 matching x86_64 and
emulated ARM64 frame pairs. All four runs and the extracted x86_64
bundle recorded the same 62 commands. Separate 360×480 Sway runs
with real NetworkManager 1.52.1 clients used a private service. Each
architecture recorded 56 requests for Ethernet and 56 for Wi-Fi.
The 39 paired frames matched, including a noncontiguous mask, custom
servers, cleared search domains and returning to DHCP. On an installed
test network, verify applied leases, routing, name resolution and
policy prompts. These checks never reconnect a device.
The 120-frame German network panel regression also matched. With these
clients, offscreen Qt completed live scaling and delivered a fresh frame
after 12 paired disconnects on x86_64 and eight on emulated ARM64.

**Network → VPN** uses `finn-vpn list` to show VPN and WireGuard
profiles. The integrated client checks NetworkManager's UUID, type,
name, activity and connection state. A stable, unique match offers
Connect or Disconnect. A transition, duplicate name, unknown state
or older client with missing columns leaves the profile read-only.
Active refers to NetworkManager's state. Internet access, routes and
tunnel reachability require separate checks.

Only an explicit action requests a change. The list helper's actions
use names, so Settings uses `nmcli` directly to address the selected
UUID under the signed-in user's permissions. It rechecks both sources
before the command and on readback. The request asks NetworkManager to
wait up to 15 seconds and bounds the command to 20 seconds. On a warning,
refresh before retrying. The service may complete a request after the
client times out. Changes can affect connectivity and routing.

Both views support Refresh, Page Up, Page Down and Escape to return.
Use full Settings for administrator prompts and profiles that
need credentials. The native views never ask for secrets. The helpers
run with a UTF-8 locale so non-ASCII network names survive terse output.

**VPN → Import…** accepts a trusted WireGuard file. Enter the absolute
path (up to 128 UTF-8 bytes) and choose Review. Check the file and
profile name. Cancel or Escape leaves the file and profiles alone.
Import is a separate button. NetworkManager may store the profile
system-wide and connect automatically, including changing routes.
Never paste keys or file contents into Settings.

The signed-in user must own the file. It must be readable, nonempty,
regular, without a final symlink or group or other write access. The
name before `.conf` becomes the interface name. Use 1–15 ASCII letters,
digits, dots, underscores or hyphens. A name used by a visible profile
or device blocks import. Settings rechecks these conditions and file
identity before submission. It passes an open file descriptor to
`nmcli` with a temporary filename pointing to `/proc/self/fd/0` under
the private runtime directory. Only NetworkManager's tool parses the
file. Settings stores no copy and sends no activation command.

Confirmation requires the added UUID, name and WireGuard type on
readback. A change during import, an unexpected reply or a timeout
can leave the result uncertain. Check VPN and refresh before retrying.
File checks cannot prevent an in-place edit during the service request
or a concurrent profile addition.

Run `python3 tests/check-native-wayland.py BIN_DIR build/vpn-import --vpn-import tools/finn-vpn`
as a regular user. The private command fixture checks a path containing
spaces, an invalid path, a symlink, device and profile conflicts,
cancellation, a replaced file, denied and unconfirmed writes, cleanup
and the refreshed profile list. The test uses a synthetic address
without keys or peers.

Across German 1× and Turkish 2× runs on x86_64 and emulated ARM64,
all 80 import frame pairs and 248 network panel frame pairs matched.
The import fixture recorded 39 calls per run and the wider panel test
recorded 181. The saved Wi-Fi draft check waits for all four edited
values and the settled focus ring before recording a frame.

For the existing design reference, a Qt Test pointer opened the
Network → VPN page of FinnOS Settings offscreen at 800×720 with
Qt 6.8.2 on x86_64 and emulated ARM64. Both showed an empty profile
list, file path field, disabled Import and a separate authentication
section. The helpers were isolated and could not contact a system
service. That comparison covers layout only. The native form keeps
the path and profile workflow, adds review before import and leaves
authorization with NetworkManager.

In 360×480 private Sway tests, both architectures used the real
`nmcli` 1.52.1 importer on an isolated bus with a simulated service.
The German test added the expected WireGuard profile with automatic
connection enabled. The Turkish test refused the request and left the
list empty. The service reports an older protocol version, so the tool
printed a version warning. All 12 frame pairs matched after fixing
keyboard focus when the list refresh finishes after leaving the form.
Check actual authorization, key storage, auto-connection and routing
in an installed test session with disposable profiles.

In Network, focus Details, Proxy or VPN. In Wi-Fi, focus Saved
networks. Press Space to open the panel, then Escape to return to
the same button. Back in Details, VPN and Saved networks also
accepts Space. In a compact window, a hidden button should stay
inactive. Shift+Space and Ctrl+Space should not reopen a panel.

The private `--network-panels tools/finn-vpn` test compares the
Details and VPN screens reached from search, Space and a click.
At 1× it opens the saved networks with Space while the simulated
radio is off. At 2× it uses the pointer. The `--proxy-editor
tools/finn-proxy` test also reopens the editor with Space after
a search. Navigation should not submit a draft or modify any profile.

Run `python3 tests/check-native-wayland.py BIN_DIR build/profiles --network-panels tools/finn-vpn`.
The review uses the real list helper with a private `nmcli` fixture and
checks its arguments, output, empty states, missing tools, a changed
device, keyboard and pointer paging, recovery and return navigation.
Check the configured and live MTU separately, including the last
page on a wireless link, a device with a new active profile and an
older tool that lacks the requested device columns.
Exercise invalid MTU input, clearing, cancel, keyboard selection, a
replaced device, a concurrent edit, access refusal and a successful
command that leaves the profile unchanged. The fixture rejects extra
properties and the wrong UUID, even for profiles with the same name.
VPN cases include transitional states, a replaced UUID, a conflicting
Ethernet profile, a denied command, unchanged state and keyboard reversal
on the second page. The test simulates both directions without a tunnel.
The capture waits for the rows and enabled controls to be presented.
All 172 German 1× and Turkish 2× frame pairs matched across x86_64 and
emulated ARM64 after adding the VPN controls. Both languages on both
architectures and the extracted x86_64 review bundle recorded the same
108 helper actions. The shared connection buttons also passed the
32-frame radio review at 2×.

Separate 360×480 headless Sway runs used NetworkManager 1.52.1 command
line tools on a private test bus with a simulated service. The German
and Turkish compact runs produced 16 matching x86_64 and emulated ARM64
frame pairs. Verify real DHCP, VPN routing, policy and adapter changes
on an installed system.

In a second compact run, both architectures used the real list helper
and `nmcli` with a simulated WireGuard profile on a private bus. The
original mock removed the active connection without signalling the
state change, so the command timed out. After adding that signal to
the test service, both clients confirmed disconnection. The real
activation commands timed out before reaching the mock. Settings showed
the inactive profile and a warning, then recovered on F5. All twelve
German and Turkish frame pairs matched. The positive activation test
uses a command fixture. Confirm real activation, policy prompts,
reconnection and route changes in an installed test session.

After adding device readings, a compact Ethernet test used a saved
MTU of 1432 and a link MTU of 1500. The German view showed both
values and a link speed of 2,5 Gbit/s. The Turkish Wi-Fi view showed
5 Mb/sn and a missing MTU. These readings came from a simulated
service through the real command line tools. The 14 compact frame
pairs matched across architectures. The full profile review produced
182 matching German 1× and Turkish 2× frame pairs on x86_64 and
emulated ARM64. All four runs and the extracted x86_64 release bundle
recorded the same 117 commands. Verify negotiated rates, address changes
and adapter removal on real devices.

In separate compact runs with `nmcli` 1.52.1, the private service
checked the connection UUID, stored the requested settings through
`Update2` and signalled the change. Both Ethernet and Wi-Fi went
through a preset, a custom address and a reset to defaults. Each
architecture recorded the same 36 requests per profile. Without
`Update2` the clients showed a failure, kept the old values and
recovered after refresh. All 43 frame pairs matched across x86_64
and emulated ARM64. Installed authorization, competing edits and the
next connection still need testing.

One Turkish 2× frame in the first full review still showed Next
highlighted after the pointer had left. The difference was confined
to the button. The review now compares the interior of visible paging
buttons, away from text and focus rings, before accepting a frame.
The previous highlight fails this check. After the change, all 240
German 1× and Turkish 2× frame pairs matched. Both architectures
and the extracted x86_64 review bundle issued the same 177 commands.

**Network → Proxy** is available with `sdk-preferences`. Use Off or
Manual, then Apply. The editor uses the existing `finn-proxy` helper
as the signed-in user. Its environment file affects new desktop sessions.
It does not alter the running session, change NetworkManager settings or
test connectivity. An empty HTTPS field uses the HTTP address. HTTP,
HTTPS and SOCKS5 URLs accept a host, an optional port and an optional
trailing slash. Use brackets around an IPv6 address in a URL. Bypass
accepts comma-separated hosts, domains, IP addresses and CIDRs.
Spaces around entries are removed. Each field is limited to 128 bytes.
Credentials, paths and shell expressions are unsupported.

Use Escape or Back to discard a draft. Refresh or F5 rereads the file.
The editor checks the helper's full `get --dry-run` output. It leaves
nonprivate files, links, additional keys, conflicting values and
unrepresentable configurations untouched. An unsupported configuration
is never populated into the fields. The editor rechecks the values and
file identity before calling the helper, then confirms the result by
reading it back. This cannot exclude a race with another writer between
the preflight check and the helper's write. A failed confirmation
requires Refresh. The client never displays raw helper diagnostics.

Run `python3 tests/check-native-wayland.py BIN_DIR build/proxy --proxy-editor tools/finn-proxy`.
Use a new directory to repeat with `--dark --scale 2`. The test uses
temporary user and proxy directories, a synthetic interface, reserved
example addresses and the real helper. It checks private permissions,
draft cancellation, invalid input, HTTP fallback, bypass rules, stale
edits, an unchanged file after a reported success, clearing and a
custom file. In the manual draft, focus the empty bypass field and
Tab twice to Apply. Ctrl+Space and Shift+Space must leave the focus
ring visible and the private directory empty. Only plain Space should
send the first request to save the draft.

Check the login environment and actual proxy connectivity
separately in a disposable installed session.
In German at 1× and Turkish at 2×, the x86_64 and emulated AArch64
reviews matched all 44 proxy captures. A separate 360×480 Sway review
pasted and extended the HTTP address, copied the selection, entered
a comma-separated bypass list and verified the saved private file.
All 16 compact captures matched. Moving the pointer clear of changing
controls and waiting for presentation also gave 21 matching captures
in the language and keyboard regression. The extracted x86_64 review
bundle passed both the proxy and language checks.

In the integrated build, press Ctrl+F and choose **Screen zoom** or
**Size of text and apps** to open the scale controls. **Brightness**
opens the display backlights. **Keyboard brightness** opens the keyboard
lights under Language & Keyboard. **Display mode**, **Resolution** and
**Refresh rate** open the connector's mode chooser without selecting
a resolution or rate. Check the connector name before making changes.
Selecting **Display** itself still opens the overview.

Search waits for the relevant inventory. Escape, Back, a new search
or another control cancels the pending request. If the helper is
unavailable, Settings leaves the overview open. Opening a result
does not change the brightness, request a mode or write preferences.
To check this, hold the brightness reply, open Size of text and apps,
then release the reply. The scale panel should stay open. Return and
repeat with the helper absent. Only the available controls should
appear.

With private device helpers, all 84 searches previously stopped at
the overview. Each now matched opening the corresponding panel by
hand, including the focus on return. The headless Wayland checks ran
at 360×480 and 800×500 on x86_64 and emulated ARM64 in English and
German at 1× and Turkish dark at 2×. All 75 captures for delayed
responses, interruptions and missing devices matched across those
builds and the x86_64 package. This exercises routing with simulated
hardware. Physical mode changes and backlights still need verification.

The integrated Display page shows **Resolution** and **Refresh rate** for
the Wayland output reported by Winit for this window. If no surface
entry is available, the SDK uses the sole advertised output. It hides
the cards when the output is ambiguous or has no valid current mode.
A missing or zero refresh rate reads as unavailable. The cards use
physical pixels and retain millihertz precision. Moving the window or
changing only the rate updates the cards on the next paint or idle
check, without an extra timer. Saved scale and DRM mode order have no
effect on these values. A window spanning outputs reports one mode.

Run `FINN_TEST_OUTPUT=1 bash tests/check-native-calculator.sh CALCULATOR CAPTURES SETTINGS`
with the integrated clients. On x86_64 and emulated AArch64 a private
Sway output changed from 60 to 59.94 Hz and back without window input
or a resize. The resolution stayed at 1280 × 832. A two-output review
moved the window to 1600 × 900 at 75 Hz, changed the first output to
120 Hz, then moved it back. All six frame pairs matched. The existing
Qt 6.8.2 offscreen Display page also showed the current size and rate
with no selectable hardware modes. Physical outputs, variable refresh
and installed sessions still need review.

**Display mode** opens a separate chooser for the connector named by
`finn-display --list`. Its target can differ from the output showing the
window. The helper currently selects one connector. Settings keeps the
reported resolution order, groups refresh rates and uses the native
aspect ratio with the same 0.5% tolerance as the Qt page. If no native
timing is reported, all modes must agree on aspect. Missing hardware,
invalid replies and incompatible helpers leave the full Settings link.

Select a resolution, then a rate or **Automatic**. Page Up and Page Down
move between groups of four. Touchpad gestures move the buttons inside
the list. Between pages, the counter shows the range of visible choices.
Tab and Shift+Tab reveal clipped buttons. Selecting a partially visible
rate brings the full label into view. Save is available only while the
entire selected rate is visible. Returning to it restores the draft.
Back returns to the page containing the chosen resolution. Cancel and
F5 discard the draft.
Save sends a single canonical size and optional integer rate through
the signed-in `finn-display --set` interface. There is no custom timing
or restart action. The existing helper verifies the active session and
supported modes. Physical changes require a restart. A virtual request
still needs confirmation on that display.

When Display mode or Output device opens, Down starts at the first
available row in view. Up starts at the last. Home and End reach
the ends of the list. Arrows cross pages and skip the selected rate
or active output. Tab still reaches the other controls. Moving focus
clears a held press. Changing pages keeps a selected rate but disables
Save until that rate is visible again. On a new page, a second key
can move focus before the repaint. A choice requires a painted row.

In both lists at 800×500, five presses of Down previously focused
General in the sidebar. With private helpers, the same keys reached
1366 × 768 and the sixth output, skipping the active first device.
On x86_64 and emulated AArch64, 32 wide captures matched between
targets, including all 24 navigation steps. The checks at 360×480
also matched the packaged x86_64 client across 30 German captures.
The helpers only received queries during these navigation trials.

The separate `--display-modes` and `--sound-fixture` checks exercise
changes in a private profile. The first ARM run captured the saved
mode after its notification had expired. The other 89 images matched
x86_64. A repeat with the notification visible matched every display
capture. Real connector changes and live audio routing still need
installed testing.

Before saving, Settings rechecks the whole report and the user file.
It declines divergent config locations, links, ambiguous keys and an
initial file that would hide existing system defaults. Afterward it
checks the exact acknowledgement, the report and the replaced user
file, including unrelated bytes. The checks cannot prevent another
writer or hotplug event during the helper call. A failure can occur
after a system request succeeds. Check the display and refresh before
retrying. Only the live cards report the active output.

The brief **Display mode saved.** confirmation follows a verified
physical-mode save. The restart instruction stays visible. A virtual
output keeps its request status without that confirmation. The review
used a private helper in a temporary home for both kinds of connector.
An installed display and a restart still need separate checks.

Run `python3 tests/check-native-wayland.py BIN_DIR build/display-modes --display-modes`.
Repeat with `--dark --scale 2` in a fresh directory. The test restricts
the client to a private helper and temporary home. It checks explicit
and automatic rates, cancellation, paging, device replacement, removal,
stale settings, denial, malformed output and unconfirmed saves.
On x86_64 and emulated AArch64 the real Qt helper reported no DRM
device. Both clients omitted the chooser on launch and refresh. The
existing C++ display tests passed on both targets. The simulated
connector review checked 1920 × 1080 at 120 Hz and 1366 × 768 with
automatic timing. Its 15 German compact and wide capture pairs matched.
The extracted x86_64 review bundle passed both the mode and scale
checks. No test changed a system display configuration. The privileged
helper path, persistent configuration, guest resize and restart still
need a disposable installed system.

In a separate 360×480 Sway check, holding the first button across
Page Down and releasing previously opened 1366 × 768 instead of
3840 × 2160. On the rate list, holding Automatic the same way selected
120 Hz. The updated client discarded both presses on x86_64 and
emulated AArch64. A fresh click still selected 120 Hz. The private
helper logged only list requests during cancellation. The Wayland
fixture also tries Save while the chosen rate is on a different page
and confirms that paging back restores the selection.

The compact gesture test moved the simulated sizes and rates by 24
pixels with the same input in English, German and Turkish. A click in
the six-pixel gap did nothing. Selecting the lower edge of 120 Hz
revealed the entire button. With the label clipped again, Save was
inactive. The temporary preference file stayed unchanged.

**Brightness** appears beside the scale button in the integrated build
when `brightnessctl` reports adjustable backlights. The helper runs as
the signed-in user. Each slider targets one literal device in the
backlight class. It never selects keyboard LEDs. Release to apply a
change or press Escape during the drag to cancel. Left and Right step
by about 5%. Home and End choose the minimum and maximum. The lower
limit is 1% rounded to the device range, with at least one raw step.
Displayed percentages use the reported levels and maximum. Done returns
to the list. In compact German windows the refresh button reads “Neu laden”.
Check the actual device for minimum visible brightness.

With either backlight slider focused, press Shift+Right and Ctrl+Home.
Both shortcuts should leave the current level alone. Check the visible
level and the command log. In the earlier build Shift+Right issued
a request on both the display and keyboard fixtures. An unmodified
Right on the display slider still raises 600 to 660 out of 1200.
An unmodified Home on the keyboard slider still turns the light off.

In the display mode list, Home focuses the first size. Ctrl+Space
and Shift+Space should leave that list in place. Space alone opens
the rates for an available size. The unit test also holds a pointer
press on a different button. Opening the rates with the keyboard
must release that press before the new controls appear.

Settings checks the name, value and maximum immediately before a write
and reads the result back. A stale value, removal, failed command or
unconfirmed level requires Refresh or F5. The helper operations are
separate, so simultaneous hardware changes still require testing. If the
helper is absent or the inventory is invalid, the kernel snapshot and
full Settings link remain available. The list accepts up to 32 unique
backlights and shows four per page.

In the integrated client, slide two fingers over a longer list to scroll
it. Page Up, Page Down and the paging buttons still move in groups of
four. Brightness and Keyboard brightness accept input only on fully
visible rows. Scroll a clipped row into view before using its slider.
The SDK keeps each slider's original track width and translates the
pointer into the same coordinates as the track. After a change Settings
restores focus by device name. The list stays in place if the selected
row fits. If a newly attached device has moved that row to another
page, Settings follows it there.

Run `python3 tests/check-native-wayland.py rust/target/release build/backlights --brightness-fixture`
with a fresh directory. Repeat with `--dark --scale 2`. Five simulated
backlights exercise paging, absolute levels, conflicting edits, denial,
unplugging and readback. The compact Sway review also used separate
x86_64 and emulated AArch64 builds of brightnessctl 0.5.1 with the device
directory redirected to temporary files. All nine keyboard and click
captures and six drag captures matched across both architectures.
Escape kept the previous level. Releasing a second drag saved the
previewed 81% and left the keyboard LED alone. When
another device sorts ahead of the selected panel during readback, that
panel moves to the next page. The test checks that the next Right key
still adjusts the same device.

In a separate 360×480 Sway check with seven simulated display lights,
the list moved 24 pixels per touchpad step. A click on a visible track
with its name clipped did nothing. Escape cancelled the drag on the
second panel. Releasing a fresh drag saved the displayed 75% and Right
stepped it to 80%. Scrolling down exposed the fifth panel, which took
a 25% setting. The x86_64 and emulated AArch64 clients produced the
same frames and calls. These tests do not measure a physical panel
or exercise live device permissions.

The same seven-device drag check passed for keyboard lighting in
English, German and Turkish. The simulated lock and radio indicators
kept their original values. Wait for all four tracks before recording
the opening frame. One dark run initially captured the loading message
on x86_64. The repeated run matched all 22 files across architectures.

While Brightness or Keyboard brightness is open, Settings checks just
that device class in the background every three seconds. A changed
reading cancels a drag on that track. Focus follows the same named
light if present. An unrelated level change leaves the active drag
alone. A missing or invalid inventory removes the targets. The panel
can recover as soon as the helper reports valid levels again. After
a refused, stale or unconfirmed edit the warning stays until Refresh
or F5. Explicit actions take priority over a pending sample.

In headless Sway, level changes, unplug, insertion, removal of all
devices and recovery previously left both panels unchanged until F5.
With automatic readings each change matched the manually refreshed
frame on x86_64 and emulated ARM64. The four runs used German with a
display and dark Turkish with keyboard lighting at 360×480. They made
only list queries. Unchanged readings produced no new Wayland buffer
attachments. Sampling stopped on the parent page and after a refused
edit. The focused light went from 87% to 92% with Right. Removing the
preceding row moved the light and its focus. Left still set the same
light to 87%. Releasing a displaced or unplugged slider never wrote to
its replacement. The 72 completed gesture captures from the earlier
seven-device checks were unchanged.

With brightnessctl 0.5.1 compiled for each architecture against a
temporary device tree, independent changes to the display (42%, 1%
and 100%) and keyboard (two, zero and three of three steps) produced
16 matching capture pairs. The foreground and background helpers
made only list queries. Verify physical hotplug, brightness keys and
access permissions on installed hardware.

Both command-line fixtures now change the simulated level, remove the
lights and restore them without input. They check the first slider
and the unavailable state. For a successful edit, an extra background
list query cannot replace the required readback after the write. The
number of read-only calls varies with timing. In German at 1× and
dark Turkish at 2× the 88 frame pairs matched across architectures.
All 19 earlier frames per run were unchanged. The same nine display
writes and eight keyboard writes ran in order. The extracted x86_64
package reproduced all 44 Turkish frames.

The integrated build adds **Size of text and apps** to Display. Like the
existing app, the grid writes one of ten desktop scales, 75% through 300%
in 25-point steps, when selected. The percentage is the user preference.
The compositor controls output density and individual clients can fit a
smaller window. Non-preset scales remain visible without selecting the
nearest button. The current choice is inactive. Refresh or F5 reloads a
conflicting edit. Done, Escape and Back return to the display list.
Text size, resolution, the system defaults and unrelated settings stay
intact. A standalone build on the older SDK keeps the display list and
the full Settings link.

Selecting a different scale gives a short confirmation after the
preference reads back correctly. Refresh, screen zoom, an unchanged
choice and a failed save do not announce a new scale. The notice sits
below Screen zoom on wide layouts. With three rows of presets it
temporarily replaces the hint above Refresh and Done. The SDK's
`toast_in` reserves that space while the notice is visible, limits
wrapping to the available height and restores the hint after dismissal.

On a private Weston display, compare the editor at 800 × 500 in English
and at 360 × 480 in Turkish and German. Select 125%, wait for the hint
to return and choose the same value again. Change the temporary scale
externally to 1.30, try another preset, refresh and retry. A concurrent
edit must survive and the notice must clear. With increased contrast
and motion enabled, hover over a confirmation for more than three
seconds. It should stay until the pointer leaves and the timer restarts.
The Linux review matched 72 settled frame pairs across x86_64 and
emulated ARM64, plus 24 high-contrast pairs. Some ARM64 captures
still showed the loading page at a fixed delay. Wait for the controls and
the end of the reveal animation before comparing frames.

The scale preview follows the FinnOS Qt Settings page. It estimates
workspace dimensions by dividing the output pixels by the saved scale
and rounding each dimension. The diagram fits an 800 × 540 sample
window inside a miniature of that output. Neither the saved resolution
nor the current buffer density determines the estimate. The diagram
collapses below 320 units of content width. Without a current output the
editor shows just the preference. The grid stays in place while the
editor reads or saves a value. A compositor can apply a different scale.

Tab into the scale grid. The arrow keys follow the rows and columns
on screen. They skip the saved preset and stop at an edge. Home and
End focus the first and last available choices. Space or Enter applies
the focused choice. Moving focus does not change the file. At 800×500,
Up from 300% now reaches 175%. At 360×480 it reaches 200%. Both
previously went left to 275%. If you resize the window, the next key
uses the new layout. The percentage label follows the Qt page and
rounds 112.5% to 113%. The preview still divides by 1.125.

The private Wayland review compared 21 German views on x86_64,
emulated ARM64 and the x86_64 review package. The same Settings
window went from compact to wide and back. Focus, the two layouts
and the final 200% save matched across runs. The scale editor check
also covers the focus ring, both activation keys, concurrent edits
and the workspace estimates at 112%, 112.5% and 113%. The final 37
frames and 16 saved files per run matched between architectures in
English at 1× and Turkish at 2×. The package matched the Turkish run.
With other CPU-heavy checks running, four and then seven emulated
2× captures showed an expired confirmation. Each affected region
matched its dismissed state. Run the editor separately to compare
the notices while they are on screen.

The private Sway review changed from 1280 × 832 to 920 × 1280 and
2400 × 800 with a 75% preference. The portrait preview showed
1227 × 1707 and the wide preview showed 3200 × 1067. Both kept the
preference file unchanged. All 16 German and Turkish frame pairs
matched across x86_64 and emulated AArch64, including the 360 × 480
layout, dark theme and increased contrast.

Run `python3 tests/check-native-wayland.py rust/target/release build/scales --scale-editor`
with a temporary output directory and Pillow. Repeat with a separate
directory and `--dark --scale 2`. The virtual output stays at its launch
density so each choice can be checked against the saved file. See
[Live scaling and small windows](#live-scaling-and-small-windows) for
the complementary Qt compositor test.

In **Size of text and apps**, **Screen zoom** enables the installed
desktop's magnification shortcuts. The switch changes only
`screen_zoom_enabled`. It leaves the desktop scale, text scale and
output mode alone. Click the switch or press Space or Enter while
focused. If another app changed this setting, use F5 to reload it.
The private scale editor test checks all three input methods, live
readback and conflicting writes. Its headless Rust compositor does
not magnify the desktop.

On a supported FinnOS desktop hold Ctrl+Alt and press Plus or Equals
to zoom in, Minus to zoom out, or 0 to reset. The Qt desktop goes
from 1× through 1.25×, 1.5×, 2×, 3× and 4×. Disabling the shortcuts
also resets the magnification. Check text, cursor tracking, focus,
shortcut handling and pointer targeting on a physical display with
each keyboard layout.

On x86_64 and emulated AArch64, native Settings ran on private Sway
with an offscreen Qt 6.8.2 compositor on its own socket sharing just
the temporary home. A test driver linked against the existing compositor
objects checked the live `screenZoom` property after each shortcut.
Pointer and keyboard toggles enabled all six levels, both end stops and
reset. Turning the switch off returned to 1× and disabled the shortcuts.
Qt Test delivered key 0 for Ctrl+Alt+Minus without a scan code, so
the driver supplied a synthetic Minus event with XKB keycode 20.
These checks cover live preference handling and shortcut logic. They
leave GPU rendering, physical keyboards and cursor tracking untested.

Light 1× and dark 2× reviews passed on x86_64 and emulated AArch64.
Each run saved the ten choices and one retry. All 22 pairs of files
matched across targets. Both builds of the C++ settings parser and
serializer preserved the scale, text size and resolution in all 44
files. The seven compact Sway captures also matched across targets.

The Linux review host exposes no DRM or backlight class. Tests cover
multiple connector directories, missing and duplicate modes, disconnected
outputs and brightness bounds. Check hotplug, live modes, scaling and
physical brightness separately on a device with a display service.

### General and Power

In the integrated client, open General → System to read the operating
system, kernel release, uptime and load averages. This restores the
system readings from the GTK General page. The panel uses the OS
release file, `/proc/sys/kernel/osrelease`, `/proc/uptime` and
`/proc/loadavg`. It takes a snapshot on opening. Refresh or F5 reads
it again. Uptime shows completed minutes. The three load figures
cover one, five and fifteen minutes. Each counts the average number of
tasks runnable or in uninterruptible sleep. Missing or malformed data
leaves the other readings available. The panel keeps no saved history.

Search for Kernel, Uptime, Load average or Operating system. Each
result should open the same panel. Escape or Back returns to System
in General. Test the English, German and Turkish captions at 360, 620
and 800 logical pixels. Names and version strings should stay intact
when the decimal separator changes.

Run `python3 tests/check-native-wayland.py BIN_DIR build/info --system-info`
and repeat with a fresh output directory and `--dark --scale 2`. Use
a disposable profile and keep the captures private because they include
the device name and host readings. The test checks the four links,
keyboard navigation and the settings file's bytes and modification time.

In a split window, press Ctrl+F with the panel open and Shift+Tab
to move back to the panel's Back button. Space should close the panel
on the first press. Tab can leave Search without choosing a result.
The query stays in the sidebar. At widths below 620 logical pixels
the sidebar occupies the window and only its own controls are active.
Before the first paint, a remembered control ID alone must not
activate a hidden button. The `pane_return_` tests exercise both
event orders. Run them together with the hidden auto-lock Cancel
test in `security.rs`.

The integrated Settings sidebar keeps the first eight rows in their
original positions and reveals six more native destinations as space
permits. The last row is Compatibility. A thin position indicator
shows where the visible rows fall in the list. Wheel steps align the
next or previous row with the top, including across section gaps.
Touchpad movement over the sidebar follows logical pixels. Search and
the detail pane stay in place. A row can stop at either edge. Only
the visible part accepts clicks, and moving keyboard focus to a
partially shown row brings the whole row into view.
From the search field press Down, then use Up, Down, Home or End to
move focus. Enter opens the focused row. Filtering, clearing and
resizing recompute the visible range, including in the compact navigation
view. The pinned SDK lacks separate wheel routing and keeps
the original eight unfiltered destinations.

At the narrowest split width (620 logical pixels), the 194-pixel
sidebar leaves 120 pixels of text beside the badge. A page name can
use two lines and a matching setting can use three. The client tries
spaces and hyphens at the usual SDK text size before trying the next
smaller label size. Current English, German and Turkish labels fit.
A future word too long to fit still gets the SDK ellipsis. The row
stays 36 pixels high for up to two lines and grows by 16 per extra
line. Keyboard reveal, clipping and hit testing use that same height.
Only the static translated phrases and the available text width
determine the cached line breaks.

For a narrow check, open Compatibility at 620×480 in German. Search
for `two`, press Down twice and check that both **Maus & Touchpad**
and **Zwei-Finger-Scrollgeschwindigkeit** are readable. Press Enter or
click the last line to open the mouse controls. Repeat with `playf`
and one Down to open Sound. The Linux Qt 6.8.2 reference uses icons
alone below 700 pixels on desktop. The native window keeps its existing
search field and captions at this width.

On private Weston seats the 40 frames from these searches matched
between x86_64 and emulated ARM64. The runs covered English, German
and Turkish at 620×480 and 800×540, in light at 1× and dark at 2×.
Against the previous x86_64 build, 27 frames changed only inside
the sidebar and 13 stayed identical. On each architecture three
clicks and two simulated taps landed 57 pixels below the top of a
wrapped row. Each opened the same detail pane as Enter. Real
touchscreens and the installed compositor still need testing.

Use the seat test with both native clients to check sidebar navigation
while the Wi-Fi fixture stays on page two. The Linux reference was the
Qt Settings sidebar at 800×500 and 360×480. The native view preserves
its existing badges, group spacing and compact back button. Language,
Users, FinnIntelligence and Power use the artwork already carried by the
SDK export. The mouse outline follows the shell glyph.

On private Sway seats at 800×500, the earlier native sidebar ignored
three 24-pixel finger frames separated by 35 ms. With the same input,
the Qt 6.8.2 sidebar moved 48 pixels on x86_64 and emulated AArch64.
The native client now follows each frame directly. The seat test
compares the interior rows after a 24-pixel move and reverses it to
recover the original image. SDK and Settings tests cover clipping and
input at 0.75×, 1×, 1.25× and 2×. Physical touchpads, momentum and
overscroll still need installed checks.

The private Sway check waits for the rows to reach the requested
position. In one earlier ARM64 run, only the hover highlight changed
after a drag ended. The check accepted it as a wheel step even though
Wi-Fi was still at the top. At 800×500 a step here should shift the
Bluetooth badge and the following rows up by 41 logical pixels.
The touchpad checks use 24 pixels for the sidebar, Wi-Fi, saved
profiles and Network. Each comparison waits for the image without
sending another scroll event. Replaying the saved captures rejected
the hover frame and all three earlier list failures.

In the integrated build, opening a page, changing the viewport height,
clearing a filter or reopening navigation brings the current destination
into view. A focused row takes precedence during keyboard navigation.
Scrolling the selected row out of view leaves the other rows unselected.
An ordinary redraw or F5 keeps the scroll position.

At 800×500, opening `--page=power` used to highlight General and leave
Power below the window. Both Linux Qt 6.8.2 offscreen references showed
Power selected near the bottom. The native session broker check now
requires the Power badge after opening it from General, refreshing and
using Forward. Private Sway runs with sample battery and audio readings
also covered direct launch, search, Back and Forward, wheel scrolling,
Home and End, 800×760 and the 360×480 navigation panel. All 32 English
light and Turkish dark frame pairs matched between x86_64 and emulated
AArch64. The pinned build still uses General for its child pages.

With continuous sidebar scrolling, the selected Power badge can occupy
either of the bottom two rows. The old broker check cut through the
last badge and timed out with the correct page visible. Check each
badge separately. After End, wait for the full Power badge immediately
above Compatibility and click the center of that row.

On the open Sound or Power page, the integrated sidebar uses the
current reading and FinnOS shell artwork. The sound glyph follows
mute and rounded volume, with transitions at 1, 34 and 67 percent.
For one system battery the Power glyph follows charging, then the
15, 35 and 75 percent thresholds in the Qt controller. The plug
requires a reported AC supply and no reported system battery.
Missing or ambiguous readings, a pending refresh and inactive pages
keep their generic badges. The sidebar never starts a device query.

The SDK embeds available status SVGs at build time and parses each
on first use. The standalone tree can omit them. The native layout
keeps the original 26 px circle and colors. Offscreen Qt 6.8.2
FinnIcon samples showed that centering a 21 px glyph on an even
background rounds the origin down in logical pixels. The first
native samples sat one pixel to the right and below at 1×.
With the corrected origin, all ten glyphs at 21 and 32 px aligned
at 1×, 1.25× and 2×. The three native sheets matched across x86_64
and emulated AArch64. Antialiasing differed from Qt, most visibly
at the fractional scale.

With temporary power supplies and an isolated audio recorder, the
Sway review checked the selected glyph against the rendered symbols.
Refresh alone could still capture an earlier percentage or a pending
output. Wait for a changed summary or the new output text too.
All 38 final German light and Turkish dark frame pairs matched.
The 26 Turkish 2× frames from `--sound-fixture` also matched between
the two Linux targets and the extracted x86_64 review bundle. Relative
to the previous version, only the Sound badge region changed. The
recorded audio commands were identical. Check physical volume changes
and battery readings separately.

General groups Language & Keyboard, Mouse & Touchpad, Users,
FinnIntelligence, Power, Compatibility and Software Update. Search
matches the English or translated name of every sidebar destination
from the first character. A space-only query restores the groups.
Searching for `&` or `-` alone matches those characters literally.
Page keys, related terms and links outside the sidebar still need at
least two characters after normalization.

In both Qt 6.8.2 Linux references, typing `p` at 800×500 kept Mouse &
Touchpad and Power in the results. The native build had lost both.
It now also keeps its Compatibility row. The private Sway checks
covered English `p`, German `ä`, Turkish `ü`, Home, End, Backspace,
clearing, literal separators and the 360×480 panel. All 40 frame
pairs matched on x86_64 and emulated AArch64. The translation fixture
also checks Power in the first result set before switching languages.

The existing Settings app still handles account changes, software
updates and other unported controls.

General shows Device name beside Hostname. The first value comes from the
first line of the firmware product name. Both native builds use the same
path and placeholder checks as the Qt Device row. Missing or unreadable
data, generic firmware labels such as `Standard PC` and names with control
characters or directional overrides show Unavailable. The hostname stays
independent. F5 rereads both fields. Search for Device name, Gerätename
or Aygıt adı to reach this view.

The Linux Qt 6.8.2 references at 800×500 showed the localized unavailable
value on x86_64 and emulated AArch64. This host exposes no product name.
In private Sway sessions the native release builds agreed across the same
three languages at 800×500 and 360×480. The German fallback uses the SDK
label size at compact width so both words fit. The Details button and
links below the card kept their original positions.

For a separate test build, redirect only the product name and the current
hostname reads to private files. Keep the hostname fixed and press F5
between short, long, non-ASCII and placeholder names. Only pixels in the
device value changed. The normal builds had 24 matching capture and
preference pairs across architectures and the fixture had 33. A physical
machine with meaningful firmware data still needs a check.

Press Ctrl+F, type “Static hostname” and press Enter. The integrated
client opens Details. “Hostname” and “Current hostname” lead to the
same view. Escape returns focus to Details. “Device name” still opens
General. The page title and firmware label do not request the saved
hostname.

Previously the Hostname result stopped at General. On private Sway
seats, 42 searches now matched the editor and return path opened by
hand. The checks covered English, German and Turkish at 800×500 and
360×480 on x86_64 and emulated ARM64, plus the English x86_64 package.
One early Turkish 2× capture still showed the editor after Escape.
Repeating the sequence and checking focus after each return matched
all 28 reference frames. A mock
service recorded one read per opening and no writes, including seven
failed reads. The 36 separate hostname editor steps also matched
across the two targets and the package.

With the integrated SDK, open General → Hostname → Details. The current
name comes from the kernel. The saved name comes from the system
hostname service and can be empty or different. Use a single label of
1–63 ASCII letters, digits and interior hyphens. Apply checks the saved
name again, then asks `org.freedesktop.hostname1` to set only the static
hostname. Settings runs `busctl` as the signed-in user, disables
interactive authorization and checks the result with a fresh read.
There is no atomic compare-and-set. A detected conflict, failed request
or unconfirmed result requires Refresh (F5). Back and Escape discard
unsaved changes. Use full Settings when administrator approval is needed.
The standalone build pinned to SDK `ccb9753` shows the current hostname
and device name without the editor.

Run `python3 tests/check-native-wayland.py BIN_DIR build/hostname --hostname-editor`
in a new directory and repeat with `--dark --scale 2`. A private command
fixture checks the arguments, validation, cancel, an unavailable service,
malformed results, a competing change, denial, partial success and
readback, including a previously unset name. After Undo the test compares
the focused field edge and help text with the first successful undo in
the same run. One x86_64 dark 2× capture used to accept the previous
save confirmation because Apply stayed disabled in both frames.
The compact host checks use
the real `busctl` against a simulated service on a private bus. They
cannot establish installed authorization policy or effects on a running
network. In a live session, Apply can rename the machine.

In that private fixture, enter a valid new name. Tab to Clear,
Back and Apply in sequence, pressing Ctrl+Space on each. The draft
should stay open and keep the new name. Shift+Space on Apply should
also leave it alone. Before this fix, Ctrl+Space on Clear discarded
the draft text. The hostname, proxy and VPN forms use the same
Space handler. It now checks that the focused button was enabled
and visible in the last frame and clears a held pointer press.

Use Shift+Tab and Space to go back without saving. Reopen with
Enter and check the original value. In the final successful case,
Tab to Apply and use Space. The private command log should contain
20 reads and four requests to set the test name across all cases.

With the integrated SDK, open General → Security. Auto-lock after
inactivity offers Never, 2, 5 and 15 minutes. Settings displays other
saved intervals up to 120 minutes without rounding them. The existing
desktop reader uses the last valid interval and defaults to five minutes.
Use Left or Right to move between available times. Home and End jump
to the first and last available times. The selected time is skipped.
Space or Enter stages a choice. Only Save writes it. Never shows a
warning before confirmation.
Escape, Cancel and Back discard the draft. If another writer changed the
interval, refresh with F5 and choose again. Saving preserves unrelated
edits and the separate lock-on-sleep setting. Change opens the Appearance
gallery with Lock Screen selected. Finish or cancel a staged timeout
before using this shortcut. The standalone build with SDK `ccb9753`
retains the link to full General settings.

Run `python3 tests/check-native-wayland.py BIN_DIR build/idle --security-editor`
with a fresh directory and repeat with `--dark --scale 2`. The test uses a
temporary home. It checks all four presets, a seven-minute custom value,
cancellation, concurrent edits, disabled controls and readback. On x86_64
and emulated AArch64 the 44 German 1× and Turkish 2× frame pairs matched.
The 360×480 Sway reviews also matched across 17 keyboard frames and
eight lock-wallpaper frames. They checked Tab, Space, Enter, refresh
after a conflict, a live language change, Turkish search and a lock-only
wallpaper change. Both C++ readers and the desktop's inactivity check
agreed on 22 files from these runs, including just before and at the
timeout. Check live inactivity, lock, unlock, suspend and resume on an
installed session. No headless test here locks a real session.

On private Sway seats, start with two minutes and a 36 px pointer.
Focus 15 minutes, then use Home, Right, End and Left. Focus should
move to Never, 5, 15 and 5. Press Space and cancel the draft. From
the first pointer preset, use End, Home and Right to reach 64, 28
and 48 px. Keep the slider at 36 throughout. Compare each frame to
the same focus reached by Tab or Shift+Tab. On x86_64 and emulated
ARM64, the English, German and Turkish runs matched at 360×480 and
800×500. Neither the file nor its modification time changed.

Power (`--page=power`) uses the two summary cards from the Qt Settings
Power page. They stack on small screens. A single system battery shows
its level and status. A discharging pack at or below 15% uses the
warning color. Several packs show a count and their individual readings.
The system library supplies capacity, state, watts, energy and cycles
where available. Empty slots are skipped. Batteries identified as
peripherals appear separately and never set the system charge level.

When a pack has no valid energy pair, Settings looks for both
`charge_now` and `charge_full` on that same supply. The detail row
shows the reported charge in mAh, retaining up to three decimal places
from the kernel's microamp-hours. The current charge can be zero. The
reported full capacity must be positive and at least as large as the
current charge. Settings never estimates watt-hours or a percentage from
charge, or substitutes design capacity for the present maximum.

The adapter list reads the Linux power supply class. AC Power is shown
as plugged in only for an online mains input. Recognized USB and wireless
inputs are listed separately. Offline, missing and ambiguous readings
never imply a connection. The Linux review host has no supply data.
The Qt 6.8.2 reference showed AC power there. The native page reports
an unknown source and missing battery information.

While Power is active, Settings samples the supplies in the background
at three-second intervals, using the same cadence as the Qt desktop
service. A change updates both cards, the device rows and the integrated
sidebar icon together. Unchanged readings need no redraw. Paging and
partial scroll positions survive a level change. If a battery or
adapter disappears, the view moves back only as far as needed.
Opening compact navigation or pressing Ctrl+F pauses sampling until
the page is active again.

The integrated Power list uses the sidebar's reading beside a single
system battery. A discharging battery at 15% or below uses the warning
color. Charging at that level uses the normal charging symbol. A
confirmed online AC supply has a plug beside its name. Accessories
and multiple batteries keep their own text without borrowing a system
reading. The symbols have no separate click targets.

The Linux reference used the Qt 6.8.2 Power source row with six
sample supplies in light, dark, compact and dark 2× layouts. Both
targets produced the same four reference images. For the native
client, all ten German 360 px and Turkish 800 px 2× captures matched
across x86_64 and emulated ARM64. Refresh, paging, switching to charge
units and plugging in AC left the rest of each frame unchanged from
the previous client. These checks used temporary power readings.
They do not establish reporting or timing on a laptop.

Use Page Up and Page Down for two readings at a time. F5 or Refresh
discards an older sample and returns to the first pair. The button
stays available during background reads. A manual refresh disables it
until the read finishes and restores focus unless it moved elsewhere.
The broker test checks both cards, refresh, history and direct navigation.
To review fixture captures, set `FINN_TEST_POWER_CAPTURES` to a new
directory and run
`cargo test --locked --manifest-path rust/Cargo.toml -p finn-settings-native --features sdk-preferences power::`.
The test uses temporary supply files. The low, charging, charge-only
and two paging states matched across x86_64 and emulated AArch64 in ten
German 1× and Turkish 2× frames. On Sway with no supplies, twelve German
light and Turkish dark captures also matched, including Refresh focus
after a click, F5 and a change from 360×480 to 800×500. Verify charging,
unplugging, real adapter names, battery swaps and suspend on hardware.

For charge-only supplies, two disposable clients read a temporary tree
on Sway. At 360×480 in German and 800×500 in Turkish, the pack changed
from 675 to 1350 mAh without input. F5 gave the same result. Zero
remained visible and an overfull reading disappeared. Adding valid energy
readings restored Wh. Removing the system pack left the accessory's
charge visible without reporting a system percentage. All 16 frame
pairs matched on x86_64 and emulated ARM64. Compared with the previous
clients, only the relevant rows changed. The tests used simulated values.

For the live test, two disposable builds read a temporary supply tree.
On Sway the previous builds kept showing a low, discharging pack until
F5. The new builds showed charging on page two, moved back after removal
of both batteries and detected the adapter going offline. Each automatic
update matched the subsequent manual refresh on the same page. All 18
German light and Turkish dark frame pairs matched across x86_64 and
emulated ARM64 at 800×500 and 360×480 respectively. In a separate
360×480 run, Refresh kept focus across a change. A file watch saw
reads about three seconds apart and none during 7.4 seconds in compact
navigation. The Wayland traces showed no new buffer attachments during
any unchanged interval.

In a longer run, a watch for completed read-only opens counted 24
samples per client. Twelve level changes produced twelve attachments
alternating between two buffers on each architecture. After the first
change both clients held 17 descriptors. The first implementation
created a thread for every sample. Its RSS settled at 9,180 KiB on
x86_64, while the emulated ARM64 process grew from 38,624 to 39,648 KiB.
In a separate Rust program without Wayland, 200 thread creations raised
the emulated process from 14,256 to 22,336 KiB. Reusing one worker kept
it near 13,704 KiB. Check memory separately on real ARM64.

Power now reuses one worker while sampling. The window requests at
most one reading at a time. Leaving Power or starting a manual read
closes the channel, so late results cannot update a new visit. In the
same 24-sample run the revised client again alternated between two
buffers for 12 changes. RSS held at 9,196 KiB on x86_64 and 38,460 KiB
under ARM64 emulation over the final seven readings. A separate test
advanced the clock for 600 reads of a changing file. Both builds used
one worker throughout and returned to their original thread and
descriptor counts when the test stopped sampling.

### Language & Keyboard

In the integrated client, Tab from the keyboard sample or layout
filter to its Clear button and press Space. Type again without a
click. Only the focused field should clear. In the picker, use Space
on Next and Previous to review the choices. Select a layout and use
Space on Cancel to return without writing. Reopen the picker, make
a selection and try Space on Save. Check the saved preference and
the focus ring back on the row.

With a private home, move to Refresh and change the layout file
outside the app. Space should reread the file and keep focus on
Refresh. Restore the earlier file and press Space again. The
`--language-editor` check verifies both readings and checks the
contents and modification times of the two files. A background
keyboard watcher can also pick up both changes. The test therefore
records a fresh call to the real `locale -a` for each press, so the
watcher alone cannot pass this check. The same test exercises
the Clear, paging, Cancel and Save buttons. The session broker check
uses Space on the full Settings link at 1× and a click at 2×.

At 360 × 480, the older clients left Clear, Next and Cancel
inactive on Space. In the revised clients all 40 pairs
of private x86_64 and emulated ARM64 captures matched, including
the German light view at 1× and the Turkish dark view at 2×.
The compact checks left both files and their timestamps intact.

With the integrated SDK, press Ctrl+F and enter “Preferred language”,
“System language”, “Keyboard layout” or “Variant”. Select the result
to open the corresponding picker with the filter focused and no
selection. If the page is still reading the available choices, wait
for the filter before typing. A new search, navigation away, Escape
or Back cancels the request. An unavailable picker leaves the
overview in place. Search does not choose a language, change the
active keymap or save anything. A page title still opens the overview.

Try “Tastaturlayout” or “Klavye düzeni” in the corresponding
language. Type `de` in the picker, then press Escape. Check that the
keyboard row has focus. With the previous build, all 48 searches
stopped at the overview. On x86_64 and emulated ARM64 the new
results and focus rings matched manual entry at 360×480 and
800×500 in English and German at 1× and Turkish dark at 2×.
The compact frame after resizing retained the last row's focus.

Another 70 captures covered clicking the result, typing in the filter,
interrupting a delayed response and handling unavailable helpers.
The checks used private Wayland seats, a fixed list of available locales
and the host XKB compiler. They also covered the x86_64 review package.
Both preference files stayed unchanged.

Search for “Layout test”, “Test keyboard layout”, “Type to test”
or the hint “Type to test the active keyboard”. The result uses the
hint in the current language. German and Turkish also accept the
matching full Settings labels, such as “Layouttest” and “Düzen testi”.
Wait for the caret before typing. The sample uses the active keyboard,
even when no layout choices are available. Selecting the result again
keeps the text. Leaving the page discards it.

Before the change all four queries left the sample unfocused in
12 combinations of architecture, language and window size. Across
x86_64, emulated ARM64 and the extracted x86_64 package, 54 fresh
searches matched a manual click and 18 repeat searches kept the
sample. These checks used the same sizes and themes as the picker
review. Twelve delayed reads opened the field. Escape, Back and a
new search cancelled another 36 requests. In eight runs with failing
locale and XKB helpers the sample still accepted the same text.
The temporary preferences did not change. A separate language
editor review compared 270 captures, window records and six saved
preference files with the previous x86_64 build.

If the locale helper fails or lists no supported languages, check
the first row at 360×480. The English message about unsupported
languages and both German messages exceeded the space beside the
title. They now wrap above the saved value, which moves down three
logical pixels only when the notice wraps. The unavailable row
still ignores clicks.

At 1× through 3×, font measurements covered seven messages in three
languages at three pane widths and six scales. Separate Wayland
checks covered missing or empty inventories, unavailable XKB tools,
a missing layout, an unlisted layout, no verified variants and a
working configuration. Of 270 captures on x86_64, emulated ARM64
and the extracted x86_64 package, 252 matched the previous frames
exactly. Changes in the other 18 stayed inside the compact language
row. Clicks on disabled rows left the preference files and helper
request counts unchanged.

Escape and Cancel return focus to the row that opened the picker.
Space opens the focused row again. A successful save restores focus
to an available row if focus has not moved. The confirmation uses
the language read back from disk or the translated layout and variant.
It describes a saved preference. The active input source can differ.
Refresh, cancellation, a hidden reply and a failed save give no success
message. If another writer changes the variant, the editor keeps that
value on disk and asks for a refresh.

The reference for the messages was the Linux Qt Settings controller.
The first native draft covered part of the reminder at 360×480.
The corrected card clears the text even when it wraps to two lines.

In a private Weston session, 56 captures matched between packaged
x86_64 and emulated AArch64. The runs covered English at 800×540,
Turkish in dark mode at 360×480 and German at the same size at 2×.
Two early 2× captures still showed an earlier state. The repeat
waited for the picker itself before recording either image.

Run `--language-editor` with the integrated clients and a private
home. The old test compared a highlighted language row with the
original plain row and timed out at both scales. It now uses Space
after cancellation and each successful save, checks both files after
Escape and moves focus away before the original comparison. All 90
window records and the final locale and layout files matched across
targets in the light 1× and dark 2× software compositor checks.
Of the 90 timed screenshot pairs, 88 matched exactly. Only the
temporary language confirmation differed at each scale. The Weston
checks above waited for both the confirmation and its dismissal.
These checks use real locale and XKB tools. They do not verify a
physical keyboard, an installed session or a macOS interface.

The Wayland review now checks the brief confirmation before waiting
for the translated window title. The title can change after the save
message appears. A trace under load showed the green indicator and
message on the overview with the earlier sidebar title still visible.
The check looks for both the indicator and text, then waits for the
message to clear and the German title to settle before keeping each
`-saved` frame. Run `--language-editor` with the German locale and
the French and Turkish keymaps available.

Across light 1× and dark 2× reviews, the check distinguished 38 active
confirmations from 342 other captures. Ten runs on x86_64, emulated
ARM64 and the extracted x86_64 package observed all 50 confirmations
and their dismissal. Each run matched the 45 settled frames, window
records and final preferences at its scale. Only the five confirmation
regions changed against the earlier x86_64 captures. The binaries and
notification timing stayed the same.

In integrated Settings, General shows the saved keyboard layout beside
Language & Keyboard. Click anywhere on the row to open the editor.
General and the idle editor check for a new saved layout or variant
every half second while visible. F5 still reloads the page. Changing
the display language translates the saved names. A missing choice shows
“No preference set”. The summary does not query the seat, compile keymaps
or indicate that the compositor has applied a layout.

At 800×500, Linux Qt 6.8.2 showed “English (US) — Dvorak” for the saved
US layout and “German — No dead keys” for German. The earlier native
row showed only the destination. For Turkish F, Qt displayed “Turkish
(f)”. Native Settings uses the same translated name as its keyboard
editor. The label yields space to the destination and chevron on narrow
windows. The standalone build pinned to SDK `ccb9753` keeps the original row.

Private Sway runs with English, German and Turkish preferences confirmed
that only the caption changed in the 800×500 row. The 360×480 checks
also kept long variants clear of the chevron. All 33 row and editor
captures matched across x86_64 and emulated AArch64. The language
fixture verifies that clicking the caption opens the editor, saving
Turkish F updates General on Back and F5 reads a different saved
layout without rewriting either preference file.

In private Sway sessions, Qt 6.8.2 picked up a change from German
without dead keys to Turkish F while General stayed open. Native
Settings used to keep the old caption until F5. Now only the caption
changes on both x86_64 and emulated AArch64. In Weston a change from
US Dvorak to German without dead keys matched a manual refresh in both
General and the editor. Neither changed the files. A failed read kept
the last good value. Both pages handled removing the layout, an
unknown layout and restoring the original.

The editor keeps the typing sample and reuses the verified choices
when only the variant changes. For a new layout it checks the variants
off the UI thread. It discards the result if the saved pair changed,
the page closed or an edit started. To test this, delay the first
French keymap check and switch to Turkish F before it returns.
Then repeat from US Dvorak and open the variant picker during the
delay. Saving Standard must report a conflict and leave the French
preference intact. After Escape, the editor must agree with F5.
These tests cover saved preferences. Verify the active keymap
separately on an installed desktop.

Use General → Language & Keyboard or `--page=language` with the integrated
SDK preferences. Filter by translated name, English name, code, native
language name or keyboard sample. For example, 日本語 finds Japanese
and QWERTZ finds German and Swiss layouts. Enter in the filter chooses
the first result. Space on a focused row selects it. Confirm with Save.
Changing the page or filter discards the selection and any held click
on the old rows. Changing the display language keeps the query but
requires a new choice if the results changed. Escape cancels and F5
reloads the preferences. The typing sample uses the window's active
keymap. Leaving the page clears it.

Press Down in the filter to enter the visible results. On a row,
Up and Down follow the list across pages. Home and End reach the
first and last matches. In the filter they still move the caret.
Moving focus leaves the saved preferences alone. Successive keys can
move past a page break before the next frame, but a reused row cannot
be selected until its new label has appeared. Scrolling or changing
the filter cancels that pending focus.

Previously, pressing Down five times in Keyboard layout focused
Next. Home and End left it there. In headless Wayland at 800×500
the fifth press now reaches Spanish. The 54 `--language-editor`
views matched on x86_64 and emulated AArch64. Both and the packaged
x86_64 client retained all 45 earlier views at their original theme
and scale. In German at 360×480, holding Down reached Korean and
holding Up returned to US English. All 23 compact captures matched
across the three clients, including selecting a filtered result and
cancelling. The original preferences survived both cancellations.
These checks used private profiles and did not switch a live keymap.

The preferred language row and the window labels now use the same
half-second locale check. A change between English regions updates
the value even when every label stays in English. The editor keeps
the typing sample and installed choices. While a
picker is open or a read or save is pending, it keeps the preference
version it started with. Save still detects an external edit. Cancel
shows the latest observed locale immediately, as does a successful
keyboard save. A successful language save uses the value read back
from its own write. An unreadable file leaves the last good value
visible until the next successful read.

In headless Weston on x86_64 and emulated AArch64, switching from
German to Turkish previously left “Almanca” under “Tercih edilen dil”
until F5. At 800×500 only that value changed in the new capture.
The live and refreshed frames now match, including in dark mode at
360×480 and 2× with the pointer outside the rows. Both runs covered
an unreadable file, recovery, US and UK English, removal of the
override and restoring Turkish. The `--language-editor` review also
checks that the sample survives a regional change and an open
language picker cannot overwrite a later Turkish preference.

Starting a save clears the Save button's focus. Previously a fast
conflict could leave Enter armed to retry the same stale preference
if the client had skipped the busy frame. Replaying the review against
earlier captures caught this in light mode on x86_64 and dark mode on
emulated AArch64. It also caught the previous British English value
on Cancel in a packaged dark-mode run. With the fix, 34 editor frames
per theme and the resulting preference files matched across targets.
The x86_64 bundle produced the same dark-mode results with and without
a 1.2-second delay before the installed locale query during Save.

The grouped rows use the native names and keyboard samples from
`SettingsController`. On compact cards a long pair wraps above and
below the row center so neither label overlaps the code. The saved
choice keeps a text label alongside its dot. With all catalog entries
available, the Rust filter returned the same ordered codes as the Qt
6.8.2 controller for 18 queries, including Cyrillic, Arabic and Hebrew
samples. In headless Sway, 12 searches that previously showed no matches
found results on both x86_64 and emulated AArch64. The host supplied
19 of the 22 UTF-8 locales. Its non-UTF-8 British English and Hindi
locales and missing Saudi Arabic locale stayed out of the picker.
For each of English, German and Turkish, 22 result rows from 17 searches
matched the corresponding unfiltered rows on both architectures. The
comparison used 360×480 windows and a dark appearance for Turkish.
These checks cover the review client and host helpers. They do not
establish font coverage or keyboard behavior on an installed desktop.

To check row identity, hold the second layout (English UK), press Page
Down, then release over Italian. The earlier client selected Italian
and enabled Save. On both architectures the updated client left Save
hidden until a fresh click. Escape preserved both preference files.

The language, layout and variant pickers use the same scroll behavior
as the Sound output list. Touchpad distance moves the rows inside the
card while the filter and actions stay in place. Page Up and Page Down
still move between groups of four. Tab, Shift+Tab and a click on the
visible part of a choice reveal its entire label. A draft remains
available while its row is visible. Scrolling it out of view clears
the draft, including when focus moves to the opposite edge.

In headless Sway the 360×480 review clients moved 24, 48 and 96
logical pixels in response to one, two and four finger-axis frames.
The first four-frame gesture used to lose movement or jump an entire
page if it followed the opening click immediately. With the pane bounds
available from that click, five consecutive fast openings per
architecture matched the 96-pixel layout reference. Tests also covered
filtering while scrolled, restoring the first page, revealing an edge
with Tab in either direction, and leaving without saving.

The language list intersects the installed app's catalog with `locale -a`.
Saving updates the user's LANG and LC_ALL together and keeps unrelated
entries. A new keyboard layout starts with its standard variant. Settings
offers variants compiled for that layout by `xkbcli` and checks the pair
again before saving. It refuses a stale edit if either member changed.
Missing helpers disable the corresponding controls. Language and layout
preferences are per user. The full Settings button remains available.

The desktop trims space, tab, carriage return and newline when it
reads a locale assignment. A nonbreaking space before `LANG` or after
`LC_ALL` belongs to the key. The native reader used to count those
lines as real settings and the writer dropped them. The reader, stale
edit check and writer now use the desktop separators. Saving a language
still replaces actual `LANG` and `LC_ALL` entries together.

In a disposable home, put U+00A0 before `LANG=tr_TR.UTF-8` and write
`LANG=de_DE.UTF-8` on the next line. Both clients should open in German.
Check the visible Settings heading when changing the file while the
window stays open. Qt can keep the initial window title. Five of the
13 personal settings cases disagreed before this change. All 13 now
match the Qt heading language on x86_64, emulated ARM64 and the x86_64
review package. The separate system default check still fails at
startup and after removal of the personal file. With the current path
definitions the preview falls back to the session language.

Run `--language-editor` to check a save with both unusual keys present.
The old binaries failed the file comparison on both targets. The new
ones preserved both keys and `LC_TIME`, rejected a stale edit and
showed all five save confirmations. The 45 corresponding captures
matched pixel for pixel at 1×. The packaged client also passed in dark
mode at 2×. These checks use private Wayland sessions.

**Keyboard brightness** appears next to Refresh when `brightnessctl`
reports a keyboard light. This page uses the same slider and keyboard
controls as Display → Brightness. Choose a named device to adjust it
as the signed-in user. Home turns its lighting off. End selects its
highest setting. A keyboard with only one lit level supports both
positions. The display minimum is unchanged.

The helper reads the `leds` class. Only `kbd_backlight` and literal device
names ending in `:kbd_backlight` qualify. The onboard names used by
the system library come first. The list can include external keyboards.
It omits lock and radio indicators. A change is checked against the
last name, maximum and value and verified by reading the result. F5
refreshes after a conflict, removal or denied request. Hotplug between
the final check and a write can still invalidate a selection.

Run `python3 tests/check-native-wayland.py BIN_DIR build/keys --keyboard-brightness`
with a new output directory and repeat at `--scale 2 --dark`. The private
helper checks three keyboards, unrelated indicators, zero and one-step
levels, stale data, removal, refusal, unconfirmed writes and the return
to Language & Keyboard. Repeat `--brightness-fixture` for the separate
display class. In a live session these controls can change real lights.

The compact Sway checks used x86_64 and emulated AArch64 builds of
`brightnessctl` 0.5.1 reading a temporary device tree. Twenty German
and Turkish frames matched, including the 0% and 100% positions.
Five drag frames matched using the headless virtual pointer. A cursor
warp alone did not deliver the drag. Escape left the external keyboard
at 10%. A second drag wrote the previewed 80% once. The display and
lock indicators kept their original levels. A separate unit test
checks that a slow lighting query leaves the layout picker usable.

With the German UTF-8 locale, French layout and Turkish F XKB variant available, run
`python3 tests/check-native-wayland.py rust/target/release build/language --language-editor`.
The temporary home isolates edits. The check covers typing, switching to
German using “Deutsch”, finding French by its German label, cancelling,
saving French via “AZERTY”, finding Turkish by its English label,
conflict, refresh and readback of both files. The helpers
ran on the x86_64 host for both the native and emulated ARM64 clients.
Readback matched on both. In a separate headless Sway check the two
clients produced identical 360×480 dark captures of the overview,
layout list, filtered selection, saved layout, variants and saved Turkish F.
Ten more compact captures matched for German and Turkish, including a
session-only German startup, a translated search, a locale change while
a selection was pending and both versions of Mouse & Touchpad.
Verify live keymap changes, translated desktop content, keyboard lighting
and physical input on an installed desktop.

### Settings translation

The SDK recognizes the optional `kSystemLocalePath` in the shared
path header. The order is a personal `LANG`, the system file, then the
session. An explicit `LANG=C` wins. A missing, unreadable or nonregular
system file supplies no language. Only the personal entries take part in
the stale edit check and a save. A system default never becomes a saved
personal preference.

The current headers in FinnOS and the pinned standalone SDK lack this
declaration. The normal x86_64 and emulated ARM64 builds and extracted
x86_64 package still missed four of eight system locale cases. To exercise
the reader, separate test builds supplied a sample declaration in
memory pointing at a private file for each architecture. The shared
header stayed unchanged. Both test clients matched the original Qt
heading language through startup, a personal override, a system change
under that override, its removal, a quoted language, an invalid line
before a valid one, session fallback and restoration. All 15 cases
with the unusual separators and personal file removal also matched.
An earlier emulator path redirection supported reads but failed metadata
checks. The successful runs used ordinary files and kept those checks.
Repeat on the regular packages when the shared header provides the path.

English, German and Turkish cover the window title,
sidebar, destination titles, search, General, Security, About, Language & Keyboard,
Mouse & Touchpad, Display, Sound, Network, Wi-Fi, Bluetooth, Users, Power,
Compatibility, FinnIntelligence links, Appearance, schedules and the
wallpaper chooser. Other languages fall
back to English. Changing the user locale while Settings is open refreshes
labels and the window title. The app ID, current page, history, input
and focus stay in place when their targets still exist. Localized names and
selected control labels are searchable alongside English aliases. Turkish
search accepts dotted and dotless I. The device lists distinguish message
keys from names and numeric readings when collecting the data. Only
the labels and displayed values follow the locale. Battery decimals,
display percentages and pointer speeds can use local conventions without
changing saved numbers, raw device levels, command arguments or route keys.
Time entry keeps its 24-hour format. The wallpaper chooser localizes
the built-in default label, preserving names derived from user files.
Known save conflicts include translated retry instructions. Other
failures translate the Settings action and preserve OS or service detail.
The independent build pinned to the earlier SDK uses the process language
at startup. Snapshot mode stays in English.

Search also accepts common keyboard spellings of translated labels.
For example, “uber” and “ueber” find **Über** in German. In Turkish,
“guc” finds **Güç** and “ag” now puts **Ağ** before the English
match in Language & Keyboard. “cikis sesi duzeyi” can find the volume
control under Sound. The keyboard and locale pickers use the same
matching rules for labels and hints. Searching for “francais” and
choosing **Français** still selects `fr_FR.UTF-8`.

The client recognizes the combining marks used on Latin letters in
these labels. It tries additional spellings only for ASCII queries with
at least two characters after normalization. A search for “u” still
leaves out “ü”. The search preserves explicit accents and marks in
other scripts, the typed text, clipboard contents and stored codes.

Run `python3 rust/native-settings/translations.py --check` to compare the
exported table with FinnUI's German and Turkish catalogs. Regenerate it
without `--check`. The script keeps native-only copy separate. The
native catalog includes both translations of the About page's Copy
details button and the Privacy search term. Regenerating used to drop
“Datenschutz” and “Gizlilik” from the search results. Verify with
`python3 tests/check-native-wayland.py BIN OUT --translation-fixture` in
both themes. It replaces the private locale file during a search, then
checks the same window and page through German, Turkish and fallback.
It searches for “output volume”, switches to German with the English
query still focused, then searches for “ausgangs”. Both German results
must show the same translated Sound page and output volume caption.
The check waits for the end of each query so an earlier frame cannot
pass just because it has a clear button and a matching badge.
With an incomplete time focused, it checks the German and Turkish
validation messages, unchanged digits, completion of the same field
and cancellation without a settings write.
It also supplies a private `ip` fixture with five interfaces. The last
one is named `Display`. The test checks that its name stays intact as
the state and address message change. It allows the initial reading
and scheduled samples during translation, then one extra read for F5.
The final Turkish keyboard searches for “gorunum” and “ag” must
reopen Appearance and Network with the same detail panes as before.
Returning to Network triggers a fresh reading. Changing language
and scrolling do not initiate a query.

To check an exported Settings tree, run
`python3 rust/native-settings/translations.py --catalog-dir /path/to/FinnOS/src/ui/i18n --check`
from the export. Use the matching FinnOS checkout. The export ships
the generated Rust table and builds without the shared JSON files.
Omit `--check` to regenerate from the same directory. The checker
leaves a missing or stale table untouched.

In Turkish, the Network Details fallback row now shows **Donanım**
when a device reading is unavailable. Applying a proxy change shows
**Uygulanıyor…**. For these two keys only, the generator supplies a
Turkish label when the shared entry still repeats the English source.
A translated FinnUI entry takes precedence. A connection named
`Hardware` keeps its original name.

For a visual check, use an isolated profile and make the device
helper return no hardware data. Page to the last row of Network
Details. Next, pause the private proxy helper during Apply and
inspect the status before allowing it to finish. On Sway, only the
two labels changed at 1× light and 2× dark. The English and German
controls matched their earlier frames. All 32 captures per build
matched across x86_64, emulated AArch64 and the extracted x86_64
package. The tests saved and cleared only temporary preferences.

In a separate virtual seat test, 19 alternate spellings originally
failed to show the same first result as their ten exact labels on
both targets. After the change the first results matched for all
19, with identical captures across CPUs for all 29 queries. Reading
the selection from another client reproduced each query byte for
byte. The test home retained its original preferences.

For a picker check, use an isolated English profile. Search for
“Francais”, “Espanol”, “portugues (brasil)” and “turkce” in turn.
Copy the whole query to another client, then press Enter to choose
the first result. Check that the locale file is unchanged. Press
Enter again to save. The four saved locales matched the original
accented searches on both targets and in the x86_64 bundle. Only
the query itself differed in 16 captures per build. The tests
waited for focus and the Save button to appear before capturing.

All 50 captures in the expanded translation check matched between
x86_64 and emulated AArch64 at 1× light and 2× dark. The initial frame
must settle before comparing a 2× run. An earlier check could capture
the interim scaled buffer. Separate compact Sway checks changed language during
schedule and wallpaper edits and on the unavailable assistant page.
The saved time, wallpaper and unrelated entries matched across CPUs.
Eight compact captures matched exactly. In each of the other three,
only three pixels in the WebP previews differed by one blue level.
The editor fixtures wait for a steady frame, confirm the dim switch
before capturing its new state and check the error color when verifying
a save conflict. With a simulated five-panel inventory, all 34 brightness
captures matched in German at 1× light and Turkish at 2× dark. All 40
radio captures and eight compact Sway display captures also matched.
The 28 backlight calls, 78 radio calls and 16 launch arguments matched
the earlier English fixtures. The scale editor produced 33 matching
preference files across the three languages, including the stale edit
retry. The fixture compares the label and changed percentage separately
so that shorter translations cannot mask a completed refresh. To repeat the
device checks, set `LANG=de_DE.UTF-8` or `LANG=tr_TR.UTF-8` for the
individual review commands. Unknown service responses and system errors
can still appear in the original language.
Check the installed session's system locale defaults and localized output
on actual hardware. Review the new wording with native speakers and finish
the individual panes, errors and number formatting before cutover.

### Compatibility

The private broker review waits for a stationary Compatibility window
before retaining each page. Row text is visible during the opening
transition. General and its Back reference wait for hover motion
to finish. The empty search and retry checks allow the complete query
to appear. Compare like-for-like states across architectures. The About
page reports live CPU, storage and memory data that can differ by host.

When full Wi-Fi settings are unavailable, move the pointer away from
the button and wait for the error to settle. On Display, wait for both
actions before clicking Refresh. Check that the controls return and
the focused button changes before saving the next frame. A fixed delay
had captured the loading message on emulated ARM64 and a transient
hover on x86_64. Both reruns matched in 36 of the 37 route images.
Only the live About readings differed.

General → Compatibility (`--page=compat`) uses the integrated SDK's
read-only `COMPAT.STATUS` request. The installed session reports the
Windows engine, runner and prefix separately. It also reports Flatpak,
Android setup, AppImage FUSE support and Xwayland readiness. The page
discards paths and free-form diagnostics. A failed or unsupported request
leaves those flags unknown.

“On PATH” means an executable was found in an absolute search directory.
Settings uses that check for the Darwin and OpenHarmony tools and as a
fallback with the Rust broker. The page never runs a candidate. Page Down
shows additional entries and F5 repeats the checks. Use full Settings
for the installed runtime details.

Status badges use the same sizes and colors as the Network adapters.
Only a positive session reading uses the success color. For Windows,
the engine, runner and initialized prefix must all be present. An
executable found on the search path alone stays neutral. High contrast
uses the outlined style for every state and keeps the status text.
At 360 logical pixels, the German Windows row can put the runner and
prefix on a separate line so that the last result stays readable.

The Linux review compared the existing Qt 6.8.2 Assistant and
Compatibility pages with integrated Rust Settings on x86_64 and
emulated ARM64. The Qt references were English offscreen renders.
The native review used a private Wayland display at 1× and 2×,
including compact and wide layouts, German, Turkish and English.
All 12 page captures matched between architectures. Against the prior
Rust build, only the three Assistant labels and four visible runtime
rows changed. Another 24 images per architecture covered complete,
partial and unsupported runtime replies, paging, refresh and high
contrast. The replies came from a test socket. No runtime, model or
account was opened. macOS and installed hardware were unavailable.

The original FinnBadge green measured 4.32 to 1 against the light
Flatpak badge, below 4.5 to 1 for small text. Integrated Settings
now mixes 3% of the SDK window ink into the light success text.
This keeps the original translucent fill, shape and spacing. The
shared palette and Qt controls are unchanged. Test
`success_badge_text_contrasts_with_the_composited_card` with
`sdk-preferences` to check the paint over the card at 2×.

On x86_64 and emulated ARM64 the new light pair measured 4.55 to 1.
Dark stayed at 5.25 to 1. In high contrast the measured light and
dark samples were 12.30 and 16.44 to 1 respectively. These are ratios
for solid text and background pixels in the headless render.
Of 36 Compatibility images on each target, 24 matched the previous
build exactly. Changes in the other 12 were confined to the letters
of 21 positive badges. The two targets matched each other throughout.
The adapter check compared 38 frames per run. Only the connected
label changed in light mode. All 38 dark images and the 105 simulated
service calls per run matched the previous build.

The broker review includes a private reply fixture, a refresh with an
unsupported command and an executable that must stay unopened. A separate
check built the installed C++ reply function on each target and replayed
its output to the matching client on a private socket. This covers the
wire format. Real runtime setup and application launches still need an
installed system.

### Users

General → Users (`--page=users`) lists local and managed accounts. The
list uses the system account parser, applies stricter host UID limits and
omits service accounts and the unused bootstrap account. It marks a
unique match for the effective UID and derives other users' initials
from their displayed names.
“Admin group” means primary or supplementary group membership only.
The review client never reads password state or other users' home
directories. Account changes and effective permissions stay in full Settings.

The integrated Users page groups the other accounts and reports their
total independently of the current filter. With more than five visible
accounts including the signed-in user, **Filter accounts** searches the
display name and login. It trims the query and ignores case. Labels such
as Local and Primary do not participate. Editing the filter returns to
page one and preserves the signed-in card. Clear or press Escape in the
field to reset it. Page Up and Page Down navigate the results. F5 applies
the query to the new list. If the field disappears the query clears too.
The pinned SDK retains the original paged list.

With a query in **Filter accounts**, Tab to Clear and press Space.
The full list returns and typing resumes in the empty filter. Try
Ctrl+Space and Shift+Space first. Both must leave the draft intact.
On a focused result, Space opens that account. Wait until Close is
visible before pressing Space again to return to the same row.

On the avatar palette, Home and End move the preview to the first
and last colors. Shift+Home leaves focus in place. Ctrl+Space and
Shift+Space must leave both the preview and the saved color alone.
Use the avatar fixture to exercise saves in a private home.

In sidebar search, choose “Filter accounts”, “Konten filtern” or
“Hesapları filtrele”. Once the list loads, typing continues in the
account filter. Selecting the result again keeps the current query.
Escape during loading or moving focus elsewhere cancels the request.
A short or unavailable list has no filter to focus. Searching for
“Accounts” still opens the overview.

In private Sway sessions the earlier result left the filter unfocused.
With a synthetic directory, direct entry, typing and Escape matched
manual entry in 12 combinations of language, width and architecture.
Five accounts kept the field hidden. Six exposed it and typing
`木` narrowed the list to a single match. With eight, reopening the
result retained `river`. The checks used English and German at 1×
and Turkish dark at 2× on x86_64 and emulated ARM64.

In the integrated client, scroll over the other accounts to move the
rows by the touchpad distance. The filter stays in place, along with
the signed-in card when present. Page Down can still free that space
for a full page of results. Page Up restores it on the first page.
Tab reveals a clipped row before activation. A press held over a page
change cannot select a different account. Refresh and filter changes
discard partial movement and row targets from the previous view.

When the other accounts need more than one page, drag the scrollbar
beside their names. The handle tracks only the rows that can move.
With a signed-in account and seven others, try these checks on a
disposable test system.

1. Drag to the bottom. The last two accounts should appear together.
   Open the last one, then press Escape. Focus should return to the
   same account and the list should stay at the bottom.
2. Return to the top and press Page Down twice. The signed-in card
   gives way to a taller list. Drag up a little and back down to
   return to the same short page. Drag all the way up to restore the
   signed-in card. Moving the pointer again before release should
   leave the first two names in place.
3. Focus the filter and start moving the handle. Type a unique login.
   The scrollbar should disappear. Release and check that the matching
   account stays visible. Clearing the filter restores the first page.

The render tests use synthetic account records at 1×, 1.25× and 2×.
These checks cover browsing. Creating and changing accounts still
requires full Settings.

Press Down in **Filter accounts** to focus the first visible match.
With no matches, focus stays in the field. In the list, Up and Down
move between accounts across page breaks. Home and End go to the first
and last matching accounts. These keys still move the caret in the
field. The signed-in card stays out of the result order. Fast repeats
can request another page, but a row only opens after it is drawn.

In a private Sway test, the third Down used to land on Next with eight
synthetic users including the signed-in account. It now reaches the
third other account. In English, German and Turkish at 360×480 and
800×500, the keyboard opened the same details as a pointer click in
the previous build. The comparisons covered filtered and unfiltered
results. All 186 pairs of captures matched between x86_64 and
emulated ARM64. The tests used the private reader described below.

Select another account with a click, Enter or Space to see its username,
numeric user ID and account type. The chevron and close icon come from
the existing FinnOS artwork. The compact detail replaces the list in
the same space. Press Escape or click the close icon to restore the
filter, page and row focus. Page keys have no effect inside the detail.
F5 dismisses the selection and refreshes the snapshot. A row cannot
open again until the new list is drawn. These details use the same
public data as the list. Use **Open full user settings** to manage accounts.

For the reference, Qt 6.8.2 loaded the existing AccountsPage on Linux
with a synthetic controller. Both x86_64 and emulated ARM64 returned the
expected names for accented text, a login, a shared surname, a Japanese
character and a missing name. The same eight sample identities went
through the Rust account parser in separate test builds, substituting
only the data reader. On private Sway seats the visible result rows
matched the corresponding unfiltered rows after typing, pasting and
paging. Refresh exercised lists of one, five, six and eight accounts.
All 35 English, German and Turkish captures matched between targets,
including the localized edit menu and the single-account empty state.
The release builds also passed the broker and avatar checks below.

For the detail view, 63 more frame pairs matched across the two targets
in English, German and Turkish. The private test seats opened rows by
pointer and keyboard, resized the window with a selection, and reloaded
after the selected synthetic entry disappeared. Aligned captures showed
the same username and user ID at 360×480 and 800×500. The English filter
and clipboard regression added 15 matching pairs. No real account list
was captured. Check the installed session and its account policy separately.

In a separate Sway comparison with the same synthetic reader, one
24-pixel gesture left the previous list unchanged. With continuous
scrolling, the aligned row interiors moved exactly 24 pixels at
360×480 and 800×500. Four gestures moved the compact list 96 pixels.
The header stayed fixed. Both targets opened the same account from
a partly visible row and from a filtered result. Escape restored the
whole row and Space reopened it. Reverse movement, the end stop,
refresh and a press held across Page Down also matched. The compact
and wide page captures at rest matched the previous implementation.
The release broker and avatar checks passed on both targets. Of 36
compared files, 34 matched. About showed different processor names
and the Display refresh button had different hover shading.

The account filter uses FinnSearchField's compact size, input surface
and tinted icons. Comparing aligned interiors of the unfocused light
fields to Qt at 1×, at 360 and 550 logical pixels of content width, the
mean absolute difference per RGB channel fell from 17–26 to 5–9 levels.
The sampled input background matched on both targets. These comparisons
cover the field only. The native page uses initials for the other users
and retains explicit paging and the handoff to full Settings.

With the integrated SDK the signed-in account shows **Avatar color**.
Click a swatch to save immediately. Left, Right, Home and End preview
the name without saving. Space or Enter applies the focused choice.
The outer focus ring and the saved selection are separate. An ambiguous
or missing account has no palette. The pinned SDK keeps the initials.
Settings only updates `avatar_color` in the user's settings file. The
card and Users sidebar badge share the SDK's profile artwork and follow
live changes. Unknown IDs fall back to blue.

Run `python3 rust/native/avatar_presets.py --check` to compare the
exportable palette with `FinnThemeManager::avatarPresets`. The visual
reference was the existing Qt Users page with Indigo selected, rendered
offscreen on Linux at 800×500 on x86_64 and emulated ARM64.
On both targets the light 40×40 Indigo portrait under headless Sway
differed from that reference by less than two intensity levels on
average per RGB channel. The center pixels of the eight 18-pixel
swatches differed by at most three levels per channel. This comparison
covers those regions only.
Use a visible unprivileged login and run
`python3 tests/check-native-wayland.py BIN_DIR build/avatars --avatar-fixture .`.
Repeat with a fresh directory and `--dark --scale 2`. This test uses a
temporary home, samples the avatar and swatches in memory and stores
only color samples. It also checks keyboard focus, external changes,
private file mode and a refused save through a symbolic link.

F5 rereads the list. The broker check verifies Refresh and the full
Settings handoff without keeping screenshots of the account list.
Synthetic account data was used to inspect compact, desktop and fractional
renders. Installed multi-user and directory service behavior needs testing.

### Mouse & Touchpad

With the integrated SDK preferences enabled, open General → Mouse & Touchpad
or use `--page=mouse`. The four speed controls use the installed 25–300%
range with 100% in the middle. Drag to preview and release to save.
Escape cancels the drag. Use Left and Right for five percentage points,
Home and End for the limits, and Space on either switch. F5 reloads.
Settings displays the saved preferences independently of device presence.
Longer translated speed labels wrap inside the row so the slider retains
its position and usable range in compact windows.

The SDK keeps the system file's values on the first user edit, since the
installed reader subsequently uses the whole user file. A save checks
the edited field against the latest data under a directory lock, retains
unrelated lines, replaces the user file and reads the result back. A
conflict disables editing until a refresh. Clients check for completed
work at frame intervals only while a request is pending.

Mouse & Touchpad checks the saved values every half second while the
page is visible. It keeps the last good values if the file becomes
unreadable. The controls use an external change on the next idle frame.
While a slider or switch is held, the value at press time remains the
reference for that edit. Cancellation shows the latest values. Saving
uses the SDK readback and discards any observation from before the save.
A conflict or failed manual reload still requires Refresh or F5.

In the integrated client, use Tab and Space to open Pointer size,
reload either page or open full pointer settings. Space on Done
returns to the mouse controls even if a read is still pending.
When you activate Refresh, the button keeps focus through a failed
read and the next retry. Moving to Search while the read finishes
keeps the focus in Search.

Check the switches and the two-finger speed in a disposable profile.
Shift+Space used to toggle each switch and Shift+Right changed the
speed from 100% to 105%. Both modified keys should now leave the
file untouched. Plain Space still toggles once. Right followed by
Left should show 105% and then 100%.

The session broker check temporarily replaces its private settings
file with a directory. The automatic check keeps the last values.
Space on Refresh should show the read error. Restore the file and
press Space again without tabbing. The same values should return,
with the original file contents and modification time.

Tap to click and Natural scrolling include the descriptions from
the FinnOS Settings rows. Both rows use the same type sizes. On
narrow cards the descriptions can wrap onto a second line inside
the existing switch targets. German and Turkish use the shared
translations. Pointer save conflicts and validation errors use
the native catalog and can also wrap. Refresh leaves the other
preferences intact.

At 800×584, the Linux Qt 6.8.2 and native pages showed both
descriptions in English, German and Turkish. The native client also
showed them at 360×480. All six native window pairs matched between
x86_64 and emulated AArch64. Only the text regions changed from
the earlier native captures. A touch on the German Tap to click
description and a click on the Natural scrolling description each
changed only that switch. Both values survived a reload. The 2×
dark review also covered German and Turkish save conflicts.

In a private Sway session the existing Linux Qt 6.8.2 app followed all
six changed values without reloading. On emulated AArch64 the first
capture was early. The next three showed the same controls as x86_64.
The old native page kept all six original values until F5. Under
Weston, the new live and reloaded controls matched on both targets.
Touch tests covered a held slider, a held Tap to click switch, a
cancelled Natural scrolling press, an unrelated edit during a save,
a change followed by its reversal and recovery from an unreadable file.

The broker test uses a disposable home to check all six fields, an
external change to all of them, a subsequent single-field save and
the link to full Settings. The optional Settings stage in
`check-native-calculator.sh` uses Sway's virtual pointer to test a
conflicting edit during an actual drag. It keeps the button down
until a language change reaches the window title and the held
percentage. On emulated AArch64 the title had already switched to
Turkish while the value still used German spacing. Release must show
the conflict and F5 must read 65%. The external restoration to 100%
must appear without another F5. The same run verifies no write during
a drag or after Escape, then a clamped save on release.
Under CPU emulation, waiting 1.5 seconds after search once captured a
blank percentage before the page arrived. The check now waits for the
enabled track, centered thumb and value in a single frame, with the
pointer off the thumb. Both drags must fill the track and show the same
changed value. Escape must restore the exact original percentage.
Both checks passed on x86_64 and on AArch64 under QEMU user mode with
host Sway. Verify speed, scrolling direction and tapping on actual
devices with the installed compositor.

### Pointer size

In an integrated build, choose Mouse & Touchpad → Pointer size or
search for *Pointer size*, *Zeigergröße* or *İmleç boyutu*. The
slider and preview use logical pixels. The range is 16–96 and the
default is 28. The preview uses the FinnOS default pointer when that
asset is available. It cannot show an app's custom cursor or confirm
the shape on a hardware plane.

Drag for a preview. Release to save or press Escape during the drag
to cancel. Use Left and Right for one pixel and Home and End for the
limits. Tab to the presets and use Left or Right to move between
available choices. Home and End jump to the first and last enabled
presets. Space or Enter selects one and returns focus to the slider.
Done and Back return to the mouse controls. F5 reloads
after a conflict. The SDK checks only the size for this edit and
retains concurrent changes to other fields.

The desktop reads the last valid `cursor_size` integer. It multiplies
by the clamped desktop scale and rounds once. For example, 34 at
125% gives 43. A trailing non-breaking space makes the integer
invalid. A non-breaking space in a key remains part of its name.
The writer preserves an unrelated key even if it looks similar.

The Linux reference linked a private observer against the Qt 6.8.2
compositor and read its `cursorSize` property. On x86_64 and under
AArch64 user-mode emulation, 30 cases per target covered valid and
invalid integers, duplicate keys, whitespace and scaling. The native
editor initially showed 46 instead of 34 for a file containing two
lookalike entries. With a valid 34 and the same malformed entries
present, it now shows 34 and the compositor reads 43 at 125%. After
one Right press the preference reads 35, the compositor reads 44 and
the unrelated key survives the edit.

In the private Sway test, an external change from 96 to 56 during
a drag survived release. After F5, Left saved 55. An unrelated speed
edit during a second drag survived the size change. Keep a separate
installed check for device scale, pointer shape and mixed outputs.
The headless runs used virtual input and a private settings file.

The paired x86_64 and emulated ARM64 runs matched 116 native
captures per target. These covered English and German at 1× and
Turkish in dark mode at 2×. Seven initial Turkish drag and navigation
captures on ARM64 were early under load. A repeat waited for each
reviewed x86_64 state, including the preview before release and the
conflict before F5. All 25 frames of that sequence matched. At
360×480 and 800×500, changes on the parent page stayed within the
new button's area. These comparisons use headless Linux outputs.

The session broker test opens this editor at 34. It reads back the
whole preference list, checks the rendered thumb at both limits and
on adjacent one-pixel steps, then exercises a preset by pointer and
another by keyboard. The standalone Settings export against the
older SDK retains the existing handoff.

### Sound

Open Sound with the integrated SDK. The top card shows the saved alert,
volume and three switches under “System sounds unavailable”.
The values come from the same settings file and defaults as the Qt
controller. Change the file in a disposable profile and press F5 to read
it again. The native client never plays an alert or writes these values.
Unknown alert names show as unavailable. A failed read or an older
standalone SDK keeps the unavailable labels.

Compare with the 1280 × 832 Sound frame. Preserve the 800 × 500 window,
250 px sidebar, five 32 px rows, 150 × 18 volume bar and 30 × 18 switches.
The bar can shrink beside long translations. The actual settings determine
the fill and switch positions. The unavailable notice and disabled colors
are deliberate. When there is room next to a known alert, the integrated
client displays the same selector and play symbols as the original
disabled row. Neither symbol receives focus or responds to a click.
The row keeps the space for text when the artwork is unavailable.
Live output controls and the full Settings link remain below the card.

In the English 1× Sound frame, compare the Default label and the
two symbols with the original 1280 × 832 reference. In the reference,
the label ends at x=966. The selector occupies x=976–983 and the
play symbol x=1007–1016. Both span y=240–251. The earlier build put
the label 51 px farther right and omitted both symbols. Compare the
positions separately from ink intensity since the status is disabled.
Use `--sound-fixture` to check that clicks on the symbols leave the
settings file and live output unchanged.

The integrated alert bar uses the SDK’s 18 × 18 slider icons, each
10 logical pixels from the track. The quiet speaker has no waves.
The loud one has three. Apply the caption opacity once so the symbols
remain opaque in high contrast. Live output still uses the shell’s
volume symbols. A build without the slider artwork can use the shell
symbols for the alert bar too.

At 1× in English light mode, compare the two 18 × 18 regions starting
at (815, 269) and (1003, 269) with the Sound frame. The sum of absolute
RGB differences fell from 16,488 to 240 on the left and from 11,871 to
2,043 on the right. Eight and 58 pixels respectively still differed.
These figures cover only the symbols. The stored volume sets the fill.

On headless Wayland, 18 pairs of Settings windows matched across
x86_64 and emulated AArch64 outside the live About readings. The
comparisons covered English at 1×, high contrast and dark Turkish at
2×. Changes from the previous rendering stayed inside the two symbol
boxes. A separate reduced SDK fixture matched the previous shell
symbols at 1×, 1.25×, 1.5× and 2× in light and dark modes.
Recheck audio and blur on an installed system.

In a disposable Sway session the three switches matched the frame at
x 991 and y 301, 333 and 365. Six 800 × 500 Sound window captures
matched across x86_64 and emulated AArch64. These covered the default
state, clicks on the disabled rows, a saved 25% level with Glass selected,
a value over 100%, a zero level and an unreadable profile. German
high-contrast 1× and Turkish dark 2× runs also matched at widths of
320, 360, 620 and 800. The Qt reference showed the same alert, level
and first two switch states in the visible area. The Qt comparison
did not cover the last switch.

Run `tests/check-native-wayland.py` with `--sound-fixture` in an
isolated session to test the disabled rows, F5 reload and live output
controls with a simulated audio service.

Use Tab to reach Mute. Press Space twice, waiting for the reported
state after each press. The first press should mute the selected
output and the second should unmute it. The minus and plus buttons
also accept Space. A button keeps focus after the reply if it is still
enabled on the same output and you have not moved focus elsewhere.
At 100%, reverse Tab from Mute skips plus. At 0%, minus is unavailable.
If a different speaker reuses the same ID, check that a second Space
does not send the previous speaker's command to the new one.

In the integrated client, Shift+Right on a 65% slider should leave
the level at 65%. Right alone should show 70% and Left should restore
65%. Shift+Space should leave Change closed. Space opens the picker.
Space on Refresh reloads the saved sound preferences and keeps the
button focused for another read. The sound fixture alternates between
two profiles and checks that neither reload writes to the file.
The session broker test uses Space on Open full sound settings at 1×
and a click at 2×.

In the integrated build, searching for Output device opens the picker
when there is another output. Output volume focuses the enabled slider
without moving it. Both wait for the output inventory and level, never
for a pending change. Escape or focusing Search cancels a pending jump.
Leaving the picker with Escape or Back to Sound returns focus to Change
when it is available.

On x86_64 and emulated ARM64 under headless Wayland, 28 direct searches
matched manual entry at 800×500 and 360×480. The runs included English,
German, Turkish and the x86_64 review package. Another 91 frames covered
delayed reads, pointer entry and cancellation. The fixture saw only
inventory and level reads during navigation. Ten before and after runs
of `--sound-fixture` matched across 300 images and window records,
including muted outputs, write errors, unplug and device ID reuse.
These checks use a private audio fixture. Physical routing, playback
and an installed session still need verification.

The integrated Mute button shows the speaker for the last confirmed
output. At zero gain it still offers Mute. Only an explicit mute shows
the warning color and offers Unmute. The caption stays centered alone
when space or artwork is missing. During a read or output change the
disabled control has no target. The existing step buttons and keyboard
order are unchanged.

The Qt 6.8.2 reference used the output row with six sample readings.
On x86_64 and emulated ARM64 its four layouts differed only by one
channel level on the disabled glyph. The 15 native control images at
1×, 1.25× and 2× matched across targets. Set
`FINN_TEST_VOLUME_CAPTURES` to an empty directory and run the
`speaker_keeps_one_mute_target_and_the_localized_caption` test with
`sdk-preferences` enabled to collect them.

The private Wayland fixture selects Mute beside the caption. It checks
the text separately so a gain change cannot pass as a mute change.
Replaying the 212 older output frames still rejected only the stale
95% reading. The standalone client against the earlier SDK passed
the German dark check with the original text control.

The English 1× and Turkish dark 2× reviews each matched on 30 frames
and 14 audio actions across x86_64 and emulated ARM64. Passive reads
varied. On x86_64, the previous English, Turkish and German runs
differed only within the Mute button. The release package matched
the 68 English Sound and adapter frames. These checks exercised
private devices and did not test playback.

- [x] Query the default output with wpctl, expose mute and 5% volume steps, cap increases at 100%, and read back the actual level. An unavailable output retains Refresh but exposes no mutating targets. The five interface sound rows in frame 71:54 remain disabled until a player and sound set ship.
- [x] When WirePlumber reports other audio sinks, Change opens the output
  picker. The current output cannot be selected again. Page Up, Page Down,
  Escape and F5 are available. The client rechecks the name, numeric ID
  and default flag before acting on a listed output, then reads back the
  default and its volume. An unrecognized status format leaves only
  the previous default-volume path. No source, video or placeholder
  output is offered in the picker.
- [x] The output picker groups up to four rows in one card. Its 44-pixel
  rows, device names, status dots and Active label follow the existing
  Sound page. The integrated client scrolls the list by touchpad distance.
  Tab and Shift+Tab reveal a partly visible choice. A change of page,
  scroll position or device snapshot invalidates the previous row targets.
  Enter or Space selects the focused device. The active device and busy
  lists have no selectable rows.

  On Linux, Qt 6.8.2 rendered the SettingsApp output delegate in
  SettingsSection with four sample devices. In private Sway comparisons
  with the pointer clear, the mean absolute difference per RGB channel
  against that card at 1× fell from 9.92 to 1.33 at 336×176 and from
  6.78 to 0.92 at 526×176. Both x86_64 and emulated ARM64 gave those
  results. The native accent comes from the SDK and can differ from Qt.
  These measurements exclude the surrounding page.

  With nine simulated outputs, aligned row interiors moved by 24 and
  96 pixels with at most one level of channel rounding. A press held
  across Page Down or a device replacement and refresh made no request
  to change the default. The only two switches in the pointer test were
  to the fifth and ninth devices. The Wayland audio fixture checks the
  names on both rows and the position of the Active label before acting.
  On a Turkish dark seat, Shift+Tab revealed the fifth device in full.
  Initially only Enter selected it. After adding Space, both keys
  produced identical frames and commands on both targets, including
  after the list shrank to one device.

  The first touchpad movement can arrive before the output list or
  keyboard picker has drawn its first frame. Both now use the parent
  pane's bounds for that gesture. Only drawn rows accept clicks.
  With the simulated outputs in Sway, six of ten rapid openings
  diverged from a 96-pixel reference before this change. All five
  reruns on x86_64 and five on emulated AArch64 matched it. The helper
  recorded only the initial status and volume queries.

  A standalone test captured 100% just after the simulated volume
  dropped to 95%. Mute hides the slider gain, and the standalone build
  only has buttons. The fixture now checks both step buttons against
  Refresh and compares the mute caption with the original localized
  label. A replay of 212 output frames rejected just the stale frame.
  The new standalone capture matched the 95% reference. All 198 fresh
  output frames passed the same check across both integrated targets,
  the x86_64 standalone tests and the extracted x86_64 package.
- [x] On a device reporting the exact J713 compatible string, Sound and
  the output picker show the installed Settings warning when the speaker
  supervisor cannot be verified. Settings reads the system service's
  ActiveState on entry, on refresh and about every ten seconds while the
  page is visible. A missing helper, denial, timeout or any state except
  active leaves the warning visible. The check requests neither service
  activation nor authentication. Audio controls keep their positions.
  The supervisor owns protection. Settings does not test playback,
  install a profile or decide which sinks are safe.

  Run the Sound tests with a fresh capture directory to inspect a simulated
  unverified supervisor alongside the picker and a volume conflict.
  Set `FINN_TEST_SPEAKER_CAPTURES` and run
  `cargo test --locked --manifest-path rust/Cargo.toml -p finn-settings-native --features sdk-preferences sound::`.
  An active service alone cannot establish that playback is safe.
  Follow [Apple Silicon](apple-silicon.md) for the separate firmware,
  silent checks and qualification requirements. Keep speakers muted
  while protection is unverified.

  On Linux, test copies substituted just the device-tree input. They used
  a private system bus with a simulated unit, host busctl and a simulated
  wpctl. The English, German and Turkish sessions covered inactive, active,
  failed, denied, delayed and missing replies. The targets made no requests
  for a similar model identifier or while another page was open. One early
  emulated frame was still checking the output. Waiting for the device
  readback and the settled output card gave 40 matching Sway frame pairs
  across x86_64 and emulated ARM64. Six more offscreen frames matched at
  1×, 1.25× and 2×. The reference was the existing SettingsRow with the
  warning enabled in an offscreen Qt 6.8.2 test. At 336 and 526 px the
  English line bounds matched at 1×. Mean absolute RGB differences over
  the aligned rows were under five levels per channel. This covers the
  warning only. No physical playback or speaker tuning was attempted.

  A separate release regression with simulated outputs returned identical
  command logs in German at 1×, Turkish at 2× and the extracted English
  x86_64 bundle. Six of the original 26 Turkish frame pairs differed.
  The picker capture on emulated ARM64 could still show a pending output
  query. Command success alone does not verify presentation.

  The audio fixture now waits for a stable frame after readback. It
  checks the selected gain against the filled track, detects a changed
  error separately from the speaker advisory and checks the selectable
  row of the output picker. Replaying the original Turkish captures
  rejected exactly the six stale images. All 26 states matched in the
  next dark run. The frozen standalone build also passed the button-only
  checks, which do not depend on slider geometry.

  The final comparison matched all 130 frame pairs on x86_64 and emulated
  ARM64. This covered English and German at 1× and Turkish at 2×, plus
  English and Turkish in the device-tree test copies with an unavailable
  speaker supervisor. The extracted x86_64 package reproduced the 26
  Turkish release frames. All five cases and the extracted package
  retained the original ordered wpctl calls.
- [x] The integrated build adds the SDK slider for a named default sink
  with a known level. Drag to preview, release to apply once, or press
  Escape to cancel. Left and Right move five points. Home and End set
  the limits of 0% and 100%. A muted slider starts at zero. A positive
  slider edit sets the gain first and unmutes only after the same output
  reports the requested level. The step buttons preserve mute. Both
  builds recheck the output, gain and mute state before editing and
  compare the readback to the requested whole percentage. A stale edit,
  refused command or unexpected readback leaves the reported state
  visible with an explanation. The standalone SDK still uses buttons.
- [x] Run `python3 tests/check-native-wayland.py BIN_DIR build/audio --sound-fixture`
  to drive the picker, 100% cap, mute, volume reduction, replacement of a
  device under the same ID and removal. This mode isolates the PipeWire
  runtime, supplies a temporary `wpctl` and checks the command sequence.
  The integrated fixture also checks pointer and keyboard adjustment,
  ignored and denied writes, external updates and the order of gain and
  unmute commands. The captures and command list describe simulated devices.
- [x] In a separate headless Sway session, run PipeWire 1.4.2 and
  WirePlumber 0.5.8 with the policy profile, private runtime and no
  hardware monitors. Two `support.null-audio-sink` adapters with DSP
  ports and `node.always-process` enabled accepted changes. Settings
  and `wpctl` ran as x86_64 and then emulated AArch64 clients of the
  x86_64 services. Independent reads confirmed 11 states, including a
  cancelled drag at 55%, a muted external change to 39%, a retry and
  a default switch. A second run without the adapter port configuration
  returned success on writes but retained 100%. Both clients showed
  the actual value and a warning. All 15 compact captures matched,
  including German and Turkish. No physical output was exercised.
- [x] Follow changes from volume keys or another client while Sound is
  visible. Like the desktop service, Settings checks about every three
  seconds. A background read leaves controls usable. A changed output,
  volume or mute state updates the sidebar and controls in the same
  frame. A held volume or mute control cannot apply to the new reading.
  Keyboard focus can stay on an enabled control of the same named
  device. An explicit action takes priority. Opening the output picker
  or leaving Sound stops sampling. Selection still checks the listed
  device before switching.

  In private Sway sessions, six external changes on each architecture
  used to leave the old frame up until F5. All six now match the
  refreshed frame, including loss of the default output, a query failure
  and recovery. Holding mute, the slider or the decrease button across
  changes sent no commands on release. Two unchanged samples in each
  active interval attached no new buffers. The picker and compact
  navigation made no background reads. All 33 capture pairs matched
  between x86_64 and emulated ARM64.

  Independent `wpctl` commands on the private PipeWire outputs above
  changed the volume to 39% and 88%, muted it and switched the default.
  With the x86_64 helper, both Settings binaries showed the same five
  states before and after F5, including the initial muted output.
  Six of twelve separate emulated ARM64 helper calls under build load
  exceeded the three-second device timeout. The UI can show a missing
  device list or a read error when that happens. With less contention,
  all twelve finished in under one second. A second run with the helper
  native to each target reproduced all ten frames and made only status
  and volume queries from Settings.

  The sound fixture now publishes simulated device changes atomically
  and waits for readback after each expected write. An unrelated status
  update cannot satisfy that check. The integrated builds matched in
  all 90 captures across English and German at 1× and dark Turkish at
  2×. The previous 26 frames per run were unchanged and all
  14 writes retained their original order. The x86_64 review package matched all
  30 Turkish frames. Both frozen SDK runs retained buttons and matched
  the earlier 16-frame English and Turkish sequences.
- [ ] Check installed WirePlumber versions, hotplug during a change, physical
  output levels and the installed handoff. Devices can change between
  calls. The ID and name check cannot identify a replacement with the
  exact same name and ID or make the sequence atomic.

### Keyboard and history

- [x] Open Settings search with Ctrl+F and press Down to focus the first
  result. Space and Return open the focused row, as in the Qt
  `FinnNavItem`. In the search field itself, Space still inserts a space.
  Home and End move the caret there and move to the first and last
  results when a row has focus.

  Shift+Space inserts a space in Search, in the keyboard sample and
  in the layout filter. Select and copy the text to check that the
  space is present. Move to a result with Down. Shift+Space should
  leave the page and search text alone. Space opens the result.
  The integrated client's Ctrl+Shift+Space shortcut is unchanged.

  In private 360 × 480 windows, the text copied from each field
  matched the typed UTF-8 bytes in German light mode at 1× and
  Turkish dark mode at 2×. Across these checks and the appearance
  shortcuts, 33 pairs of x86_64 and emulated ARM64 frames matched.
  The contrast fixture below contributed 18 more matching pairs.

  On a row, Page Down and Page Up move focus without changing the
  open page. Focus moves to the farthest whole row that fits on one
  screen with the starting row. Section gaps and wrapped captions
  count toward that distance. If the results change before repaint,
  the next key moves one row in the new order. Paging stops at the
  first and last rows. In the integrated build a wheel step still
  goes to the pane under the pointer.

  At 800×500 with the default text size, start at Wi-Fi. Page Down
  reaches About. A second press reaches Compatibility in the integrated
  build. Page Up twice returns to Wi-Fi. The native Calculator and
  Settings test compares the heading opened by Page Down and Space
  with the one opened by eight Down presses from search and Return.
  On x86_64 and emulated ARM64, the same sequences agreed in short
  windows. A German search preserved the order of translated results.
  A Turkish 360×480 window at 2× reached the same destinations. Check
  installed fonts and physical keyboards separately.

- [x] Keep keyboard focus when Settings changes between two panes and
  one. Below 620 logical pixels, show the pane containing the focused
  control. Widen the window again with the compact Settings button
  focused to put focus in Search. Resizing alone leaves the open page
  and history intact.

  On About, press Tab and Down four times to focus General. Narrow the
  window from 800×500 to 360×480. The focused row stays visible and
  Space opens General. The Wayland input test compares the row before
  and after resizing and checks the title after reopening the split view.

  For the reverse case, start on General in the integrated client.
  Press Ctrl+F and Shift+Tab to reach the last detail button. Narrowing
  keeps that button in view. On About, check that Copy details returns
  on widening when a clipboard is available and the sidebar appeared
  only for the resize. An explicit search stays open. Repainting at
  the same width while saved networks load must leave the page alone.

- [x] Use Space on the compact Settings button, Clear in the search
  field, the General links and the Back and Forward buttons. The
  integrated client also accepts Space on Details and Security.
  Plain Space in a text field still inserts a space. A history button
  from an earlier frame cannot cancel a newly opened form with Space.

  Open `--page=general` in a fresh 360×480 window. Press Tab and
  Space to show the sidebar. Type `ge`, then press Tab and Space to
  clear the query and return focus to Search. Escape returns to
  General. In the integrated client, three Tab presses now reach
  Language & Keyboard. Press Space to open it. Tab twice to Back,
  press Space and repeat to go Forward. When the window already has
  history, follow the focus ring as more buttons may be enabled.

  Private Wayland tests compared all seven controls with Return in
  English at 1× and Turkish in dark mode at 2×. The resulting windows
  matched on x86_64 and emulated ARM64. On x86_64 the standalone
  client matched Return on five controls, with Power as the General
  link. Physical keyboard testing on an installed desktop remains open.

- [x] In a Settings list, Tab to Next, Previous or Refresh and press
  Space. Only an available button on the visible list responds.
  Opening a form, replacing the list with a display editor or reaching
  the last page can disable a button before the next frame appears.

  In a new 360×480 Compatibility window, press Tab twice and Space
  to see the next entries. To check Previous, start on the first page
  with no focus, use Page Down, then Tab twice and Space. For Refresh,
  use three Tabs after Page Down. Refresh returns to the first entries.
  The integrated client matched Return on all three buttons in German
  at 1× and with Space held in Turkish dark mode at 2× on x86_64 and
  emulated ARM64. The Network input test checks the actual addresses
  after each step against the pages reached with Page Down.

  Power can look identical after Refresh. On both private Wayland
  targets, Space and Return each triggered one fresh read between
  scheduled samples. The standalone x86_64 client did too, keeping
  the pinned SDK's focus ring. These checks observed requests for
  the power supply directory. The host had no batteries to report.

- [x] In integrated Settings, Space opens Wallpaper, Schedules, Size
  of text and apps, Display mode, Brightness and Keyboard brightness
  when the corresponding button is available and focused. An open
  editor keeps its draft. Shift+Space leaves the button alone.

  Start with a new 360×480 window on `--page=appearance`. Press
  Shift+Tab and Space to open Wallpaper. Press Escape, then Shift+Tab
  and Space to open Schedules. The input test checks the same four
  time fields as a mouse click and compares the Wallpaper Cancel
  button with the one shown after Return.

  On Displays, Tab to Size of text and apps and press Space. Try
  Space on Refresh and Done. Both brightness panels also support
  Space on those buttons and on Next and Previous when more lights
  are available. Space on a slider leaves its value alone.

  Private Wayland checks matched Return on x86_64 and emulated
  ARM64 at 1× and with Space held in Turkish dark mode at 2×.
  Refresh picked up a change to 125% with screen zoom enabled and
  read new levels from six simulated lights of each kind. Opening
  the panels issued only read requests. Actual display modes and
  backlight devices still need testing on installed systems.

- [x] Use Space on Cancel, Refresh and Save in Security and Schedules.
  The button must be visible, enabled and focused. Shift+Space leaves
  the draft alone, including the Eye Care and Dark Mode switches.
  The four clock fields keep their own editing keys.

  Start integrated Settings at 360×480 on `--page=general`. Press
  Shift+Tab and Space to open Security. With no unsaved change, use
  Shift+Tab and Space to cancel, then Space to reopen. Two reverse
  steps from the newly opened editor reach Change. Space there opens
  Wallpaper on the Lock Screen target.

  Stage a new interval and press Space on Save. Unless you move
  focus while waiting, a successful write returns it to Security.
  Space alone reopens the saved interval. A conflicting write keeps
  the editor open and focuses Refresh. If you move to Search
  while saving, focus stays there.

  On a fresh `--page=appearance` window, use Shift+Tab twice and
  Space to open Schedules. With an unchanged draft, reverse once to
  Refresh and twice to Cancel. Try both with Space, then enable a
  schedule and use Space on Save.

  Repeat `--security-editor` and `--schedule-editor` in separate
  temporary homes at 1× and with `--dark --scale 2`. The private
  Wayland checks also covered German at 1× and held Space in Turkish
  at 2× on x86_64 and emulated ARM64. Both C++ readers agreed on the
  15-minute lock interval and the 21:15 to 07:00 schedule. Testing
  actual locking and tint still requires an installed session.

- [x] Keep keyboard focus on Refresh after reading Security or
  Schedules. A frame painted during a slow read temporarily disables
  Refresh. Previously that frame could drop keyboard focus. A second
  Space or Enter then left the old value on screen.

  In a private profile, set auto-lock to seven minutes. Focus Refresh
  in Security. From a second process, change the interval to five
  minutes. Press Space. Restore seven minutes from the second process
  and press Space again without tabbing. Both changes should appear.
  Repeat with Enter. In Schedules, try alternating the Eye Care start
  time between 20:00 and 21:15. F5 also reloads the editor.

  The 360×480 Wayland checks covered German at 1× and Turkish in dark
  mode at 2×, including held Space. The 800×500 checks compare Space
  and Enter across two consecutive reads in each editor. Both targets
  showed the updated values and kept the focus outline. The checks
  used temporary files. Refresh never wrote a preference.

- [x] In the integrated Settings client, Back or Ctrl+[ closes the
  output picker, an account card or the language picker before leaving
  the page. It returns focus to Change, the selected account or the
  language control. Forward cannot leave a picker or card. The title
  bar hides page history and the two mouse history buttons stay
  inactive until the parent page is visible again. The next Back
  returns to the previous page. Forward opens the overview.

  On private Wayland seats the previous client skipped Sound and Users
  with Back or mouse button 8. Forward could leave all three views.
  The updated x86_64 and emulated ARM64 builds ran 36 routes at 360×480
  and 800×500 in English, German and Turkish. Four more ran from the
  x86_64 package. The tests used simulated outputs, a private language
  catalog and synthetic accounts. In 240 nested views only the history
  controls differed from the previous build. The 400 other frames
  matched the reference route using Escape. Check physical mouse
  buttons and keyboard mappings on installed systems.

- [x] In a focused SDK text field or its edit menu, pressing two or
  more of Ctrl, Alt and Super with a character, Delete or Backspace
  leaves the selection, text and clipboard alone. Releasing the
  modifiers first cannot turn a held Backspace into a deletion.
  Ctrl and Super still work individually as command keys. Shift
  remains available for selection, redo and the existing shifted
  clipboard shortcuts.

  In Settings, select `green` in `red green blue` with `Dune` on the
  clipboard. Ctrl+Alt+X used to cut the word. Ctrl+Super+V replaced
  it. The previous x86_64 and emulated ARM64 clients acted on 40 such
  field commands and dismissed the menu in 12 cases. Both updated
  clients and the extracted x86_64 package preserved all 60 field
  selections and kept all 18 menus open until Escape. The packaged
  test also holds Backspace across modifier release.

  The Qt 6.8.2 FinnSearchField and SettingsTextField preserved text
  and clipboard with Ctrl+Alt and Ctrl+Super on both targets. Qt
  could collapse the selection on Backspace and type letters with
  Alt+Super. The SDK keeps Super as a command key and preserves the
  selection. Its Ctrl+Shift+X, C and V actions also differ from Qt.

- [x] In a focused native text field, Space can start or finish an
  XKB Compose sequence. On US International, type `s`, apostrophe,
  Space and `f`. The old Settings search field showed `s f` where
  the Qt controls showed `s'f`. On US with a Compose key, either
  order of Space and minus after Compose now inserts one tilde.
  The SDK reads the completed text from the key event. On Linux it
  skips a Space consumed by XKB and its repeats until release. Menu
  actions, ordinary Space, buttons and command shortcuts keep their
  existing behavior.

  On isolated Sway seats, 29 paced sequences covered German,
  Turkish Q, US International and US with Menu mapped to Compose.
  Both Qt 6.8.2 fields agreed on x86_64 and emulated ARM64. Native
  Settings and the extracted x86_64 package matched all 87 results,
  including AltGr, shifted accents and nonbreaking space. Run the
  input check below with `FINN_TEST_IME=1` and a UTF-8 locale with
  XKB Compose data. The clipboard must contain `A^ é~Z`.

  Holding ordinary Space repeats in both clients. When Space is
  the first symbol after Compose, the native field waits for the
  next distinct press. Qt repeated Space into a nonbreaking space
  and more spaces. Qt also reordered some characters when a whole
  sequence was sent in one batch. The comparison used separate
  key events at least 61 ms apart. Check installed keymaps and
  physical keyboards separately.

- [x] Native letter shortcuts follow the active Latin keyboard layout.
  A single non-Latin letter with Ctrl or Super uses the corresponding
  US letter position for shortcuts. The fallback leaves ordinary
  typing, Alt combinations, punctuation, dead keys and composed text
  intact. The same rule applies to the Settings edit menu.
  On a Russian-only XKB seat, Linux Qt 6.8.2 Settings and both earlier
  native clients produced no clipboard offer for the physical Copy
  shortcut. Native Settings and Calculator now support it without a
  layout switch. Run `python3 tests/check-native-clipboard.py BIN --shortcut-layout ru`
  and repeat with `gr`, `il`, `fr`, `de` and `us`. Compare physical
  keyboards and switching between layout groups on an installed seat.

- [x] In the integrated SDK a held Enter, Escape, F5, dedicated history
  key or character shortcut runs once per press. Holding Space activates
  a control once and still repeats in registered text fields. Navigation,
  slider arrows, typing and deletion continue to repeat. Separate Return
  presses still repeat Calculator's last operation. Run
  `bash tests/check-native-calculator.sh BIN/finn-calculator-native OUT BIN/finn-settings-native`
  on a private headless Sway seat with key repeat enabled. The check
  holds Return and Backspace in Calculator and Space in Appearance.
  It pins the first replacement file long enough to catch a second save.
  Standalone builds still pinned to the older SDK lack the repeat guard.

  In the search check, the previous fully selected query could persist
  until after the reader received the word restored by Undo. Wait for
  the selected word between the unselected `a` and `Z` in `aBirdZ` before
  taking the reference. With `FINN_TEST_NOTO=1`, also wait for a caret
  and text at the expected paragraph edge before clicking. Earlier
  timed captures sometimes still showed selected CJK text in the Arabic
  step and selected Arabic text in the Hebrew step. On emulated AArch64,
  the previous split selection in `ABC אבג XYZ` also survived long enough
  to pass a stability check after double-clicking the Hebrew word.
  Require one highlighted span with unselected text on both sides
  before copying the word. Keep the separate logical clipboard check.

  Send both presses and both releases of each word double-click in
  one Sway request. On a busy emulated AArch64 run, four separate
  commands delivered the second press 428 ms after the first. That
  exceeded the 400 ms interval, so the field correctly treated the
  presses as separate clicks. The check still compares the clipboard
  bytes for `café`, `I’m` and, with Noto, `אבג`.

- [x] Settings keeps up to 32 native page visits in each window. Back and
  Forward appear beside the window controls after the first page change.
  Ctrl+[ and Ctrl+] (or the corresponding Super shortcuts) and dedicated
  Back and Forward keys navigate without repeating a broker request.
  Direct launches start without history. A new destination drops the
  forward branch. The Wayland review compares About and Sound before
  and after pointer navigation. It excludes transient toolbar highlights.
- [x] With the integrated SDK, the mouse's Back and Forward buttons
  activate the corresponding enabled history control once on press.
  They follow the same page history as the toolbar. Settings opts in.
  The pinned client and other applications retain their previous input
  behavior. Modifiers, an inactive window, an interrupted touch,
  held controls, drags and text composition inhibit the shortcut.
  Opening a form or picker immediately blocks mouse history, even
  before a new frame replaces the old toolbar.

  On a private Sway seat, run `tests/check-native-calculator.sh` with
  the Calculator binary, a new output directory and the Settings
  binary. The gallery check opens Appearance, visits General and
  sends buttons 8, 9 and 8. Forward must not move to General while
  holding the motion control or using the wallpaper library. The
  temporary preferences must stay unchanged.

  The earlier build stayed on General after Back. On x86_64 and
  emulated ARM64, the new client returned to Appearance, revisited
  General and returned to Appearance again. The first German run
  exposed a timing problem in the older test. A cursor change alone
  could satisfy the check for a held thumbnail. The test now waits
  for three distinct fills behind the caption, away from the pointer.
  It checks the normal, hover and pressed states before Right or Tab
  cancels the press.

  Of the 20 earlier German images, 14 were unchanged and four changed
  only in the history buttons. The two held frames now show the
  pressed fill. Both targets produced matching RGB pixels in all 26
  states per language in English, German and Turkish. Repeat with a
  physical mouse on installed FinnOS.

- [x] Settings search supports Home, End, Left, Right, Shift selection,
  Delete, Backspace, Ctrl+A and an inline clear button. Ctrl+F selects
  the current query. Up and Down follow the filtered pages even if the
  previous frame is still on screen. Search also recognizes terms such
  as “volume”, “dark”, “IP address” and “Wi Fi”. Text stays within 128
  bytes and editing preserves UTF-8 boundaries. The field scrolls to
  the caret.
- [x] With two or more letters, Settings searches selected control labels
  in English and the current language. Try “refresh rate”, “output volume”
  and “keyboard layout”. A matching control appears below the page title
  in the same row. The title, caption and Enter lead to the same
  destination.
  Search uses a fixed list of terms. It cannot tell whether a particular
  device or setting is available. It never queries hardware or searches
  account names, devices or profiles. A single letter still searches
  visible page titles only.

  Both Linux Qt 6.8.2 Settings and the previous native build matched
  “sound” but returned no row for “output volume” on x86_64. The new
  native build preserves the single-line results for page titles and
  aliases such as “audio”. At 360×480, clicking the localized caption
  for “accent color” or pressing Down and Enter opened the same content
  as a direct Appearance search. The 14 private Sway captures matched
  on x86_64 and emulated AArch64 in German light and Turkish dark.
  Compare these interactions on an installed desktop and with macOS
  System Settings when available.

- [x] With two or more letters, a whole page title or page key ranks
  first, followed by a matching control's full name, then partial
  matches in sidebar order. Up and Down follow the displayed list.
  Home and End select its first and last rows while the list has focus.
  In German, “Hintergrundbild” now leads with Wallpaper in Appearance.
  Previously Enter chose General because the longer name for the lock
  screen wallpaper starts with the same word. “Hintergrund” still gives
  both results in the original order.

  On private Sway seats, Enter and Down, Down, Up, End, Home, Enter
  reached the same destination. All 11 frames matched on x86_64,
  emulated ARM64 and the x86_64 review package. Another 29 German and
  Turkish searches agreed across architectures. Also try “Alert volume”
  and “Play UI sound effects”. Both now find Sound, where the rows
  remain unavailable. Checks in English, German and Turkish compared
  the keyboard and pointer routes with opening Sound by its title.
  The 21 frames matched across CPUs at 800×500, 360×480 and 360×480
  at 2×. Preference and photo files stayed unchanged.

- [x] With the integrated SDK, choose a result for Wallpaper or
  dimming to open the wallpaper gallery. Eye Care and either schedule
  lead to the schedule editor. Security, Privacy, automatic locking
  and lock screen wallpaper open Security under General. Use Change
  there to choose a lock screen picture. Each route follows an existing
  button. Opening the result leaves the controls untouched. Escape
  returns to that button and Back returns to the previous page.
  Page titles and inline controls such as Accent color still open
  their page. The pinned SDK retains page navigation.

  Use Ctrl+F in a German session, type “Hintergrundbild” and press
  Enter for the gallery. Repeat and press Down twice before Enter for
  Security. Both routes also work by clicking the result. The comparison
  used 800×500 English and German windows and a dark 360×480 Turkish
  window at 2× on private Sway seats. In 25 searches, the detail matched
  the existing editor both on entry and after a second Enter. Closing
  it matched Escape after opening the editor by hand. Preference and
  photo files kept their contents, modification times and identities.

  The English check used dwebp 1.5.0. Wait for the Dunes thumbnail
  before comparing the gallery. The first emulated ARM64 run caught a
  loading frame. Of 114 settled captures, 109 matched across CPUs. Each
  difference was confined to the same six thumbnail pixels, by at most
  one level per RGB channel. The previous builds showed the same six
  differences. Using x86_64 dwebp with both clients made all 37 English
  captures match. The German and Turkish checks covered the missing
  decoder message. All 114 frames matched the x86_64 review package
  on x86_64. Another 20 compact frames matched on both targets and
  in the package while clicking each German result title and caption.

- [x] In Settings, Ctrl+Z undoes a text edit. Ctrl+Shift+Z and Ctrl+Y
  redo it. Each field keeps up to 64 changes in memory, including both
  ends of the selection. Consecutive typing, Backspace or Delete forms
  one step until the caret moves or the selection changes. Word removals,
  cuts, pastes and confirmed input-method text are separate steps.
  A new edit discards any redo branch. Clearing or reloading the field
  resets its history. Undo never sends a system request.
  The Linux Qt 6.8.2 Settings search reference grouped typing and
  repeated deletions and restored the original selection on undo.
  A direct Qt input-method commit without a draft joined the typing
  group. Native Settings keeps each commit separate so undo can recover
  the selection that preceded composition.
  The headless Sway check reads back both redo shortcuts, paste,
  replacement, branching and, with `FINN_TEST_IME=1`, a committed
  selection. The `--hostname-editor` fixture also checks validation,
  cancellation and a fresh history after saving.
- [x] Integrated Settings enables Wayland text input only on focused,
  visible search, language filter and keyboard sample fields. The SDK
  places the candidate rectangle at the shaped caret in surface coordinates.
  Underlined drafts support a selected range and a hidden caret. Drafts
  leave the original selection, search results and clipboard unchanged.
  Escape cancels a draft first. Moving focus discards it. Confirmed text
  replaces the original selection subject to the single-line byte limit.
  Direct keyboard events still work without an input method.
- Run `FINN_TEST_IME=1 bash tests/check-native-calculator.sh BIN/finn-calculator-native OUT BIN/finn-settings-native`
  with Sway's input-method-v2 and text-input-v3 protocols. The fixture
  sends fixed samples on a new headless seat. It checks cancellation by
  both the service and Escape, multibyte replacement, multiline rejection
  and focus loss. The same check reads the exact selected bytes for
  a joined profession emoji, a flag pair and a decomposed accent. After
  three deletions only the surrounding letters remain. The previous build
  split the joined sequence on both architectures. Both x86_64 and
  emulated ARM64 passed after the change. Separate checks
  covered the compact Language & Keyboard fields and a fitted 400×350
  logical window at 2×. The app sends no surrounding text. Winit 0.30
  does not forward surrounding-text deletions. Verify installed services,
  candidate popups, reconversion and physical input on FinnOS.
- The headless input check waits for the seat to acknowledge focus
  changes before sending the next sample. On a busy emulated ARM64 run,
  Ctrl+F and Copy succeeded while the seat still reported an inactive
  input method. Only the status request repeats. A missing transition
  must still fail. In separate x86_64 and emulated ARM64 traces, three
  Tab and Ctrl+F cycles produced four activations including initial
  focus, three deactivations and one committed string per client.
  Keeping focus outside Search failed the readiness check on x86_64.
- [x] On a seat with a clipboard, Ctrl+C and Ctrl+X offer the selected
  search text. Without one, Cut preserves it. The clipboard test uses an
  independent Wayland reader to check both the cut suffix and the remaining
  query, then checks that the offer disappears on exit.
- [x] Use Ctrl+Left or Ctrl+Right to cross a word, with Shift to extend
  a selection. Ctrl+Backspace and Ctrl+Delete remove the selection or
  one word. The integrated SDK maps pointer positions to the visible
  portion of the shaped line. Click to place the caret, Shift-click or
  drag to extend, double-click a word or triple-click the whole field.
  The keyboard sample and language filter use the same editing controls.
  Clicking the filter keeps it active. Enter chooses the first result.
  The Sway check uses an independent reader to verify a multibyte word,
  replacement, reverse drag and keyboard editing. The pinned SDK has
  keyboard editing only. The integrated selection and input method
  checks above use private seats.

  After a double-click, dragging extends the selection from the start
  of the word. Double-click `green` in `red green blue`, keep the
  button down and drag to the beginning. Copy should return `red `
  with the space. A triple-click starts from the beginning of the line.
  Use relative pointer motion on Sway. It can ignore absolute moves
  while a button is held.

  A focused Linux check separated click sequences by 560 ms after
  some triple-clicks in a larger Qt run failed to select the line.
  Both Qt 6.8.2 fields and native Settings agreed on 16 cases in
  English, French, Turkish and Hebrew on x86_64 and emulated ARM64.
  The extracted x86_64 client passed the same 16 clipboard checks.

  Ctrl+Right from Home in `red  green` now lands at `green`. With
  Shift it selects `red` and both spaces. A run of ASCII punctuation
  forms its own step. Underscores stay in the word. For example,
  From Home, Ctrl+Right followed by Ctrl+Shift+Right in `proxy_2://host.io`
  selects just `://`. Ctrl+Backspace removes that selection. The
  integrated client reverses arrow direction for right-to-left text.

  On Linux, the Qt 6.8.2 FinnSearchField and SettingsTextField agreed
  across 15,012 key actions per target. Replaying the 7,482 distinct
  cases on x86_64 and emulated ARM64 matched 6,383 exactly. For 820
  Ctrl+Delete and Ctrl+Backspace cases the native client deliberately
  removes only the selected text. Qt first changes the range. Another
  126 cases contained control characters and 153 used a position inside
  a grapheme. The integrated editor keeps whole graphemes together.

  In the Sway check, copy both examples above and read back the
  exact bytes with wl-paste. The old build copied `://host`. The
  updated build preserved the hostname after deletion. Nine captures
  and nine clipboard reads per configuration matched on both Linux
  targets and the extracted x86_64 package in German at 1× and Turkish
  at 2×. Undo followed by Select All returned the original text.

  The integrated field uses the same punctuation rule for a double
  click. For example, double-click on the I in `I’m here`. Copy now
  gives `I’m`, and Backspace leaves the space before `here`. In
  `can't` the straight apostrophe is a separate target. Double-clicking
  a space still selects the run of spaces. Triple-click selects all.

  On Linux we recorded 1,816 double clicks per architecture in Qt
  6.8.2 FinnSearchField and SettingsTextField. For each control all
  final ranges and selected strings matched across architectures.
  The controls differed at nine of 908 paired positions near narrow
  punctuation or spaces. We compared the words without assuming both
  controls had identical hit targets. Qt can include the previous
  word when clicking inside a gap. Native Settings keeps its existing
  handling of gaps and combined characters.

  On Sway, compare 11 queries at 1× light in German and 2× dark in
  Turkish. The changed selections were `I’m`, `new—name`, `a✈️b`
  and `test👋🏽abc`. The independent reader returned the same bytes
  and all 22 frames matched across x86_64, emulated ARM64 and the
  extracted x86_64 package. The combined test also checks the bytes
  left after Backspace.

  One earlier x86_64 run stopped at Select All and Copy before this
  case. The window received keyboard focus before the clipboard
  worker requested its keyboard. Only the first keyboard received
  Enter, and the client made no offer. Twelve separate attempts at
  the same edit passed. The startup order check below now covers
  this case for both Calculator and Settings.
- [x] With `sdk-preferences`, right-click an editable field,
  [hold it on a touchscreen](#editing-by-touch), or focus it and
  use Shift+F10 or Menu. Cut and Copy require a selection and an
  available clipboard. Select All requires content. Paste follows the
  plain text types offered on the seat, even while the menu is open.
  Up and Down skip disabled rows. Return or Space invokes a highlighted
  action. A lost offer clears a Paste highlight without choosing Cut.
  Escape, a click outside or losing focus dismisses the menu. It uses
  the existing editing commands and cancels any unfinished composition.
  The pinned SDK lacks this menu.

  Compared the native search field with FinnSearchField and
  FinnContextMenu from the Qt 6.8.2 Linux offscreen build. Checked empty,
  selected and filled fields, keyboard highlights and shortcut alignment.
  The four native labels are localized in German and Turkish, including
  Paste and Select All where the Qt captures showed English. On private
  Sway seats on x86_64 and emulated ARM64 the independent reader checked
  Copy, Select All, Cut and Paste. A non-text offer disabled Paste.
  A separate owner saw no data request on open and a single request on
  activation. Opening the menu over an input method preview cancels it,
  prevents a late commit, then restores editing on dismissal.

  Select text and open the menu before the next paint. The first
  frame now takes the selection and empty state from the newly drawn
  field. A different field, changed position or changed labels still
  dismiss the menu. Once visible or navigated by keyboard the commands
  cannot switch to a different selection state. The seat check sends
  Ctrl+A and Shift+F10 together, then right-clicks immediately after
  editing. With input queued on each private Linux seat, six of nine
  right-clicks previously lost the menu. All nine now match the settled
  reference, as do twelve more samples per target with normal dispatch.
  Wait for the menu pixels to settle. A fixed 1.1-second sample missed
  frames under load. A separate reader confirmed all three queued
  keyboard copies on each target.

  A keyboard accelerator can arrive before even this first paint.
  The SDK now asks the client for the field's current state at menu
  open and again before invoking a command. Settings reports whether
  the field is empty, filled or selected, and rejects fields that are
  no longer editable. The menu never receives the text. Clients without
  this hook retain the last painted state. In the layout test, send
  Select All, Shift+F10 and Copy together with the caret collapsed.
  Also test End, Shift+F10 and Copy with all text selected. The first
  sequence must supply a fresh offer and the second must leave the
  disabled action in the open menu.
  On the US and Greek x86_64 seats and the emulated ARM64 Russian
  seat, two of five rapid copies per seat previously missed the offer.
  All 15 now returned an offer. The reader checked both directions
  across six layouts on each architecture. For the separate reverse
  drag test, wait for the shorter replacement to render. A fixed
  half-second delay missed the new offsets on a busy ARM64 run.

  The integrated SDK fades the whole menu including its shadow. Pointer
  hits track the scaled card. The departing card has no input targets.
  The first reveal and each dismissal use 110 ms for opacity and 130 ms
  for zoom. Subsequent reveals take 80 ms. Reduce Motion keeps the scale
  fixed and fades over 60 ms. Compared 211 Qt card property samples with
  the Rust curves at reconstructed animation ticks on the two Linux
  targets. In three open and close cycles per mode on each private Sway
  seat, all 14 pairs of settled regions matched across architectures.
  Surface commits stopped at rest. Another 26 menu and input method
  capture pairs matched. Emulation skipped intermediate frames and a
  loaded ARM64 run took over a second to settle. Check presentation
  timing, real input methods and assistive technology on installed seats.

  An expanding row could leave Select All highlighted after it moved away
  from a stationary pointer. The menu now checks the current scaled bounds
  and samples motion after the client paint. Moving within the same row
  updates the pointer without repainting unchanged content. On each
  architecture 12 moves within each of Cut, Copy and disabled Paste went
  from 36 surface commits to zero. Each highlight change still produced
  one commit. All 17 settled captures matched the previous build per
  target. On the same private 800×500 Sway setup the median time from
  requesting a transition to observing the final frame across four opens
  and four closes went from 145 to 129 ms on x86_64 and 338 to 183 ms on
  emulated ARM64. These small samples include input and capture overhead.
- [x] In a native Settings text field, try Ctrl+Insert to copy,
  Shift+Insert to paste and Shift+Delete to cut. These Linux shortcuts
  use the same offer, validation, length limit and undo history as the
  menu. The SDK only claims the exact chords in a focused editor that
  registered text actions. With no selection, Shift+Delete deletes
  forward in the field and Cut stays disabled in the menu. Without a
  copy provider a selected range is preserved. A held shortcut invokes
  its command once.

  On isolated Linux seats the Qt 6.8.2 Settings search field copied
  `one`, pasted after `onetwo` and offered `e` after cutting the last
  letter. The native field previously offered nothing and ended at
  `onetw`. On x86_64 and emulated ARM64, the release client now ends
  at `onetwoon` and the reader received `e`. The layout check reads
  back the exact UTF-8 after each transfer across six layouts.
  The Sway check holds Shift+Insert and Shift+Delete with text on
  both sides of the caret.
- [x] On a single Wayland seat with the primary selection protocol,
  middle-click inside a native Settings editor to insert the primary
  text at the pointer. This preserves text outside the insertion point,
  including a previously selected range. Undo restores that selection.
  Selecting text alone makes no offer. Ctrl+V, Shift+Insert and the
  edit menu still use the regular clipboard. There is no substitution
  between the two sources.

  The client opts in with `Client::primary_paste_limit` and handles
  the completed UTF-8 reply in `Client::paste_at`. The SDK requests
  bytes only after a matching press and release on an active editor.
  Settings checks the clicked grapheme boundary and the 128-byte
  field limit before inserting anything. The leading search icon and
  Clear button never request primary text.

  To check fast input, select all of a mixed-script search and press
  Backspace. Immediately middle-click over the former text. If both
  actions arrive before the next paint, the previous layout still
  identifies the text area. The empty field has just one insertion
  point, byte zero. Copy the result to the Qt field and check that
  the primary word arrived once. Repeat over the search icon and
  check that the field stays empty.

  Run `FINN_TEST_PRIMARY=1 bash tests/check-native-calculator.sh BIN/finn-calculator-native OUT BIN/finn-settings-native`
  with Sway, wl-copy and wl-paste. This uses synthetic offers on the
  private seat. A compositor without primary selection can still run
  the regular clipboard check. Check protocol availability and physical
  middle buttons on installed systems.

  On x86_64 and emulated AArch64, Linux Qt 6.8.2 Settings and the
  integrated client both inserted the primary value in the middle of
  a word, with or without another selection. Each insertion requested
  UTF-8 text once. The icon requested nothing. The previous native
  client ignored the click. All 89 captures in the combined seat
  check matched between targets, including the restored selection.

  Separate Sway tests used a private wl-copy owner. Without an offer
  or with only application/octet-stream there was no request. A single-use
  offer completed. Line breaks and oversized input left the field intact.
  Typing, focus loss, timeout and replacement of the primary owner
  cancelled late replies. A change to the ordinary clipboard preserved
  the pending primary request.
- [x] In native Settings search, hold Space to choose Copy in the
  edit menu. The selection must survive dismissal. Cut a selection
  with Shift+Delete and release Shift first. Keep holding Delete.
  The next character must stay in the field. Both checks are in
  `tests/check-native-calculator.sh` with the Settings binary.

  The SDK now filters repeats before they can cancel a paste. It
  remembers which physical keys invoked single actions until release
  or focus loss. On separate private Sway seats, a delayed clipboard
  owner served one request per press. Before the change, only four
  of 18 expected transfers reached the field intact. Holding Ctrl+V
  could discard the reply, and releasing Ctrl first could insert
  repeated letters instead.

  After the change all 18 transfers reached the field on x86_64
  and emulated ARM64. The extracted x86_64 package passed nine more.
  These included Super+V, Shift+Insert and menu activation with
  Return and Space. A new edit cancelled the delayed reply in all
  three runs. Holding a letter or space in the editor still repeated.
  Check physical keyboards and input methods on an installed seat.

  The Sway check also holds Ctrl+V for a second while the clipboard
  owner withholds the end of the transfer. After one readiness read,
  the owner must see exactly one request with the pipe still open.
  Releasing the reply changes `X` to `XDune`. One Undo restores `X`.
  Both earlier builds closed the pipe during repeat. The new check
  passed on x86_64, emulated ARM64 and in the extracted x86_64 bundle.
- [x] With `sdk-preferences`, Ctrl+V or Super+V pastes the seat's plain
  UTF-8 selection into the focused search, layout test or picker field.
  The SDK requests clipboard bytes on a shortcut or menu action with
  a single seat. It waits for a complete transfer without blocking the
  window. Settings leaves the text and selection intact on empty,
  malformed, multiline, control or oversized input. The two-second
  timeout, a replacement selection, further editing or loss of focus
  cancels a pending paste.
  Add `--settings-paste` to the clipboard check to exercise replacement,
  rejection and cancellation with a slow owner, including the menu.
  A single-use owner can clear the seat immediately after writing and
  closing its descriptor. On withdrawal, a nonblocking read must reach
  EOF within the byte limit. An open writer still cancels the paste.
  The receiver rechecks the deadline and focus before delivery.

  With `--settings-paste --no-terminal --settle 8`, the old focus helper
  waited two seconds for the next input before checking the transfer.
  The test now confirms the writer is still open, requests a focus
  change, observes closure within the original two seconds and verifies
  focus in both the reader and compositor. The separate timeout case
  still leaves the writer open until the SDK cancels it.
  The default and eight-second settling checks both passed on x86_64
  and emulated AArch64. A control run that withheld the focus change
  still failed at the deadline. In the Sway review, the German clients
  on both targets and the Turkish x86_64 package passed all 26 checks.

  On a private Sway seat, `wl-copy --paste-once` sent the sample once
  in every trial. Before the fix, the old selection survived all four
  Ctrl+V and four menu attempts per architecture. The updated builds
  inserted the expected sample in all 16 attempts on x86_64 and
  emulated ARM64. Each check appended a character and used a separate
  clipboard reader. The private compositor test also distinguishes
  closing the writer before destroying its source from destroying a
  source that still holds its writer open.
  The pinned standalone SDK lacks the receive API. Its Settings build
  keeps copy and cut.
- [x] Run `FINN_TEST_QT=1 bash tests/check-native-calculator.sh BIN/finn-calculator-native OUT BIN/finn-settings-native`
  with integrated Settings on the script's private Sway seat. This
  optional check builds a small Qt 6 Widgets text field in the temporary
  directory. Use a C++20 compiler, pkg-config and the Qt Wayland plugin.
  The Rust clients and normal checks have no additional dependencies.
  Keep `check-native-wayland.py` beside the shell script for the later
  Settings checks. A partial test copy originally failed with a window
  timeout. It now identifies the missing file before starting Sway.

  The field offers Turkish, a combining accent, Arabic and an emoji
  on the clipboard, with a different word on the primary selection.
  Paste into Settings search, append a character and copy back.
  Middle-click in the empty field and check that the primary text
  arrived without replacing the ordinary offer. Copy it back as well.
  The Qt field must paste both updated values and Calculator's result
  for `6*7`. Reading back its own offer fails the test.

  Qt 6.8.2 received the same UTF-8 bytes on Linux x86_64 and ARM64
  under QEMU user mode. On both targets the Wayland trace showed
  separate requests for the ordinary and primary offers. These
  checks used virtual input. Qt logged an unknown keymap format on
  virtual keyboard changes. All three transfers completed. A separate
  run that kept Qt as the offer owner failed as expected.
  Check real keyboard and pointer behavior on installed systems.

- [x] In the combined Sway run, check the four titles in
  `saved-second.png`. Page Down should replace Example 1–4 with
  Example 5–8. The previous test sometimes accepted the first
  page because the Open button still showed a highlight after a
  drag. Replaying that frame followed by the second page now
  rejects the first and accepts the second. The same check covers
  each adapter and address title. In the photo picker, wait for
  the highlight on Downloads as well as the new thumbnails during
  an upward drag. Eight runs across x86_64 and emulated ARM64
  matched all 31 gallery frames. The full runs on both targets
  and the extracted x86_64 package matched 192 frames each,
  including the list pages. Each run also served 65 clipboard offers.

- [x] Each native Copy and Cut in the combined Sway test must now
  publish a fresh offer. The independent reader must get the exact
  bytes from that source, including any trailing line break. For
  example, the Calculator cuts 1295 and then copies 0. Check both
  transfers in `client.log`. An early ARM64 test confused the two
  offers when it started checking Copy before Cut finished. Twenty
  repeated sequences passed per target after separating the reads.

  In a private copy of the test, select “café nord 42” twice in
  Settings. Skip the second Copy or let another owner supply the same
  text before the read. Both cases used to pass on x86_64 and emulated
  ARM64. Both now fail, as does a value with an extra newline. If the
  reader misses a valid copy, use `settings.log` to distinguish a
  missing `set_selection` from a missing `send` on that source. Read
  only the part of the trace after the shortcut. Wayland can reuse
  source IDs.

- [x] On Linux x86_64 and ARM64, register the clipboard keyboard
  before showing the first buffer on a single seat. The SDK uses
  one data device for Copy, Paste and file drops when the compositor
  advertises version 2 or later of `wl_data_device_manager`. The
  window and the clipboard watch the same surface. Cut checks
  keyboard focus before deleting a selection. Losing focus prevents
  a new offer but still lets another window read the current one.

  On Sway with a keyboard, start Calculator, type a number and copy
  it without switching windows. Repeat with new processes, including
  a run pinned to one CPU. Compare `get_keyboard`, the first buffer
  attachment, `enter` and `set_selection` in `client.log`. A previous
  x86_64 build missed one of 60 first copies in Calculator. We also
  saw this after selecting the whole search query on the Mouse page.
  In both traces a separate worker requested a keyboard after the
  window received Enter. That keyboard got key events but never
  received Enter, so the worker discarded Copy even seconds later.

  Each offer retains its own text until cancellation. In a burst
  the SDK keeps up to eight offers and eight transfers. A partial
  write continues at the next frame. The display thread never waits
  for space in a pipe and drops a stalled transfer after two seconds.
  Test a full pipe, an early close and a short write across UTF-8
  bytes from `rust/` with `cargo test --locked -p finn-native wayland::copy`.

  On separate Sway displays the first request returned the expected
  bytes in all 120 x86_64, 16 emulated ARM64 and 16 packaged x86_64
  starts across Settings and Calculator. Check the order even when
  the read succeeds. In an earlier trace the second keyboard arrived
  between attachment and focus, just in time to receive Enter. The
  combined test rejects this order. In 18 additional starts each
  offer served seven reads, including three concurrent readers after
  an idle interval. The readers asked for `text/plain`, its UTF-8
  variant and `UTF8_STRING`.

  The earlier worker remains available at startup with multiple
  seats, an older data device or another CPU. With a keyboard on
  each of two virtual seats, use `wl-paste --seat` to name the seat
  that supplied the input. The other seat had no offer in all 12
  trials on x86_64 and emulated ARM64. Recheck keyboard hotplug,
  multiple seats and older protocol versions on installed systems.

- [x] The Calculator trace in `qt-calculator.log` distinguishes keyboard
  focus, a new clipboard offer, the first reader and Qt's request.
  A prior packaged run received no `42`. That failure did not recur in
  39 traced exchanges and its cause is still unknown. The old check
  also accepted `42` supplied by an unrelated owner. To reproduce this
  in a separate copy of the test, replace the final copy shortcut with
  `printf 42 | wl-copy`. Repeat with the other owner taking over just
  before the first read or just before `peer_read 42`.

  The revised check waits for keyboard focus and the offer instead of
  delaying input for a fixed interval. It requires a new transfer from
  Calculator for each reader. All three substitutions failed at the
  expected step with the x86_64 package and emulated ARM64. The normal
  exchange passed 15 times across both architectures and the package.
  All 169 frames matched the previous combined run.

  Two separate compatibility checks on Linux still have open issues.

  - Set `FINN_MCP_BINARY` explicitly and run `tests/test_mcp.py`
    through unittest discovery. The run with the Qt server passed all
    seven tests. The run with Rust passed six. Each run includes one
    independent keymap test. The Rust server rejected the control character
    before display access, but its "Unsupported control character"
    message differs from the expected "Unsupported character".
  - With Qt 6.8.2, Python 3.13 and PyQt 6.9.0, 15 of the 47 legacy
    `test_accounts_page.py` tests raised errors while treating a
    `QJSValue` as a Python mapping. They failed identically on
    `8a72b4c`. In a diagnostic process only, calling `toVariant()`
    for the `account` and `currentAccount` properties made all 47
    pass. The original suite still needs a compatible binding or a
    change to the test. It exercises the QML page with a test model.
- [x] Support Ctrl+F in Settings, Ctrl+H and Ctrl+S in Calculator and Page Up / Page Down to reach all 50 history entries. Focus follows live targets. Modifier combinations no longer append text by accident.
- [x] Use `FINN_TEST_GTK4=1 bash tests/check-native-calculator.sh BIN/finn-calculator-native OUT BIN/finn-settings-native`
  on the same private Sway seat. This optional peer needs Python with
  PyGObject and the GTK 4 introspection data. Set `FINN_GTK4_PYTHON`
  to the interpreter path when those modules use a different Python.
  The default test and the native clients do not load GTK. Set
  `FINN_TEST_QT=1` as well to run both fields in order.

  The GTK entry and the Qt field offer the same text and separate
  primary selection. Each widget pastes the two edited Settings
  values and Calculator's result. Check both the pasted bytes and
  the native source's send event for each read. The trace prefixes
  are `gtk4-` and `qt-`. A clipboard manager can keep the bytes
  identical even after a client has lost ownership.

  In a separate copy of the test, let `wl-copy` take over the same
  text immediately before one widget read. Wait for the old source
  to receive `cancelled`. These substitutions were rejected for
  all three reads with x86_64 GTK 4.18.6 and Qt 6.8.2 peers and
  both x86_64 and emulated ARM64 clients. This exercises the private
  Wayland seat. Keep the installed compositor and physical input
  checks open.

- [x] Set `FINN_TEST_GTK3=1` for the same Settings and Calculator
  exchanges with a GTK 3 entry. Use `FINN_GTK3_PYTHON` to select
  Python with PyGObject and GTK 3 introspection data. Set any
  combination of the GTK 3, GTK 4 and Qt options. Each field runs
  in a separate process and records its own transfers. Check
  `gtk3-field.log` against `gtk3-settings.log` and `gtk3-calculator.log`.

  Supply the integrated Settings binary for the optional checks.
  With the pinned standalone Settings build the script rejects
  those options before testing Calculator. Without the options,
  it checks Page Up and Page Down against both Wi-Fi pages and
  reports a skip for wheel paging. SDK `ccb9753` has no wheel
  handler. The integrated test still requires wheel and keyboard
  navigation to show the same rows.

  An x86_64 GTK 3.24.49 entry pasted the mixed text, the primary
  word and the number from the native clients on both targets and
  from the extracted x86_64 tools. The same three substitutions
  with `wl-copy` failed the source check on each target even with
  identical bytes in the entry.

- [x] Exchange text between Settings and an x86_64 SDL 2.32.4 client
  on Wayland and through Xwayland. Each isolated Sway 1.10.1 seat
  used software rendering. The peer read back the regular clipboard
  after a middle click inserted `Göl` from the independent primary
  selection and after Undo. Settings accepted exactly 128 UTF-8
  bytes (62 copies of `é` and a four-byte emoji), rejected overflow
  and a line break, and round-tripped Japanese and Hebrew text.

  The runs covered x86_64 Settings, user-mode emulated ARM64 Settings
  and the extracted x86_64 package before and after the shortcut fix.
  All 96 round trips and 12 primary selection checks passed. The 204
  byte samples and 192 field captures matched their references. These
  checks leave the installed compositor and physical seats untested.

- [x] Check a real input method with native Settings under headless
  Sway. Fcitx 5.1.12 with Hangul 5.1.6 replaced a selected `s` in `sf`.
  On the US keyboard, enable Hangul and type `gks`. Backspace changes
  한 to 하. Type `s` to restore 한, then `rmf` to commit it and start
  글. Space commits 글 and inserts a space. Turn Hangul off and copy
  the line. A separate Wayland reader received `한글 f`. Three undo
  steps returned `한글f`, `한f` and `sf`. Redo retraced those steps.
  Backspacing through an entire draft also left the original line
  intact. The client sent no surrounding text. In both Linux Qt 6.8.2
  reference fields, one undo restored the whole original selection.
  The native editor keeps a step per commit as described above.

  With `FINN_TEST_IME=1` the headless check replays two syllable commits
  without installing a service. It checks the underlines, cancellation,
  clipboard, original selection and separate undo and redo steps.
  The real service and the test helper need separate seats.

- [x] Check on-screen typing with wvkbd-mobintl 0.15 on a private
  Wayland seat. Clicks produced `Finn OS`, `sound`, `fán` and `sαn`.
  Left, Backspace and `n` changed `souf` to `sonf`. The key labelled
  `æ` produced `ç` in Settings and both Qt controls. The lowercase
  entry in that version's `layout.mobintl.h` maps to U+00E7. Keep
  the character actually sent by the keyboard.

  The real input checks used x86_64 peers with x86_64, emulated
  AArch64 and extracted x86_64 clients. All 42 field and keyboard
  captures and 14 clipboard samples per client matched across runs.
  The shipping compositor does not advertise Wayland text input v3.
  These checks cover the clients on Sway.

- [ ] Check input methods and clipboard transfers across additional toolkits and hardware seats.

## Firmware verification

- [x] Run `vm/uefi-review.sh` to build two 16 MiB FAT images using Clang, the repository COFF converter and mtools. Run `python3 vm/check-uefi-review.py` with QEMU and EDK2 installed. Set `QEMU_SHARE` for firmware outside the default Apple Silicon package prefix. Compare independent builds with `shasum -a 256 build/rust-review/*.img`.
- [x] Both architectures reached the existing EFI verification payload with the expected loader identity and selected entry. These images only exercise bootloader handoff. They contain no desktop, installer or OS kernel.
- [ ] Repeat the entire USB installer, first boot and recovery sequence with packaged FinnOS media on both targets.

## Previous integration inventory (historical)

The local branch is `codex/rust-settings-parity`. No shared pins have moved.
The review copies in Settings and Calculator use the sibling FinnOS-SDK
checkout at `2160be1` until a published revision is available.
They have independent manifests and lockfiles. The monorepo keeps the same
source in `rust/native-settings` and `rust/apps/calculator`.

At the initial fetch, 13 of the 14 component heads matched `components.lock`.
Console had advanced from `cf04461` to `de49596`. Review Console, Notes,
DeepSystem, Viewer and Settings source differences before the next component
export. Keep active work in System UI, shared widgets, system services,
registry and component pins separate from these review clients.
The additional repositories checked include Share (`ab3966b`) and
FinnOS-Packages (`2224e1a`). The coordination board read was advisory.
No ownership changes were posted.

### Remaining parity gates

| Surface | Evidence or dependency | Still required before changing production |
| --- | --- | --- |
| Compositor | Virtual seat, input masks, software callbacks, committed maximize and restore, 1× and 2× tests | Real KMS and seat support, hardware presentation, full session lock and logout, multi-output workspaces, clipboard integration on hardware and fractional scaling |
| System UI | Existing shell and desktop remain installed | Launcher, search, dock, control center, notifications, lock, login, onboarding, wallpaper, tablet, phone, TV, input and assistive technology |
| Settings | Native sidebar, General, static hostname requests, auto-lock preference, About, Sound, Appearance, WebP, PNG, JPEG and BMP selection and import, photo folder navigation, confirmed photo drops, direct selection in Your Photos, library reuse, separate wallpaper resets and photo moves to Trash, live output mode, reported mode requests, desktop scale, screen zoom shortcuts and backlights, keyboard lighting, language, keyboard and pointer preferences, Users, FinnIntelligence links, radio power, Wi-Fi scan requests, per-interface management, Bluetooth discovery and paired connections, saved Wi-Fi profiles, confirmed removal of inactive profiles, device connection requests and policy editing, cached network sign-in, read-only Apple Wi-Fi status, network details, live link readings and saved MTU, MAC, IPv4 and DNS settings, VPN connection requests and confirmed WireGuard file import, session proxy editor, device snapshots and broker handoff | Radio hardware, network connections, installed mode requests and panel checks, proxy login behavior, live VPN activation, import and routing, installed hostname policy, installed lock checks, translation, physical input, account management, installed assistant and shortcut checks, AVIF, Trash recovery and live wallpaper output, power controls and updates |
| Calculator | Expression parser, selection, repeated equals and read-only error history | Keyboard layouts, immediate arithmetic, accessibility and localization |
| Files, Archive and Share | Existing implementations retained | File operations, mounts, associations, extraction containment, drag queue, LocalSend discovery and transfer |
| Console | Newer upstream work in input and rendering | Prompt navigation, image protocols, selection, progress, tab directory and keyboard regression tests |
| Notes, Viewer, Capture and Monitor | No production substitution | Document persistence, PDF and print workflow, recording permissions, telemetry and process actions |
| Store, Elaris and compatibility | External runtimes remain in place | Packages, alternatives, APK install and launch, Linux handlers, Windows, Darwin and OHOS integration |
| DeepSystem | Existing on-demand service | Opt-in inference, missing runtime, model lifecycle and offline checks |
| Installer, recovery and OTA | Planner fixtures and firmware tests | Signed images, offline media, power loss, real A/B rollback, disk identity, encryption, repair and data retention |
| Hardware and SDK | Host tests and virtual devices only | Physical displays, radios, input, power, GPU, printers, accessibility, localization and third-party SDK consumers |

### Performance

#### Native button captions

The SDK shapes a button caption once to choose a font size, center
the line and paint the glyphs. A truncated line still needs another
pass for the ellipsis. The painter keeps no text between frames.
From `rust/` run
`cargo test --locked -p finn-native button_captions_match`.
This compares all pixels with a separate measure-and-draw path at
1×, 1.25× and 2×. It covers a single digit, Latin and Arabic text,
a combining accent, an emoji sequence and empty text. Five widths per
string exercise the fit boundary and narrow buttons.

A separate Linux x86_64 drawing test used grids of 24 keypad captions
and 24 mixed-language labels, with one hovered button, disabled buttons
and alternating widths. For each scale and grid, compare 12 batches of
140 repaints and 18 batches of 320 repaints after 12 warmups per process.
Rotate the order of the previous, selected and alternative implementations
on one logical CPU. The saved grids matched at both scales. The new path
took less time than the previous version in 116 of 120 paired batches.
These medians in microseconds measure a full grid repaint.

| Grid | 1× previous | 1× updated | 2× previous | 2× updated |
| --- | ---: | ---: | ---: | ---: |
| Keypad | 176.6 | 130.8 | 447.8 | 381.1 |
| Mixed labels | 704.3 | 361.8 | 1022.5 | 705.3 |

For the full Calculator window, alternate the previous release build
(`c7c492c`, same client sources as `58fd121`) and the update on Weston
14.0.2 with Pixman. Move between MC and MR at (34, 184) and (126, 184)
in a 380 × 540 window. Each of eight session pairs per condition used two
warmup moves and eight measured moves per launch. Record the client CPU
clock over 700 ms per move. Sample the interior of each button on every
repaint and compare the complete settled pixels. All 640 moves reached
the reference images.

| Motion | Scale | Client CPU median (ms) | Session pairs using less CPU | Settled median (ms) |
| --- | ---: | ---: | ---: | ---: |
| Standard | 1× | 6.68 → 6.90 | 4/8 | 160.25 → 160.30 |
| Standard | 2× | 23.59 → 23.17 | 3/8 | 160.69 → 160.72 |
| Reduced | 1× | 1.30 → 1.36 | 3/8 | 9.18 → 9.18 |
| Reduced | 2× | 4.52 → 4.43 | 5/8 | 9.22 → 9.22 |

The table pools moves for each median and compares session medians
within pairs. The isolated grid used less drawing time. The complete
app showed no consistent CPU improvement. Check physical presentation
and power separately.

#### Launch after binding the clipboard keyboard

Compare the x86_64 release clients at `3dc736f` and `c7c492c` with
`bench_launch.py` on a single Sway seat at 1× and 2×. Use
`--page appearance` for Settings and `--calculator` for Calculator.
Run each condition twice with the binary arguments reversed the second
time. Each session used two warmup pairs and 30 measured pairs.

In all 240 pairs the updated client held 11 file descriptors at the
first reading, down from 15. Proportional memory fell in 222 pairs.
The median paired savings at 1× and 2× were 74 and 80 KiB in Settings
and 40.5 and 59 KiB in Calculator. At 1× Settings mapped earlier in
42 of 60 pairs by a median of 3.36 ms across all 60. In each other
condition the timing direction changed between sessions. At 2× the
95th percentile in Settings rose from 38.67 to 46.07 ms. All settled
RGB comparisons matched. This run measured startup without a Copy
request. Check first-copy delivery separately.

#### Reusing rounded controls during pointer motion

Repeat the [Appearance pointer test](#small-repaint-requests-during-pointer-motion)
against `176065c`. Both versions include the glyph cache and partial
ABGR8888 repaints. Only the SDK changed between these x86_64 client
builds.

For each condition run eight pairs of new Weston sessions, alternating
which build starts first. Each session has two warmup moves and eight
measured moves. First and last are the times of the first and last
change at the two sampled pixels. PSS is the median paired change in
Settings proportional memory (KiB) after the last move. Read memory
outside the timed interval.

Separately, use the Rust review compositor with an 800×500 window
on a light 1280×832 logical desktop. Alternate between (958, 186)
and (988, 186). Run four pairs per condition, with two warmups and
six measured moves each. Include the pointer request and a wait
of 650 ms at 1× or 820 ms at 2×. Read the JPEG outside the timed
window. All 288 decoded endpoints matched their reference images.

Times are medians in milliseconds, previous → updated. CPU adds the
client and compositor process times. Each Lower column counts pairs
with lower median CPU time after the change. Compare within each
compositor. The input paths and observation windows differ.

| Motion | Weston CPU | Lower | First | Last | PSS | Rust CPU | Lower |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1× standard | 41.9 → 22.4 | 8/8 | 34.3 → 34.3 | 160.3 → 160.4 | +18.0 | 59.3 → 35.1 | 4/4 |
| 1× reduced | 8.5 → 5.0 | 7/8 | 9.2 → 9.2 | 9.2 → 9.2 | +20.0 | 9.7 → 6.5 | 4/4 |
| 2× standard | 84.2 → 46.2 | 8/8 | 34.5 → 34.5 | 161.0 → 160.8 | -58.0 | 124.6 → 73.4 | 4/4 |
| 2× reduced | 17.6 → 9.3 | 8/8 | 34.6 → 9.3 | 34.6 → 9.3 | -36.5 | 18.8 → 12.4 | 4/4 |

Combined CPU time fell in 31 of 32 paired Weston runs. At standard
motion the sampled pixels still changed six times in the median move.
The 95th percentile time to the last change went from 167.1 to
168.7 ms at 1× and from 183.0 to 177.1 ms at 2×. At 2× with reduced
motion the median change came one repaint earlier.

Starting memory differed between the builds. Subtracting each
client's ready PSS from its final PSS before pairing gave 44 KiB
more growth at 1× and 4 KiB more at 2× in both motion settings.
These observations cover the clients and virtual outputs only.

On the Rust review compositor, combined CPU fell in all 16 pairs.
At 2× with standard motion the compositor's own 95th percentile
rose from 30.8 to 41.6 ms. With reduced motion at 2× the compositor
used more CPU in each pair, with a median of 4.1 ms up from 3.6 ms.

The [Sway launch check](#settings-launch-and-memory) used 30
alternating pairs per scale and app, then 30 more starting in the
opposite order. It timed the interval from just before process creation
to Sway's window event, which can precede a complete frame.
All 480 measured launches and 32
warmups closed normally with identical RGB output for both builds
within each condition. The paired columns give the median difference
in map time (updated minus previous) in milliseconds. Each Lower column
counts how often the updated client mapped earlier. The last two columns
show the 95th percentile map times in milliseconds, previous → updated.

| App | Scale | Paired | Lower | Repeat paired | Lower | p95 | Repeat p95 |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Settings | 1× | +1.44 | 10/30 | -0.55 | 16/30 | 35.0 → 41.3 | 47.7 → 42.9 |
| Settings | 2× | -0.54 | 17/30 | +2.61 | 12/30 | 28.2 → 32.1 | 41.7 → 38.6 |
| Calculator | 1× | -1.17 | 17/30 | +1.53 | 14/30 | 30.1 → 28.5 | 33.5 → 29.8 |
| Calculator | 2× | +0.95 | 13/30 | +0.52 | 12/30 | 39.5 → 39.2 | 30.1 → 31.6 |

The paired difference changed sign on repeat in three conditions.
Calculator mapped later at 2× in 35 of 60 pairs. Check this possible
cost on installed systems. CPU time through the 1.5-second sample
had a median paired change of zero in all eight series at 10 ms
resolution. Across the 60 pairs per condition, median paired client
PSS changes were −48 and −28 KiB in Settings and +6 and +8 KiB in
Calculator at 1× and 2×. These warm launches did not show a consistent
startup gain.

#### Window repaints with repeated glyphs

Repeat the pointer test below against `9b234df`. Only tests and docs
changed between that build and `7a5e7f3`. Both versions used partial
ABGR8888 repaints. Each x86_64 build had 64 measured moves per
condition on Weston. Check the client memory counters outside the
timing window. PSS is the paired median change in KiB after the
last move. First and last refer to the two observed pixels on Weston.
The medians in ms compare the earlier and updated clients. CPU adds
the client and compositor clocks. The counts show how often the newer
build had a smaller median CPU time across matched sessions.

In a separate check on the Rust review compositor, run the same page
in an 800×500 window on a light 1280×832 logical desktop. Alternate
between (958, 186) and (988, 186). Use four pairs per condition with
six measured moves after an initial frame and two warmups. Include
the pointer request and wait 650 ms at 1× or 820 ms at 2×. Read the
JPEG after timing. All 288 decoded endpoints matched their references.
The two compositors use different input paths and sampling windows.

| Motion | Weston CPU | Lower | First | Last | PSS | Rust CPU | Lower |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 1× standard | 83.3 → 42.9 | 8/8 | 34.6 → 34.3 | 164.0 → 160.4 | +103.5 | 90.4 → 56.8 | 4/4 |
| 1× reduced | 13.1 → 9.2 | 7/8 | 34.4 → 9.2 | 34.4 → 9.2 | +76.0 | 13.0 → 8.6 | 4/4 |
| 2× standard | 134.9 → 93.2 | 8/8 | 52.9 → 34.7 | 186.0 → 163.5 | 0.0 | 155.6 → 118.5 | 4/4 |
| 2× reduced | 26.6 → 17.1 | 8/8 | 34.5 → 34.5 | 34.5 → 34.5 | +4.5 | 26.3 → 18.5 | 4/4 |

Combined CPU time in Weston fell in 31 of the 32 pairs. With standard
motion at 2×, the median number of visible changes at the sampled
pixels rose from five to six. Reduced motion produced just one change.
At 1× with reduced motion the median first change moved to an earlier
repaint, but the 95th percentile stayed near 36 ms. Neither check
measures physical presentation or whole-system performance.
In the Rust review run all 16 pairs used less combined CPU. The
compositor itself used more CPU in three of four standard-motion
pairs at 2×. Its median rose from 13.4 to 16.0 ms per move.

For the same two SDK builds, run the launch script below in Sway
with 30 alternating pairs per app and scale. All 240 measured
launches and 16 warmups closed normally. Both builds produced one
matching RGB image per condition. The window event can precede a
complete frame. Sample client proportional set size (PSS) 1.5 seconds
after that event. The paired time is the median of the updated map
time minus the previous one within each pair.

| App | Scale | Map time (ms) | Paired time (ms) | Updated earlier | PSS (MiB) |
| --- | --- | ---: | ---: | ---: | ---: |
| Settings | 1× | 22.89 → 21.92 | +0.81 | 14/30 | 8.99 → 9.01 |
| Settings | 2× | 18.16 → 18.55 | +0.16 | 15/30 | 18.90 → 18.92 |
| Calculator | 1× | 14.48 → 13.93 | +0.38 | 13/30 | 7.48 → 7.49 |
| Calculator | 2× | 14.94 → 15.16 | +0.09 | 14/30 | 17.38 → 17.39 |

The updated clients had slightly later paired map times in each row.
Calculator's 2× 95th percentile went from 27.05 to 45.14 ms. Reversing
the starting order in another 30 pairs with two warmup pairs gave
43.83 and 38.04 ms. The updated app mapped earlier in 11 of those
30 pairs and the paired median was 1.07 ms later. All 64 repeat
captures matched the first run. With 30 samples per build, p95 is
the second-slowest observation. Keep the variable tail and small
memory increases in view when evaluating the repaint savings.

#### Small repaint requests during pointer motion

Compare the release client at `1a99587` with the same app and the
updated SDK. Only review tooling and documentation changed between
`1a99587` and `65d88fe`. Use the Appearance page in German with
an 800×540 logical window. On a private Weston 14.0.2 headless output
with Pixman, alternate the pointer between Restore and Minimise at
(718, 20) and (748, 20). At each software repaint, sample the client
surface at (712, 15) and (742, 15). Measure from input dispatch to the
first and last change in those two pixels. Sample the Settings and
Weston process clocks across a 700 ms observation window. Check the
whole RGBA surface after the timed part. Trace the buffer format in
separate runs to keep protocol logging out of the timings. Both
builds used ABGR8888. Count the cursor surface separately. Its
buffers can reuse an earlier application buffer ID at a different
pool offset.

For each scale and motion setting the x86_64 host ran eight pairs of
fresh sessions with each build first four times. Each session had
two warmup moves and eight measured moves. All 640 final frames
matched the reference images, including the 128 warmups. These are
medians in milliseconds over 64 moves per build per row, earlier to
updated. Combined CPU adds both process times for each move before
taking the median.

| Scale | Motion | First change | Last change | Settings CPU | Weston CPU | Combined CPU |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| 1× | Standard | 35.6 → 34.5 | 167.6 → 160.9 | 86.6 → 85.0 | 7.5 → 1.7 | 94.1 → 87.0 |
| 1× | Reduced | 36.0 → 34.5 | 36.0 → 34.5 | 16.1 → 15.8 | 2.2 → 0.6 | 18.4 → 16.5 |
| 2× | Standard | 65.0 → 57.5 | 195.4 → 194.8 | 119.9 → 139.2 | 24.6 → 1.7 | 145.4 → 140.8 |
| 2× | Reduced | 50.7 → 34.7 | 50.7 → 34.7 | 35.0 → 33.6 | 8.1 → 0.7 | 43.3 → 34.2 |

Weston used less CPU in all 32 paired session medians. Combined CPU
fell in 28. At standard 2× Settings used more CPU in all eight pairs
and the median number of observed changes rose from four to five.
At standard 1× it stayed at six. The 95th percentile of the time to
the last change rose from 180.7 to 186.5 ms at 1× and from 237.1 to
239.3 ms at 2×. Reduced motion produced one observed change per move.
Timing on the installed compositors, hardware presentation and power
draw all require separate checks.

For the same two SDK builds, run the launch script below in Sway
with 30 alternating pairs per app and scale. All 240 measured
launches and 16 warmups closed normally. Both builds produced one
matching RGB image per condition. The window event can precede a
complete frame. Sample client proportional set size (PSS) 1.5 seconds
after that event. The paired time is the median of the updated map
time minus the previous one within each pair.

| App | Scale | Map time (ms) | Paired time (ms) | Earlier map | PSS (MiB) |
| --- | --- | ---: | ---: | ---: | ---: |
| Settings | 1× | 29.76 → 30.16 | -0.29 | 16/30 | 8.96 → 9.00 |
| Settings | 2× | 28.84 → 28.76 | -1.05 | 17/30 | 18.95 → 18.90 |
| Calculator | 1× | 23.10 → 21.47 | -1.70 | 19/30 | 7.47 → 7.48 |
| Calculator | 2× | 16.84 → 18.58 | +1.48 | 8/30 | 17.36 → 17.37 |

Calculator's 2× map time rose in 22 of the initial 30 pairs. Its
95th percentile rose from 27.47 to 40.26 ms. A separate repeat
reversed the starting order. With the previous build listed first
the repeat medians were 14.97 and 14.75 ms, and the 95th
percentiles were 24.37 and 35.28 ms. The updated build mapped
earlier in 14 of 30 repeat pairs. The paired median was
0.26 ms later. All 64 repeat launches, including four
warmups, produced the same image as the first run.
The 2× Calculator tail was slower in both series. Repeat with
installed builds before drawing conclusions about startup.

#### Settings launch and memory

Use two release builds on the same Linux machine. The following run
opens the Appearance page with fresh clients and warm caches. It needs
Sway, swaymsg, grim, Python 3 with Pillow and access to the test
processes' Linux memory accounting. Run as a regular user from the
source root so the Qt client can find the bundled fonts.

```sh
for scale in 1 2; do
    python3 rust/native-settings/bench_launch.py \
        build/apps/settings/finn-settings \
        rust/target/release/finn-settings-native \
        "build/settings-launch-${scale}x" --scale "$scale" || break
done
```

Use new output directories. Each run records the executable hashes,
launch order and samples, including warmups. It stores one PNG per
distinct RGB image per build. Inspect the images and local log before
using the summary. Early 2× captures under load could show the first
shorter frame even after the compositor reported the final geometry.

`summary.json` excludes warmups. For each metric it lists medians,
nearest-rank 95th percentiles and maxima for both executables. The
paired median change uses candidate minus baseline **within each
pair**. A negative time means the candidate took less time. The two
group medians can move in a different direction from the paired
median. Check the counts of lower, higher and equal values alongside
the raw `samples.jsonl`. The summary also lists the measured RGB hashes
for each client. Image consistency alone cannot verify the design.

To check a saved run, use the directory passed to the launch script.
Only Python 3.10 or newer and Pillow are needed. The verifier reads
the evidence without starting a display server or running either app.

```sh
python3 -B rust/native-settings/verify_launch.py build/settings-launch-1x \
    --binaries build/apps/settings/finn-settings rust/target/release/finn-settings-native
```

Omit `--binaries` if the original executables are unavailable. This
skips the check against their recorded SHA-256 hashes. Keep the original
builds if you plan to repeat the measurements. The verifier checks the
host metadata, order and number of launches including warmups,
timing and memory values, compositor CPU counters, the size and RGB
hash of every PNG and the measured summary. It requires the client
log but leaves its interpretation to the reader.
A passing check establishes consistency within the saved run.
It cannot establish that the right page appeared or that two builds
offer the same features. Retain the original directory and inspect
every capture and the client log.

Run `python3 -B -m unittest discover -s rust/native-settings -p test_bench_launch.py`
to exercise the pairing rules and test the verifier with altered copies.

The timer starts before process creation and ends when the private
Sway connection receives the new window event for that process.
After 1.5 seconds the runner samples the main process. Proportional
set size (PSS) counts private resident memory and a share of ordinary
shared pages. CPU time includes the interval from startup through that
sample. The runner measures another 1.5 seconds of idle time, takes a
screenshot, closes the window and checks that the process exited.
A zero idle reading can be below the clock's resolution.

On the x86_64 Linux review machine, each scale used 30 measured
launches per client after two warmups. Qt 6.8.2 and the integrated
Rust release came from `8a55da3`. The Qt sources still matched
`8a72b4c`. Sway 1.10.1 used a headless 800×540 logical output and
software rendering. The CPU quota was four cores. The 95th percentile
is the 29th time in ascending order. The other columns are medians.

| Settings | Scale | Window | Window p95 | PSS | CPU time |
| --- | ---: | ---: | ---: | ---: | ---: |
| Qt | 1× | 901.9 ms | 1,192.9 ms | 210.6 MiB | 1,290 ms |
| Rust | 1× | 44.4 ms | 96.7 ms | 8.9 MiB | 70 ms |
| Qt | 2× | 1,125.8 ms | 1,696.3 ms | 370.3 MiB | 1,480 ms |
| Rust | 2× | 39.9 ms | 127.4 ms | 18.8 MiB | 130 ms |

Each build produced one consistent English image at each scale.
Qt warned about missing Devanagari support in Fixel Display and Noto
Sans. The two pages differ. Qt displays the schedule rows immediately
and starts several service probes. Rust opens schedules separately.
A window event can precede the final layout. The higher resolution
Rust run had a slightly lower median but a higher 95th percentile and
higher CPU time. Repeat on installed systems at feature parity before
drawing conclusions about responsiveness or the whole desktop.

#### Calculator launch and memory

Use the same environment and flags with two Calculator binaries.
`--calculator` starts each with no page argument. It cannot be
combined with the Settings option `--page`.

```sh
for scale in 1 2; do
    python3 rust/native-settings/bench_launch.py \
        build/apps/calculator/finn-calculator \
        rust/target/release/finn-calculator-native \
        "build/calculator-launch-${scale}x" --calculator --scale "$scale" || break
done
```

The original runs used this launch procedure with a separate copy of
the runner that omitted the page argument. Both applications showed
Standard mode with zero in the display. The Qt source matched
`8a72b4c` and the Rust build came from `77da285`. These x86_64 Linux
software tests used a four-core quota, an 800×540 logical output,
two warmups and 30 measured launches per build at each scale.
Each pair started both clients, alternating the order. All columns
show medians.

| Scale | Build | Sway window event | PSS | Process CPU | Weston full-size frame |
| --- | --- | ---: | ---: | ---: | ---: |
| 1× | Qt 6.8.2 | 291.0 ms | 62.6 MiB | 340 ms | 280.2 ms |
| 1× | Rust | 24.2 ms | 7.5 MiB | 40 ms | 47.3 ms |
| 2× | Qt 6.8.2 | 440.4 ms | 108.0 MiB | 575 ms | 354.9 ms |
| 2× | Rust | 25.1 ms | 17.3 MiB | 80 ms | 193.7 ms |

The last column comes from a **separate** Weston 14.0.2 test.
An observer timestamped each Pixman repaint before copying pixels.
Timing ran from just before process creation through the first
matching full-size surface. The 128 full-size RGBA frames including
warmups matched each client's own reference. In all 30 measured
Rust launches at 2× a smaller frame appeared first. Its median time
was 112.8 ms. Do not subtract times across compositors or interpret
either as physical presentation latency. The two clients still
differ in layout and features. Repeat these measurements on the
installed system after the rewrite.

#### Drawing a live window

The native SDK prepares the window surface before calling the app.
On a compositor without background blur it fills a rounded canvas.
For the standard radius of 12 logical pixels, the SDK draws all
four corners together in one small temporary image. At 1× the image
is 29×29 pixels. At 2× it is 53×53. With square window corners
the sample is 5×5. A window must be at least as wide as the sample
and taller than it. The SDK keeps the full draw for fractional
scales and unusual outlines. Clear and solid canvases keep their
ordinary fills. The SDK fills one scanline, copies it down the canvas
and then restores the corner pixels.

Calculator uses `window_glass`, which adds a layer over the current
pixels. Unlike the explicit `window_background` reset, it has to
preserve earlier drawing, including direct edits to the pixmap. Before
using the corner image, the SDK checks the entire sample for solid
rows and columns between the corners. It compares all four corners
of the live canvas, every row between them and the center of each
end row with a fresh canvas. A single changed byte keeps the entire
overlay on the original path. A partial overlay, offscreen frame or
unsupported geometry also keeps that path. This adds no retained
surface to the renderer.

Settings uses `window_background` to replace the entire canvas. When
there is room on both sides of a divider, the SDK renders the corner
arcs and divider together. It checks five columns on each side before
repeating solid pixels out to the true divider position. The three
center rows still have to match. Narrow panels retain the wider strip.
The cache key includes the full size and original divider position.
The cache holds only SDK artwork within the original one MiB limit.

Check these paths with
`cargo test --locked --manifest-path rust/Cargo.toml -p finn-native glass::`.
The tests cover direct edits near both corners and through the middle,
stacked overlays, previous frame contents, partial coverage and
fractional geometry. Two release comparisons on x86_64 and emulated
ARM64 tested each target against the full renderer. One checked
1,296 draws across nine scales, including the first background and
a cache hit. The other checked 1,830 size and shape cases near the
corner and 4,096-pixel cutoffs. The pixels matched throughout.

The same comparisons passed with the smaller images. Another 2,016
comparisons per architecture checked the first draw and cache hit near
the panel size limits. The SDK tests change each channel in the five
columns on either side of a test divider. They also change each
channel at 49 positions on the live canvas per scale. The checks
detected all 120 column edits and 392 canvas edits.

On x86_64 and emulated ARM64, both release clients returned frame
callbacks at ten scales from 75% to 300%. After six paired disconnects
on x86_64 and four on ARM64 the Qt compositor still delivered a new
frame. On each architecture, the saved desktop images matched six
schedule frames, eight compact and regular window states, 40 sidebar
frames and 26 gallery frames from earlier builds.

##### Earlier comparison with the full-width canvas strip

For a direct comparison, run the previous optimized Rust clients
(`9f958a5`), the canvas change (`e6b3131`) and the Qt 6.8.2 apps
from `8a72b4c`. Build both Rust revisions with the same command.

```sh
cargo build --release --locked --manifest-path rust/Cargo.toml \
    -p finn-settings-native -p finn-calculator-native \
    --features finn-settings-native/sdk-preferences
```

Record the executable hashes before building the review bundle.
Cargo can replace the binaries in the same target directory. Building
the clients with the compositor and tools also enables more features
of shared dependencies. On this host, `cargo tree` showed extra text,
font and raster support in the bundled SVG renderer. Keep the two
builds separate when comparing launch times or memory use.

Use English Settings on Appearance and the standard Calculator keypad.
On the x86_64 Linux host, a separate Weston 14.0.2 headless Pixman
session for each launch used an 800×540 logical output. Each client
started in a fresh temporary home, with a shared warm cache for the
app study. The clock ran from just before process creation to the first
repaint with a full-size client surface, before copying its pixels.
The 2× Rust clients first showed a smaller surface. The table counts
the later 1600×1080 frame. It excludes display scanout.

At each scale, three warmup rounds preceded 30 measured rounds per
app. Each of the six launch orders occurred five times. Every one
of the 396 frames matched the corresponding full-size RGBA reference.
The Rust versions shared an image and Qt used its own. These clients
differ in features and layout. Use the two Rust columns to judge
the SDK change.

| App | Scale | Qt median | Earlier Rust median | Updated Rust median | Lower than earlier Rust |
| --- | --- | ---: | ---: | ---: | ---: |
| Calculator | 1× | 252.8 ms | 46.0 ms | 36.9 ms | 24/30 |
| Calculator | 2× | 348.9 ms | 192.1 ms | 160.2 ms | 25/30 |
| Settings | 1× | 836.5 ms | 38.2 ms | 38.2 ms | 15/30 |
| Settings | 2× | 1293.7 ms | 199.3 ms | 185.2 ms | 17/30 |

The clearest difference between the Rust builds was in Calculator.
Compared within rounds, its median change was −9.5 ms at 1× and
−30.6 ms at 2×. The Settings differences varied more. Its paired
medians were −0.1 and −7.7 ms, with only 15 and 17 lower readings.
Repeat on installed systems before drawing conclusions for users.

A separate German Settings run used four matched pairs of Weston
sessions for each scale and motion preference. In each session the
pointer moved between two window controls ten times. Ignore the
first two moves. At each repaint, sample two points in the controls.
Measure from input dispatch in the compositor to the first change
and to the last change during a 610 ms interval. Check the entire
settled frame. All 320 settled frames including warmups matched the
corresponding RGBA references.

| Scale | Motion | First change | Last change | Earlier CPU | Updated CPU |
| --- | --- | ---: | ---: | ---: | ---: |
| 1× | Standard | 35.7 ms | 168.7 ms | 80.4 ms | 84.7 ms |
| 1× | Reduced | 36.1 ms | 36.1 ms | 15.7 ms | 15.8 ms |
| 2× | Standard | 69.0 ms | 195.7 ms | 129.8 ms | 126.1 ms |
| 2× | Reduced | 45.2 ms | 45.2 ms | 34.5 ms | 32.1 ms |

The first and last change columns use the updated client. All entries
are medians of 32 movements, with the CPU time from the client process
clock. Standard motion had six changes at the median at 1× and four
at 2×. Reduced motion showed one change per move. The results varied
across sessions, with no consistent CPU improvement. This test measures
two sample points in a virtual session. Physical response time and
sustained frame rate need separate tests.

Run the launch script above to compare the same clients in separate
headless Sway sessions. Each row uses two warmup pairs followed by
30 pairs in alternating order. Values are medians from the named
baseline to the updated Rust client. Compare within a row. The window
event can precede the first complete frame. PSS and accumulated client
CPU time were sampled 1.5 seconds after the event. CPU samples have
10 ms resolution.

| App | Scale | Baseline | Window (ms) | PSS (MiB) | CPU (ms) |
| --- | --- | --- | ---: | ---: | ---: |
| Calculator | 1× | Qt | 296.1 → 20.3 | 62.63 → 7.54 | 335 → 20 |
| Calculator | 1× | Earlier Rust | 25.9 → 20.9 | 7.45 → 7.54 | 40 → 30 |
| Calculator | 2× | Qt | 418.2 → 21.1 | 108.11 → 17.67 | 575 → 45 |
| Calculator | 2× | Earlier Rust | 25.6 → 21.5 | 17.35 → 17.68 | 95 → 50 |
| Settings | 1× | Qt | 863.9 → 28.5 | 210.59 → 9.09 | 1240 → 30 |
| Settings | 1× | Earlier Rust | 30.1 → 30.6 | 9.07 → 9.09 | 40 → 40 |
| Settings | 2× | Qt | 1458.9 → 28.5 | 370.25 → 19.23 | 1855 → 60 |
| Settings | 2× | Earlier Rust | 28.3 → 27.8 | 19.21 → 19.20 | 60 → 65 |

The Sway 1.10.1 run included 512 launches with warmups. Each build
had a single distinct RGB frame per app and scale at the sample
point. The updated Rust client used less proportional memory than
Qt in all 120 measured pairs. These figures cover client processes,
excluding the compositor and external services.

Compared with the earlier Rust build, Calculator's PSS increased in
all 60 pairs. The median paired change was +96 KiB at 1× and +337.5
KiB at 2×. The temporary canvas strip occupies about 91 and 331 KiB
at these sizes. Measuring process memory after launch does not tell
us exactly which allocations account for the difference. For Settings
the paired changes were +4 and −8 KiB, with changes in both directions
at each scale. Keep these memory results alongside the timing data.

##### Drawing the two panels and four corners

At 800×540 logical pixels the original canvas strip held 92,800 bytes
at 1× and 339,200 at 2×. The small corner image holds 3,364 and
11,236 bytes respectively. The saved Settings background for a
250-pixel sidebar now uses a 37×29 or 61×53 pixel allocation. The
corresponding capacities on the review host were 4,292 and 12,932
bytes. These counts exclude the final buffer and allocator overhead.

The first experiment filled the canvas pixel by pixel. It reduced
Calculator memory but took longer to draw cached Settings backgrounds
in all 30 pairs at 2×. The median paired increase was 0.37 ms. We
changed the fill to copy scanlines and included the divider in the
small image. On an 800×540 preallocated surface, the uncached Settings
background then took a median 0.49 ms at 1× and 1.39 ms at 2×. The
earlier Rust build took 1.46 and 4.32 ms. The updated draw was faster
in every pair. Cached draws had mixed results. This release test
included both the initial canvas and the background reset. It rotated
three implementations through all six orders, with three warmup rounds
followed by 30 measured rounds of eight draws each. It checked pixels
against the full renderer outside the timing interval.

We repeated the application tests on the same x86_64 Linux Cloud
host with Qt from `8a72b4c`, Rust from `a4fd117` and Rust with the
revised SDK. The Rust builds used the same application sources and
produced the same complete launch frames. Qt has its own layout
and references. The timings cover warm headless launches with software
rendering. They exclude physical displays, emulated ARM64 and the rest
of the operating system.

The first table gives the median time to a complete frame in Weston.
The last two columns give median changes within pairs relative to
the earlier Rust build. Each column uses 30 measured rounds. In the
first trial each of the six possible orders ran five times. In a
second trial we left out Qt, with each Rust version running first
15 times. All 396 frames in the first trial and all 264 in the repeat
matched the expected pixels, including three warmup rounds per trial.

| App | Scale | Qt | Earlier Rust | Updated Rust | Paired change | Rust-only repeat |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Calculator | 1× | 262.7 ms | 37.7 ms | 36.6 ms | −0.26 ms | +0.09 ms |
| Calculator | 2× | 342.2 ms | 162.7 ms | 160.5 ms | −5.42 ms | −1.20 ms |
| Settings | 1× | 765.8 ms | 37.5 ms | 37.5 ms | −0.49 ms | +0.22 ms |
| Settings | 2× | 1111.5 ms | 160.7 ms | 162.9 ms | +2.25 ms | −0.63 ms |

The updated build reached a full frame before Qt in all 120
measured comparisons. The two Rust builds were much closer. At 2×
Calculator finished sooner in 19 of 30 rounds, then 16 of 30 in
the repeat. Settings finished sooner in 14 rounds, then 16. At
1× both paired medians changed direction in the repeat. These
samples give little evidence of a consistent change in launch speed
from the drawing change alone. At 2× every measured Rust launch
still showed a smaller initial buffer. Measuring that first repaint
would understate the wait for the complete frame.

The next table compares median proportional set size 1.5 seconds after
Sway announced the window. Each baseline had a separate run with two
warmup pairs and 30 measured pairs in alternating order. Read each
arrow within its column. The last two columns compare the two Rust
builds within pairs. Each client had one distinct RGB image per app
and scale throughout the 512 launches.

| App | Scale | Qt → updated (MiB) | Earlier → updated Rust (MiB) | Paired change | Lower |
| --- | --- | ---: | ---: | ---: | ---: |
| Calculator | 1× | 62.63 → 7.47 | 7.56 → 7.47 | −96.5 KiB | 30/30 |
| Calculator | 2× | 108.01 → 17.36 | 17.67 → 17.36 | −319.5 KiB | 30/30 |
| Settings | 1× | 210.58 → 8.97 | 9.09 → 8.96 | −130.0 KiB | 29/30 |
| Settings | 2× | 370.24 → 18.86 | 19.22 → 18.87 | −366.0 KiB | 30/30 |

The updated clients used less proportional memory than their Rust
predecessors in 119 of 120 pairs. Settings used more memory in one
pair at 1×. Allocation sizes for a single surface do not predict
how much memory the allocator or the rest of the process will retain.
The median paired change in client CPU time was zero at the clock's
10 ms resolution for every Rust comparison. The separate 2× Settings
group medians were 60 and 70 ms. Both that difference and the slower
individual launches warrant checks on installed systems.

All 66 Weston and 64 Sway launches of Qt Settings, including warmups,
logged missing OpenType support for script 11 in Fixel Display and
Noto Sans. Their full-size images matched the Qt references. Check
the fonts on the installed desktop. The effect on these timings is
unknown.

The same German Settings hover test covered four matched session
pairs per scale and preference. The 320 settled frames matched their
references. The first and last changes use the updated build. CPU
time comes from the client clock. All entries are medians of the 32
measured movements per client in each row.

| Scale | Motion | First change | Last change | Earlier CPU | Updated CPU |
| --- | --- | ---: | ---: | ---: | ---: |
| 1× | Standard | 35.6 ms | 165.7 ms | 75.0 ms | 74.4 ms |
| 1× | Reduced | 35.3 ms | 35.3 ms | 14.2 ms | 14.4 ms |
| 2× | Standard | 60.0 ms | 186.6 ms | 120.9 ms | 119.6 ms |
| 2× | Reduced | 40.3 ms | 40.3 ms | 29.0 ms | 28.5 ms |

The 2× standard transition showed a median of four changes at the
sample points, down from five. The median time to the last sampled
change rose from 181.7 to 186.6 ms. At 1× both builds showed six
changes. With reduced motion both builds went straight to the final
state at both scales. Four session pairs cannot establish a change
in smoothness. Recheck frame delivery and the slower launches with
the installed compositor, physical displays and GPU drivers.

##### First full frame on a single 2× output

Compare the compact-corner build at `c8c4b6b` with the first buffer
change above. Both are Rust release builds. Each trial started
Calculator and Settings Appearance separately at 1× and 2× on
x86_64 Linux. Use a new private Weston 14.0.2 kiosk with Pixman,
an 800×540 logical display, English, light appearance and reduced
motion for each launch. Each app and scale had three warmup pairs
followed by 30 measured pairs per trial. Each build went first 15
times. The second trial used a fresh build of the same Weston
measurement module and a new cache per app.

Times in milliseconds start immediately before launching the client.
The first repaint with app content can have fewer pixels than the
display area. The first full repaint must match the reference byte
for byte. Take both timestamps after software rendering and before
copying pixels or flipping the output. All 120 measured earlier
launches at 2× first drew the smaller frame. All 120 updated launches
at 2× drew the full frame first. Both builds drew the full frame first
at 1×. First and full times are medians. The 95th percentile uses
the 29th ordered time to full resolution in a group of 30.

| App | Scale | Trial | Earlier first | Earlier full | Updated first and full | Earlier p95 full | Updated p95 full |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Calculator | 2× | 1 | 102.7 | 161.8 | 68.4 | 213.1 | 141.9 |
| Calculator | 2× | 2 | 113.2 | 171.8 | 76.6 | 252.2 | 113.6 |
| Settings | 2× | 1 | 108.6 | 165.5 | 79.9 | 236.6 | 145.6 |
| Settings | 2× | 2 | 128.8 | 192.1 | 89.1 | 349.1 | 132.3 |
| Calculator | 1× | 1 | 36.6 | 36.6 | 37.7 | 41.0 | 54.2 |
| Calculator | 1× | 2 | 37.4 | 37.4 | 37.9 | 53.3 | 53.6 |
| Settings | 1× | 1 | 37.8 | 37.8 | 36.8 | 58.2 | 54.3 |
| Settings | 1× | 2 | 50.1 | 50.1 | 47.5 | 70.0 | 66.9 |

The updated client reached full resolution sooner in every 2×
pair, in both launch orders. In 11 of those 120 pairs, the earlier
build showed some app content sooner. At 1× each build was faster
in 60 pairs. Calculator's 1× 95th percentile rose by 13.2 ms in the
first trial and 0.3 ms in the second. The second trial's 1× Settings
launches were slower overall. Both trials used the same Cloud host.

Pair launches in the same block. A negative difference means the
updated build used less or arrived sooner. The following medians
of paired differences can differ from the changes between group
medians above. The count uses time to full resolution. Sample
client memory and CPU 1.5 s after the full repaint. The CPU clock
includes user and kernel time in 10 ms increments.

| App | Scale | Trial | First Δ (ms) | Full Δ (ms) | Faster full | PSS Δ (KiB) | CPU Δ (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Calculator | 2× | 1 | −34.6 | −94.0 | 30/30 | −14.0 | +20.0 |
| Calculator | 2× | 2 | −33.8 | −90.9 | 30/30 | −6.5 | +30.0 |
| Settings | 2× | 1 | −29.1 | −85.0 | 30/30 | 0.0 | +35.0 |
| Settings | 2× | 2 | −35.9 | −108.0 | 30/30 | −8.0 | +20.0 |
| Calculator | 1× | 1 | −0.1 | −0.1 | 16/30 | +4.0 | 0.0 |
| Calculator | 1× | 2 | +0.2 | +0.2 | 13/30 | −2.0 | 0.0 |
| Settings | 1× | 1 | −0.6 | −0.6 | 18/30 | +22.0 | 0.0 |
| Settings | 1× | 2 | +1.3 | +1.3 | 13/30 | +46.0 | 0.0 |

The 2× median PSS stayed near 14.8 MiB for Calculator and 16.3 MiB
for Settings. The updated apps spent 20–35 ms more CPU time at 2×
in paired medians. Their memory readings give no measure of peak
usage. In a separate trace at both scales, each of 16 launches
attached two buffers for the main window. Across both builds, all
43 repaints matched the reference for the observed buffer size.
At 2× the updated clients attached two full-size buffers with the
same content. The next comparison measures the cost of drawing
those pixels a second time.

This test times the client on a single software display. It does
not measure GPU presentation or input readiness. Keep it separate
from the earlier Qt comparison and the Sway memory samples.
Repeat both applications on installed x86_64 and AArch64 systems
with mixed displays, normal motion and working session services.

##### CPU cost of confirming the first frame

Use the full-size startup from `ec5d9a9` as the immediate baseline.
Compare it to a client that can reuse the first pixels on a quiet
confirmation. Keep `c8c4b6b`, which starts with a smaller buffer
at 2×, as a third control. Launch Calculator and Settings Appearance
in separate headless Weston 14.0.2 kiosk sessions with Pixman at
800×540, in English with Light and reduced motion. Use fresh homes
and a separate shared cache per app in each run.

Start the clock immediately before spawning the client. Record
Weston's first output repaint with a client surface covering the
center and its first repaint with the full buffer dimensions.
These events come after software rendering and before the flip.
At 1.5 seconds after the full-size event, read the application
and Weston process CPU clocks. Subtract Weston's prelaunch reading.
Combine the clock values per launch before calculating differences
or medians. Wait until after sampling to copy and check the settled
pixels. This keeps the copy out of the CPU values.

Run 1 used both scales and run 2 repeated 2×. Each combination of
app, scale and run had three warmup blocks followed by 30 measured
blocks, each containing one launch per build. Use all six orders
five times in each measured set. All 594 launches matched their
settled RGBA reference. The table shows median changes in ms
within a block for reuse minus `ec5d9a9` on Linux x86_64.
The final column counts lower combined CPU values.

| App | Scale | Run | Full repaint | App CPU | Weston CPU | Combined CPU | Lower |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: |
| Calculator | 2× | 1 | −1.1 | −18.6 | +0.3 | −19.3 | 27/30 |
| Settings | 2× | 1 | +4.1 | −22.0 | −0.3 | −23.6 | 23/30 |
| Calculator | 2× | 2 | −3.7 | −18.0 | −1.1 | −21.2 | 23/30 |
| Settings | 2× | 2 | −4.6 | −28.8 | −2.1 | −32.3 | 26/30 |
| Calculator | 1× | 1 | −0.6 | +0.8 | −0.1 | +0.1 | 14/30 |
| Settings | 1× | 1 | +3.3 | +1.7 | +0.1 | +2.1 | 11/30 |

At 2×, reuse saved application CPU time in 108 of 120 matched
launches and combined CPU time in 99. The full-size repaint was
earlier in only 65. Settings went from 4.1 ms later in the first
run to 4.6 ms earlier in the repeat. The first run's 95th percentile
for Calculator full size rose from 118.6 to 155.0 ms. In the repeat
it fell from 132.6 to 121.6 ms. Treat this as an improvement in
CPU cost. The time to first content still varies. At 1× the new
path is inactive. Combined CPU was lower in 25 of 60 comparisons.

Against the original smaller first buffer in `c8c4b6b`, the reuse
build reached full size sooner in 119 of 120 matched 2× launches.
The four paired median changes ranged from −96.8 to −83.0 ms.
First content came sooner in 107 of 120. The paired median change
in combined CPU ranged from −77.4 to −58.1 ms. This comparison
includes the change in initial scale as well as frame reuse.

An earlier attempt stopped during launch 212 when a timing check
failed. Exclude that attempt in full. For both reported runs,
resolve process clock IDs before waiting for the sampling deadline.
Keep the same 10 ms bound for reading the clocks and 100 ms bound
for the complete sample. Recomputing from the raw integer clocks
confirmed all 180 timing and CPU medians. Both runs rejected 36
altered inputs each.

The two process clocks omit any other processes. The observation
window includes startup and runs through the settling interval,
so it lasts longer for a slower launch. These results apply to
warm launches in this software session. Check both physical
architectures before drawing conclusions about installed systems,
first input or display latency.

#### First Settings frame with the earlier canvas strip

On a full native window at 1× or 2×, the SDK can draw the rounded
corners and divider on a shorter surface, then repeat the middle
scanline. It uses the same canvas, path renderer and color tokens as
the full draw. The temporary frame has room for the corner bands
and three middle rows. All three have to agree byte for byte. This
also works with square corners, a compact menu or a full-width detail.
It retains the previous limit of one MiB per renderer.

Keep the full draw for fractional scales. An initial experiment
changed a few pixels on the lower curves at 1.253× and 1.5×. The
SDK also takes the full path for fractional dividers, other radii,
partially covered surfaces, very small windows and dimensions above
4096 physical pixels. Offscreen clients retain their own backgrounds.

In an x86_64 release experiment we varied the physical height from
54 to 4096 at each of 1× and 2× on narrow surfaces. All 8,086 draws
matched. A second sweep varied width over the same range, with
different canvases, dividers, colors and corner styles. Both the
initial draw and the cache hit matched the full frame in every case.
These were separate sweeps of each dimension. On x86_64 and emulated
ARM64 the guarded path matched the full draw in 864 comparisons per
target, covering nine scales including the fractional failures.
Sixteen isolated images with glass, rounded or square corners and
fractional scaling also matched the previous reference on both targets.

The x86_64 release test timed an uncached draw of the canvas,
glass and sidebar divider on a preallocated 800×540 logical surface.
After three warmups it rotated the order of three methods in 42 sets
at each scale and canvas type. Every draw matched the original pixels.
The table compares the original full draw and the new path, including
the SDK's initial canvas draw. The third method deferred that initial
draw and was only an experiment. These numbers exclude text, controls,
process launch and presentation.

| Surface | Scale | Full draw, median | Shortened draw, median |
| --- | --- | ---: | ---: |
| Rounded canvas | 1× | 14.46 ms | 1.10 ms |
| Rounded canvas | 2× | 59.09 ms | 5.54 ms |
| Clear canvas | 1× | 15.80 ms | 0.90 ms |
| Clear canvas | 2× | 55.71 ms | 3.56 ms |

For an end-to-end check, a Weston 14.0.2 observer read the Linux
monotonic clock at the end of a Pixman repaint, before copying any
pixels. We timed from just before process launch to the first repaint
with the expected surface size under the center of the virtual display.
The full-size RGBA buffer had to equal the reference. A control run
using a different hover state as the reference failed as intended.

The test opened Appearance in German with light colors and reduced
motion at 800×540 logical pixels. Each round launched all three Rust
releases on x86_64 with a new process, home and private headless
compositor for each client. Three warmup rounds preceded 30 measured
rounds per scale. Each of the six launch orders ran five times.
The 95th percentile is the 29th sorted sample.

| Scale | Rust release | Median to full size | 95th percentile |
| --- | --- | ---: | ---: |
| 1× | `8a55da3` | 63.3 ms | 113.9 ms |
| 1× | `5a902ab` | 61.4 ms | 73.9 ms |
| 1× | Shortened draw | 38.6 ms | 51.0 ms |
| 2× | `8a55da3` | 254.2 ms | 372.2 ms |
| 2× | `5a902ab` | 262.3 ms | 385.1 ms |
| 2× | Shortened draw | 176.1 ms | 320.9 ms |

The new version reached full size sooner than `5a902ab` in 29 of
30 rounds at 1× and 25 at 2×. All 198 trials including warmups
matched the references. Every measured 2× trial showed a smaller
surface first. For example, with the new build the median time
to any client surface was 116.3 ms at 2×. Keep these software
repaint times separate from Sway window events, physical display
latency and readiness to accept input.

A separate x86_64 comparison repeated the pointer test below
with `8a55da3` and the new build. Both builds produced the expected
RGBA buffers on all 768 movements. The median client CPU cost per
checked update fell from 35.9 to 14.8 ms at 1× and from 119.6 to
35.8 ms at 2×. It fell in all eight pairs at each scale. This comparison
includes the earlier background reuse change. It cannot isolate the
effect of the first draw on later paints.

A shorter comparison between `5a902ab` and the new release on
emulated ARM64 matched 48 movements. It used only two pairs per
scale. The median CPU cost fell at 1× and rose at 2×. Do not
extrapolate the emulated times to hardware.

In the Sway comparison, the two releases from the pointer test
opened Appearance in English using default preferences. We ran two
warmups and 30 measured launches per client at each scale, alternating
order. The table gives medians except for the window event's 95th
percentile. Process CPU and proportional set size (PSS) were sampled
1.5 seconds after that event. Every measured screenshot matched the
original release at its scale.

| Scale | Release | Window event | 95th percentile | Process CPU | PSS |
| --- | --- | ---: | ---: | ---: | ---: |
| 1× | `8a55da3` | 42.5 ms | 67.1 ms | 70 ms | 8.91 MiB |
| 1× | Shortened draw | 29.4 ms | 49.2 ms | 40 ms | 9.19 MiB |
| 2× | `8a55da3` | 41.1 ms | 64.0 ms | 140 ms | 18.81 MiB |
| 2× | Shortened draw | 27.1 ms | 46.1 ms | 60 ms | 19.53 MiB |

The new window event arrived sooner in 27 of 30 pairs at 1× and
28 at 2×. Memory use increased in every pair. Median PSS rose by
282 KiB at 1× and 732 KiB at 2×. A window event alone does not
establish when the full-size frame reached the display.

Both architectures passed 163 SDK tests and 317 Settings tests.
The frozen SDK passed all 163 tests. Both the default Settings build
and the one using the previous SDK pin passed 129. The host suite
passed 610 and skipped 32. All 123 images for accents, contrast,
translations, sound and interfaces matched the earlier release on
each target and matched across targets. Avatar samples, interface
requests and 14 audio actions matched. The number of passive audio
reads varied. Eight RGBA images of compact navigation and appearance
changes also matched the previous release on each target.

The packaged x86_64 release passed the Qt 6.8.2 check at all ten
live scales from 75% to 300% with Settings and Calculator. On emulated
ARM64 the first run timed out under build and test load before the
first Settings submission and Calculator callback. With the builds
finished, the same clients passed all ten scales within the unchanged
timeout. A fresh client received a callback after six paired disconnects
on x86_64 and four on emulated ARM64. This leaves installed compositor
behavior and GPU presentation open.

#### Reusing the temporary window pixels

At 1× and 2× the renderer can keep the temporary drawing's allocation.
It moves the lower corners over the two extra check rows after
verifying all three middle rows. If the allocation exceeds one MiB
it copies only the rows that fit the budget. On a full frame it still
takes a separate copy so the application can present the original
pixels. The cached image contains no text, controls or app content.

A retained strip has room for two unused rows. At 800×540 logical
pixels and the standard corner radius the earlier full-width strip
held 92,800 bytes at 1× and 339,200 at 2×. An isolated trial that
allocated a 2× frame directly showed a median increase of 12 KiB in
memory growth. The same
test starting at 1× before changing to 2× saved 400 KiB. These
paired differences measure a short allocation sequence in a separate
test process. Initial size and allocator history matter.

Two integrated x86_64 releases opened Appearance in English at
800×540 logical pixels on private Sway 1.10.1 software outputs. Each
scale had two warmups per client and 30 measured pairs, alternating
which client launched first. Main process proportional set size
(PSS) was sampled 1.5 seconds after the window event. Each scale
produced one RGB image across all trials and both builds.

| Scale | Median PSS at `bf8e3cc` | Median PSS with reuse | Median saving within pairs |
| --- | ---: | ---: | ---: |
| 1× | 9,426 KiB | 9,308 KiB | 118 KiB |
| 2× | 20,010 KiB | 19,682 KiB | 334 KiB |

PSS was lower with reuse in all 60 measured pairs. The median of
the paired differences can differ from the difference between the
two medians. This recovers part of the memory cost of keeping the
rows. Median CPU time remained 40 ms at 1× and 70 ms at 2×. The
window event came sooner in 16 pairs at 1× and 13 at 2×.

The separate Weston 14.0.2 test repeated the German Appearance
comparison with three Rust builds. Each run rotated the launch order
as above. The second run exchanged the positions of `77da285` and
the new build. The table compares the new build with its immediate
predecessor. Each median covers 30 launches. The last column counts
rounds in which the new full-size repaint arrived sooner.

| Scale | Run | `bf8e3cc` | With reuse | Earlier |
| --- | ---: | ---: | ---: | ---: |
| 1× | 1 | 36.6 ms | 38.9 ms | 9/30 |
| 1× | 2 | 37.5 ms | 37.9 ms | 12/30 |
| 2× | 1 | 160.0 ms | 161.1 ms | 15/30 |
| 2× | 2 | 159.6 ms | 156.0 ms | 20/30 |

All 396 full-size RGBA images matched, including warmups. At 2×
every measured launch showed the smaller surface first. Across the
60 measured pairs per scale the median paired change was 0.97 ms
later at 1× and 3.02 ms sooner at 2×. This is a memory saving with
a small measured 1× timing cost on this host.

During the first pointer comparison on x86_64, the private Weston
14.0.2 server exited with SIGSEGV on the third client. The updated
client had shown its initial view and then reported a broken pipe at
the first hover. We retained the incomplete run and excluded it from
the timing summary. There was no stack trace. This server used the
headless Pixman backend, kiosk shell and a test input module. Its
failure and the earlier crash of the installed ARM64 compositor have
no established link.

A repeat with the same executables and harness completed eight
pairs per scale. A second run reversed the starting order and
completed twelve more. All 1,920 measured updates matched the
reference pixels. Median per-process CPU time per update went
from 15.82 ms to 15.45 ms at 1× and from 36.26 ms to 34.28 ms at
2×. The new build used less CPU in 11 of 20 pairs at 1× and 12 at
2×. The direction reversed between runs. Another 24 fresh starts
with Wayland tracing at 1× matched 48 hover states and ended cleanly.
Keep the isolated failure open for follow-up.

The first draw and a redraw again matched the full path in all 864
comparisons on each of x86_64 and emulated ARM64. The native releases
matched all 123 feature captures and eight navigation and theme frames
per target. All 12 Assistant and Compatibility views and 24 simulated
service states matched too. Both targets passed 164 SDK tests and 321
Settings tests. The frozen SDK passed 164 and the default and pinned
Settings builds passed 129 each. The host suite passed 610 and skipped
32. On Qt 6.8.2 both clients received callbacks at all ten live scales
from 75% to 300%. Qt delivered another frame after six paired
disconnects on packaged x86_64 and four on emulated ARM64.
These are software renderer checks. Installed tests remain open.

#### Renderer and earlier window checks

- [x] At `5a902ab`, integrated Settings reuses the last plain window background.
  The SDK keeps the corner rows and one interior row only when every
  interior row matches byte for byte. It allows at most 1 MiB of saved
  pixels per renderer. At 800×540 with rounded corners this took
  86,400 bytes at 1× and 326,400 bytes at 2×. A different size, scale,
  radius, backing surface, color scheme, contrast setting or sidebar
  boundary requires a new drawing. Compact navigation has a single
  layer and the compact detail view has two. On a miss the renderer
  rebuilds the background from the SDK canvas, so earlier application
  content cannot enter the saved rows. Offscreen frames and clients
  that use `window_glass` still paint over the caller's artwork.

  A release test painted the canvas, both glass layers, four cards
  with labels and eight sidebar rows. With the fallback canvas at
  800×540 the median time per sample fell from 24.0 to 9.4 ms at 1×
  and 68.6 to 17.0 ms at 2× on x86_64. On emulated ARM64 it fell from
  116.3 to 60.0 ms and 308.1 to 102.4 ms respectively. Each case had
  two warmups, then 30 x86_64 or 12 emulated pairs in alternating
  order. Every draw matched its control. Sixteen reference images
  also matched between targets, including fractional scales and
  square corners. This test excludes presentation and application
  startup.

  In the running x86_64 Settings client, a private Weston 14.0.2
  seat moved the pointer between the expand and minimize controls
  on Appearance. Reduced motion was on. Each trial checked both
  hover images, warmed up with four more moves and measured 24 moves.
  Each move had to produce the matching RGBA buffer before the next.
  Across eight pairs of release processes with alternating order,
  median client CPU time per update fell from 39.8 to 18.7 ms at 1×
  and from 124.7 to 39.8 ms at 2×. These are per-process CPU times
  divided by the number of checked updates. Capture and display time
  are excluded. A shorter emulated ARM64 check matched the pixels but
  varied too widely to estimate device performance.

  The repaint test compared the integrated release from `8a55da3`
  with the updated client. We also repeated the launch check above
  with those two Rust builds, 30 launches per client and scale after
  warmups. All of the measured English screenshots matched the earlier
  Rust output at each scale.
  At 1× the median window event rose from 44.6 to 48.5 ms and
  the 95th percentile from 58.8 to 71.2 ms. At 2× the median rose
  from 42.0 to 44.2 ms and the 95th percentile from 57.7 to 91.2 ms.
  The updated client was slower in 18 of 30 pairs at 1× and 19
  at 2×. Median PSS rose by 78 and 356 KiB respectively. Reuse
  reduces CPU cost on repeated paints. This run shows no startup
  improvement. Across 42 sets of three isolated x86_64
  draws per case, the first uncached fallback draw added a median
  1.5 ms at 1× and 1.1 ms at 2× within each set. We rotated the
  order of the three paths. Skipping the first rounded canvas
  draw had mixed results. These measurements alone
  cannot explain the slower launches.

  Both targets passed all 162 SDK and 317 integrated Settings tests.
  The SDK also passed its 162 tests in a separate frozen checkout.
  Default and pinned Settings builds passed 129 tests each. The host
  suite passed 610 and skipped 32. All 123 images for accents, contrast,
  language changes, audio controls and network interfaces matched the
  earlier client on each target and matched across architectures.
  The avatar samples, 14 audio actions and interface requests matched.
  The count of passive audio reads varied.

  On private Weston seats, both targets matched the previous eight
  RGBA images for 2× compact navigation and 1× scheme and contrast
  changes. Wait for the expected image before sending input. Fixed
  delays on the previous ARM64 client could still show the initial
  1× buffer or a pending change. With the packaged x86_64 clients
  and with the emulated ARM64 releases, Qt 6.8.2 delivered callbacks
  to both Settings and Calculator at all ten live scales. A new client
  also drew after six and four paired disconnects respectively. These
  software tests leave GPU presentation and the installed crash open.

- [x] The native renderer keeps the last small, tinted drawing of each
  bundled icon. It matches the actual SVG scale and the resolved ink,
  including opacity. This keeps fractional sizes with the same rounded
  bounds distinct. Changing the profile replaces the artwork and its
  saved drawing together. A drawing larger than 64 physical pixels on
  either side is temporary. Each saved drawing uses at most 16 KiB for
  pixels. Direct full-color SVG rendering is unchanged.

  Across eight pairs of release runs with alternating order at 75%,
  100%, 125% and 200%, median paint time for a set of 14 mixed icons
  fell by 29–46% on x86_64 and 21–35% on emulated ARM64. Nine sound
  and battery symbols took 77–89% and 41–73% less time respectively.
  These measurements cover the draw calls after six warmups. Changing
  the tint on every frame had mixed results, including a 12% slowdown
  at 125% on emulated ARM64. All 36 raw RGBA samples per target
  matched the previous renderer and each other across architectures.

  All 159 SDK tests passed on each target and in the frozen SDK
  checkout. The host suite passed 610 tests and skipped 32. In the
  native Settings review, all eight avatar samples and all 85 accent,
  contrast, translation and sound frames matched the earlier clients
  on each target. The 31 folder frames matched on ARM64. One x86_64
  capture differed in the hover fill under the pointer. Both Sway
  runs passed after repeating an ARM64 run that captured the floating
  Calculator during a resize.

- [x] The SDK reuses at most two OpenType plans per renderer for Fixel
  Display Regular. They cover left-to-right Latin and runs without an
  inferred script, such as numbers. A language tag, a different script
  or direction, or a fallback face still gets an independent plan.
  These slots retain no input text. They add 496 bytes to the renderer
  on both review targets before the plans allocate their own tables.

  Compared with `47e7702`, measuring 32 English, German, Turkish and
  numeric labels took a median of 0.084–0.085 ms instead of 0.217–0.218 ms
  on x86_64 and 1.03–1.17 ms instead of 3.09–3.28 ms on emulated AArch64.
  Two Linux release runs alternated build order over four pairs each.
  At each scale, each build had three warm-ups followed by 33 samples
  per pair in the first run and 41 in the second on x86_64. Under
  emulation the corresponding counts were 9 and 11.
  Widths were pooled across scales. A second batch used 16 mixed-script
  and emoji labels. Both batches kept identical width totals and RGBA
  output at 1×, 1.25× and 2×, including truncation. Results for clearing
  the surface, measuring and painting varied. For example, the first
  2× emulated UI batch took 6% longer and the repeat took 7% less time.
  These timings do not measure hardware frame latency.

  On each target all 157 SDK tests passed, including the optional font
  and Unicode suites. The 23 translation captures and 14 Keyboard and
  Privacy touch captures matched their earlier versions. Qt 6.8.2
  delivered callbacks at ten scales and after four pairs of clients
  disconnected. The independent clipboard and Sway checks passed on
  repeat. Under emulation an earlier clipboard check exceeded the focus
  cancellation deadline. One Sway run compared Undo with a stale search
  selection. Another captured the intermediate `7×` while the independent
  reader already had the result `21`. Do not use those frames as references.

- [x] Compared the new pixel copy paths with `de5666f` using Settings
  `--page=appearance`, light colors and reduced motion on the private
  Rust compositor (ARGB). Each release had one warm-up and 30 measured
  window cycles with `tests/bench-native-windows.py`. MCP median map
  times went from 82.00 to 81.91 ms on x86_64 and from 735.86 to
  730.85 ms on emulated AArch64. Maxima went from 164.29 to 83.63 ms
  and 1381.73 to 830.03 ms respectively. The 80 ms sampling interval
  limits precision. The faster [copy loop](#buffer-copy-cost) does
  not establish a launch speedup. Each client kept 16 descriptors and
  steady RSS for 20 idle seconds (10,352 and 10,404 KiB on x86_64,
  37,004 and 37,140 KiB under emulation). At every sampled close the
  server returned to five descriptors. Its RSS with the new clients
  stayed at 21,432 KiB and 36,448 KiB respectively.

- [x] Compared General before and after adding the saved layout in
  `6b1ed8f`. The release builds opened `--page=general` with US Dvorak
  saved, using the same private software compositor per architecture.
  Each had one warm-up and 30 measured maximize, restore, minimize,
  refocus and close cycles with `tests/bench-native-windows.py`. MCP
  median time to observe the map went from 81.76 to 81.52 ms on x86_64
  and 567.17 to 566.35 ms on emulated AArch64. Maxima went from 85.15
  to 83.38 ms and 650.48 to 649.95 ms respectively. These small
  differences do not establish a speedup. Client RSS held at 10,180
  and 10,256 KiB on x86_64 and 37,136 and 37,104 KiB under emulation
  during the 20-second idle samples. Each client kept 16 descriptors.
  Every sampled close restored the original pixels and five server
  descriptors. In the earlier x86_64 run, server RSS grew by 4,160 KiB
  by cycle five. All four runs were flat from cycle five through 30.

- [x] The mixed-direction SDK change was compared with `e2fd467` on a
  private Linux software compositor. Each release ran one warm-up and
  30 Settings window cycles per target. MCP median time to observe a
  mapped window went from 81.66 to 81.72 ms on x86_64 and 567.10 to
  569.37 ms on emulated AArch64. The maxima were 84.93 and 88.87 ms
  on x86_64 and 818.41 and 831.69 ms under emulation. In both runs,
  the compositor returned to five descriptors and the original pixels
  at every sampled close. Server RSS changed by 0 KiB and 16 KiB
  respectively between warm-up and final close. Client RSS was stable
  over the 20-second idle sample. These timings include MCP observation.
  They do not establish hardware frame latency.

- [x] On x86_64 Linux, `tests/bench-native-windows.py` with the release
  Display review at `aaa0f5b` completed 30 measured window cycles after
  warm-up. The median map observation was 82.72 ms and the maximum 84.96 ms,
  including the 80 ms observation interval. At every fifth close the server
  held 25,728 KiB RSS and five descriptors and restored the original
  wallpaper. During a 20-second idle interval the server used 0.03 CPU
  seconds and the client used less than one measured tick. These virtual
  output samples do not measure physical presentation latency.

- [x] Run `FINN_RENDER_CHECKS=1 tests/bench-rust-render.sh 89bcde3` for
  differential pixel and cache checks, then omit the environment variable
  for timings. On the ARM64 Mac, cached Settings composition fell from
  6.602 to 1.498 ms median at 1×. Maximized 2× fell from 69.245 to
  15.008 ms. Scaled animation fell from 8.525 to 2.933 ms. These are CPU
  benchmarks with synthetic frames. A separate ARM guest debug run during
  a concurrent full build observed a 384 ms median map time, 27,724 KiB
  server RSS and five descriptors after 30 closes. Repeat under idle load.

`tests/bench-rust-glass.sh 2be9c33` compares identical inputs with 15 interleaved rounds. On the ARM64 development Mac under concurrent VM load, the 1080p scene to 800×600 panel test at 0.9 opacity measured 5.102 ms baseline and 1.269 ms optimized (median, 4.02×). This measures CPU work. Full desktop frame timings, animation latency, leak checks and long-running memory growth are open.

## Earlier checkpoint (historical)

The installed desktop at the first checkpoint was the shipping Qt shell.
The original review plan included Desktop, Home, Search and Control Center.
The current review brief at the top supersedes the old design access step.
Check contributor claims before editing. Compare the wallpaper, four dock
groups, icon sizes, insets, blur and shadows at 1280×832 before polishing
more app pages. Preserve the click-through mask and live dock targets.
The standalone System UI checkout predates the current shell publisher.
Do not overwrite its diverging implementation with the integration copy.

- [x] Local FinnOS commits through `57f2b26`, SDK through `f05d71d`. The latter extends the SDK revision used in the two standalone app checks. All four branches are local. Current published pins and registry remain intact.
- [x] Host lint, ISO tree checks and unit suite passed. Host Python run before the last display regression test had 597 passes and 40 skips. The targeted display rerun had two passes and one skip. Ten Rust packages passed 96 host tests. The full host workspace lacks GTK development libraries.
- [x] ARM builder reached the installed desktop at 1440×900. The setup wizard reached networking and reported NetworkManager unavailable. The installed first-boot helper completed provisioning of the disposable review account. Verify a fully interactive setup separately. The setup wrapper reported a trailing shell parse error after deployment while the file was being edited. The saved script passes bash syntax checking. Repeat from a fresh instance.
- [x] ARM locked Rust workspace passed 242 tests with one interactive terminal test ignored. The upstream [CI run](https://github.com/Finn-Technologies/FinnOS/actions/runs/51603206408) pertains to the base commit only. No branch CI or release was triggered.
- [x] The separate Wayland client run at 1280×832 covered hover, press, search focus, missing audio, missing broker, compact layout, dark theme and calculator input. RSS was unchanged over 20 idle seconds at 12,196 KiB for Settings and 8,568 KiB for Calculator. The short sample cannot establish leak freedom.
- [x] On the FinnOS desktop, MCP observed native About, Sound, maximize, restore, minimize, refocus and the Display handoff. The private probe raised a QML TypeError before `e23f3d5`. After the rebuild, Display opened without that error. After `57f2b26` the signed-in shell successfully replaced the setup account's dock and blur files.
- [ ] MCP observed all 12 registry applications opening windows. The compositor crashed once near the end of the sweep and restarted. The first run logged a GPU adapter failure. Elaris opened on its own afterward. Investigate the ARM core with `sudo coredumpctl info 23865`. The initial backtrace was inconclusive. MCP Alt+F4 did not reliably close windows. Retest each window individually with its close control. Recheck missing fonts, automount and networking services.
- [x] Resumed the x86_64 builder in the continuation. Its current test checkout is `~/glass/rust`.
- [ ] The ARM instance is `finnos-review-arm`. The disposable account is `review`. Its local credential is stored with mode 0600 under the instance directory, outside Git. Once signed in, run `limactl shell --workdir / finnos-review-arm sudo -Hu review env XDG_RUNTIME_DIR=/run/user/1001 /usr/local/bin/finn-mcp`. The independent native binaries in /usr/local/bin are named finn-settings-native and finn-calculator-native.
- [ ] Screenshots, logs, benchmark and EFI images are local under `build/rust-review/`. Preserve them before cleaning the build. The JPEGs are MCP captures, setup PNGs are framebuffer captures and other PNGs come from the separate Wayland run. None is a full installer ISO.

## Continuation checks

- [x] Bind the test listener before connecting the Wayland client. The x86_64
  builder observed a socket path before the listener was ready and refused
  the first connection. The compositor suite and 15 additional consecutive
  registry, buffer and capture runs passed on each Linux architecture.
- [x] Let xdg clients choose their initial size, place them on buffer commit
  and use the same animated bounds for drawing and hit testing. At 1280×832
  the ARM64 headless compositor reported the native Settings client at
  (240, 166) with an 800×500 buffer. The previous forced size was 853×554.
- [x] Defer wl_surface frame callbacks until a commit and the virtual output
  tick. Tests distinguish callbacks on different surfaces, check callback
  retirement and exercise 1× and 2× buffer sizing. Physical display timing,
  presentation feedback, client shadows and full xdg state remain open.
- [x] Linux native windows use premultiplied ARGB buffers and the
  ext-background-effect-v1 blur capability. The SDK keeps opaque interiors
  with transparent rounded corners on hosts without this extension. On
  ARM64 the Wayland trace shows Settings requesting the region, releasing
  the temporary region, attaching an 800×500 ARGB buffer and receiving the
  committed callback. Both light and dark captures used the Rust compositor.
  Recheck blur during live resizes, fractional scaling and multi-output moves.
- [x] Native hover and press use the shared duration tokens. Check reduced
  motion, reversing transitions, target removal and idle redraw suppression
  with the finn-native tests. The Linux client retains winit's display for
  the lifetime of the two borrowed Wayland handles.
- [x] Exercise the session broker's rejected-UID path with a silent client.
  Previously the x86_64 test sometimes wrote after the broker had already
  denied the peer. The test now requires denial before any request bytes.
  No authorization checks changed.
- [x] Deliver authenticated desktop pointer and key requests to the matching
  Wayland resources. Respect surface input masks, handle minimize and focus,
  and commit maximized or restored bounds after acknowledgement and a matching
  buffer. The virtual keyboard needs xkbcli and supports `--layout` and `--variant`.
  This path exercises the software output only.
- [x] Run the following as a non-root Linux user with xkbcli installed. The
  harness creates its own Wayland display, runtime, login marker and user
  preferences. It writes MCP screenshots and window state for each step.
  Inspect the frames for visual correctness. Distinct images alone cannot
  establish a match to the design.

```sh
(cd rust && cargo build --locked -p finn-comp-rs -p finn-tools-rs \
    --bin finn-comp-rs --bin finn-mcp &&
 cargo build --locked -p finn-settings-native -p finn-calculator-native \
    --features finn-settings-native/sdk-preferences \
    --bin finn-settings-native --bin finn-calculator-native)
python3 tests/check-native-wayland.py rust/target/debug build/native/light
python3 tests/check-native-wayland.py rust/target/debug build/native/dark --dark
```

- [x] Match the Sound list to five 32 px rows with 12 px captions. Keep
  unsupported system sound settings disabled. Verify the default output
  separately from system sounds.
- [x] Restore Calculator memory operations and handle overflow, nested signs
  and multibyte expressions. The display keeps the most recent operand in view.
  The corresponding local branches are Settings at `042d410`, Calculator at
  `1946b7a` and SDK at `524ab42`.


### Standalone Calculator migration

- [x] Replace the standalone GTK front end and Cairo keys with the tested
  Rust library. Both executable names use that library. The generated review
  catalogue uses the standalone binary. Use `cargo test --locked -p finn-calculator`
  inside `rust/` for the parser and client tests.
- [x] Run `tests/check-native-calculator.sh rust/target/debug/finn-calculator build/clipboard`
  from the project root on ARM64. Sway accepted both client widths. An
  independent wl-paste read 14, 81 and the divide-by-zero error from the
  private clipboard. The GTK-free client needs a compositor with Wayland
  data-device support for Copy. No clipboard access is implied by a screenshot.
- [x] Bring up the virtual keyboard before launching Calculator. In one
  emulated AArch64 trace the clipboard listener received the first
  expression and Copy before the application bound its keyboard.
  The test now checks the seat capability before launch and waits for
  keyboard focus before typing. It still requires the result from
  the independent clipboard reader.
- [x] Check the visible state separately from the clipboard using Pillow.
  The clipboard can be current while Sway still shows the preceding frame.
  One emulated ARM64 run returned the divide-by-zero error while the
  captured display still showed 81. The seat test now uses the focused
  window's position to wait for the active History button, the error
  text color and the selection highlight. Only a matching frame is kept
  for each step. The Settings search checks also require the selection
  highlight. A stationary caret can otherwise match several successive
  frames before the selection appears. The exact strings still come
  from `wl-paste`. For the long Hebrew and numeric line the test checks
  both the complete copied text and a full-width selection before
  comparing End, Home and End again. Under emulation a fixed delay
  previously captured a field ending at 16 before it reached 20.
  Before switching to the small tiled output, the seat test waits for
  the search field to clear. It then checks the switch thumb on both
  sides of the click. Window geometry alone can match while the compact
  search panel still covers Mouse & Touchpad.
- [x] The Settings sidebar, Wi-Fi, Bluetooth, Network and its subpages,
  Display including mode choices, both brightness panels, Power, Users,
  Sound output, Language & Keyboard and Compatibility lists handle
  touchpad distances directly in the integrated build. Other paged views use the
  native clients' existing Page Up and Page Down actions for vertical
  wheel steps and accumulated touchpad movement. The SDK ignores
  modified, horizontal and title-bar scrolling. A reversal, interruption
  or pause clears partial movement. Continuous scrolling in the remaining
  paged views and physical input-device checks are still open.
  Pass the native Settings executable as a third argument to
  `tests/check-native-calculator.sh` to include Wi-Fi fixture pages.
  A C11 helper keeps Sway's virtual pointer active and sends wheel and
  finger axis frames. Calculator's wheel and finger results and Settings'
  wheel results matched their keyboard page crops byte for byte on
  x86_64 and emulated AArch64. The host runs Sway and the helper.
- [ ] The older combined desktop preview still provides an editable GTK
  entry with text selection. The installed Qt client has a separate arithmetic
  engine with immediate execution and different operation semantics. Cover both
  paths before removing them. No production registry or component pin changed.

- [x] Repeated equals reuses the outer binary operation with its evaluated
  right operand. Failed entries stay visible without accepting input. In the
  ARM64 Sway run, independent clipboard reads confirmed 7 and then 5 after
  entering 9 minus 2 and pressing equals twice following a division error.

### Buffer copy cost

For the native client, two optimized runs compared the copy loop at
`de5666f` with each new path. The harness interleaved the three
implementations on the same premultiplied pixmap, checked all output
channels, discarded five warm-ups per run and took 61 samples per run.
The table gives the combined median in microseconds for a single copy.

| Target | Frame | Previous ARGB | Packed ARGB | Direct ABGR |
| --- | --- | ---: | ---: | ---: |
| x86_64 | 361×481 | 82.87 | 26.20 | 14.89 |
| x86_64 | 800×500 | 220.92 | 96.45 | 96.51 |
| x86_64 | 1280×832 | 726.78 | 350.78 | 341.00 |
| AArch64 under QEMU | 361×481 | 3610.15 | 247.32 | 30.26 |
| AArch64 under QEMU | 800×500 | 8629.76 | 611.60 | 97.68 |
| AArch64 under QEMU | 1280×832 | 22988.58 | 1766.21 | 298.84 |

The two new paths were effectively tied at 800×500 on this x86_64
host. Emulation magnifies the difference between per-pixel work and
a bulk copy. Repeat on real ARM hardware. These timings omit drawing,
compositing and scanout.

On the ARM64 Linux guest the snapshot microbenchmark against `e375b8c`
measured 0.7600 to 0.0930 ms for 800×500 packed ARGB and 2.7217 to
0.4316 ms for 1280×832. Padded XRGB at 800×500 measured 0.2966 to 0.2826 ms.
These medians cover a cached positional read into a frame. Physical
presentation latency and sustained frame rate still need measurement.

### Window focus

- [x] In the native SDK, moving keyboard focus while holding a control
  cancels its pending click. This covers Tab and Shift+Tab as well as
  navigation handled by an application. Key events that leave focus in
  place do not by themselves cancel a click. The window drag and slider
  handlers keep their own release and cancellation rules.

  In Settings under Sway, holding Standard motion while moving from
  Light to Dark with Right used to save Standard on release. Holding
  the first photo in the picker while pressing Tab also enabled Import
  for that photo. Both reproduced on x86_64 and emulated AArch64.
  The regression in `tests/check-native-calculator.sh` checks that
  navigating back restores the original frame and that the private
  preferences are unchanged.

  In the release build both targets kept the motion setting. With a
  held photo, Right, Tab, Down, Up and Shift+Tab all moved focus without
  selecting a thumbnail on release. Returning to the middle thumbnail
  restored the same pixels. Space and a new click still selected it.
  In a separate check all 144 SDK tests passed against the pinned
  standalone tree.

- [x] Share a single layer, focus and stack ordering between hit testing
  and drawing. Restore the most recently focused visible client after a
  workspace switch, minimize or close. Test a 1,600-surface stack and an
  overlay that passes pointer events through to the active client.
- [x] Use the Wayland harness to launch Settings over Calculator. Click
  the exposed percent key and then the exposed Settings search field.
  Check the active window after each click and after closing Settings.

- [x] SDK buttons follow the two logical pixel outline in
  `src/ui/qml/controls/FinnFocusRing.qml`. A primary button uses a
  thin inner edge in its label color so the ring stays distinct from
  its fill. If a custom accent blends into a normal window surface, the
  outline uses the SDK's on color. The stored accent and hit box stay
  unchanged. Disabled buttons have no ring. The hover-in and press-in
  durations control focus arrival and departure. Reduced motion snaps
  immediately. The scheduler compares the floating-point opacity that
  the renderer uses, including the last step before it goes idle.

  Repeat `--security-editor` in both appearances. It uses Shift+Tab to
  move focus to Save and then Cancel. It checks both rows of the outer
  edge and verifies that the old outline disappeared. The original
  button edge failed this check. Unit tests cover 1×, 1.25× and 2×,
  custom accents, high contrast, disabled controls, interrupted fades,
  window deactivation and the last frame.

  All 48 German 1× and Turkish 2× frame pairs matched across x86_64
  and emulated AArch64. In 360×480 Sway windows, Save lost its ring
  while Calculator had focus and recovered it when Settings regained
  focus. Tab traversal returned to the same pixels. All 11 compact
  captures matched. The offscreen Qt regression also delivered callbacks
  at all ten scales and a fresh frame after 18 paired disconnects on
  x86_64 and eight on emulated AArch64.

### Appearance and scaling

- [x] The native theme, schedule, avatar, keyboard, scale, zoom,
  pointer and wallpaper readers share the desktop rules for spaces in
  settings files. They split at the first `=` and trim ordinary spaces,
  tabs, carriage returns and line feeds around the key and value.
  Other characters stay in the key or value. For example, a key with a
  leading nonbreaking space cannot turn on dark mode. Spaces in a photo
  filename survive. Each reader still validates its own values.
  In a private Wayland session, General originally showed Turkish F
  instead of US International when extra keyboard keys contained
  Unicode spaces. The language editor now leaves those lines intact
  when saving a new layout and variant. On x86_64 and user-mode ARM64,
  the desktop parser and the original Qt General page agreed on all
  17 test profiles. Comparing native windows before and after this
  change at 800×500 corrected seven views across General, Appearance
  and Users. The other 22 matched pixel for pixel on each architecture
  and in the x86_64 review package. These checks use disposable
  settings files and do not change an installed desktop.

- [x] Open Appearance in native Settings and persist the scheme, motion
  preference and accent on a worker thread. The SDK handles invalid
  settings files, concurrent updates from cooperating writers and
  private file permissions. Other clients observe changes on their
  next theme poll. The full Appearance button opens the installed app
  for additional controls.
- [x] The integrated SDK shows both Light and Dark previews in the
  existing scheme row. The reference was FinnOS Qt Settings 6.8.2,
  viewed offscreen under Linux at 800×500 and 360×480. Each preview
  shows a miniature desktop and window with the live accent. Native
  buttons keep their labels, fill, hover and focus feedback. The inner
  outline marks the selection even when the accent matches the card.
  High contrast replaces the gradient with a solid surface. The pinned
  standalone SDK retains the text buttons.

  Within Color scheme or Motion, Left and Right move focus between the
  two options. Home and End go to the first and last. Try Shift+Home
  on the last accent and hold Shift while navigating the two option
  rows. Focus should stay on the same choice. Ctrl+Space and Shift+Space
  must preserve the selection and the settings file. Click or press
  Enter or Space to apply. The accent fixture below also clicks a
  preview, changes motion and checks keyboard restoration, file contents
  and repaint. Use the integrated SDK to run the preview checks.
  On x86_64 and emulated ARM64 the extended fixture produced 54 matching
  capture pairs in German at 1× and Turkish at 2×. In a separate
  360×480 Sway session both targets saved the scheme and motion with
  Space, preserved the accent and kept high contrast through the
  motion changes. Offscreen Qt delivered a fresh frame after 12 paired
  disconnects on x86_64 and eight on emulated ARM64.
- [x] Accent color keeps the four SDK swatches and adds the eight
  preference values offered by the Qt app. The dot marks the active
  color. A custom hex value stays visible even if no swatch matches.
  Tab into the group and use Left, Right, Home or End to preview a name
  and hex value. Click or press Space or Enter to save. At narrow widths
  the two groups occupy separate rows. The SDK defaults remain unchanged.
  Check the generated choices against `apps/settings/ui/SettingsApp.qml`
  with `python3 rust/native-settings/accent_presets.py --check`.
  Run `python3 tests/check-native-wayland.py BIN OUT --accent-fixture .`
  from the integrated checkout. The fixture checks all twelve saves,
  live repaint and navigation without writes in a temporary home.
  Repeat in a fresh directory with `--dark --scale 2`.
  On x86_64 and emulated ARM64, 42 desktop and 32 compact capture pairs
  matched in German and Turkish. Each architecture's twelve files from
  the 360×480 light run also loaded unchanged in Qt 6.8.2 offscreen at
  800×500. The selected theme border used each saved RGB value. Qt
  marked the eight named presets and left the other four unmarked.
  The color rows matched across targets. Other regions differed and
  Qt logged missing script support for some fonts. These checks cover
  software rendering only.
- [x] With the integrated SDK, saving an accent shows a short
  confirmation with the translated preset name or the SDK swatch's
  hex value. It leaves the keyboard focus on the swatch. A failed
  save clears an older confirmation and keeps the error visible.
  The standalone app with the pinned SDK keeps its previous behavior.

  The SDK draws the card below edit menus. It uses the same layer
  compositor as the menus. Hover pauses the 2.8 second timer and
  leaving starts a fresh interval. The initial reveal and exit take
  220 ms. Reopening takes 160 ms. Reduced motion uses a 90 ms fade
  without the 10 px slide. These curves follow two measured cycles
  of FinnToast in offscreen Qt 6.8.2 on Linux. The Rust shadow uses
  three translucent outlines. At 360×480 without a daily schedule the
  card moves down to keep Schedules and Wallpaper readable.

  In private Weston sessions the packaged x86_64 and emulated ARM64
  clients matched in 19 captures each. They covered English, German,
  Turkish, 1× and 2×, hover past the timeout, the exit delay, high
  contrast and a permission failure after a successful save. Wait for
  the first confirmation before attempting the second save. An earlier
  ARM64 trial clicked while the controls were still busy and produced
  no error. The corrected trial required the error in the capture
  and checked the original saved bytes.

  For the twelve swatches, 28 settled frame pairs matched across
  targets, counting the initial and dismissed frames at both scales.
  In the separate accent fixture above, all 16 saves at each scale
  matched. Of 54 timed capture pairs, 35 matched exactly. The other
  19 differed only in the notification area. These virtual outputs
  do not measure device latency.
- [x] After a wallpaper save, native Settings names the target that
  changed. Resetting only the lock picture tells you it now follows
  the desktop. Reset and Move to Trash give separate confirmations.
  Settings waits for the worker to confirm the change. A failed save
  or an unconfirmed move clears any earlier message. Adjusting only
  dimming stays quiet. Refresh clears the last reset message when
  it reloads the gallery.

  With a daily Dark Mode schedule, the normal position covered the
  warning in short windows. Below 552 logical pixels the confirmation
  sits beside the Appearance title. When space is tight it briefly
  replaces just that title. The warning and buttons stay visible.
  The references were the wallpaper actions in the Qt Settings
  controller and the existing FinnOS toast on Linux.

  After Save, Enter reopens Wallpaper or Schedules. If saving fails
  with the draft still open, Enter retries Save. This works when the
  reply arrives before the busy frame and when it arrives later.
  Settings leaves focus alone if you moved it elsewhere. To test both
  paths, run `--wallpaper-editor assets/wallpaper` and `--schedule-editor`
  in separate output directories. Each test creates a second conflict
  in a private home and verifies that the newer file survives. It then
  restores the reviewed values and retries with Enter.

  On the first build, four of 36 packaged Refresh frames still showed
  a previous reset after assignments changed. Run `--photo-trash`
  with `--restore-photo` for the full private recovery check.
  After the fix, all 72 Refresh frames in four recovery runs were
  clear of the old message. Linux tests used German and Turkish on
  packaged x86_64 and emulated ARM64. All 282 window records and
  30 text files matched. Of the paired screenshots, 223 were identical,
  38 differed by at most four color levels in previews and 21 differed
  only in the temporary confirmation. Reset stayed in effect after
  cancelling a separate request to move the picture to Trash.
  All 95 paired captures of the editors and schedule warning matched,
  including high contrast. A fixed delay missed one confirmation under
  load. Wait for the message before comparing it with the idle state.
  The Qt photo drop test also showed why the first frame after a save
  can be too early. Both clients matched once the message was visible.
  These checks used virtual displays. They do not cover installed
  compositors, real wallpaper services or macOS.
- [x] With the integrated SDK, toggle High contrast under Color scheme
  with the pointer, Space or Enter. The SDK follows the FinnUI neutral
  colors, makes glass opaque and strengthens borders. A custom accent
  that blends into a control gets a temporary SDK focus color. The
  saved accent remains available when switching back. Tests cover
  representative text, border and button pairs. Other palettes, assistive
  technology and the installed desktop still need review.
  Run `python3 tests/check-native-wayland.py rust/target/release build/contrast --contrast-fixture`
  and repeat with a fresh directory and `--dark --scale 2`. This
  checks that Settings and Calculator repaint and then restore their
  previous appearance in a private session. The pinned standalone
  Settings build keeps the full Appearance link for this preference.

  Check the focus ring as you move from High contrast through Light
  and Dark and back. The contrast fixture presses Shift+Space on
  each control and checks the contents and modification time of the
  preferences file. Use an active schedule in a disposable profile
  for a second check. Previously, Shift+Space on the opposite theme
  selected it and disabled the schedule. Both settings should now
  survive. Space alone still chooses a manual theme. Also check that
  Shift+Space leaves the accent and reduced motion setting alone.

- [x] With the integrated SDK, open Appearance → Wallpaper. Choose
  Desktop, Lock Screen or Both, then an image and Save. Both clears
  the separate lock wallpaper so it follows future desktop changes.
  Dimming can be saved separately. Escape discards the draft. Refresh
  or F5 reloads the saved preferences after a concurrent change.
  The chooser reads installed and imported WebP, PNG, JPEG and BMP files,
  three per page.
  Each directory is limited to 64 regular images up to 32 MiB each
  from its first 1,024 entries. If the active desktop or lock image
  is outside that listing, the chooser checks its saved absolute
  path against the same regular-file, type and size limits. It does
  not scan the image's parent directory. Opening the chooser shows
  the desktop selection. Switching targets reveals the corresponding
  page when possible. Page Up and Page Down move between pages, and
  Home and End jump to the first and last.

  Use Tab and Shift+Tab between controls. Left and Right move focus
  within a single row of folders, photos, locations or destinations.
  They stop at the ends and skip unreadable photos and a disabled Up
  button. Space chooses the focused item. It also toggles the dimming
  draft or **Show on Lock Screen** in Options. Enter still activates
  the focused control. Save, Apply or Import commits the change.

  In the integrated client, Space also activates enabled buttons for
  paging, Refresh, Add, Your Photos, Options, Preview, Back, Cancel
  and Save (including Apply and Import). Cancel remains available
  while photos load. Shift+Space and Ctrl+Space leave the draft alone.
  Space cannot start a reset, open a photo removal review or confirm
  a removal. To review a photo, press Delete on its tile or Enter on
  its badge. Cancel receives focus first.

  On the previous build, a photo's badge entered the Tab order only
  after a repaint. Six rapid Tabs from the first of three removable
  photos could land on Dim or Options instead of Previous. Eligible
  badges now keep their place in both directions. A hidden badge
  has no pointer target. It appears when its photo or the badge has
  focus or the pointer moves over it.

  To reproduce, use six disposable photos in My Wallpapers. Open the
  gallery, press End and wait for the first tile on page two to gain
  focus. Press Tab six times quickly, then Space. The gallery should
  return to the first page with its first photo focused. Repeat
  slowly and with Enter. The check requires a working GIO Trash
  provider and three eligible photos on the second page.

  Run `--wallpaper-editor assets/wallpaper` for paging and a lock
  screen draft. Preview and Back should keep the draft until Save.
  Run `--photo-trash` to check Space on the badge, confirmation and
  Cancel. The fixture checks the request log and the preference file
  in a temporary home.

  The SDK's `Input::choice_key` takes a range of control IDs in visual
  order. It uses the hit targets registered for the displayed frame.
  Moving focus cancels a held press, and Space returns the selected ID
  through the same path as a click. The gallery keeps photo actions
  separate from their Trash badges. It ignores row keys during loading
  and review, and until the replacement page is presented.

  On x86_64 and emulated AArch64, the Sway keyboard checks matched
  80 frame pairs. At 800×500, Space and a pointer click selected the
  same photo. Changing focus while holding a different photo cancelled
  the press. With an unreadable photo between two valid ones, Right
  skipped it. At 360×480, the English, German and Turkish runs switched
  between Pictures, Downloads and My Wallpapers, stopped before the
  disabled Up button and toggled dimming. Cancelling left the private
  preferences and original photos unchanged. A separate Options run
  in the same review checked Space and Enter while switching themes.

  The `--wallpaper-options` fixture checks a click, Space and Enter
  before resetting the pair. German at 1× and Turkish at 2× produced
  ten matching preference files and 72 of 74 matching frame pairs.
  Two Turkish pairs differed at Cancel and the lock switch during
  focus transitions. In the combined Sway test the switch check
  now waits for the High contrast track and knob before clicking and
  before holding Space. A save may finish before the switch repaints.

  The High contrast track and knob can reach the requested state
  while the pointer highlight is fading. The combined test now takes
  three matching samples of the card at least 120 ms apart. If the
  switch changes position it starts over within the same timeout.
  Replaying 18 sequences from three x86_64 builds reproduced eight
  early frames that the previous check accepted. The test kept the
  settled frames and still timed out with the switch stuck on or off.
  On private Wayland seats, x86_64, emulated ARM64 and the extracted
  x86_64 package matched all 193 reference frames per run. The test
  script changed. The four packaged binaries stayed byte-identical.

  The editor opens a nonblocking file handle without following a final
  symlink. It checks the file identity, type and dimensions before
  passing that handle to an image decoder off the UI thread. Sources are limited
  to 16,384 pixels per side and 67,108,864 pixels in total. The preview fits
  within 384×512 and preserves the original aspect ratio before the
  centered crop. Previews outside the size or time limits and missing tools
  leave the affected images unselectable. Opening the gallery never
  imports or removes a picture. Use full Appearance for other formats
  and additional photo management. The pinned SDK build retains that handoff.
  In 1× light and 2× dark virtual reviews, x86_64 and emulated AArch64
  saved matching preferences. Both builds of the C++ parser read all
  three cases. At 360×480 the gallery comparisons found three pixels
  differing by one blue level. The decoder outputs also varied slightly.
  The `--wallpaper-editor` test also puts custom active files on
  separate pages, changes targets, replaces a previewed file with
  one of the same size and checks that saving requires a fresh preview.
  It generates a 270×480 portrait, checks the colored bands in the
  visible crop and saves a separate lock choice without editing the image.
  In a separate 360×480 Sway review both builds selected and saved that
  portrait for both targets. The only pixel differences in the two
  gallery frames were two blue values in the neighboring stock thumbnail.
- [x] In Appearance → Wallpaper, switch between Desktop and Lock
  Screen. The heading names the **Current** photo even when paging
  away from it. A linked lock screen shows the desktop photo. Both
  shows a shared name only when the two paths agree. If the active
  path is absent from the inspected gallery, the heading omits it.
  Pick a different photo to see **Selected** until Save or Cancel.
  The heading reuses the translated labels and abbreviated gallery
  names. Painting it never opens a file.

  Run `--wallpaper-editor assets/wallpaper` to check the labels
  across targets, Home and End, and an unsaved choice. This check
  caught the old static heading. In English, German and Turkish,
  78 before-and-after x86_64 captures changed only in the heading.
  Across x86_64 and emulated ARM64 all 78 headings matched. Of
  those JPEG pairs, 50 differed inside the photo tiles by at most
  four levels per channel. All 30 additional Sway pairs, including
  the 360×480 views, matched exactly. The packaged x86_64 build
  matched both x86_64 sets. One loaded ARM64 run timed out reopening
  the gallery in German. The full rerun passed with the same timeout.
- [x] In Appearance → Wallpaper, select a picture or change **Dim
  wallpaper in Dark Mode**, then choose **Preview**. The two 16:10
  cards show how the draft affects Desktop and Lock Screen. An
  independent lock screen keeps its photo when the desktop changes,
  even if both originally showed the same file. A linked lock screen
  follows the new desktop. Choosing Both links them. A dimming-only
  draft leaves both assignments alone.

  The preview starts in the current appearance. Choose Light or Dark
  to see the effect on the photos without changing the window theme.
  Left and Right move focus and Space selects the focused sample.
  In the dark sample the lock screen always has a 45% shade. The
  desktop uses it only when dimming is selected. Missing previews
  stay labeled. Back and Escape return to the same gallery draft.
  F5, page keys and Delete have no effect inside Preview. Return to
  the gallery to save a gallery edit.

  Run `--wallpaper-options` with the usual WebP tools and repeat
  with `--dark --scale 2`. Check a dimming-only edit, a pinned lock
  photo, the Light and Dark controls, focus changes and saved files.
  A previous build timed out on the first draft preview. The focus
  check waits for the ring because Light may already be selected.
  The check originally sent only an arrow key and stopped before
  applying the choice. It now checks focus and activation separately.

  On x86_64 and emulated ARM64, all 153 desktop and 156 compact
  preview and options frames matched across English, German and
  Turkish. The extracted x86_64 package also matched the individual
  build in those views and 78 gallery views. Compared with the
  previous x86_64 build, 108 of 111 existing options frames and 51
  of 78 gallery frames were identical. The remaining changes stayed
  inside the Preview button region. Across architectures, 50 of 78
  gallery frames differed inside the photo tiles by at most four
  levels per channel on up to 164 pixels per frame. The C++
  preference readers and serializers on both targets agreed with
  the saved settings in all 155 samples, including the earlier runs.
  The compact fixtures use Sway and solid colours. The full-window
  checks use the headless review compositor. Verify the final result
  on the installed desktop and lock screen separately.

- [x] In Appearance → Wallpaper → Add, select a photo, choose a
  target and select Preview beside Refresh. Preview appears only
  when the selected photo can be imported or applied. It shows the
  proposed desktop and lock photos, including unsaved dimming and
  the effect of applying one picture to both screens. Light and
  Dark here leave the actual window theme alone. Back or Escape
  restores the same folder, page, photo and target. Import still
  makes a private copy. In Your Photos, Apply uses the original.

  The preview uses the tile already on screen. Folder entries and
  earlier pages count towards its position. The unedited screen
  uses the saved assignment in the library, even when both photos
  have the same name or list position. A pending press on the old
  Preview button expires when the file list changes. Returning to
  the picker leaves existing checks for changed files and stale
  preferences in place.

  Run `--bitmap-formats` with Pillow. Check the two colour bands
  in each photo, switch the sample, try F5, Delete and Page Down,
  then use Escape and import the lock photo. Run `--photo-sources`
  with dwebp to preview Desktop, Lock Screen and Both before applying
  the originals. Repeat each in a fresh directory with `--dark --scale 2`.
  The old build timed out on the first import preview. An early
  check used the Sway key spelling `Page_Down`. The FinnOS input
  driver accepts `PageDown`.

  The compact Sway runs covered a file list with a folder before
  the chosen photo, the next page, duplicate names, and a selection
  from Your Photos. Four previews per language left the original
  files, settings and library alone. Across English, German and
  Turkish all 93 captures matched on x86_64 and emulated ARM64.

  In the desktop checks the two-band sample initially extended below
  the shorter Options cards. Sampling the shared part of the photos
  there restored all 153 matches against the previous x86_64 build.
  The bitmap preview still checks both bands. Of 208 existing views
  for bitmaps, Your Photos and folder navigation, 166 matched the
  previous build exactly. The other 42 differed only at the new
  Preview button. The extracted x86_64 package matched 557 desktop
  and 93 compact captures from the individual build. Emulated
  ARM64 matched those same 650 views. Both C++ readers and
  serializers checked 162 settings files, including earlier
  controls. For the compact lock selection, sample the button
  padding so the translated text does not affect the colour check.
  Check the applied photos on the installed desktop and lock screen
  separately. These reviews used Linux without a macOS reference.

- [x] In Appearance → Wallpaper, choose Options to review the saved
  desktop and lock pictures side by side when there is no pending
  gallery change. The controls use the existing Settings preference keys.
  Show on Lock Screen clears the lock override on Save. With the two
  linked, turning it off pins the reviewed desktop file to the lock
  screen. Later desktop changes leave that path alone. Pinning requires
  a readable preview. To choose a different file, return to the gallery.

  In Dark Mode the lock preview always has a 45% shade, even if it
  follows the desktop. The desktop preview follows the saved **Dim
  wallpaper in Dark Mode** setting. Both cards use the original
  thumbnails in Light Mode. The shade is painted over the cropped
  preview with the SDK's dark surface color. It leaves the gallery
  thumbnails, missing-image messages and stored photos unchanged.
  This follows the Settings preview. The Qt compositor separately
  sets its desktop dimming target to 158/255.

  On Linux x86_64 and emulated ARM64, 38 pairs of Sway captures
  matched exactly at 800 and 360 pixels wide, including a narrow
  high-contrast run. Switch themes, link the cards, then change the
  dimming preference externally and refresh. Across these states,
  96 preview center samples matched the original Qt 6.8.2 Settings
  offscreen colors within two levels per RGB channel. Unshaded colors
  matched exactly. Changes from the earlier native captures stayed
  inside the photos. Installed displays and macOS remain untested.

  Reset to Default previews clearing both paths. Undo Reset returns to
  the previous draft. Cancel, Escape and Back discard the options draft.
  Refresh or F5 reloads the gallery. Only Save changes preferences.
  Reset preserves dimming and the photo library and works even after an
  image goes missing. A missing default image has no preview.

  In the original Qt 6.8.2 Settings on Linux x86_64 and emulated ARM64,
  private offscreen runs at 800×1130 checked six saved states. Choosing
  Lock while synced wrote the current desktop path to the lock setting.
  Qt's switch still looked on when the two paths were identical. The
  native switch reports whether the lock follows *future* changes. It
  stays off for an explicit lock path even if the previews match.

  Run `python3 tests/check-native-wayland.py BIN_DIR build/options --wallpaper-options`
  with dwebp and Pillow WebP support. Repeat in a fresh directory with
  `--dark --scale 2`. This uses a temporary home, separate gallery pages,
  a photo outside the library, an intervening preference change and a
  replacement image with the same contents. It checks Cancel, undo,
  recovery, saved paths, dimming and the original files.

  On the first x86_64 and emulated ARM64 comparison all 70 German 1×
  and Turkish 2× frame pairs and ten saved files matched. A disabled Save can mean
  the previous request is still running. The test waits for the Motion
  control on Appearance before opening the gallery again. It also checks
  that Refresh is available before toggling the lock setting. A repeat
  with the revised checks matched 68 of 70 pairs. Two Turkish frames
  differed around button focus. All saved values matched, including
  the extracted x86_64 package.

  With preview shading, the 2× run starts with desktop dimming off,
  changes the preference outside Settings, then checks both cards
  after F5. Across both scales, 72 of 74 frame pairs and all ten
  preference files matched. The two other pairs differed at the
  Cancel focus ring. The extracted x86_64 package matched the direct
  Turkish run in all five saved files and 34 of 37 frames. The same
  ring accounted for the remaining differences.

  The review host lacked the installed wallpaper directory. In 20
  compact Sway pairs both clients kept the default preview unavailable
  when the file was absent. In a separate test build the SDK read the
  three original WebP files from a temporary directory. Both clients
  showed the default image in the two cards after Reset and could
  pin it independently. In the eight additional compact pairs and the
  original 20, differences stayed within the previews at up to two
  levels per RGB channel. Installed outputs still need review.

  Adding two more stock entries exercised a page boundary during
  selection. In 36 further virtual frame pairs, 25 matched and the
  rest differed in previews and one Cancel focus transition. Both
  C++ readers and serializers checked 82 saved preference files
  from these reviews and the gallery, folder and Trash regressions.

  Use separate Cargo targets for test trees with different path headers.
  Reusing a target after the temporary directory test left a test path
  in a later review build. `vm/native-review.sh` checks for the default
  wallpaper path from the current header in the staged Settings binary
  before creating the archive. A fresh build directory also avoids
  carrying over unrelated cached settings that this check cannot detect.
  The check refused both temporary builds and the affected client and
  package. Rebuilding the clients after isolating the cached SDK outputs
  restored their original checksums. The rebuilt review package passed
  both options checks.
- [x] To add a local photo, open Appearance → Wallpaper → Add. Select
  a folder, a preview and the destination, then
  Import. The chosen picture is copied into the user's wallpaper
  library and applied to Desktop, Lock Screen or Both. Cancel, Escape
  or Back returns to the previous gallery draft without copying. F5 or
  Refresh discards both drafts and reloads the library and preferences.

  When the library or Add picker has more than three entries, drag
  the row of thumbnails up to see the next page. Drag down to go
  back. A drag starts after 10 logical pixels. Page changes use
  the same 80-pixel threshold as touchpad scrolling, measured from
  the initial press.
  Returning to the starting point before reaching 80 cancels the
  turn. Each press can turn at most one page, including at the ends
  of the list. Releasing a drag over a folder, picture or × leaves
  it alone. A movement of five pixels still counts as a click.

  On Linux, the Qt 6.8.2 photo picker scrolled its grid 104 pixels
  during a 136-pixel upward drag and stayed in Pictures. The native
  picker keeps the existing layout and loads one page at a time.
  Before this change, dragging up 80 pixels and returning to the
  first thumbnail before release opened its folder or selected its
  wallpaper. The same test now matches Page Down followed by Tab
  in the virtual seat test. Reverse the gesture and compare with
  Page Up followed by Tab. Both tests run before the Qt file drop.

  In separate Sway checks, use ten entries to leave just one on
  page four. Try reversing after 79 pixels, dragging sideways,
  interrupting with a key, pulling past either end, and starting a
  drag on ×. The saved photos and preferences must remain unchanged.
  All 128 new captures matched on x86_64 and emulated AArch64 in
  English at 800×500 light 1× and Turkish at 360×480 dark 2×.
  The library checks ran with and without dwebp. In one earlier
  ARM64 run the first compact capture still showed the wide layout
  during resize. Both older builds matched after settling. Check
  the physical mouse and installed desktop separately.

  A thumbnail press belongs to the visible photo or folder. In an
  earlier private seat run, holding the middle thumbnail across Page
  Down and releasing it selected the next page's middle photo. Holding
  it in Pictures while pressing Escape could instead change the draft
  in the library. Both happened on x86_64 and emulated AArch64.
  Loading a new page or returning from the picker now cancels input
  tied to the old thumbnails, their close buttons and the save action.
  Focus still moves to the first available item after paging and to
  Add on return from the picker.

  In the Sway seat test, the six BMP samples live in a temporary
  Pictures folder. Compare the Tab focus after normal paging with the
  focus after paging while holding a thumbnail. The frames must match.
  A fresh click must enable Import without changing preferences.

  Folder browsing lists one folder at a time, starting with Pictures.
  Pictures, Downloads and Desktop use the literal XDG user directory
  settings under Home, including localized paths. Missing entries use
  the standard folder names.
  Redirected folders, links, hidden entries and disabled places are
  excluded. It never runs the directory configuration as a script.
  The same file count, byte, dimension and preview limits apply as in
  the library. Full Settings retains the general file browser, other
  formats and removal of active copies.

  Import checks the selected file and preferences again before copying.
  It stages a private file in the library and uses a hard link to make
  the completed copy visible without replacing an existing name. Name
  collisions get a numeric suffix, even for equal sizes. This requires
  hard links within the library. A later preference write failure can
  leave the complete copy in the library. Refresh before retrying.
  Run `python3 tests/check-native-wayland.py BIN_DIR build/photos --wallpaper-import`
  with `dwebp` and Pillow WebP support. This tests paging, cancellation,
  unavailable folders, changed sources, stale settings and collisions
  in a temporary home. Repeat with a fresh directory and `--dark --scale 2`.
  The German 1× and Turkish 2× import reviews produced 48 matching
  capture pairs across x86_64 and emulated AArch64. A 360×480 Sway
  review also switched language in place and imported from Downloads.
  Its saved settings matched. Hover and thumbnail pixels varied in
  some compact frames. The C++ settings parser and serializer on both
  targets read all 20 files from these reviews and the gallery rerun.
- [x] In the Linux review build, drag one local photo onto the wallpaper
  gallery. The accent outline follows the drop area. A drop opens the
  picker with just that file selected. Check the preview and target, then
  choose Import or Apply. Escape or Cancel returns to the previous draft.
  The original stays in place. An existing library photo needs no copy.

  The Qt Settings grid calls `importWallpaperFile` with the first URL
  on drop. The native gallery requires confirmation and declines lists
  with several files. It accepts a visible PNG, JPEG, WebP or BMP under
  Home, or a file directly in My Wallpapers. The picker reuses the
  folder checks and the 32 MiB file limit. It opens the selected file
  on a worker without scanning its siblings and rechecks the path and
  file identity before saving.

  The SDK uses a separate Wayland drag offer on the paste device.
  It requests a copy over the target on version 3, reads `text/uri-list`
  only on drop and allows 16 KiB and two seconds for the transfer.
  The target uses surface coordinates including the small-window fit.
  The client decodes the UTF-8 file URL once. Move-only offers and plain
  text do not start a read. Clipboard and primary selection still work
  independently.

  On private Sway seats, a Qt 6.8.2 source dragged `A Göl #1.png` into
  Settings on x86_64 and emulated ARM64. The German 800×500 and 360×480
  reviews and the dark Turkish 2× review changed only the lock photo and
  saved one identical copy. Replacing the source with identical bytes
  in a different file after preview showed a warning and saved nothing.
  All 31 settled frames matched across the two targets. Move-only, text
  and two-file drags left the gallery and settings unchanged.

  With `FINN_TEST_QT=1`, the combined seat check also drags out of the
  target, cancels a selection and confirms an import. The Qt source
  fixes its own size before mapping. The driver consumes motion replies
  before the next input method request. Both releases and the x86_64
  review package passed all 30 checks. All 159 frames matched, including
  150 unchanged from the previous review. See `vm/native-review.sh`
  for prerequisites. Installed desktop and file manager checks remain.

  Returning to Appearance can take less time than showing the save
  confirmation. The combined check now waits for two identical frames
  with text below the buttons before saving `gallery-drop-saved.png`.
  It then waits for that strip to match its initial background in
  `gallery-drop-dismissed.png`. The file check still compares the
  original with the saved bytes.

- [x] The picker also offers Home folder and My Wallpapers. Home is
  opened only by explicit navigation. Up or Backspace returns to the
  parent. Home and the hidden library root are boundaries. Apply reuses
  a library photo without making a second copy.
  A dimming draft and the chosen target survive folder navigation.

  The listing shows up to 64 visible folders in name order before up to
  64 photos, newest first. Each scan examines at most 1,024 entries.
  Directory reads and preview work run off the UI thread. Each descent
  opens a directory relative to its parent without following links.
  Linux enumerates photos through the checked handle using procfs.
  Preview and import reopen the chain and check device and inode at
  every level. A changed ancestor invalidates the selection even if
  a link would still reach the same file.

  The Qt 6.8.2 FinnOS Settings reference ran offscreen on Linux x86_64
  and emulated ARM64 at 800×620. A test driver opened the picker and
  sent pointer clicks for Landscapes, Up, Home, My Wallpapers and Cancel.
  The native layout keeps the three-column gallery, target buttons and
  separate confirmation. It uses two rows for the places and Up so they
  remain visible at 360×480. The integrated SDK uses the original shell
  folder SVG with the focus color. SDK exports without that asset show
  a translated Folder label.

  Run `python3 tests/check-native-wayland.py BIN_DIR build/folders --photo-folders`
  with the same dependencies as `--wallpaper-import`. It checks mixed
  pages, key and pointer navigation, Home and library boundaries,
  cancellation, a redirected parent, private import and reuse.
  The keyboard test reopens a folder with Enter after paging and after
  Backspace. Focus must survive a loading frame without moving away
  from a control the user selected in the meantime.

  Up and Backspace focus the folder just left, even when a new
  listing puts it on another page. The picker matches its path, device
  and inode. If no entry matches, no tile inherits focus. A keyboard
  choice made while the listing loads still takes priority.

  To reproduce the earlier failure, open Winter in the second column,
  press Backspace, then Enter. The first folder, Landscapes, used to
  open instead. The review also clicks Up after adding Beach and Lake,
  reopens Winter, then replaces it with a different directory of the
  same name. Enter must leave the parent open in the last case. All 38
  captures and both saved preference files matched per locale across
  Linux x86_64, its review package and emulated AArch64 on the private
  Rust compositor. This covers English and German at 1× and dark Turkish
  at 2×. The previous 31 captures per locale still match on x86_64.

  Park the pointer over the heading after opening the album and
  returning to Your Photos. After End, check the focus ring along
  the top of the folder, outside the artwork. Otherwise a hover fill
  can outlast the page it belongs to. The 31 captures and two saved
  preference files matched across the old and new icon renderers in
  German at 1× on both targets and in Turkish at 2× on x86_64.
  The new clients matched each other on both targets in both runs.
  The packaged x86_64 German check also matched the direct run.

  German 1× and Turkish 2× reviews of the folder picker matched across
  x86_64 and emulated ARM64 for all 62 screenshots and four preference
  files. The extracted x86_64 bundle matched the German run. In the
  separate 360×480 Sway runs a fixed delay initially let clicks reach
  the preceding screen under load. The repeat checked the displayed
  folder and tile names before sending input. Four of 18 frame pairs
  matched pixel for pixel. In each other pair, at most five pixels
  inside a WebP thumbnail differed, by up to two levels per channel.
  The compact review used the matching architecture's WebP 1.5.0 tools.
  The original `--wallpaper-editor` review also passed. Twelve of its
  23 frame pairs differed by one level in the same 8×8 region at the
  edge of a wallpaper preview.
  After moving the pointer clear of the asynchronously replaced
  Downloads button, all 76 WebP, mixed-format and BMP import frame
  pairs matched. The existing C++ settings reader and serializer on
  both targets round-tripped all 34 saved preference samples from
  these reviews, including the extracted bundle.
- [x] To use an original in place, open Appearance → Wallpaper → Add →
  Your Photos. Pick a preview and choose Desktop, Lock Screen or Both,
  then Apply. Source badges identify My Wallpapers, Downloads and
  Pictures. The original needs to stay at the saved path. Use Import
  in a specific folder to keep a separate copy instead. Up is inactive
  in the combined view. Select any place to return to folder browsing.

  Opening Your Photos scans up to 64 library photos and 32 photos each
  in Downloads, Pictures and its Wallpapers subfolder, newest first
  within each source. It uses the configured Pictures path for the
  subfolder too, including on localized systems. These four listings
  are nonrecursive. Shared paths are listed once. Missing, disabled or
  redirected places are skipped. No directory is created by browsing.
  The same checked directory trail is used for previews and Apply.
  After saving, another program could still move or replace an original.
  The main gallery retains custom active pictures outside these folders.
  F5 returns to the main gallery. Reopen Your Photos for a fresh listing.

  The Qt 6.8.2 reference ran offscreen at 800×1130 on Linux x86_64 and
  emulated ARM64. Pointer clicks selected a Pictures photo for Desktop,
  a library photo for Lock, then a Downloads photo for Desktop. Both
  runs retained the separate lock choice and left the library unchanged.
  Run `python3 tests/check-native-wayland.py BIN_DIR build/sources --photo-sources`
  with dwebp and Pillow WebP support. It checks these choices in localized
  XDG folders, plus paging, Both, dimming, cancellation, a redirected
  parent, a concurrent change and unavailable folders.

  All 94 German 1× and Turkish 2× capture pairs and eight preference
  pairs matched across x86_64 and emulated AArch64. The extracted
  x86_64 package matched the German run. In a separate 360×480 Sway
  check, a fixed delay sent End during loading on ARM64. Waiting for
  the expected tile names before each action produced 14 comparable
  frames per CPU. Four pairs were identical. Differences in the other
  ten were confined to thumbnails, by up to two levels per channel.
  The three Qt choices agreed with all four native runs after mapping
  the localized folder names. Both C++ readers and serializers accepted
  46 preference samples including the Qt reference, the package and
  repeated folder, import and Trash checks.

- [x] To move an inactive library photo to Trash, hover or focus its
  tile in the main gallery and choose ×. Delete on a focused photo
  opens the same review. Check the preview and complete filename.
  Cancel has initial focus. Escape or Back also returns to the gallery.
  Only the separate Move to Trash button submits a request. The visible
  photo must fit the review, including the entire filename. A draft
  selection of another image and pending dimming changes are retained.
  They still need a separate Save.

  For an active photo the first review offers **Reset**. The label
  identifies which wallpaper will change. A separate lock image stays
  in place when only the desktop resets. Resetting only the lock image
  makes it follow the desktop, which can make the desktop photo visible
  before unlock. If both use this photo they return to the default.
  To keep a custom image, cancel and choose a replacement instead.

  Reset checks the reviewed settings, file and library again under the
  preferences lock and reads back the new assignments. It leaves the
  photo in the gallery with keyboard focus. Use × or Delete again to
  review moving it to Trash. Cancel at that point keeps the reset.
  A change to either assignment since the second review blocks the
  move. The Qt controller removes the file before updating active
  paths. The native client keeps these operations separate so a failed
  reset never moves a photo.

  The native client protects both active paths, including aliases.
  Reset matches only explicitly saved paths. The action needs
  a regular user, an available `gio trash` command and a decoded,
  singly linked file directly in My Wallpapers. The user must own the
  file and the directories from Home down to the library, without
  group or other write access. The system collection, external photos
  and picker entries have no removal action.

  On confirmation the native preference directory lock covers a fresh
  read of both active paths, identity checks and the local GIO request.
  Settings checks that the entry disappeared and the open file still
  has a link. It never falls back to deletion or empties the Trash.
  GIO uses a path, so those checks cannot exclude a simultaneous change
  by another process running as the user. Other settings clients may
  ignore the advisory lock. After an uncertain result, check Trash,
  cancel the review and refresh before deciding whether to retry.

  The original Qt 6.8.2 gallery ran offscreen at 800×1130 on Linux
  x86_64 and emulated ARM64. Moving the pointer over the imported
  photo revealed an 18×18 close button. Downloads and Pictures kept
  their previews without that action. The native gallery uses the
  same disc size and adds keyboard access and confirmation.

  Run `python3 tests/check-native-wayland.py BIN_DIR build/trash --photo-trash`
  as a regular user with GIO, dwebp and Pillow WebP support. The test
  supplies its own home, data folder and local Trash. It checks absent
  tools, shared write access, hard links, cancellation, active photos,
  aliases, reset of each assignment and both together, a busy lock,
  permission and assignment changes, file replacement, a redirected
  parent, a refusal and a success exit without a move. The final request uses
  real GIO and verifies the moved bytes and recovery metadata. Check
  the installed desktop's Trash provider and recovery UI separately.

  In isolated Sway sessions at 360×480, x86_64 and emulated ARM64
  used GIO 2.84.4 to move the imported copy, with matching recovery
  paths in German and Turkish. In 12 compact capture pairs only the
  image previews varied, by up to two RGB levels. In the larger
  virtual review, an early comparison caught hover and focus changes
  in progress and a selection from before Refresh. The test now checks
  the tile highlight, focus rings and Save state before comparing.
  All 86 final Trash frame pairs matched at 1× light and 2× dark.
  Both C++ readers and serializers checked 21 saved settings files
  from the Trash, gallery and photo folder regressions.
  The extracted x86_64 package reproduced the German Trash and Turkish
  folder reviews, including the saved preferences.

  The expanded active-photo review produced 192 matching frame pairs
  on x86_64 and emulated ARM64 in German light at 1× and Turkish dark
  at 2×. The 16 records matched, including the reset assignments, GIO
  requests, recovery paths and saved drafts. The extracted x86_64
  package reproduced all 96 German frames and eight records. In the
  separate 360×480 Sway check the first ARM64 run clicked before the
  previews appeared. With a wait for the gallery, both languages
  completed reset, refocus, second review and real GIO move. The 14
  compact frame pairs differed only in previews by up to two RGB levels.
  Across the options, gallery, source and folder regression checks,
  124 of 136 frame pairs matched exactly. The other 12 differed by one
  RGB level inside the default thumbnail, as in earlier reviews. Both
  C++ readers and serializers accepted all 66 settings files from
  the two architectures and the extracted package.

- [x] To check recovery, add `--restore-photo` to `--photo-trash`
  with a new capture directory. This needs dbus-daemon, gdbus,
  gvfsd, the GVfs GIO module and its Trash backend. The test runs
  a separate session bus and starts GVfs without FUSE. The app
  still sends its original request to the local GIO backend.

  Save closes the gallery. Reopen it with only two photos present
  and check `before-restore.jpg`. The test reads the moved photo
  from its Trash URI. It puts a different file at the original
  path and requires GIO to refuse the restore without changing
  either file or the recovery metadata. It sets the other file
  aside and retries without force. Check the bytes, the removal
  of the Trash entry and the saved preferences. After Refresh,
  `restored-gallery.jpg` should show the recovered A Göl photo
  first and the same C Lock wallpaper selected.

  The first run waited for Refresh on the Appearance page after
  Save. Reopening the gallery before recovery fixed the timeout.
  In the German 1× and Turkish dark 2× reviews the original 192
  captures were unchanged. All 196 captures with recovery matched
  between the individual x86_64 release, its extracted package and
  emulated ARM64. All three used GIO 2.84.4 and GVfs 1.57.2 on the
  Linux x86_64 host. Separate tests restored names containing spaces,
  accents, percent signs, # and mixed scripts. A bus warning
  appeared when stopping the private session after the checks passed.
  Repeat through the installed Files and Trash interface separately.

- [x] Review a mixed folder with
  `python3 tests/check-native-wayland.py BIN_DIR build/formats --photo-formats`.
  This requires Pillow with PNG, JPEG and WebP support and both `cwebp`
  and `dwebp`. Repeat with a new directory and `--dark --scale 2`.
  Large or complex static PNGs and 8-bit sequential or progressive
  JPEGs use `cwebp` to resize the image before decoding the preview
  with `dwebp`.
  Each helper has six seconds and a 1 MiB output limit. Header checks
  stop after 1 MiB. WebP only needs `dwebp`. The picker rejects animated
  images, mismatched extensions and malformed headers. Import preserves
  the original bytes and uses a lowercase extension. Check the orientation
  of camera images and the installed image loaders separately.

  German 1× and Turkish 2× reviews saved identical files on x86_64 and
  emulated AArch64. In one run, two of the 52 paired frames differed
  within the just-clicked folder and destination buttons. A repeat
  matched all 26 Turkish frames, including both buttons. Both builds
  showed the missing `cwebp` message in compact Sway, kept the unavailable
  PNG disabled and imported a neighboring WebP. A child exiting with
  status 127 also reports the missing helper. Both C++ readers and
  serializers checked 26 saved settings files from the mixed gallery,
  compact windows and WebP reviews. The packaged x86_64 review passed
  the mixed gallery test.

- [x] Run
  `python3 tests/check-native-wayland.py BIN_DIR build/small --small-png`
  with Pillow. The test supplies an empty search path to Settings.
  Check the palette, RGB and RGBA tiles and the original bytes of
  both private copies. Animated and truncated files must remain
  disabled. Repeat with a new output directory and `--dark --scale 2`.

  Settings can now decode a complete static PNG in the SDK when the
  original is at most 384×512, at most 8 bits per channel and strictly
  smaller than the 1 MiB header limit. The original may include a
  palette, transparency, a background colour, physical dimensions
  and standard colour information. The reader checks the data chunk
  boundaries and the final end marker before taking this path. Files
  with profiles, text metadata or additional chunks after the image
  data still use the external converters. Both paths recheck the
  chosen photo before returning a preview. Import keeps the source
  file intact.

  The Qt 6.8.2 reference and Rust SDK agreed on all 1,601,411 pixels
  in 35 generated photos on x86_64 and emulated AArch64 after alpha
  premultiplication. They also agreed on 6,666 pixels in five small
  images from the checkout. With no converters the previous Settings
  decoder opened none of these files and the updated decoder opened
  all 40 on each target. With converters available three emulated
  requests reached the six-second deadline under concurrent load.
  The same files passed on a separate run with the earlier decoder.

  In the German 1× and Turkish dark 2× reviews, the native x86_64,
  emulated AArch64 and packaged x86_64 clients agreed on all 26
  captured states per configuration. Each review applied an original
  to the lock screen and another to both screens. Two C++ builds
  read and serialized the saved settings. This checks local storage
  and preview behaviour. The installed screens still need review.

  A separate x86_64 benchmark compared the preview code in `ff2d7a5`
  with this change. Both builds used Rust 1.101.0 with size
  optimization and thin LTO. WebP 1.5.0 tools were available. Time
  each call to `preview::decode` on local files with warm caches.
  Sum the durations for each sequential batch. Vary which build
  runs first, giving each ten turns after two warmup pairs.

  The median time for the five boot graphics fell from 207.4 ms to
  0.26 ms. The 35 generated images took 5,477 ms and 26.4 ms
  respectively. These are the medians from the run without concurrent
  test jobs. The updated decoder took less time in all 120 measured
  pairs across three runs, including one with reversed input order
  and concurrent tests. The times include the savings from avoiding
  upscaling and conversion. They exclude startup, drawing, large
  photos and installed desktop performance.

  A second x86_64 check compared `ff2d7a5` with `44ed967` in the
  running Settings client. Start each process in Appearance, wait
  for a stable hover, then time the press on Wallpaper to the first
  Weston software repaint with the entire gallery surface matching
  the reference. Each row lists medians from 20 paired opens at
  each scale, after two warm-up pairs. The 800×540 logical window
  used reduced motion. Each build ran first in ten pairs per group.

  | Three pictures | 1× before | 1× after | 2× before | 2× after |
  | --- | ---: | ---: | ---: | ---: |
  | 384×512 PNG patterns | 273.2 ms | 64.0 ms | 353.5 ms | 111.0 ms |
  | 121×241 PNG patterns | 1,052.0 ms | 62.5 ms | 1,219.3 ms | 103.6 ms |
  | Stock WebP photos | 352.8 ms | 370.9 ms | 532.3 ms | 490.1 ms |

  The larger PNG gallery matched byte for byte and opened sooner in
  39 of 40 pairs. The smaller PNGs differed only within the photos.
  Each PNG gallery previously started three encoders and three
  decoders. Neither was needed afterward. The WebP path still used
  three decoders. Its paired change reversed with launch order.

  The first run lost a Weston process while hovering before a click.
  We excluded that series and retained it separately. All 264 opens
  in the repeat matched the expected frames. A shorter check lost
  another Weston process before a click. Three hover-only checks
  also stopped when the x86_64 Weston 14.0.2 server received signal
  11 during a Pixman repaint. All five exits occurred with the
  earlier build. We have no confirmed cause.

  With Weston's GL renderer and Mesa llvmpipe, all 160 hover visits
  matched the original frames before and after pointer motion. A
  further 12 clicks matched the gallery references across both scales,
  both builds and all three sets of images. These checks contribute
  no timings. Neither software renderer tests physical presentation
  or explains the installed ARM64 compositor failure.

- [x] Settings waits for input or output on the helper pipes when neither
  can make progress. It used to sleep for 10 ms, sometimes repeatedly
  during a single transfer. Once the output closes, finish sending any
  pending input and check the exit status. A helper can close its output
  and still fail. The original deadline and byte limits apply throughout
  the exchange.

  Run the Settings tests filtered to `probe::` with and without
  `sdk-preferences`. The integrated tests cover a helper that fills
  stdout before reading, one that reads everything before answering,
  and one that closes stdout first. Both builds check failed commands,
  excess output, invalid data and timeouts.

  In four alternating pairs of optimized builds on Linux, a 1 MiB
  read from `head` took a median 82.8 ms before and 3.9 ms after on
  x86_64. A 1 MiB round trip through `cat` went from 49.7 to 5.8 ms.
  With the Settings code under AArch64 user emulation and the same
  host utilities, these medians went from 40.7 to 10.9 ms and 31.6 to
  13.9 ms. These samples include starting the child. Each revision ran
  32 times on x86_64 and 16 times on emulated AArch64.

  Resizing the three bundled WebP images with each architecture's
  dwebp 1.5.0 produced identical PNG bytes before and after on that CPU.
  The x86_64 medians fell by 8–15%. The emulated AArch64 medians were
  up to 2% slower. These results do not explain the gallery timeouts
  under heavy load or predict installed performance.

  On the private Wayland output, 24 x86_64 scenarios covered device
  changes, network edits and photos. The packaged client matched the
  development build across 58 frames and eight saved files for wired
  networking, the wallpaper editor and photo formats. On both x86_64
  and emulated AArch64 the 23 editor frames and five saved files matched
  the previous build on the same architecture. This uses fixture devices
  and temporary homes.

- [x] For Windows bitmaps run
  `python3 tests/check-native-wayland.py BIN_DIR build/bitmaps --bitmap-formats`
  with Pillow. Repeat in a fresh directory with `--dark --scale 2`.
  The SDK reads uncompressed 1-, 4- and 8-bit indexed images, 16-bit
  RGB555, 24-bit BGR and 32-bit BGRX with a 40-byte information
  header. It checks palette length, pixel offset, row stride,
  file length and dimensions, then averages colours one scanline
  at a time into the preview.
  Top-down and bottom-up files use the same crop. No external converter
  is needed. The original is copied unchanged. Compression,
  bitfields, extended headers and truncated files remain unavailable.
  For indexed photos the colour table must immediately precede the
  image data. An out-of-range pixel index disables the photo. Padding
  and the unused low bits of a partial byte are ignored. To bound
  decoding work, even a one-bit file must fit the same pixel budget
  as a 24-bit photo in 32 MiB.

  For 16-bit BI_RGB, the high bit is unused. Expand each five-bit
  channel by repeating its three highest bits before downsampling.
  This agrees with Qt 6.8.2 at all 32 levels. Rounding a scaled
  fraction instead changes four levels. RGB565 requires explicit
  masks and remains outside this reader.

  Both x86_64 and emulated ARM64 Qt decoded 28 RGB555 fixtures
  containing 951,100 pixels in total, including every 16-bit word,
  both row orders, nonzero padding and nonintegral scale factors.
  The previous SDK rejected all 28. On each target all 663,650
  Rust preview pixels matched the averaged Qt colours. The first
  comparison script still expected 80 inputs from the indexed test.
  After correcting that count we repeated the check on both targets.

  In Settings the previous build timed out on the last page of
  Pictures. The new build showed the top-down RGB555 photo there,
  returned to the gallery on cancel, and imported a bottom-up
  RGB555 file from Downloads for the lock screen without changing
  its bytes. The final import set an indexed photo for both screens.
  All 52 frames (German light 1× and Turkish dark 2×), window states
  and saved preferences matched the previous build with equivalent
  24-bit colours on x86_64, emulated ARM64 and in the extracted
  x86_64 package. Both C++ readers and serializers accepted all
  16 preference files from these runs, including the controls.

  Qt 6.8.2 decoded all 80 indexed samples on x86_64 and emulated
  AArch64. Before indexed support the SDK declined all 80. The Rust
  preview matched all 119,184 pixels after averaging the Qt reference
  colours. The fixtures include short and full palettes, nonzero
  padding, odd widths, both row orders and downscaling.
  In Settings, replace the first three true-colour fixtures with the
  same two colour bands encoded at 8, 4 and 1 bits. The first page
  must show all three and the next page must keep truncated data and
  a bad palette index disabled. The German light 1× and Turkish dark
  2× runs matched all 52 earlier frames, 52 window records and four
  normalized saves on each target and in the extracted x86_64 package.
  Both C++ readers and serializers accepted all 16 preference files
  including the four from the reference run.

  The Qt 6.8.2 image reader on x86_64 and emulated AArch64 agreed on
  the row order and opaque colour values of eight sample files, including
  32-bit images with different reserved byte values.
  In the first Turkish 2× run one frame still showed focus on Downloads.
  Waiting for the lock target's focus ring gave 52 matching BMP frames
  across the German 1× and Turkish 2× reviews. All 26 German mixed-format
  frames also matched across targets and against the previous x86_64
  release. Both C++ readers and serializers accepted the 16 preference
  files from the final runs, including the extracted x86_64 review bundle.
  Both Qt image readers failed to load a static AVIF that Pillow decoded
  successfully. Neither listed AVIF as supported. Leave that import
  disabled until the installed desktop and lock screen can display it.
  Check colour profiles and physical outputs separately.
- [x] The Eye Care and Dim wallpaper in Dark Mode switches now include
  the explanations from the existing Settings page. Both labels share
  one target with the switch. Use the same sizing as Mouse & Touchpad.
  At 360 px the German wallpaper title uses the small label and the
  explanation occupies two lines above the lock screen note.
  The Linux Qt 6.8.2 reference showed both descriptions in English,
  German and Turkish on x86_64 and emulated AArch64. The native editors
  open separately. Compare those with their previous native frames
  at 800×500 and 360×480. The schedule, wallpaper and session broker
  reviews check for description text below the switch titles.

  For each of the three languages, Sway showed the same native Appearance
  page, both editors at both sizes and the focus ring after Escape on
  x86_64 and emulated AArch64. Outside the label areas, each editor
  matched its earlier capture. In Weston, tap the description, cancel
  with Escape and verify that the file did not change. Reopen, click the
  description, tap the title to undo the pending choice, then tap the
  description again. Save and reopen. At 360×480, the two clients agreed
  on all 21 frames per language, including Turkish at 2× in dark mode.
  The English run used separate desktop and lock screen pictures. Both
  paths and both files stayed intact when dimming changed.

  Two emulated ARM64 wallpaper runs under build and test load timed
  out waiting for all three previews after visiting an unreadable
  image. A diagnostic run and the unchanged German test passed at lower
  load. With dwebp 1.5.0 at 1×, 12 of 31 paired German schedule and
  wallpaper JPEGs differed by one channel level in the same thumbnail
  region as before. At 2×, 20 of 31 Turkish pairs differed by up to four
  levels inside the previews. The caption areas matched in every pair.
  Recheck preview latency on hardware.
- [x] The wallpaper library keeps up to three previews from the previous
  page while the editor is open. Going back reopens each file on the
  worker and compares its path, device, inode, size, modification time
  and change time before reusing the image. Only successful previews
  qualify. This adds at most 3 MiB of pixel storage. The photo picker
  keeps no previous page. Refresh, closing the editor, resetting a
  selection and moving a copy to Trash discard the retained page.

  The gallery review below counts launches of the real decoder. While
  another page is visible, it overwrites a header in place and restores
  the old modification time. The damaged file must become unavailable
  on return. Its neighbors must remain visible without new decoder
  calls. Restoring the header and pressing F5 must reload all three.

  A separate German run opened the gallery, went to the page with
  the unreadable image and back three times and requested a fresh
  load. On x86_64 and emulated AArch64 with dwebp 1.5.0, this took
  six decoder launches per run, down from fifteen at `88487da`.
  All eight captures matched the earlier build on each target.
  The full German 1× and dark Turkish 2× reviews also reproduced all
  46 existing gallery captures and ten saved files per target. Across
  targets the new 26-frame reviews differed by up to one channel level
  in 14 German frames and four levels in 22 Turkish frames, confined
  to the previews. Installed frame timing still needs a hardware check.

- [ ] Verify live wallpaper and dimming across installed outputs and
  the lock screen. The virtual compositor checks the editor and the
  settings files only. Run
  `python3 tests/check-native-wayland.py BIN_DIR build/gallery --wallpaper-editor assets/wallpaper`
  with the stock three images, `dwebp` and WebP support in Pillow.
  It copies the images into an isolated
  home and tests unreadable data, cancellation, conflicts and saved choices.
- [x] Choosing Light or Dark turns off the dark schedule in the same
  file replacement as the manual choice. The Wayland review seeds a
  schedule and checks both directions, preserving start and end times,
  Eye Care, comments and unrelated preferences. Changing motion or
  accent alone leaves the schedule enabled.
- [x] With the integrated SDK, Appearance shows the local start and end
  of an enabled Dark Mode schedule and explains the effect of choosing
  Light or Dark. The hours come from the same read as the live theme.
  A change to just the hours now updates the notice, even when the
  colors stay the same. The hint uses the SDK's `WINDOW_HINT` color
  below the existing controls. It stays out of the editor, progress
  and error messages. The pinned SDK keeps the earlier layout.
  Eye Care still has its own switch and times in Schedules.

  The interaction reference was FinnOS Qt Settings 6.8.2 on Linux,
  offscreen at 800×850. On x86_64 and emulated ARM64 the schedule
  region matched, including the warning and the 22:15 to 05:45
  interval. Other regions differed. Qt logged missing script support
  for some fonts. There was no direct macOS comparison.

  Run the schedule editor test below in both appearances and at
  both scales. It replaces the start time outside the form, checks
  the live notice, tests conflicts and chooses Light while already
  light. The Dark Mode schedule must turn off, while both sets of
  hours and the separate Eye Care preference must survive.

  A separate headless Weston 14 check covered English, German and
  Turkish in light and dark windows between 360×480 and 800×540.
  On each target it captured the disabled state, 22:15 to 05:45,
  a live change to 23:00 and a manual override in each of six layouts.
  The 24 pairs of complete RGBA frames matched between x86_64 and
  emulated ARM64. At 2×, wait for the full buffer dimensions. In one
  early capture the window entered its output after the first 360×480
  buffer, then switched to 720×960 when it learned the scale.
- [x] Follow daily dark mode in local time on 64-bit Linux x86_64 and
  AArch64. The SDK uses the user's complete schedule when a user file
  exists, retaining fallback colors and motion. It includes the start
  minute and excludes the end, including for overnight intervals.
  If local time is unavailable it keeps the manual mode. The Linux
  clock binding uses the system timezone rules. Other targets keep
  manual mode.
- [x] Run `python3 tests/check-native-wayland.py BIN_DIR build/midnight --schedule-fixture`
  and repeat with a separate output directory and `--dark --scale 2`.
  On slower guests, add up to 30 seconds of startup time with
  `--settle 30`. This moves the boundary later in the test. The
  initial capture must still show both windows before local midnight.
  An early 2× emulated ARM64 run missed the original 22-second
  window under load. With 30 extra seconds, the initial capture
  passed 7.79 seconds before midnight. At 1× the test used 20 extra
  seconds. Both x86_64 checks passed with the original startup window.

  Comparing the first desktop captures exposed the opening animation
  and real device readings on About. The test now opens Appearance
  and waits for a steady frame at each step. Repeating both directions
  with the same startup allowances gave six matching pairs of decoded
  RGB frames at 1280×832, including the two manual overrides. A
  separate simulation checked 336 combinations of local time and
  startup delay. The test still rejects a late initial capture.

  A process-local timezone places midnight inside the test. Settings
  and Calculator remain open, change together without rewriting the
  settings file and follow a manual override. Both directions passed
  on x86_64 and AArch64 under QEMU user mode. These runs used the GNU
  C library. Other C libraries and installed timezone changes need
  separate checks.
- [x] In builds with the integrated preferences, open Appearance →
  Eye Care and Dark Mode. Type four digits per field, use Up and Down
  for minutes or hold Shift for hours. Save applies both intervals
  together. Cancel or Escape discards the draft. A manual Eye Care choice
  turns off its own schedule. A conflicting edit requires a refresh
  with F5 or the Refresh button. The existing full Settings path is
  still available.
- [x] Select and edit hours or minutes in all four native time fields.
  A first click leaves the caret at the end. Backspace removes the last
  digit. Drag or hold Shift with Left or Right to select digits. A
  double-click selects one component. Ctrl+A selects the entire time.
  Cut, Copy and Paste work from the keyboard and the context menu.
  Each field has its own undo and redo history. A cut leaves dashes in
  the empty slots. Save stays disabled until both intervals are valid.

  Paste a valid 24-hour time such as `06:35` or `2215`. To replace a
  selected hour or minute, paste two digits. An hour copied with its
  trailing colon also fits the hour selection. Invalid clipboard text
  leaves the draft and selection intact. Middle-click accepts a full
  time or a pair of digits for the part under the pointer.

  In FinnOS Qt Settings 6.8.2 running offscreen on Linux, Home and two
  Shift+Right presses selected `20:` in `20:00`. Typing `19` kept
  the minutes. Cutting the last two digits and undoing restored the
  selection. Both paste formats worked. At `bef0d2e` native Settings
  left the previous clipboard offer in place and ignored paste.

  The private Sway runs on x86_64, emulated ARM64 and the extracted
  x86_64 package matched on 35 clipboard reads and 27 frames each.
  They included Turkish at 360×480 and 2× scale. The preference and
  photo files kept their contents, timestamps and identities across
  edits, cancellation and reopening. The unfocused 800×500 editor
  matched its prior frame.

  Run `--schedule-editor` at 1× and with `--dark --scale 2`. The test
  changes the hour in `19:30`, enters invalid minutes and undoes that
  edit. Save must store 1230 minutes for the start of Eye Care. Run
  `--translation-fixture` to delete just the last digit in German and
  finish the time after switching to Turkish. All 55 frames matched
  across the three builds. With `--schedule-fixture` the six midnight
  and manual override frames also matched between architectures.

- [x] Preview input method edits in each schedule field. The marked
  digits are underlined. A cursor after the second digit of `0625` sits
  at the start of the minutes in `06:25`. A hidden cursor leaves the
  underline visible. Cancellation restores the draft and its selection.
  Committing the composition adds one undo step. Changes still require
  Save.

  Run `FINN_TEST_IME=1 bash tests/check-native-calculator.sh BIN/finn-calculator-native OUT BIN/finn-settings-native`.
  The private Sway test waits for a frame, a hover response and the four
  time fields before selecting `19:23`. It previews and cancels `0625`,
  commits it, copies `06:25` and undoes the change without saving. The
  previous native build kept showing the old selection during composition.
  The ten captures matched on x86_64, emulated ARM64 and the extracted
  x86_64 package. This exercises a test input method on a private seat.

- [ ] Check the installed compositor's warm tint and its transitions on
  a display. The software review can verify preference readback only.
  Run `python3 tests/check-native-wayland.py BIN_DIR build/schedules --schedule-editor`
  for field validation, overnight intervals, a conflicting change,
  cancellation and a manual override in an isolated home.
- [x] On ARM64, test both directions of live scheme changes within a
  single process at 1280×832 and 2560×1664. The wallpaper stays on the
  theme chosen by the test compositor's command line. The window updates
  without restarting. Output coordinates in the JSON records are physical.
  JPEGs are normalized to 1280×832. The larger surface opened at
  (480,332) with a 1600×1000 buffer, maximized to 2560×1664 and restored.
- [x] Read the About and Sound frames in the Figma desktop application.
  The measured reference uses an 800×500 window at (240,166), a 250 px
  sidebar, two 258 px columns and a 10 px gap. The taskbar at (306,773)
  is 713×44 with 15 px gaps. Its 254×44 app group has 32 px tiles with
  10 px gaps, a radius of 12 and a 70% white background over blur.
  The native compositor captures exercise clients without the dock.
- [ ] Verify the complete desktop against exported reference images. The
  screenshot checks inspect specific regions, including hover, sidebar
  badges, Sound, search, live appearance and minimize. They cannot establish
  pixel equality. The native Appearance controls extend the design language.
  Real device values and disabled sound services differ from sample content.

To rerun the scaled check, add `--scale 2` to both Wayland commands above.
Use a separate output directory. With Pillow installed, run
`python3 tests/check-native-captures.py build/native` on the parent of the
light and dark directories. Use `--settle 6` for slow emulated guest CPUs.
Do not infer that a frame is up to date from geometry alone.
