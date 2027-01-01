# Desktop motion and session checks

The installed shell is `finn-shell` (Qt Quick). Home, Search, Control Center,
Overview and Notification Center use `PanelMotion.qml` for their reveal and
dismissal. Opening takes 235 ms and dismissal takes 145 ms. The same progress
drives translation, opacity and scale. The dock has separate press and release
timings. Notifications slide in and expand on hover. Reduced motion skips
these transitions. The lock cover appears immediately; only the contents
move on entry. The login greeter stays still. Setup blends the outgoing and
incoming page snapshots for 245 ms.

Search remembers up to four distinct app IDs after a successful launch from
Search. It resolves the labels and icons from the current catalog. This
in-memory list starts empty and never contains typed queries or prompts.
The session broker maintains its own existing application recents.
Control Center keeps the two footer links to Appearance and Settings.
Power and theme preferences remain available from Settings.

## Rust software compositor

The experimental `finn-comp-rs` uses critically damped curves for window
geometry, opacity and workspace motion. Minimize removes input immediately;
restore reverses the motion from its current position. Closing the focused
client can retain one detached frame for the fade. A session lock drops the
frame and blacks out software rendering. The lock marker wins if an unlock
marker is present in the same poll. These test markers provide no user
authentication. Production login and unlock still use the existing services.

On the private desktop input protocol, Alt+Tab and Alt+Shift+Tab cycle
visible applications in creation order. Ctrl+Alt+Left/Right switches between
workspaces, including empty ones. Alt+F4 and `window-cmd` close requests
send an xdg close event so the application can prompt about unsaved edits.
Pinned layers stay put during workspace changes. Only the destination
workspace accepts application clicks during a slide.

## Reproduce

Run the compositor tests and the [staged SDK checks](apps-and-sdk.md#staged-rust-applications)
at both scales. The shell checks cover unsaved Notes and the application
checks cover window cycling, workspaces, lock denial and focus recovery.

```sh
cargo test --locked --manifest-path rust/Cargo.toml -p finn-comp-core -p finn-comp-rs
```

In a disposable Linux guest with the Qt build configured, Pillow, Xvfb,
xauth, xdotool, ImageMagick, dbus-run-session and notify-send installed:

```sh
cmake --build build --target finn-shell finn-greeter finn-oobe
FINN_TEST_SHELL="$PWD/build/src/shell/finn-shell" \
  xvfb-run -a -s '-screen 0 1280x832x24' dbus-run-session -- \
  python3 tests/test_desktop_motion.py
```

This exercises the actual Qt shell against a private launch fixture and
session bus. It verifies five panels, recent app activation, and notification
stack expansion. The test drives the entire X display; use Xvfb.

For the mixed client teardown check, use a stage from `make install-native`
and a symbol-enabled Qt compositor:

```sh
FINN_TEST_COMP="$PWD/build/src/comp/finn-comp" \
FINN_TEST_BIN="$stage/usr/local/bin" \
  python3 tests/test_desktop_motion.py ClientTeardown
```

The test starts twelve DeepSystem instances, then two rounds of all eleven
SDK applications with an additional Calculator, then a fresh Settings
client. It checks Wayland submissions and process survival. DeepSystem's
first frame and smaller search frame can be in flight together. Each uses
its own 64-byte-aligned shared memory pool so Qt can keep the earlier buffer
mapped until release. In the previous build Qt 6.10.2 rejected the second
buffer with an invalid stride error during concurrent launches.

Before changing defaults, test the installed ARM64 compositor with symbols,
DRM/KMS, Xwayland, the eleven SDK apps and Elaris. Capture the journal and
backtrace if disconnecting or switching clients crashes it. Verify login,
setup, suspension, wrong-password refusal, notification privacy, unlock and
rollback on the target. Software tests cannot establish those results.
