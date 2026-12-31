#!/bin/bash
# Keep review binaries out of the system registry and the installed session.
set -euo pipefail
cd "$(dirname "$0")/.."
dest=${1:-build/native-review}
profile=${2:-release}
case "$profile" in
    release) options=(--release) ;;
    debug) options=() ;;
    *) echo "Use release or debug" >&2; exit 2 ;;
esac
[[ $(uname -s) == Linux ]] || { echo "Build in a Linux guest" >&2; exit 1; }
dest=$(mkdir -p "$dest" && realpath "$dest")
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
arch=$(uname -m)
name=finn-native-$arch-$profile
stage="$work/$name"
mkdir -p "$stage/bin"
target=${CARGO_TARGET_DIR:-"$PWD/rust/target"}
# A shared Cargo target may retain an SDK build script's output from
# an older checkout. Reject a missing installed path before packaging.
check_wallpaper_path() {
    local expected
    expected=$(awk -F'"' '/ kDefaultWallpaperPath = / {print $2}' src/common/paths.hpp)
    if [[ "$expected" != /* || "$expected" == *$'\n'* ]] ||
        ! LC_ALL=C grep -aFq -- "$expected" "$1"; then
        echo "Settings lacks the configured default wallpaper path. Rebuild with a fresh CARGO_TARGET_DIR." >&2
        return 1
    fi
}
# Cargo unifies dependency features within one build. Keep the
# tools' SVG text and embedded image features out of the native clients.
cargo build --manifest-path rust/Cargo.toml --target-dir "$target" --locked "${options[@]}" \
    -p finn-comp-rs -p finn-tools-rs -p finn-session-client \
    --bin finn-comp-rs --bin finn-mcp --bin finn-session-rs
cargo build --manifest-path rust/Cargo.toml --target-dir "$target" --locked "${options[@]}" \
    --features finn-settings-native/sdk-preferences \
    -p finn-settings-native -p finn-calculator-native \
    --bin finn-settings-native --bin finn-calculator-native
for bin in finn-comp-rs finn-mcp finn-session-rs finn-settings-native finn-calculator-native; do
    install -m755 "$target/$profile/$bin" "$stage/bin/"
    if [[ "$profile" == debug ]]; then strip --strip-debug "$stage/bin/$bin"; fi
    # Inspect the resolved chain too, since an SDK dependency can bring in a toolkit.
    links=$(LC_ALL=C ldd "$stage/bin/$bin")
    if grep -Eq '(^|[[:space:]/])lib(Qt[0-9A-Za-z]|gtk[-.]|gtkmm[-.])|=> not found' <<<"$links"; then
        printf 'Unexpected UI toolkit or missing library in %s\n%s\n' "$bin" "$links" >&2
        exit 1
    fi
done
check_wallpaper_path "$stage/bin/finn-settings-native"
install -m644 LICENSE NOTICE CREDITS rust/native/LICENSE-UNICODE rust/Cargo.lock \
    tests/check-native-{captures,wayland,terminal,clipboard}.py tests/clipboard-reader.c \
    tests/check-native-calculator.sh tests/bench-native-windows.py "$stage/"
cat >"$stage/README.md" <<'GUIDE'
# Native Wayland review

This Linux test bundle runs a private software compositor under a non-root
account. The session broker in `bin` is for the private tests below.
Leave the installed broker and application registry in place. This
bundle contains no operating system, installer or bootloader.
The host needs Python 3, xkbcli, libwayland-client, libxkbcommon and a
compatible C library. Install Pillow for the Wayland capture and region checks. Run from the
extracted directory.

```sh
sha256sum -c SHA256SUMS
python3 check-native-wayland.py bin captures/light
python3 check-native-wayland.py bin captures/dark --dark
python3 check-native-captures.py captures
python3 bench-native-windows.py bin --cycles 30
```

Append `--scale 2` to both Wayland commands for a 2560×1664 virtual display.
On slow emulated CPUs add `--settle 6` to allow for software rendering.
Both modes normalize the JPEGs to 1280×832. The default check double-clicks
the title bar in Settings and Calculator and verifies maximized and restored
bounds, keyboard focus, the Settings sidebar and the Calculator result.
The controls must return to their idle appearance on restore when the
pointer is outside the window.
It briefly stops and resumes each private client to deliver two slow clicks
together. These must leave the window at its original size.
The optional clipboard test
uses Pillow, a C11 compiler, Sway with its virtual pointer protocol,
wtype, grim and wl-paste in a new headless session. It checks Calculator
frames for History, error and selection feedback separately from the
copied values. It also drags all four sides and corners of Calculator.
Use `resize.txt` to check the origin changes and sizes, and `client.log`
for Wayland requests and callbacks in this private session.
Each Ctrl+C check requires a fresh offer from the client and a read
from that source. The pasted bytes must match, including line endings.
Use `settings.log`, `schedule.log` and `fitted-client.log` for the search,
clock and tiled Calculator transfers. Compare the source in
`set_selection` with the `send` event for that copy. IDs can be reused.
In `fullscreen.png` all four Calculator corners should be filled. The
restore button must then exit fullscreen and return to the floating size.
The optional Settings argument checks wheel navigation with a private
Wi-Fi fixture. After holding Scan, pressing Page Up and releasing,
`wifi-calls.txt` may repeat the status, power and cache reads. Any
discovery request fails the test. In the private photo picker,
compare `gallery-focus.png` with `gallery-released.png`. Only the fresh
click in `gallery-selected.png` should enable Import.
On a page with more than three photos, drag a thumbnail 80 logical
pixels up or down. The picker should advance one page. In
`gallery-pan-next.png`, Downloads should show the hover highlight
as the pointer reaches it. Move back to
the starting position before releasing. `gallery-pan-next-released.png`
and `gallery-pan-previous-released.png` must match the keyboard results,
including focus after Tab. No photo should become selected on release.
The test keeps the detail page fixed while scrolling the sidebar
and checks Home and End on a focused row. A 24-pixel touchpad
step must move the Wi-Fi list, saved profiles, Network addresses or sidebar by exactly
that distance. The opposite step should restore the original rows.
Compare `wifi-first.png`, `wifi-finger.png` and `wifi-finger-back.png`.
Page Down must replace every title in `wifi-second.png`,
`saved-second.png` and `network-second.png`. Check the fixture names
after the drag. A highlighted Open or Scan button can appear first.
For each of the four lists, compare the upper left of `*-finger.png`
with `*-pan-up.png` after dragging the same distance with the mouse.
Reversing and releasing over Scan, Open or a sidebar row should
restore the original list and leave the page unchanged.
Repeat with `saved-first.png`, `saved-finger.png` and `saved-finger-back.png`.
Escape returns to the previous Wi-Fi page. `saved-calls.txt` should
contain just one listing of saved networks.
The private `ip` fixture supplies nine interfaces. The Network summary
must stay in place. In `network-calls.txt` expect the initial address
query and at most one scheduled read every three seconds. Scrolling
does not trigger a read. The test also exercises pointer speed preview,
cancellation and release under a temporary home.
It also checks double-click selection, reverse dragging and word editing
in the Settings search field using a separate clipboard reader.
Leave key repeat enabled on the private seat. The test holds Return and
Backspace in Calculator and Space on the Settings contrast switch. Each
activation should occur once while deletion repeats.
With Noto Sans CJK, Arabic and Hebrew installed, prefix the command below with
`FINN_TEST_NOTO=1` for pointer selection and caret checks in both scripts.
The combined test checks two separate selection regions in mixed Hebrew
and Latin text, verifies arrow direction, scrolls a long number sequence
and reads the logical selection from another client.
In Settings, right-click a selection or press Shift+F10. Verify Cut, Copy,
Paste and Select All. Switch to another window while the menu is open,
then return and check the selection. Open and dismiss the menu several
times. With Reduce Motion on, check for a short fade without zoom.
With it off, check that hover and clicks follow the moving rows.
The combined test checks clipboard
contents after editing and dismisses the popup over the Clear button.
Type over part of a query, then use Ctrl+Z to recover the selected text.
Try Ctrl+Shift+Z or Ctrl+Y to redo, undo again and type something new.
Check that redo leaves the new query intact. Repeat after a paste and
after confirming an input-method draft. In a form, check that undo
changes only the focused field and never applies a setting.
The private compositor test with `--settings-paste` verifies that opening
the menu does not request clipboard text. It covers owners that close
after a single reply and owners that withdraw an incomplete reply.
With wl-copy and Sway's primary selection protocol, add
`FINN_TEST_PRIMARY=1` to the combined test. The search field must
insert the primary selection at the middle click. Undo must restore
the old selection. A click on the search icon must leave it alone.
In interactive review use two distinct sample strings and confirm
that Shift+Insert still pastes from the ordinary clipboard.
For a Qt clipboard peer, add `FINN_TEST_QT=1` to the combined test.
This option requires integrated Settings, pkg-config, a C++20 compiler,
Qt 6 Widgets headers and the Qt Wayland plugin. The temporary text
field checks a mixed-language round trip, a separate primary selection
and a result copied from Calculator. See `clipboard/qt-field.log` for
the Qt version and the three pasted values in UTF-8 hex.
The same option opens a temporary Qt photo source on the private Sway
seat. Dragging outside the gallery and cancelling a preview must leave
the temporary home unchanged. Confirming Import must preserve the
original and save one byte-identical copy in the wallpaper library.
Look for a readable confirmation in `gallery-drop-saved.png` and its
disappearance in `gallery-drop-dismissed.png`.
See `clipboard/qt-drag.log` and `clipboard/gallery-drop-*.png`.
On Sway with input-method-v2 and text-input-v3 add `FINN_TEST_IME=1`
to test draft, cancellation, validation and commit in Settings search.
It also opens the menu during composition, attempts a late commit and
checks that the original selection survives dismissal.
It reads back a selected accent, flag and joined emoji after editing.
With Noto Color Emoji installed, inspect the flag and joined glyph in
`clipboard/grapheme-joined.png`. Clipboard checks also work without this font.
The fixture uses fixed samples on its private seat and never grabs the keyboard.

```sh
bash check-native-calculator.sh bin/finn-calculator-native clipboard bin/finn-settings-native
```

To test Calculator and Settings clipboard ownership and transfers in the software compositor
with a C compiler and an independent Wayland reader, run
`python3 check-native-clipboard.py bin --settings-paste --no-terminal`.
The reader compares About reports requested by click, Enter and Space.
Ctrl+Space must leave the clipboard alone. Settings also checks UTF-8
replacement, size limits, cancellation and recovery from a stalled
selection owner. The optional GTK terminal stage requires a separate
desktop preview and VTE runtime.

Use `python3 check-native-clipboard.py bin --shortcut-layout ru` for a
Russian XKB seat. Repeat with `us`, `de`, `fr`, `gr` and `il`. This checks
Calculator Copy and the Settings search shortcuts, including the text
returned by the edit menu. On a physical keyboard switch layouts with
the field focused. Check Ctrl+F, Ctrl+A, Ctrl+C and Ctrl+Z, then type
without modifiers and check that the text follows the new layout.
Press End and then Ctrl+A, Shift+F10 and Ctrl+C in rapid succession.
Paste into a separate scratch field to confirm that the entire query
was copied. Reverse the selection with End before opening the menu
again and check that Copy stays disabled.
With the menu closed, use Ctrl+Insert to copy a selection. Move to
the middle of some text and hold Shift+Insert. Check for one insertion.
Select that insertion and hold Shift+Delete. Check the surrounding
text and paste the cut selection in a separate scratch field.

Add `--terminal-bin /path/to/finn-desktop-rs` to the layout command
to exercise the GTK preview with VTE. This pastes distinct markers
into the first tab, a new tab and its split, then reads the selections
and a search match through the independent reader. It also checks
Ctrl+A, Ctrl+X, Ctrl+V and Ctrl+C inside the Search field. On hardware,
repeat the edit after switching layouts in Rename Tab and confirm
Ctrl+C still interrupts a foreground job after leaving the field.

With a GTK desktop build, Pillow, stty and dd, run
`python3 check-native-clipboard.py bin --terminal-bin /path/to/finn-desktop-rs --terminal-controls NEW_DIR`.
This saves PTY sizes and private display captures in a new directory.
It checks live theme and selection colors, a program's true-color output,
zoom and reset. A raw foreground reader verifies Clear sends no input.
On Linux it starts a second shell, checks shared zoom, switches tabs,
cancels Close All and verifies that closing a tab ends only that shell.
It opens a split, checks pointer focus and PTY sizes, then verifies that
the same shell returns after hiding the split and cancelling window close.
The menu regression needs VTE 0.76 or newer. It tests Shift+F10 and
Escape with a raw foreground reader, verifies plain F10, then uses a
secondary click and keyboard navigation to start another shell.
It also opens Rename Tab from the menu, cancels an edit and checks
Copy and Cut in the name and search fields in all three text formats.
Copy All Output must include scrollback, preserve the selection and
send no input to the running job. The split repeats the copy without
a selection. For a manual check, print a test marker, then run a
full-screen text editor. Copy its alternate screen and confirm the
marker is absent. Close the editor and check the normal screen again.
The test also checks the active shell directory across tabs, splits
and a rename. With VTE 0.80 or newer, set `FINN_TEST_VTE_PROGRESS=1`
for the same command to verify OSC 9;4 tab progress, reduced motion,
reset and an unchanged PTY grid.
The native compositor has no hardware output, primary selection or drag-and-drop.

Run the middle-click check separately on a private headless Sway seat.
It needs the GTK preview with VTE 0.68 or later, a C compiler, Sway,
wtype, wl-clipboard and grim. The raw foreground reader checks default
cancellation, the approved primary selection, mouse reports, Shift
override and scrollback. Each run requires a new evidence directory.

```sh
python3 check-native-clipboard.py bin --terminal-bin /path/to/finn-desktop-rs --terminal-primary NEW_DIR
```

Set `FINN_TEST_VTE_LINKS=1` for the same command with VTE 0.76 or
newer. A private recorder stands in for both web link handlers. The
test checks right-click, clipboard targets, cancellation and the
original address after a terminal update. No browser is needed.

Set `FINN_TEST_VTE_TABS=1` for the same command with Python 3.8+
on the shell path. The test also drags the active tab to the front,
cycles with Ctrl+Tab and Ctrl+Shift+Tab and checks the three readers
after closing the last tab in the reordered strip. It then double-clicks
an inactive tab, saves a name and restores the latest shell title.

Set `FINN_TEST_VTE_THEME=1` with Pillow installed to check a custom
Terminal background, text, cursor and selection in the private profile.
Add `FINN_TEST_VTE_COLORS=1` to check that explicit cursor and selection
colors and opacity still take precedence over the custom accent.

Use `FINN_TEST_VTE_PALETTE=1` with the same command to render the
sixteen saved ANSI colors in the alternate screen. The temporary
profile disables contrast correction for exact color comparisons.
The check also covers indexed and true-color output.

Set `FINN_TEST_VTE_SCHEME=1` on the same `--terminal-primary` command
with Pillow to check Solarized Light and a local scheme called Harbor.
The test checks paper and ink in reverse video and all sixteen ANSI
colors with contrast correction on. A second Harbor file must replace
the first at index 7. Inspect `scheme/` and `local-scheme/` to see the
transition to the alternate screen and back.

With Pillow installed, add `FINN_TEST_VTE_SPEED=1` to the
`--terminal-primary` command. Two extra private sessions compare
one wheel or touchpad step at twice the speed with two steps at
normal speed. Both sessions check the same keyboard page distance
and confirm that scrolling sends no input to the foreground reader.

With Pillow and `stty`, add `FINN_TEST_VTE_STATUS=1` to the same
`--terminal-primary` command. Two private windows compare the PTY
dimensions with all fields hidden and with only the shell timer
enabled. Check the captures in `status-on/` for advancing seconds
and a stable `Exit 7` after the shell exits.

Run the GTK tab rail and line spacing checks on the same kind of
private Sway seat. Supply the matching GTK preview built separately.
The test configures a temporary profile, then verifies the live grid
in each tab and split across zoom, reset and window resizing.

```sh
FINN_TEST_VTE_SPACING=1 python3 check-native-clipboard.py bin --terminal-bin /path/to/finn-desktop-rs --terminal-vertical NEW_DIR
```

Add `FINN_TEST_VTE_DARK_2X=1` and use another new directory for a
dark 2× output. This run also checks the toolbar on the wide window
with Pillow. Both runs need VTE 0.52 or later for cell spacing.
Add `FINN_TEST_VTE_PADDING=1` for a profile with 40 px margins.
The check compares column counts before and after splitting the
window and checks the New Tab button at 360×480 immediately after
hiding a bottom pane.
Add `FINN_TEST_VTE_ICONS=1` to select the rocket symbol and a blue
accent. With Pillow and wl-paste, the test checks selection, dragging,
double-click rename and the menu on the icons. The selected icon
keeps its accent when the strip moves above the grid.

For the separate Qt disconnect regression, supply a locally built Qt
`finn-comp` executable. The test starts it on a private offscreen socket,
forces client repaints, disconnects pairs of clients and checks that a fresh
client receives a frame callback. It does not connect to an installed seat.

```sh
python3 check-native-wayland.py bin --qt-compositor /path/to/finn-comp --cycles 30
```

Use `--qt-pairs 6 --cycles 2` for twelve simultaneous clients. Each pair
opens the same Settings and Calculator binaries on a private display.
This checks concurrent surfaces and teardown. The installed application
sweep, Xwayland and hardware drivers require a separate review.
Add `--live-scale` when the Qt build supports fractional scaling. Every
client in the first cycle must receive scale updates and frame callbacks
at each of the ten display presets. The test writes only temporary user
preferences.
Check the picker itself with `python3 check-native-wayland.py bin scales --scale-editor`.
The virtual output stays fixed while the test checks each selection, the
saved preferences and recovery from another writer's edit.
The same test changes Screen zoom with a click, Space and Enter. Verify
actual magnification on the installed desktop. Enable Screen zoom under
Display → Size of text and apps, then use Ctrl+Alt with Plus, Minus or
0. Check the upper and lower limits and turn the switch off while zoomed.

Run `python3 check-native-wayland.py bin idle --security-editor` to check
General → Security in a temporary home. Select each interval, including
Never, cancel a draft and check stale edits and saved values. The test
also checks the keyboard focus outlines on Save and Cancel. For the
interactive review, Change opens the wallpaper chooser on Lock Screen.
The private compositor cannot verify installed session locking or resume.

Run `python3 check-native-wayland.py bin sign-in --network-sign-in bin/finn-session-rs`
to check the Network sign-in row with a private registry and browser
argument recorder. This test does not visit a website. In interactive
Settings, the visible overview and Refresh read cached connectivity.
Selecting Open asks Elaris to open the displayed HTTP address. A
captive portal may redirect the request.

On a supported Mac with an Apple Wi-Fi notice in Network, open Details.
Use Copy report and paste into a local scratch field. Check the chip,
driver and firmware observations against the cards. Refresh with F5,
then use Tab and Enter to repeat the copy. An unavailable card must
leave Copy report disabled, with no change to the existing clipboard.
Do not infer connectivity from installed firmware files.

Run `python3 check-native-wayland.py bin profiles --network-panels /path/to/FinnOS/tools/finn-vpn`
to check Network Details, VPN and saved Wi-Fi networks. This uses the trusted helper's list
command with synthetic NetworkManager responses. Check the live and
configured addresses and MTU, driver, MAC address and speed, paging,
refresh after replacement and empty or unavailable profiles. A changed
device UUID must discard the snapshot. An unsupported device query
keeps the profile. Check that the two saved networks with the same
name show different SSIDs. The review edits the second profile by UUID,
checks cancellation and verifies rejection of stale changes. It needs
no network connection or administrator access. VPN requests in the
review use a private command fixture. It checks both directions and
handles ambiguous profiles, missing fields and unconfirmed changes.
Details → Options checks MTU validation, MAC presets, cancel, a changed
connection and readback. In a live session, Save in those options or
Wi-Fi → Saved networks → Options modifies the stored network policy.
Reconnect to use changed link settings. Network → VPN can change
actual routing.

Run `python3 check-native-wayland.py bin import --vpn-import /path/to/FinnOS/tools/finn-vpn`
as a regular user. This checks WireGuard import against a private command
fixture, including cancellation, file replacement, collisions and readback.
In live Settings only enter a trusted file path. NetworkManager may store
the profile for all users and connect automatically after confirmation.
Use a disposable test session to check routing and policy prompts.

Run `python3 check-native-wayland.py bin profile-ip --address-editor`
for the IPv4 and DNS editors. The test uses private NetworkManager
fixtures and checks the exact changed properties. Look for disabled
Save on invalid inputs and no Edit buttons for unsupported combinations.
Changing to automatic clears the corresponding manual values. Live
saves affect the stored profile, with no automatic reconnection.

Run `python3 check-native-wayland.py bin host --hostname-editor`
to check General → Hostname → Details with a private command fixture.
Look for a disabled Apply on invalid names, a warning on conflicting
or unconfirmed writes and separate current and saved names. In a
live session Apply can change the static hostname. Use full Settings
for administrator approval.

Run `python3 check-native-wayland.py bin proxy --proxy-editor /path/to/FinnOS/tools/finn-proxy`
with the trusted FinnOS user helper. The check uses a temporary home,
a separate proxy directory and synthetic interface data. It exercises
validation, private file creation, conflicts, readback and clearing
without making a network request. Interactive proxy changes affect
future sign-ins.

Run `python3 check-native-wayland.py bin backlights --brightness-fixture`
to review five simulated backlights. This test supplies a private
brightnessctl helper. In an interactive session the Display page offers
Brightness only for reported devices and can change real panel levels.

Run `python3 check-native-wayland.py bin keys --keyboard-brightness`
for a private keyboard lighting fixture. The keyboard control in
Language & Keyboard can switch a named light off. Caps Lock, Num Lock
and Wi-Fi indicators stay outside the list. Check physical keyboard
brightness, permissions and hotplug separately.
Both fixtures change the simulated level, remove the adjustable lights
and restore them without sending input. Settings should follow these
changes without a write. Passive checks add list queries to the log.

Use the bundled session broker for the page routing check.
This mode uses a temporary registry and records launch arguments without
opening installed apps. Wi-Fi and Bluetooth use sample data from temporary
helpers. Captures named `fixture-*` are not measurements of real devices.
This build enables the integrated SDK preferences. The routing check also
exercises Mouse & Touchpad saves, external edits and the Pointer size
slider and presets. The saved size is in logical pixels. The system
pointer on a physical display needs a separate check. In Mouse & Touchpad,
hold a drag on the size slider, then press Escape. The preview should
revert. Try another drag and release it, then check the size after F5.
Use the 28 px preset to return to the FinnOS default.
It checks the Users controls without saving the account list.
On a separate test installation with six or more visible accounts,
open General → Users. Filter by part of a name or username. Check that
the signed-in card remains on page one, the count excludes it and the
other rows follow the filter. Check Page Down and Page Up, clearing,
Escape and F5. Click a row with a chevron. Check its username, numeric
ID and account type. Page Down should stay in the detail. Escape or
the close icon should restore the same filtered row. Reopen it using
Space and Enter. F5 should close the detail and reload the list.
With five or fewer accounts the field and its query should disappear.
Keep real account lists out of test captures.
Compatibility uses a separate private socket to check session flags,
paging and executable discovery when the broker lacks that command.
The FinnIntelligence check returns to General after the full-page handoff.
It does not open the assistant. In an interactive session, each Open button
asks the installed app for Profile, Models or Providers.
### Open the native Settings build

From the extracted directory on a Wayland desktop, use
`bin/finn-settings-native` for About and `bin/finn-settings-native display`
for the Display shortcut sent by Rust Search. The latter should match
`bin/finn-settings-native --page=displays`. The dock uses the session's
registered Settings. Extracting this bundle leaves that choice unchanged.
Keep full Settings registered so the preview can delegate actions.

Run `bin/finn-settings-native --list-native-pages` to see the available pages.
With the integrated SDK, `--page=keyboard` opens Language & Keyboard and
`--page=privacy` opens General, where Security is available. These are
shortcuts to existing pages. The private broker check compares all three
shortcuts with their canonical pages and checks each full Settings request.

```sh
python3 check-native-wayland.py bin launches --launch-broker bin/finn-session-rs
python3 check-native-wayland.py bin routes --session-broker bin/finn-session-rs
```

The first command checks entry through a private app catalogue. MCP
launches Settings and Calculator by ID. The test compares About, two
Display shortcuts and a calculation with direct runs. It also checks
that the broker refuses an app without an installed marker. Repeat
with a fresh capture directory and `--scale 2 --dark` for dark mode at 2×.
The second command checks requests going out of Settings. Both modes
use temporary sockets, registries and installed lists. Neither checks
which app the installed desktop opens.

Exercise Wi-Fi and Bluetooth power and paired Bluetooth connections with
`python3 check-native-wayland.py bin radios --radio-fixture`.
This mode uses disposable command helpers and test adapters. Leave each
radio page idle for the external power changes. The switches and rows
should update without a click. The test also checks which device gets
a request when several have the same name. Interactive
controls operate real radios and may disconnect a network or input device.

Run `python3 check-native-wayland.py bin wired --wired-only` for the
wired portion alone. It uses private network helpers to check the link
to Network, live address loss and recovery, Back, cable removal,
unmanaged Ethernet, service loss and an interface with just a link-local
IPv6 address. It also works with a standalone Settings client that uses
text buttons for radio power.

Run `python3 check-native-wayland.py bin wifi-devices --wifi-devices`
as a regular user to exercise saved Wi-Fi connection requests with
private command fixtures. Interactive Devices buttons use the system
NetworkManager service. Disconnect interrupts active network access.

Run `python3 check-native-wayland.py bin interfaces --wifi-interfaces`
for per-adapter management switches on a private command fixture.
In live Settings turning off management can drop an active connection.
Enabling management can start scans and connect a saved network.

Run `python3 check-native-wayland.py bin forget --forget-profile` as a
regular user. This test uses disposable nmcli and busctl fixtures with
no system bus. It checks cancellation, same-name profiles, stale state,
a service restart and unconfirmed changes. In a live session, confirming
Forget removes the saved profile. Rejoining may require credentials.
Check the full name, SSID and UUID first. Use a disposable test profile.

Run `python3 check-native-wayland.py bin wifi-scan --wifi-scan`
to check explicit discovery on simulated adapters. Scan requests
discovery on the chosen interface only. With seven adapters, paging
and pressing Enter must not reuse focus from the previous page.
Refresh and F5 read cached
results. Use a physical adapter to check real coverage and timing.

Exercise the output picker, mute, volume slider and hotplug handling against
temporary test devices with `python3 check-native-wayland.py bin audio --sound-fixture`.
That command supplies an isolated substitute for wpctl and records its calls.
Before sending input it changes the simulated level and mute state,
removes an output and restores it. Settings should follow these changes
on its own without issuing a command to modify the devices.
It waits for the output, slider and picker to reflect the requested state.
Repeat in another directory with `--dark --scale 2` to cover the larger
buffers. Wait for the result before comparing the captured frames.
On J713, Sound also checks the speaker supervisor. The isolated test
does not verify protection or playback. A missing or inactive service
should show the warning in both Sound and the picker. Keep the speakers
muted until the separate hardware qualification checks pass.
In a live session, dragging previews the level. Escape cancels the drag.
Releasing above zero may unmute the selected output after gain confirmation.

Check scheduled themes in Settings and Calculator with
`python3 check-native-wayland.py bin midnight --schedule-fixture`.
Run it again with a different output directory and `--dark --scale 2` to
check the opposite transition. The test adjusts only the clients' timezone
and waits for local midnight, about 22 seconds after launch.
Use `python3 check-native-wayland.py bin contrast --contrast-fixture`
to toggle High contrast in a private home. Check that both Settings and
Calculator update and the saved accent survives. Repeat with a fresh
directory and `--dark --scale 2`.
With the matching FinnOS source tree, run
`python3 check-native-wayland.py bin accents --accent-fixture /path/to/FinnOS`.
It checks all twelve colors in Appearance, the two scheme previews,
motion, the saved values, live repaint and keyboard traversal. On a
narrow screen check both rows of swatches, the dot on the saved color
and the focus ring on the current choice. Use Left and Right followed
by Space to change the scheme and motion.
With a unique visible login account, run
`python3 check-native-wayland.py bin avatars --avatar-fixture /path/to/FinnOS`.
It exercises the eight Users colors, keyboard navigation, live changes
and a refused save in a temporary home. Only color samples are saved.
On a tall window check that the Users badge and account picture update
together. Repeat in a fresh directory with `--dark --scale 2`.
Use `python3 check-native-wayland.py bin schedules --schedule-editor`
to check entry, validation, saving and stale changes in a temporary home.
After Save, Enter reopens the editor. After a conflict the test restores
the reviewed values and presses Enter to retry the pending change.
Checking the Eye Care tint requires an installed compositor and display.

Run `python3 check-native-wayland.py bin language --language-editor` to
exercise language and keyboard preferences in a temporary home. The host
needs the de_DE.UTF-8 locale, xkbcli and Turkish F layout data. The test
opens Language & Keyboard from the saved layout on General, switches
Settings to German and checks translated and English lookups. It reads
back both files and checks the summary after Back and F5. Verify live
keymap switching on a real desktop.

Run `python3 check-native-wayland.py bin translations --translation-fixture`
to switch a single Settings window between English, German and Turkish.
This checks the translated window title, search focus across a locale
change, matching English aliases and the unsupported-language fallback.
It switches languages with an incomplete schedule time, completes the
same field without clicking again, then cancels and checks the saved file.
The private network inventory checks the active interface and IPv4 cards,
paging and two language switches without another device query. Refreshing
with a malformed address must replace both cards and all previous rows.
A valid refresh then restores the overview. In Turkish the test uses
the spellings “gorunum” and “ag” to reopen Appearance and Network.
It compares both panes with their earlier captures and checks for a
fresh interface reading on return to Network. The temporary home
supplies the locale file and a test ip helper.

In interactive Settings, search for “output volume” in English or German.
The Sound row shows the volume label in the current language. Click its
second line, then repeat with Enter. Both should open the same page
without changing volume.

To review the wallpaper chooser, use the original three WebP files,
the dwebp command and Pillow with WebP support. Run
`python3 check-native-wayland.py bin gallery --wallpaper-editor /path/to/FinnOS/assets/wallpaper`.
This verifies landscape and portrait crops, active custom images outside
the library, Home and End navigation and replacement conflicts in a temporary
home. The portrait fixture stays unchanged after saving the lock choice.
Enter reopens the gallery after saving. It retries a failed save only
after the test restores the reviewed file in that temporary home.
Run `python3 check-native-wayland.py bin options --wallpaper-options` with
dwebp and Pillow WebP support to check sync, pinning the desktop image to
the lock screen, stale settings, a replaced file, reset and undo. It also
previews a dimming change and a new desktop beside the pinned lock photo.
Light and Dark change the preview only. Check Escape returns to the draft.
The test uses a temporary home. Repeat in a fresh folder with `--dark --scale 2`.
Run `python3 check-native-wayland.py bin photos --wallpaper-import` to
check Add, folder switching, cancel, source changes, conflicts and private
copies with localized XDG folders in a temporary home. Preview two photos
with the same name before import and return to the pending choice. The
originals, library and preferences should stay unchanged. This uses dwebp
and Pillow with WebP support. Repeat in a fresh directory with
`--dark --scale 2`. This check reads the saved preferences and files.
Use `python3 check-native-wayland.py bin folders --photo-folders` with
the same tools for subfolders, Home folder, My Wallpapers, Up, Backspace,
returning to the same page, rejecting a redirected parent and reusing
an imported photo without making another copy.
Run `python3 check-native-wayland.py bin sources --photo-sources` with
the same tools to apply the original from Your Photos. This checks the
previews and saved paths for Desktop, Lock Screen and Both, the library contents,
changed folders, stale settings, cancellation and disabled XDG places.
Run `python3 check-native-wayland.py bin trash --photo-trash` with
`gio`, dwebp and Pillow WebP support. The test sends one disposable
library copy to a private Trash under a temporary home. It checks
the actual file contents and recovery metadata as well as protected
photos, cancellation, replacements, permission failure and ambiguous
success. Active photos need a separate reset before a move. The test
checks the reset leaves the photo intact, returns focus and requires
a new review before the move. No installed wallpaper changes are required.
For a round trip, add `--restore-photo` to `--photo-trash` and use a new
capture directory. This also needs dbus-daemon, gdbus, gvfsd, the GVfs
GIO module and its Trash backend. Review before-restore and restored-gallery.
The test starts a separate session bus without FUSE, checks that a name
conflict leaves both copies intact and restores the photo without force.
Refresh should show all three photos and keep the active one selected.
Run `python3 check-native-wayland.py bin formats --photo-formats` with
cwebp and dwebp plus PNG, JPEG and WebP support in Pillow. The mixed
gallery includes a progressive JPEG, a PNG with the wrong extension and
an unreadable file. Check the saved originals and disabled previews.
Run `python3 check-native-wayland.py bin small --small-png` with Pillow.
The client gets an empty command search path. Check palette, RGB and
RGBA previews, both private copies and disabled tiles for animated and
incomplete PNGs.
Run `python3 check-native-wayland.py bin bitmaps --bitmap-formats` with
Pillow for indexed (1, 4 and 8-bit), RGB555, 24-bit and 32-bit BMP originals,
both row orders and padding. Truncated data and an invalid colour
index should disable the affected photos. No converter is required.
Check the installed desktop and lock screen separately.

Use a disposable session for interactive testing. The Settings client
can edit user preferences, change the default audio level and ask the
installed user broker to open other pages.
GUIDE
(cd "$stage" && LC_ALL=C sha256sum bin/* *.c *.py *.sh *.md LICENSE LICENSE-UNICODE NOTICE CREDITS Cargo.lock >SHA256SUMS)
tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner --mode='u+rwX,go+rX,go-w' \
    -C "$work" -cf - "$name" | gzip -n -1 >"$work/$name.tar.gz"
mv "$work/$name.tar.gz" "$dest/"
(cd "$dest" && sha256sum "$name.tar.gz")
