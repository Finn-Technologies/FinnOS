# Testing

Automated host suites, ASan/UBSan C++20 unit tests, VM verification, and honest gaps.

## Desktop MCP

On a Linux build run `python3 tests/test_mcp.py` after building `finn-mcp`.
Set `FINN_MCP_BINARY` for a custom build directory. The tests need no display.
On a disposable desktop try the [local and SSH examples](desktop-mcp.md).
Check Calculator shows 168, click 7 and send +45 and Enter in one batch,
then verify 52 in the returned frame. Launch another app and focus Calculator
by ID. Keep the same connection open across lock and logout and verify that
capture, input and window listing fail. Check the same refusal for a different
UID. Verify pointer and keyboard delivery on physical DRM/KMS separately.

## Desktop regression checks

At 540 × 420, check Notes with a long title and Find open. Save, Replace All
and Delete should all stay reachable. In Calculator switch between Standard
and Scientific and check the bottom row. In Monitor scroll the process list
and check column alignment. At 940 × 590 the same pages should use the extra
width. In Settings → Sound check that long labels wrap above their dividers.
Search for a single letter in Spotlight with eight matches. Arrow down to the
last match and back to the first. The highlight and all text should stay
within the results panel. Test a German keyboard with the MCP `type` step
using `Zürich Yz @ €` to exercise swapped letters, Shift and AltGr.

On Linux with Qt, `test_files_controller` exercises two controllers sharing the clipboard, asynchronous paste, cut, conflicts and recursive destinations. On a signed-in desktop, copy between separate Files processes and check the footer during a large transfer. Attach a removable drive, check that it mounts under the signed-in user and disappears from Files after unmount. Physical hotplug and DRM input still need hardware verification.

Check Recovery with `--page complete`, Setup with `--step 2` and Terminal in both themes. Click each arrow and verify Tab focus remains visible. For intermittent desktop exits, collect the event time, `journalctl -b -u finn-shell -u finn-comp -u finn-session` and `coredumpctl list`. The client disconnect test covers a broken broker socket only.

## Host Python suite (`make test`)

Runs `python3 -m unittest discover` in `tests/` (needs no display):
- `test_base.py` — base package manifests (`x86_64`, `aarch64`), boot chain & Plymouth `72×72` mark parity with OOBE, installer safety, branding guardrails, installed-app consistency.
- `test_oobe.py` — `tools/finn-oobe-apply` argument validation, marker writing, one-shot sudoers retirement, and OOBE completion checks.
- `test_ota.py` — RFC 8032 Ed25519 sign/verify, HTTP Range resume, `zstd` delta patching + fallback, staged rollout bucketing, and `systemd-boot`/`GRUB` A/B rollback simulation.
- `test_recovery_installer.py` — 15 end-to-end offline installer scenarios (`vm/finn-install.sh`, `vm/finn-chroot.sh`, GPT/MBR, UEFI/BIOS, dual-boot resize, A/B slots, reinstall, bootloader repair).
- `test_uefi_boot_harness.py` — live QEMU + EDK2 OVMF verification of `finn-bootx64.efi` GOP boot picker and systemd BLI EFI variables (skips or requires `qemu-system-x86_64` + OVMF).
- `test_login_auth.py` — login units, greeter account on every install path, the PAM stack, the `base/setup.sh` gate, the socket mode assertion, and the Settings logout wiring.
- `test_greeter_strings.py` — every greeter sentence is a catalogue key with a Turkish value, and the source only says strings the list names.
- `test_greeter_wiring.py` — the greeter is a client of the login service, not a second authority, and it is not an app.
- `test_accounts_page.py` — the Users page state machine, panel exclusivity, and logout confirmation (skips without PyQt6).
- `test_icons.py`, `test_chroot_password.py`, `test_wine_prefix_path.py`, `test_downloadable_apps.py`, `test_release.py`, `test_x86_boot.py`.
- For a local macOS package check, put `finn-darwin` on `PATH` and run
  `FINN_TEST_PACKAGE_DIR=/path/to/packages python3 tests/test_downloadable_apps.py -v`.
  The test installs each ZIP, DMG or PKG in a temporary home and compares
  the launch check of each installed app with a separate `diagnose` run.
  A copied bundle can still lack a matching CPU slice or required API.
  This check leaves the apps closed.
- `test_accounts.py` — `finn-accounts --dry-run` and fixture-based account policy (filter, UID allocation, guards, argv shape).
- `test_accounts_page.py` — the Users QML page's batch/preview/result state machine with Qt's QML engine (skips when PyQt6 is unavailable).
- `test_lock_screen.py` — a source-level regression check that the lock screen names only the current session user, has no user switcher, and has no cross-user authentication path. It does not execute a password check; `test_unlock_command` covers the argv/payload shape and the real PAM check is a VM/manual check.

## C++20 ASan/UBSan unit tests (`make test-unit`)

Built and executed under `-fsanitize=address,undefined` in `tests/unit/`:
- `test_compositor` — `SceneLayer`, `WorkspaceModel`, `InputRouter`
- `test_recovery` — `recovery_engine` (`lsblk`/parted parsing, SHA-512 verification, GPT/MBR & dual-boot planning)
- `test_bootloader` — `bls_parser` & `boot_ui` (BLS Type #1/#2, boot-counting, UKI extraction)
- `test_oobe` — 10-step `FullOobeFlow` state machine & capability gating
- `test_accounts` — account filter/UID policy, last-enabled-admin/primary/current guards, username and full-name validation, password generation, and argv builders for `useradd`/`usermod`/`chage`/`userdel`, including the rollback delete decision
- `test_unlock_command` — the lock-screen argv and NUL-terminated password payload (no display, no PAM helper)
- `test_store` — curated catalog, Flathub/winget/Aurora provider parsing, store controller logic
- `test_app_registry` & `test_session_client` — 7-source app discovery & socket protocol
- `test_compat` & `test_windows_modules` — `.desktop`, Flatpak, AppImage, ELF probe, Wine prefix/MSI/PE/ICO/registry
- `test_darwin` — Mach-O loader, ObjC runtime, plist, compiled main nib and storyboard decoding and rejection, Foundation/AppKit/Swift shims
- `test_ohos` — `.hap` ZIP reader, `module.json`, Panda `.abc` VM, ArkUI/NAPI
- `test_android` — APK/AXML/`resources.arsc` parser, DEX verifier/disassembler, installer
- `test_spring`, `test_animation`, `test_search`, `test_sys_files`, `test_shell_dock` (the pure taskbar docking rule), plus `test_tokens.py`
- `test_accounts` — human-account filter and UID policy, shadow status (including passwordless), roles, guards, and argv builders
- `test_login_session` — login marker/drop-ins, predicates, framing, the socket readers, the offer policy for LIST, and the limiter

With Xcode installed, `test_darwin` compiles guest executables for the
test process architecture. It checks fallback through missing weak
imports and the values printed by a Swift Foundation guest. To check a
Linux build, copy the compiled probe to a VM with the same CPU type and
run it with `finn-darwin run`. Compare the output with the assertions in
`test_live_swift_honest_diagnosis`.

## Lint & ISO checks

```sh
make lint                 # git diff --check, generated_tokens.hpp freshness, zero app IDs in src/comp,
                          # Python compileall, and tools/check-branding.sh
base/mkfinniso --check    # ISO profile, boot menus, branding, and dual-unit parity (base/ vs airootfs/)
```

## Linux A/B OTA loopback test

```sh
sudo ota/verify-ab-linux.sh
```

Exercises real loopback ext4 A/B slots on both `SystemdBootBackend` and `GrubBootBackend` (upgrade + health-check commit, broken update + 3-boot rollback).

## VM & visual verification

On a running Linux VM (`vm/deploy.sh`):
- `finn-comp`, `finn-session`, `finn-shell`, and `finn-wallpaper` come up cleanly under systemd.
- `finn-session --list` and `finn-session --launch <id>` launch all 11 registry apps (`settings`, `files`, `terminal`, `notes`, `store`, `viewer`, `monitor`, `calculator`, `archive`, `capture`, optional `flourish`).
- `vm/shot.sh out.png` captures the live desktop for pixel verification.
- Drag a pinned Dock app across several slots and back. Its neighbours should make room as it moves, and its new position should be saved on release. Drag out of the Dock vertically and release to cancel. Repeat with Reduced Motion and confirm a click still launches or focuses the app.

- Test a touchpad present at compositor startup and one attached afterward. Move the pointer, tap once, physically click once and scroll vertically with two fingers. A Wayland input trace should contain one press and release for each click, with vertical scroll events and no horizontal motion during the vertical gesture.
- Open Settings → Mouse & Touchpad and change pointer speed, scroll speed and natural scrolling while moving the pointer and scrolling. Each change should apply immediately to a mouse, a pointing stick and a touchpad without restarting the session; touchscreens and tablets should stay unaffected.
- Open two apps with editable fields. Close the focused app, focus the surviving window and type into it. The compositor should stay active and deliver the keystrokes to that window.
- Leave an editor focused and open a second client with several windows, including a dialog. Terminate that test client without closing the windows individually. Check that all its rows disappear from `windows.tsv`, `systemctl show -p MainPID -p NRestarts finn-comp` remains unchanged and the editor accepts typing again without a click. Repeat after launching the client from a status item.

Login and logout need the VM and a real PAM stack:

- Boot and land on `finn-greeter`, not the desktop: no dock, no shell. `systemctl status finn-session finn-shell finn-wallpaper` reports a failed condition until someone signs in.
- Five wrong passwords show the service's countdown; wait it out and sign in with the right one. A disabled account and a wrong password must answer the same way at `AUTH`.
- `chage -d 0 <user>` produces the change screen, and the new password starts the session. With `FINN_LOGIN_AUTH_DEBUG_PROMPTS=1` set on `finn-login-auth`, the journal shows the prompt texts and which answer (old/new) was used.
- A standard account signs in with its own `id`, `$HOME` and `loginctl show-user <name> -p State` = `State=active`; `loginctl list-users` may also name the lingered bootstrap `finn`, which is the provisioning account, not a second session.
- Settings → Users → Log out returns to the greeter. `pgrep -u <name>` is empty, `/run/user/<uid>` is gone (except the lingered `finn`), `/run/finn/login-user` is gone, and the logout request leaves no pending lock state.
- Lock the screen, then log out from Settings while locked: the greeter and the next session must be unlocked.
- `systemctl kill -s KILL finn-greeter` at the login screen brings it back; a reboot shows the greeter and the login drop-in has been removed.
- A stale `/run/finn/login-user` with no session behind it is reconciled on service restart, not answered `ERR session-active` forever.
- A machine without `/var/lib/finn/oobe_complete` runs OOBE instead of the greeter; after OOBE the next boot shows the greeter.
- Suspend wakes back to the greeter; restart reboots.

### Compatibility windows

- With an isolated `FINN_WIN_PREFIX`, launch `finn-win notepad.exe`. Check
  the caption, File menu and Open dialog at 100% and 150%, then change the
  theme and relaunch. Check minimize, maximize, restore and close. Verify
  that the prefix has a private symbol font and Wine's original is unchanged.
  Repeat with a user-supplied Marlett and verify that the runner skips it. See
  [Windows coverage](windows-app-coverage.md#window-decorations).
- Open two Notepad windows at once with the same empty Wine prefix.
  Check for one setup dialog in the selected theme, then drag one
  Notepad window aside. Each window should have its own single caption.
  Close the first and type in the second. Repeat with light and dark
  themes, using a fresh empty directory each time.
- Drag Notepad's title bar to the left edge. The split picker must
  exclude the fullscreen shell. Dismiss it, launch Base64, drag it to the
  right edge and choose Notepad for the other side. Switch between them. At 150% and
  1440 × 900, expect 716 × 777 per pane with the menu bar and 716 × 822
  without it. In a Wayland trace check the viewport source dimensions,
  the resize acknowledgement and the final button release. Copy
  `Hello FinnOS` from Notepad to Base64, then paste the encoded result
  back into Notepad. Hold the button across the focus change and repeat.
  Check the Edit menu and close both apps using their title bars.
- Open a two-file ZIP in 7-Zip File Manager and click Test. Check the size of
  the result dialog and click OK. With Wayland tracing, compare the visible
  viewport to the frame recorded in `/run/finn/state/windows.tsv`. In the
  ARM64 VM at 150%, a Notepad surface used an 896 × 768 buffer for an
  855 × 641 viewport and a 570 × 427 destination. The window measured
  855 × 641. The 7-Zip result dialog measured 222 × 196.
- Open a multi-page PDF in SumatraPDF 3.6.1 x64, page forward, maximize,
  restore and close the viewer. Check its [per-app Wine setting](windows-app-coverage.md#window-decorations)
  if the control area is blank. Verify that other programs keep the default.
- For [the example Cocoa apps](darwin-framework-coverage.md#applications-exercised-on-arm64),
  run `finn-darwin diagnose App.app`, then `finn-darwin run App.app` on a
  matching CPU. Exercise the controls and check the result. Open and dismiss
  the app menu, check that the guest regains keyboard focus and use Quit.
  Remove the declared main nib from a disposable copy. Diagnosis must exit 2
  with the missing file name and launch must exit without a hidden event loop.
- With Notepad focused, open Search and launch Itsycal. Type in
  Notepad without clicking it again. Open the calendar and use the gear
  menu to quit. Press Return and type another line. The keystrokes should
  go to Notepad and Itsycal should stay closed. Repeat with a quick click
  and with a pause while the mouse button is down. Close Search with
  Escape and verify that Return cannot activate the previous result.
- Launch the installed DeskTimer bundle from the session at 75%, 100%,
  125%, 150% and 175%. Compare its 480 × 400 point frame with the measured
  widths of 360, 480, 600, 720 and 840 pixels. At 150% start the timer
  and check that the alert accepts both pointer and keyboard input.
  At 200% and 300%, check for widths of 960 and 1440 on a 1440 × 900
  output. The desktop constrains the height. Maximize and restore at
  200%, then repeat with Notepad and check for a single title bar.
- At 150% scale, open a Wayland combo box and a nested menu. Compare
  the list width and left edge with the field. Move the window close
  to the bottom right and pick an entry above the field and in the
  left-opening submenu. Check the text the app receives. Stop the test
  client with both menus open and check the compositor process and focus.
- Install Itsycal 0.29.0 from the published ZIP in an isolated home. Click
  the day number in the menu bar. Compare it with the local date and
  switch between light and dark while the app is open. Check the number
  remains legible with a different theme in the app. Compare the month, weekday headings and 42 day labels
  against the calendar, including the adjacent months. Check that the
  navigation images are present. Click another date in the current month.
  Today's accent outline should remain, with a separate outline on the
  clicked date. Use Next and Previous across a year boundary. Select
  February 29 in a leap year, check the outline ends there and return
  with Today. Click the gear, click outside the popup, then open it
  again. Drag the window and verify that the popup follows it. Choose
  Quit Itsycal. Check that the status and popup files disappear and
  the compositor process stays up.
- In Itsycal Settings, select About and compare the build number with
  Info.plist. Return to General, then choose About from the gear menu.
  Check the selected toolbar item, the window size and the visible panel.
- With networking isolated, choose Check for Updates in Itsycal 0.29.0.
  Dismiss the app's configuration warning, advance the month and repeat
  the check. Verify that Quit stops the process cleanly and removes its
  menu files. This tests the error path only.
- In Appearance, select each menu icon and compare it with the menu
  bar. The grid and face should disable the month and weekday options.
  Select the filled date and enable month and weekday. Verify the date
  order and day name against the local calendar, then relaunch and check
  that the same settings persist. Restore the day-only icon after testing.
- In Settings, change the hourly checkbox and window position in the
  isolated home. Quit and relaunch, verify both values, then restore
  them. Confirm that the automatic update checkbox stays disabled when
  its updater is missing. This checks preference storage only.
- Choose Go to Date, change the year to 2028, enter February 29 and
  press Return. Verify the selected date and reopen the field. Try Escape
  and a click outside, then confirm a change with the arrow button.
  Repeat on Intel with the universal build linked in
  [the compatibility table](darwin-framework-coverage.md#intel-linux-and-universal-bundles).
  Verify the day numbers fit and remain centered in both appearances.
- At 150% scale on a 1440 × 900 desktop, open a large Cocoa window with
  a global menu. Check `#TOP` in `dock-targets.tsv` and the frame in
  `windows.tsv`. With a 45-pixel menu and a 78-pixel dock the maximized
  frame starts at y = 45 and is 777 pixels tall. Check the menu shortcuts,
  maximize, restore and minimize. The reservation should clear on minimize
  and return on activation from the dock.
- Build the Base64 target linked in the Cocoa examples for arm64 in Release
  with the deployment target set to macOS 12 and code signing off. Install
  the bundle, run the installed copy, encode `Hello FinnOS` and paste its
  result into Decode. Verify the original text, read-only output, draggable
  split, complete labels and Ctrl+Q. Open About from the global menu, check
  the version and website, close it, type into the main window and reopen
  About. The text should remain in place. Remove the view nib from a disposable
  copy and check that diagnosis identifies the missing file and exits 2.
- Build and install Rechner with the same settings. Click 7, *, 6 and =.
  Clear twice, then divide 1 by 4. Clear twice and press 2, ∑, 4 and =.
  The history should contain 42, 0.25 and 9 with legible operators.
  Check all four group titles and the input and output fields.
- Build the linked DeskTimer Release target with the same settings and
  run the bundle on the matching architecture. Set Sec to 15 and click
  Start. Confirm that the digits change every second and Stop becomes
  available. Click Stop with time remaining. Wait three seconds, check
  the digits are unchanged and click Start. Dismiss “Time elapsed!” with
  OK, repeat with Return and verify Start is available again. Check the
  open alert across a theme switch. With no system sounds installed,
  the sound selector should stay empty and disabled.
- Present a three-button `NSAlert` with its third button disabled.
  Check that a disabled click keeps the alert open, and that the first
  two choices deliver 1000 and 1001 on separate runs. Verify the sheet
  completion sees changes to a captured `__block` variable made after
  presentation, and that `runModal` waits for the button click.

## Honest testing gaps

- **Physical bare-metal DRM/KMS & `Qt6WaylandCompositor` runtime**: The rewritten Qt 6 compositor and QML shell have been verified via ASan/UBSan unit tests and Qt 6 offscreen rendering, with Linux VM testing ongoing; broad bare-metal GPU (Intel, AMD, NVIDIA) and multi-monitor hotplug matrices are untested. `test_display_modes` covers synthetic sysfs/EDID parsing and mode validation, not an actual KMS modeset or Qt's config hot-reload.
- **Input hardware**: Real multi-touch touchscreens, Wacom/stylus tablets, and hardware suspend/resume cycles on bare metal are untested.
- **Real-disk A/B power-cycle rollback**: Verified on Linux loopback images (`ota/verify-ab-linux.sh`) and host tests, not yet across physical power-loss cycles on bare metal.
- **Third-party toolkit & guest coverage**: GTK3/GTK4/Electron/Steam/complex macOS/OpenHarmony/Android apps are only partially exercised; see the individual `docs/*-coverage.md` pages.
- **Last-enabled-admin UI branch**: On the test VM the only enabled administrator is also the primary account, so the page refuses that row through the current/primary guard and the last-enabled-admin branch cannot be reached there. `tests/unit/test_accounts.cpp` covers the branch directly; a VM with a second non-primary admin would exercise it end to end.
- **Mutating `finn-accounts` verbs**: `create`, `import`, `set-role`, `set-enabled`, `passwd`, `delete`, and rollback are covered by VM manual checks only, not by the automated suite. The host tests cover the pure policy, argv builders, and the QML state machine around them.
- **Fast user switching**: not implemented, so it is not tested. The login path is one account at a time; a concurrent desktop or switch-user menu has no coverage because it does not exist.
- **aarch64 VM login**: no aarch64 build or run was performed; the PAM prompt sequence and seat handoff are verified on `x86_64` only.

## Recovery interface

Configure with `-DFINN_RECOVERY_TESTS=ON`, build the `test-recovery-ui` target
and run `build/apps/recovery-mode/test-recovery-ui` on Linux with Qt Test.
It checks the desktop pointer pixels and hotspot, clicks through the overlay,
interrupts navigation with Escape and reopens Install with Return. It also checks background log loading, Network and Keyboard navigation, and access to all ten rows at 800 × 600. It does
not start an installation. On a recovery boot, still check physical mouse and
touchpad motion, text entry, terminal resizing and frame pacing on linuxfb
and EGLFS.
