# Changelog

The shape of this file is the shape of the project: the system is small,
and the changes to it are worth reading.

## Unreleased

- eMMC, SD, and USB flash under 64 GiB can take a single-system install from 8 GB (8,000,000,000 bytes), with a 256 MiB EFI partition. A/B rollback still needs 14 GiB. USB hard disks and USB SSDs of 64 GiB or more keep the 12 GiB layout. USB flash and UFS use deadline scheduling and a 512 KiB readahead instead of the SSD queue.
- The startup menu lists an `/EFI/Linux/*.efi` file only when it has a UKI `.osrel` section. A PE header whose `e_lfanew` does not fit in the file is rejected instead of being read past the buffer.
- Android apps keep the message on their own exception and error types. `StringBuffer` is no longer treated as a `StringBuilder`.
- **Network settings: joining networks, saved profiles, VPN and proxy (`apps/settings/`, `tools/finn-wifi-join`, `tools/finn-vpn`, `tools/finn-proxy`, `src/ui/i18n/`)**: Wi-Fi → **Other network** joins a hidden SSID, a WPA2/WPA3 or Enhanced Open network, and a WPA-Enterprise network with PEAP/MSCHAPv2 or with TLS and a client certificate and key. The password reaches the root helper on stdin, never in `argv`. **Saved networks** is a page of its own that fills the window; each row shows whether the profile is connected or connects automatically, and opens a profile page with **Connect automatically**, **Priority**, **Metered network**, the per-network **MAC address** mode and **Forget**. Network also gains **VPN** (list, connect, disconnect, WireGuard import), **Proxy** (manual HTTP/HTTPS and bypass), a captive-portal notice, and cloned-MAC and hostname fields in Network Details. English is the source language and now has an explicit identity catalogue (`en.json`) so the English fallback is testable. Screenshots `09`–`18` are in `docs/network-settings/` (`16`–`18` in English).

## 0.0.3 (2026-12-12)

- Recovery puts all ten actions in one list beside the Finn mark and title. It uses the first-time setup layout and desktop pointers. Page changes use lighter motion and log reads and image checks run in the background.

- FinnUI toolbars wrap in narrow windows. Spotlight scrolls long result lists, Settings wraps longer labels, and Notes, Calculator and Monitor fit more controls on small displays.
- Desktop MCP resolves typed characters using the desktop’s keyboard layout and variant, including Shift and AltGr.

- Desktop MCP clients can inspect windows, launch apps, capture the screen and send batched keyboard and pointer input locally or over SSH on an unlocked desktop.

- Files supports cross-window copy and cut, shows transfer progress and mounted volumes, and opens Terminal in the current folder.

- The signed-in desktop requests automatic mounting of supported removable drives through UDisks.

- Terminal follows light and dark appearance across tabs, split panes and scrollback.

- Recovery fits the restart instructions and offers a single-system erase option alongside default A/B rollback. Setup and Recovery arrows accept click focus as well as keyboard focus.

- A session broker disconnect during a request now returns a client error without terminating the caller.

- The greeter shows each account once. Idle locking waits for sign-in, and the dock disappears immediately when the screen locks.

- Settings now shows each page title once in the window header. Software Update fills the pane with the same compact wordmark as About, one monochrome action and 32 px full-color app icons in release notes. The information button opens technical details.

- The lock screen accepts typing without a click when setup or wallpaper is also fullscreen.
- Flourish opens the requested address on startup, shows loading feedback and uses software video decoding with the Qt Quick software backend by default.
- Settings gives longer labels more room. App sidebars bring the selected row into view and highlight it in heavier type.
- Buttons ease into hover states and pages fade in briefly on navigation. Reduced Motion skips both effects.
- The desktop lock screen has a wider password field and a larger submit button.
- **Terminal: themes, settings, split & fetch-follow (`apps/terminal/`, `tools/finn-fetch.cpp`, `tools/finn-theme`, `base/airootfs/etc/skel/.bashrc`)**: The terminal ships the palettes people search for — **FinnOS** (default), Dracula, Nord, Gruvbox Dark, Tokyo Night, Solarized Light and a green-phosphor **Hacker** scheme — plus **own themes**: `finn-theme new NAME` copies a commented template into `~/.config/finn/terminal-themes/*.conf`, which both the terminal (Darstellung panel → ↻) and finn-fetch load on top of the built-ins. Block elements (█ ▀ ▄ ░ ▒ ▓, quadrants, partial blocks) are now painted as **real rectangles instead of font glyphs**, which removes the seams and black gaps in fetch/block art for good. Every scheme paints its own canvas wash and answers OSC 10/11 with its true background; light schemes get a nearly opaque bright canvas. The Darstellung panel lists all schemes dynamically (custom ones included), a −/＋ size stepper and toggles for cursor blink and copy-on-select, all persisted. **The running fetch follows theme switches live** (the terminal publishes its scheme to a state file; new shells additionally get `FINN_TERM_THEME`), fetch text contrast was lifted (labels/hint line), the default theme is simply named **FinnOS**, and the Hacker fetch spans the full terminal width with a persistent subtle **matrix rain** beside the panel. The default prompt is the two-line `╭─ finn@finnos ~/pfad (branch)` / `╰─❯` style, and opening a terminal shows a `fetch --once` banner **without controls** — the interactive fetch with hotkeys stays a manual `fetch`. **Split View is now browser-style**: the toolbar button carries a two-pane icon, splitting with a single tab creates a real second tab, both panes show real tabs side by side, and clicking a pane makes its tab active and swaps the panes. Verified in the VM: prompt/banner on open, Dir row, live theme-follow, custom theme in panel and fetch, split with auto-tab, matrix rain, gap-free logo; `test_terminal_vt` passes.
- **Network details: live IPv6, autoconnect and MTU (`apps/settings/`, `src/ui/i18n/{tr,de}.json`)**: Settings → Network now opens a **Network Details** page instead of adding rows to the main page. It shows the connection name/device/type, the current IPv4 address and gateway, IPv6 global/link-local/gateway, the DNS servers with a `From DHCP`/`Manual` subtitle, and the hardware facts (driver, MAC, link speed, MTU). Autoconnect is a toggle; IPv4 has Automatic/Manual/Disabled with validated address, mask and gateway; DNS can stay automatic or take manual servers and search domains while IPv4 stays on DHCP; MTU accepts 576–9000 and writes the Ethernet or Wi-Fi property. Every change runs `nmcli connection modify` + `connection up` through sudo, shows an administrator-password field only when sudo asks for one, and reports success or the error on the page. The interface list now carries a real state (`Connected`, `Link up`, `Connecting`, `No cable`, `Down`), the global IPv6 address and the MAC. The Apple WLAN row is hidden unless setup is needed. Verified in the VM against a fake `nmcli` (IPv4 disabled/auto, autoconnect off/on, MTU apply); real hardware, Wi-Fi and IPv6 editing remain untested. See `docs/network-settings.md`, `docs/network-drivers.md` and `docs/network-settings-vm-test.md`.
- **Terminal: real VT layer, full keyboard, and pacman-clean rendering (`src/common/terminal_vt.hpp`, `apps/terminal/`, `tests/unit/test_terminal_vt.cpp`)**: The terminal's VT handling moved out of the Qt painter into a Qt-free, unit-tested screen model (`VtScreen`) and grew the sequences real programs send: erase-display modes 0/1/3 (before, `ESC[J` alone left garbage behind every shell redraw, which is what made arrow-key history look broken), cursor-horizontal/vertical absolute, next/previous line, erase/insert/delete characters, insert/delete lines, xterm/DEC save-restore cursor, DECSTBM scrolling regions (vim, less and pacman redraw inside their region instead of trampling the screen), the alternate screen (`?1049`, so vim and less no longer pollute scrollback or leave fragments after quitting), cursor visibility (`?25l/h`, so pacman's progress bars no longer blink a phantom cursor over their redraw), deferred autowrap (no more phantom doubled columns at the right edge), and SGR with 16/256-colour/truecolor foreground and background plus dim/italic/underline/reverse/strike, with back-colour erase so cleared areas keep the current background. UTF-8 decodes statefully across PTY read boundaries, so split multibyte characters no longer render as pairs of replacement glyphs. The keyboard now sends what the keys mean: Insert (`ESC[2~`), Delete (`ESC[3~`), Home, End, PageUp/PageDown, F1–F12, Shift/Ctrl/Alt-modified arrows as `ESC[1;5D`-style sequences (word jumps in readline), Alt+key as ESC prefix, Ctrl+Backspace as `0x17`, Shift+Tab, and application cursor keys (`DECCKM`) when the program requests them, so vim's hjkl-mode arrows behave. PageUp/PageDown page the terminal's own scrollback on the primary screen and reach the program in the alternate screen; `Ctrl+Shift+K` clears screen and scrollback; `Ctrl+PageUp/PageDown` switch tabs. Pasting honours bracketed paste mode. Painting is run-based instead of per-cell (one fill and one text call per style change), the cursor blinks and goes hollow when unfocused, and a scrollbar shows the scrollback position. Selecting text fills the primary selection for middle-click paste, Ctrl+wheel zooms the font, and the fallback font is DejaVu Sans Mono (Qt's generic monospace pick insets its half-block glyphs, which striped block art).

- **Terminal: the most-requested features (`apps/terminal/`)**: Scrollback search (`Ctrl+Shift+F`, the single most requested terminal feature per Ghostty's 1.3 notes and the 1,600-user terminal-frustrations survey) highlights every case-insensitive match in yellow and the current one in purple, walks them with Enter/Shift+Enter or the bar's arrows, shows an n/m counter and scrolls to each hit; new output and clears re-run the search. Smart `Ctrl+C`/`Ctrl+V` follow the Windows Terminal convention — with a selection they copy/paste, without one `Ctrl+C` still interrupts. URL detection puts an enabled **Open URL** entry in the context menu when the right-click lands on an `http(s)://` or `www.` token and opens it through `finn-open`. **Copy All Output** copies the whole buffer (scrollback + screen) and lives, with Select All, Paste, Search, New Tab, Split and Clear, in a new three-dots overflow menu next to the window controls; the right-click menu gained the same entries. Tabs are renamed in place with a double click (program-set titles no longer overwrite user-renamed tabs), close with a middle click, and the view drops the extra 2 px row leading so block art renders without stripes. Verified by `tests/unit/test_terminal_vt.cpp` (9 groups: wrap, scrollback, erasure, SGR, regions, alt screen, save/restore, split UTF-8, modes); the Qt renderer itself still needs a `make apps` on the dev VM to compile-check and a visual pass with pacman, bash history, vim and less.
- **`finn-fetch` 2.0 (`tools/finn-fetch.cpp`, `tools/CMakeLists.txt`, `Makefile`)**: FinnOS's own fetch, written from scratch, now renders the Finn mark analytically: the four brand shapes (rounded square, circle, star, diamond from `assets/icons/shell/finn-logo-*.svg`) are evaluated as signed distance fields with 4x4 supersampling into half-block art (quadrant blocks turned out striped on fonts that inset them, so the crisp half-block form ships), coloured with the vertical brand gradient `#5CAEFF` → `#0066DB` → teal. On a terminal the mark materialises out of sparse braille samples in a diagonal wave over ~340 ms; every frame is one `write()` with deduplicated SGR runs inside DEC SET sync mode 2026, the cursor hides for the animation and is restored even on Ctrl+C. In pipes, CI, `NO_COLOR`, `--plain` or `--no-anim` it renders instantly. Facts are read honestly from `/proc`, `uname`, `/usr/share/finn/version` and the pacman local database — a missing fact is omitted, never guessed; memory shows a ten-step accent gauge.
- **Apple iMac Wi-Fi in Settings → Network (`apps/settings/`, `tools/finn-apple-wifi`, `base/packages.x86_64`)**: iMacs from 2006 to 2015 use the Broadcom cards this page knows: `b43` and `brcmsmac` cover the 2006–2012 models, and the BCM4360 in the late-2013 to mid-2015 iMacs (iMac14,x and iMac15,1) needs Broadcom's proprietary `broadcom-wl`, which FinnOS does not ship. The Network page now shows an **Apple Wi-Fi** row when that hardware is present. Its subpage reports the chip and the bound driver. When the proprietary b43 firmware is missing, one button downloads and installs it after an explicit licence notice; when the card is a BCM4360, the page offers an **Install** button that installs `broadcom-wl-dkms` through pacman after the same licence step. The brcmsmac firmware ships through `linux-firmware-broadcom`; the b43 firmware is never shipped. The kernel drivers are GPL-2.0 and the firmware is proprietary, while FinnOS's own code stays MIT. The page's strings ship in Turkish and German (`src/ui/i18n/{tr,de}.json`); untranslated text falls back to English.

- Wayland drop-downs and submenus follow their window's scale and
  open beside their controls at fractional display settings.
- The menu bar gives wider date icons room for the month and weekday
  while preserving the height of nearby icons.
- Mac apps can list folders using file URLs. Filenames containing spaces,
  non-ASCII letters or URL delimiters survive a round trip.
- Cocoa apps can distinguish the main thread from a worker. Dismissing
  Itsycal's unavailable update alert now returns to the calendar.
- Cocoa apps can draw separators and rounded boxes with their own border
  and fill colors. Itsycal now shows the handle under its calendar grid.
- Swift apps can cast `Any` to the matching `Int`, `UInt`, `Bool`,
  `Float`, `Double` or `String`. Long UTF-8 literals keep their text,
  and printed numbers keep the precision needed to read them back.
  Swift boxes for those values preserve copy-on-write behavior.
  Weak references to Swift and Objective-C objects now clear when the
  last owner releases them, including after a weak reference is moved.
  Swift file URLs keep their path when copied and passed to Objective-C.
  Cocoa apps can exchange lists of URLs, text, integers and booleans
  between Swift and Objective-C. Swift string comparisons and hashing
  recognize canonically equivalent Unicode text on ICU builds.
  FileManager calls from Swift can read directory entries as URLs,
  compare file keys and handle a missing directory.
- Compiled Mac interfaces can show integer fields with zero padding and
  pop-up menus populated through an array controller. Empty bound menus
  and buttons without an action stay disabled.
- Mac callbacks keep their captured values when the function that
  created the callback returns. A copied callback shares changes to
  variables declared with `__block`.
- Cocoa alerts present the app's buttons and return the selected choice.
  DeskTimer can show and dismiss its visual alarm in a window-modal dialog.
- Cocoa countdowns can read and move the next timer deadline. Delayed
  repeating timers skip missed ticks and keep their original cadence.
- Core Graphics and Foundation split a rectangle from the requested
  edge, including the right and upper edges, and limit oversized slices.
- macOS apps can read the US keyboard layout and translate Shift,
  Caps Lock and shifted punctuation.
- macOS apps can compute SHA-1 checksums with the SDK's incremental
  and one-shot APIs.
- Itsycal shades the selected weekday columns in light and dark mode.
- macOS settings grids can move columns and show labeled checkboxes.
  Itsycal keeps selected weekdays when the first day of the week changes.
- macOS windows and their inner views can grow and shrink together.
  Itsycal shows the full calendar at all three sizes and can add week
  numbers without clipping the last day of each row.
- Itsycal applies datetime patterns as you type. Clearing the field
  restores the icon. Its Help links pass the app's saved URLs to FinnOS.
- With ICU installed, macOS apps can format dates and day names for a
  selected locale, including Itsycal's optional month and weekday.
- macOS segmented controls show an app's text and images, update the
  selected option and send the change to bound preferences.
- macOS apps can measure and draw labels into icons with their chosen
  font and set accessibility text on independent copies.
- macOS toolbar buttons can switch settings tabs. Itsycal opens the
  About panel from both its toolbar and its gear menu.
- Supported macOS settings panels save checkbox, text and menu edits
  and reflect changes made by the app.
- Resetting an app preference restores its registered default. Bound
  macOS properties receive numeric changes with the expected type.
- macOS panels can measure their contents, display checkboxes and
  drop-down menus, and switch between child views.
- macOS dialogs with flexible margins give longer labels and lists
  room to show their full text.
- The menu bar displays images drawn by macOS apps, including the current
  day on Itsycal's button. Template icons follow the desktop theme.
- Windows with padded Wayland buffers and small fixed-size dialogs keep
  their proportions. A late scale change keeps the frame inside the usable desktop.
- At 200% and 300%, Wayland windows following the preferred scale keep
  their proportions when resized to fit the desktop.
- Snapped windows resize to fit their pane. Dragging a client title bar
  releases the mouse button when the window lands.
- The split-screen picker excludes fullscreen and minimized windows,
  including the shell overlay.
- The desktop reserves room for a visible global menu so it leaves window
  titles and controls accessible.
- The shell releases the top bar when a macOS menu app stops unexpectedly.
- Closing Search or a macOS menu returns typing to the previous visible
  window. A hidden search field cannot launch the last result again.
- The compositor waits for all windows of a disconnected client to close
  before restoring keyboard focus. Closing a group of windows from a
  status item returns typing to the previous desktop window.
- The macOS installer reports launch check failures even when it copied
  the application successfully. Disk image errors identify a missing
  extractor or show which tool failed and its exit code when available.
- Windows apps keep a single Wine or app-drawn title bar. FinnOS no longer
  crops captions by executable name. `finn-win` updates standard Wine
  caption colors, typography and metrics on new and existing prefixes.
  It draws four FinnOS window symbols in a private copy of Wine's symbol font.
- Windows apps launched together share the first setup of their Wine
  prefix, so each launch can read the imported window settings. Wine's
  first setup dialog uses the selected colors and scale in a new prefix.
- First launch allows extra time to create the Wine prefix on slower
  systems. A failed setup reports the prefix and retries on the next launch.
  Only `finn-win init` forces a Wine prefix update.
- The session applies the desktop scale once when launching installed
  macOS apps. A 480 × 400 window opens at 720 × 600 pixels at 150%.
- `finn-darwin` loads simple compiled Interface Builder windows, controls and
  menus for same-CPU Objective-C apps. Diagnosis reports missing or
  unsupported main interfaces. The shell keeps a guest's menu open during
  the focus change and returns focus on dismissal.
- Cocoa notification callbacks keep their captures alive after registration.
  Apps can remove a listener during delivery and receive UI updates on the
  main thread.
- macOS apps can reschedule dispatch timers after launch. Cancelling a
  timer or replacing its callback releases the captured objects once the
  active callback returns.
- AppKit delivers launch, text edit and window close notifications to
  registered listeners. Window delegates receive the closing window.
- Cocoa apps now count and index text using UTF-16 units. For example,
  `NSString.length` returns 8 for `İstanbul`.
- The Cocoa runtime reads Unicode literals in Mach-O executables, including
  mathematical symbols and emoji.
- Cocoa apps can encode and decode Base64 strings and binary data with
  `NSData`.
- Older macOS apps can read simple keyed preferences, look up common
  filename extensions and exchange Objective-C method implementations.
- Apps can read an embedded framework's own metadata and save top-level
  binary preferences across launches.
- The macOS runtime can load an initial storyboard window and connect its
  controllers, tabs, resizable split panes and plain text editors. Edited
  text reaches the guest app's delegate.
- Compiled Cocoa windows now support titled groups, multiline text fields
  and actions and outlets attached to button and text cells.
- Cocoa apps can change menu actions at launch and use a window
  controller to open a second interface file on demand.
- macOS apps can attach a content view controller in code. If an
  independent helper declines initialization, other windows still open.
- Programmatic Cocoa views now initialize their children, including on
  ARM64 apps that bind several named views at once. Text fields support
  integer values and formatting. Unhiding an app keeps helper windows hidden.
- Intel macOS apps now center and right-align text consistently in code
  and in compiled interfaces.
- Cocoa windows now apply a subset of programmatic Auto Layout, including
  safe area anchors, Visual Format spacing and intrinsic view sizes.
  The published Itsycal 0.29.0 app draws its month grid.
- Cocoa apps can show a transient date picker in their window. Itsycal's
  Go to Date menu accepts a date by keyboard or pointer.
- Installed macOS apps can use linked grayscale button images from
  `Assets.car`, including the month controls in Itsycal.
- The macOS runtime reads named sRGB colors from compiled catalogs and
  refreshes guest windows and labels when FinnOS changes appearance.
- Cocoa date formatters and calendars use the desktop time zone.
  Calendar days follow local changes in the UTC offset.
- Custom Cocoa views draw lines, tangent arcs and filled or outlined
  shapes. Itsycal shows the current day and responds to date selection.
- Intel Cocoa apps can read rectangles returned by Objective-C methods
  and their superclass implementations.
- Mac apps can detect a missing optional function and use their built-in
  fallback.
- Swift guests can read Foundation values on Intel and receive notification
  names and optional objects on both architectures. Swift printing handles
  single-precision numbers and Boolean values in reused buffers.
- Mac apps using the legacy file tree API can walk directories and read
  disk space and file counts on both architectures.
- Cocoa apps can insert commands into popup menus. The Itsycal gear menu
  follows the window and can be reopened after dismissal. Switching focus
  to the shell preserves commands such as Quit.

- Settings' Sound page no longer offers controls that can never act. There is no system-sound player and no sound files in the image, so the alert-sound picker, alert volume, and the three interface-sound toggles are drawn disabled with the reason named, and the preview button no longer claims to play a sound. The saved preferences are kept for when sounds land.
- Store no longer invents facts: the detail page's Version tile shows "Not reported" instead of "Latest" when a provider reports no version; downloads without a Content-Length stay indeterminate instead of showing a fabricated 30%; Aurora and winget items no longer carry "Verified Publisher" badges that nothing verified; curated catalogue sizes are gone rather than shown as measured; and the Windows-installer dialog's **Run Windows version anyway** button is disabled with a reason when no `finn-win`/Wine runtime exists.
- The lock screen surfaces a failed power action ("Power action unavailable") instead of leaving the button looking dead, matching the greeter.
- Settings → About reports missing hardware as missing: no invented device name, CPU model, GPU vendor, 60 Hz refresh rate, or unconditional "Unified Memory".
- Settings → Users shows "Could not read the account list" instead of a fabricated signed-in identity card when the account list is unreadable.
- The Mouse & Touchpad page says what it controls (mice and touchpads through `finn-comp`; touchscreens/tablets stay on Qt's seat) and that tap-to-click is always on. The Bluetooth page says "Paired devices" — no discovery scan is started.
- Release pipeline hardening: the OTA `min_version` floor defaults to the tree's `VERSION` (the old `0.1.0` default blocked every 0.0.x machine), refuses a floor newer than the release, and the OTA workflow now refuses a version input that disagrees with `VERSION` and a signing key whose public half does not match the shipped `ota/finnos-ota-pubkey.pem`. The ISO workflow gained the tag↔`VERSION` agreement check the runtime workflow already had. The one-shot 0.0.1B scheduled-release cron and its time gate were retired; dispatching it now publishes the tag it is given and re-points the channel, verifying the live manifests against the shipped key.
- The live ISO's serial console now autologins as root like tty1 does (root's shadow entry is locked, so a serial getty without `--autologin` could only ever answer "Login incorrect" — found by booting the aarch64 ISO headless). The graphical session itself verified on the same boot.
- `finn-login-auth` logs a failed `chown` of the user runtime directory instead of ignoring it (makepkg's `-Werror=unused-result` failed the runtime-package build on both arches).
- Fixed the red CI on `main`: `tests/test_settings_pages.py` still expected the Users page inline in `SettingsApp.qml` after it was extracted to `AccountsPage.qml`; the checks now pin the extracted component, its controller verbs, and its Turkish catalog coverage.

- Settings pages share one calm layout: a page header, a section label, 8 px cards with 1 px hairlines and 14/20 row text, reflowing to one column in narrow windows. The Users page keeps its existing layout.
- Opening a known Windows installer now shows the a standalone suggestion dialog instead of running it immediately. The sheet names the native Linux app, a Linux alternative, a built-in FinnOS app, the official web version, or explains why the app is not needed on Linux; **Run Windows version anyway** still starts `finn-win`. Unknown installers and files inside the Wine prefix keep the direct path.
- Settings has a Mouse & Touchpad page for pointer speed, scroll speed and natural scrolling. `finn-comp` applies the saved values live to mice, pointing sticks and touchpads through its libinput path context; touchscreens and tablets stay on Qt's seat. The udev rule now claims every relative pointer device instead of only touchpads.
- ARM64 optical media load GRUB from a 16 MiB EFI image. The installer kernel and initramfs are read from the main disc volume.
- Settings, first-time setup and recovery show the result of each Wi-Fi connection. Recovery scans and connects asynchronously with the shared NetworkManager timeouts.
- Files opens PDFs in Viewer with continuous scrolling, thumbnails, search and text copying.
  A registered browser still opens PDFs on systems where Viewer has been removed.
- Settings → Users now hides system accounts, supports administrator/standard roles, disabling, bulk creation with generated passwords, and keeps home directories unless explicitly deleted.
- Added the `finn-accounts` helper and shared account policy. Settings makes every account change through it, as root, with passwords on a pipe rather than an argument; see `docs/accounts.md`.
- Runtime package updates, VM deployments and offline installations now install the touchpad, backlight and storage udev rules together.
- Dock app icons keep the same `6 px` to the pill edge on all four sides. They sat `4 px` from the top and `8 px` from the bottom.
- Rows in the Store's downloads panel stay in place while a download runs. The panel rebuilt every row on each progress update, which made the progress bar jump and the Cancel button flicker.
- The desktop right-click menu stays beside the pointer when the shell and display use different coordinate scales.
- **Install File** in Store, and the file pickers in Flourish, open a dialog. The app aborted instead, because its QML harness could not create widgets.
- Touchpads added after startup can move the pointer, click and scroll. Tap and physical clicks send one button press each, and two-finger scrolling uses the distance reported for that gesture.
- An app that crashes or is killed no longer takes the desktop down with it. `finn-comp` read the closed app's surface while moving keyboard focus and crashed, closing every other app.
- Multiple local accounts can sign in and out on one machine through a native greeter and `finn-login-auth`; an expired password is changed before the session starts, and disabled or passwordless accounts cannot sign in. Only one account is signed in at a time, and Settings → Users now has **Log out**.
- The lock screen shows and unlocks only the account that owns the running session. It listed every interactive account, offered `su` for the others, and let an empty password through the passwordless check; it still has no switch-user control — signing out from Settings returns to the greeter.

## 0.0.2 (2026-12-07)

### Added

- **Accessibility, Localization, Audio & Desktop Polish (#39–#56)**: Added pointer-following Screen Zoom (also offered during OOBE), full desktop i18n language application across FinnOS apps and shell, automatic PipeWire audio output recovery when no default sink is set, OOBE keyboard suggestion from language/region + audio group membership + light/dark selection contrast + `Türkiye` region name, optional dark-mode wallpaper dimming synced with compositor window blur, live Dock icon reordering preview, Settings sidebar section dividers, and measured Flatpak dependency install progress in Store.
- **2-finger trackpad pinch zoom (`src/comp/pointer_gestures.{hpp,cpp}`, `src/comp/server.cpp`)**: Implemented `zwp_pointer_gestures_v1` (v3) directly in `finn-comp` with a `Ctrl+wheel` fallback so 2-finger trackpad pinch zoom reaches browsers and editors natively.
- **Windows-style multitasking: drag-to-edge snap preview, hover snap layouts, and a split-screen picker (`src/comp/core/snap_layout.hpp`, `src/comp/core/workspace_model.{hpp,cpp}`, `src/comp/server.{hpp,cpp}`, `src/comp/qml/{WaylandCompositorScene,CompositorScene}.qml`, `src/ui/qml/controls/{FinnWindowControls,FinnIconButton,FinnApplicationWindow}.qml`, `src/ui/qml/finn_qml_types.{hpp,cpp}`, `tests/unit/test_compositor.cpp`)**: Dragging a window against a screen edge or corner now shows a translucent preview of its landing rectangle (top edge maximizes, corners snap to quarters) and releasing snaps it there. Resting the pointer on the maximize button for about 650 ms opens six snap-layout tiles (left/right half, wide left/right, thirds, quarters) in the shared window-controls pill used by FinnUI apps and compositor chrome alike; a plain click still toggles maximize instantly, and FinnUI apps reach the compositor through a `window-layout` state-file request. After a snap, a split-screen picker opens over the still-open side offering the other windows on the desktop with live thumbnails; choosing one fills the slot and advances to the next (thirds and quarters walk every remaining slot), and `Esc`, the close button, or a click outside dismisses it. Windows whose minimum size exceeds their slot grow from the snapped edge instead of leaving the output. The preview and picker are notification-driven (zone changes only) with single-shot hover timers, so idle cost is zero. Verified by extended `test_compositor` unit tests (zone geometry, slot tiling, minimum-size clamping, assist pick/cancel guards) and offscreen preview screenshots of the snapped window, layout popup, and picker; the live Wayland thumbnail path shares the same scene code and remains to be exercised on a Linux compositor host. See `docs/architecture.md`.

- **macOS global menu bar at the top of the screen (`src/darwin/appkit_bridge.cpp`, `src/common/macos_menu_bar.hpp`, `src/common/paths.hpp`, `src/shell/core/shell_corona.{hpp,cpp}`, `src/shell/ui/desktop/MacOSMenuBar.qml`, `tests/unit/test_macos_menu_bar.cpp`)**: A focused `finn-darwin` app's `NSMenu` main menu now renders in a screen-top menu bar in `finn-shell` (bold app menu, File/Edit/…, clock at right) instead of a per-window title-bar strip, as on macOS. `finn-darwin` publishes the tree to a per-pid TSV state file (shared wire format in `src/common/macos_menu_bar.hpp`, removed on deactivation/exit, writes coalesced when the tree is unchanged), the shell polls it byte-compared on its existing 250 ms window tick and shows the bar only while a `finn-darwin` window is focused, and picking an item dispatches through the same target/delegate/action path as a `QMenuBar` action; submenus nest three deep, disabled items refuse dispatch, and `FINN_DARWIN_WINDOW_MENU=1` restores the old per-window bar. `NSStatusItem` menus publish alongside (`macos-status-<pid>.tsv`) and render at the right of the same bar regardless of focus — status buttons gained real `attributedTitle` support, and the legacy floating status strip is suppressed in global mode. Manual `popUpMenuPositioningItem:`/`popUpContextMenu:` popups publish to `macos-popup-<pid>.tsv` and render as a transient modal popup at the guest-requested position (async instead of AppKit's blocking call). Foundation gained a bounded KVC/KVO slice (`valueForKey:`/`setValue:forKey:`(+Path), `bind:toObject:withKeyPath:options:` with live propagation, observer registration), the bridge gained `NSWindowController`/`NSViewController` (lazy view loading), recorded `NSLayoutConstraint`/anchor/`NSTableView`/`NSTableColumn` storage, and `EKEventStore` with an honestly-empty store; guest-class realization now resolves superclass `__objc_superrefs` slots to the real bridge classes and never allocates below the superclass layout, and releases validate against the live-allocation set. Tracing Itsycal end-to-end (stack sampling + ASan) found and fixed its startup chain — the "move to Applications" modal (bundle paths under an `Applications` directory now report the canonical `/Applications/<App>.app`), the `_NSDictionaryOfVariableBindings` argument order, and a 40-byte `NSTrackingArea` allocation overflow — after which it reaches status-item creation clean under ASan. A first compatibility batch landed with it: `_swift_deletedMethodError` trap semantics, `___sincos_stret`, `_proc_pidinfo` (`ENOSYS`), `_objc_exception_throw`, cross-platform `libbz2` binding, TIS copy/list/property functions with the standard US-layout values and `kTISProperty*` constants, and the AX family returning `kAXErrorFailure` with nulled out-params (Maccy 1,742 → 1,676 and Rectangle 602 → 559 missing symbols across the two batches; the SwiftUI/Combine metadata wall remains). Menu population is also incremental now (`addItem:` appends one `QAction` instead of rebuilding the whole menu). Verified with a compiled test app end-to-end on the aarch64 dev VM and a macOS host (publish, nested-submenu dispatch, disabled refusal, Quit exit 0, screenshots of the bar and open dropdown), plus real free apps: Itsycal installs, diagnoses clean (479 symbols, 0 missing) and stays alive — deeper probing shows it never reaches status-item creation within 15 s under this runtime and drives its menu with manual `popUpMenuPositioningItem:` popups, which remain unbridged); Maccy 2.8.0 and Rectangle 2.0.5 are diagnosed honestly at the SwiftUI/Combine wall (1,676 and 559 missing symbols after the compatibility batches below). See `docs/darwin-framework-coverage.md`.
- **macOS app compatibility batch: Swift hello-world runs, libdispatch timer sources, and a Foundation/AppKit widening (`src/darwin/swiftui/{swift_runtime_ext,abi_metadata}.cpp`, `src/darwin/{libsystem,foundation,appkit_bridge,workspace_shims,swift_runtime,objc_runtime}.cpp`, `tests/unit/test_darwin.cpp`)**: Swift `print` now follows the real call-site ABI (variadic `Any` arrives as a `_ContiguousArrayStorage` — count at +16, 32-byte existential elements with metadata at +24 — and separators/terminators are `String`s by value), with small/static/heap string decoding guarded by mapped-range checks, so compiled `print("hello from Swift")` programs (and Int/Bool/Double/empty-print variants) print correctly and exit 0 on host and VM. `_swift_getTypeByMangledNameInContext2`/`...InMetadataState2` (layout verified at Maccy call sites), basic-type nominal metadata (`Int`/`UInt`/`Bool`/`Double`/`Float`), the `__swiftEmpty{ArrayStorage,DictionarySingleton,SetSingleton}` singletons, `__swift_stdlib_operatingSystemVersion` (14.0.0) and the unimplemented-initializer trap landed with them. libdispatch gained `dispatch_walltime`, QoS queue attributes, real groups (enter/leave/wait/notify), and timer sources on real threads (suspended until `dispatch_resume`, firing on start+interval, stoppable via cancel; non-timer source types are reported and dormant). Foundation gained multi-range `NSIndexSet`/`NSMutableIndexSet`, real `NSSet`/`NSMutableSet`, dictionary merge + fast enumeration, `sortUsingComparator:`, `arrayForKey:`/`dictionaryForKey:`, and `NSObject +instancesRespondToSelector:`; AppKit gained unscheduled `NSTimer` inits that `-[NSRunLoop addTimer:forMode:]` actually starts, `NSScreen` (host geometry, zero frame headless), paragraph-style storage, view layout marks, status-item `autosaveName`, and two-hop superref→classref superclass resolution. Maccy diagnose: 1,676 → 1,653 missing symbols; Rectangle: 559 → 541 (~15 ms each, host and VM agree). Itsycal survives repeated full runs on host (incl. ASan) and the isolated VM copy with only the documented `EventCenter` guest-layout stall left (12 unimplemented sends, all in that path; no status file yet), and the MenuTest popup/status-Quit flow still passes end to end on the VM. See `docs/darwin-framework-coverage.md`.
- **Guest ivar-layout fix unblocks Itsycal end to end (`src/darwin/objc_runtime.cpp`, `src/darwin/{coregraphics,appkit_bridge,foundation,carbon_compat,workspace_shims}.cpp`, `src/common/macos_menu_bar.hpp`, `src/shell/core/shell_corona.cpp`, `src/shell/ui/desktop/MacOSMenuBar.qml`, `tests/unit/{test_darwin,test_macos_menu_bar}.cpp`)**: Guest subclass ivar offsets are baked assuming an 8-byte superclass, but bridge superclasses are larger C++ structs whose fields live at those low offsets — so a view controller's `view` slot actually held its `EventCenter`, stalling Itsycal's constraint setup and status-title path. Class realization now performs libobjc's non-fragile adjustment (per-level delta `realized superclass size − ro.instanceStart` applied to ivar offset slots, allocations sized for bridge superclass + own span, patched once per ivar list), and the intermittent startup SIGBUS is fixed by probing mapped pages with a kernel-mediated one-byte read (`vm_read_overwrite`/`process_vm_readv`) instead of `msync` (which lied about past-EOF file pages). Icon-only status items are now first-class: the status wire line carries has-image + image path, the shell renders file images or a generic glyph for custom-drawn ones, button clicks dispatch a new `b` action that fires the guest's target/action, and the action poller consumes actions before publishing (publishing an empty main menu deleted pending actions for menu-bar-only apps). Also landed: `-[NSString stringByAppendingFormat:]`, `+[NSArray arrayWithArray:]`, `+[NSSet setWithArray:]`, `-[NSArray sortedArrayUsingComparator:]`, immortal `___NSArray0__`/`___NSDictionary0__` singletons, `NSWindow` frame/screen/occlusion/convert/first-responder methods, `-[NSApplication unhideWithoutActivation]`, `NSBezierPath` rect/oval/`CGPath` constructors backed by a real `CGPath` rect storage, `CAShapeLayer` storage, and EventKit `reset`/`calendarsForEntityType:` (denied by default; `FINN_DARWIN_EK_GRANT=1` simulates a grant). Verified on host (unit suites, ASan-clean Itsycal runs publishing its status file and answering button clicks through `statusItemClicked:` into its popover) and in an isolated VM copy (clean build, Itsycal + MenuTest end to end, Swift probes, Maccy/Rectangle diagnose unchanged at 1,653/541). See `docs/darwin-framework-coverage.md`.
- **Swift metadata cluster batch: 103 descriptors, 81 accessors, 166 conformances (`src/darwin/swiftui/abi_metadata.cpp`, `src/darwin/swiftui/foundation_overlay.cpp`, `src/darwin/objc_runtime.cpp`)**: Worked the Maccy/Rectangle diagnose lists down by cluster — nominal descriptors (`...VMn`) registered as real descriptor+metadata pairs, metadata accessors (`...VMa`) as per-type trampolines returning real metadata boxes, and conformance records (`...Mc`) verified at call sites to be loaded as data for `_swift_getWitnessTable`. Verification with compiled Swift probes exposed two latent bugs: overlay metadata blocks had no value-witness pointer at meta−8 (compiler-emitted `allocate_value_buffer` dereferences it unconditionally), and overlay `...VMa` symbols were registered as data instead of accessor functions (guest stubs branched into the metadata object); the opaque value-witness table layout also now matches the real one (buffer witnesses, size at +0x40, flags at +0x50). `Date` getters and `UUID.uuidString` are implemented with their verified ABIs — sret writes captured in naked trampolines before any prologue can clobber x8, getter self read from the projected value buffer when it lives in a guest image (falling back to the direct register) — and compiled probes print exact values (`1234.5`, stable v4 UUIDs) on host and under ASan. Maccy diagnose: 1,653 → 1,328 missing symbols; Rectangle: 541 → 484. See `docs/darwin-framework-coverage.md`.
- **Verified `vg` getter cluster: String/Array getters and Foundation.Notification end to end (`src/darwin/swiftui/foundation_overlay.cpp`, `src/darwin/swift_runtime.cpp`)**: `String.count` (grapheme count; all decoders now recognize the non-ASCII small-string kind), `String.capitalized`, `String.removingPercentEncoding`, `Array.count`, and `String.hashValue` with the direct-register ABIs verified in compiled call sites, plus the static-string decode fix in the shared string helper. `Foundation.Notification` is implemented end to end — the `NSNotification` bridge writes the real 64-byte layout (name, existential object with null-metadata=nil encoding, userInfo storage), the type carries a real copy/destroy value-witness table, getters resolve self from the projected buffer / heap box / direct pointer by scoring plausible bodies, and `String`↔`NSString` bridges landed with it; `_swift_dynamicCast` now handles existential containers (bool result + destination write) alongside legacy heap-object casts. Verified with compiled probes on host and ASan (NotificationCenter post → observe round trip prints the exact name and nil-object check). Maccy diagnose: 1,328 → 1,317; Rectangle: 484 → 477. `__DataStorage`/`URLComponents` getters remain open (representation mismatch, documented). See `docs/darwin-framework-coverage.md`.
- **Static-variable (`vgZ`) cluster + two latent ABI bugs (`src/darwin/swiftui/foundation_overlay.cpp`)**: `Date.distantFuture`/`distantPast`/`now`, `Locale.current`/`autoupdatingCurrent` (+ `Locale.identifier` getter; identifier derived from `LC_ALL`/`LC_MESSAGES`/`LANG`), `JSONEncoder.OutputFormatting.sortedKeys`/`prettyPrinted` (+ `rawValue`), `String.Encoding.utf8` (+ `rawValue`), the three `CharacterSet` statics, `NSNumber` integer/boolean literals and the `Bool` bridge (via real ObjC factories), and `NSSound.beep()`. Call-site verification showed Swift writes `vgZ` results through the caller-set x8 sret buffer, so all entries use sret-capturing naked trampolines; the CharacterSet statics were converted from (incorrect) by-value returns. Fixes found along the way: `CharacterSet.contains` takes its scalar in x0 with self in the x20 projected buffer, and `is_live_backing` range-checks before dereferencing. Verified with a compiled probe on host and VM (ASan clean) and added to `test_darwin`. Maccy diagnose: 1,317 → 1,309; Rectangle: 477 → 468. See `docs/darwin-framework-coverage.md`.
- **URL buffer ABI (`src/darwin/swiftui/foundation_overlay.cpp`)**: the `URL` shims now use the real indirect ABI verified at host-compiled call sites — self via the x20 projected buffer (captured in naked tail-branch trampolines; in-body x20 reads proved unreliable under some compilers), results through the x8 sret buffer, `==` on buffer pointers, and `Optional<URL>` nil as two zero words at the unchanged 16-byte stride. `URL` gained a real value-witness table (16-byte copies, nil-tag slot) replacing the shared opaque no-op table that zeroed guest buffers; `appendingPathComponent(_:isDirectory:)` and `.standardized` landed too. Helper fixes: empty-authority `file:///` reassembly keeps `//`, `path` strips trailing slashes except `/`, and `deletingLastPathComponent` keeps query/fragment. Verified byte-for-byte against host Foundation on host, in the ASan test binary, and under ASan CLI; covered in `test_darwin`. Rectangle diagnose: 468 → 467. See `docs/darwin-framework-coverage.md`.
- **Store redesign: canonical categories, ranked search, and a fast resumable download engine (`apps/store/`, `tests/unit/test_store.cpp`)**: Discover gains an animated editorial hero, browsable category tiles with live counts, and horizontal shelves; every provider category string now folds into one canonical taxonomy (`store_categories.hpp`) shared by tiles, chips, shelves and detail pages. The Apps grid is virtualised with display-sized icon decoding, skeleton loading, stale-while-revalidate session caching, request cancellation for superseded loads, and infinite scrolling for both browse and search pages (search results are relevance-ranked locally as you type, refined online, pageable, and sortable by relevance or name). The detail page was redesigned around a single custom header (no duplicate window title; Back sits at the top), an action row (Get/Open, Cancel, Uninstall), metric tiles, a scrollable screenshot carousel with a full-size viewer (arrows, dots, keyboard), About, Information with permission chips, and Similar Apps. No star ratings or reviews are shown anywhere — no provider reports them, and the previously fabricated curated-catalogue ratings were removed. Downloads are much faster: parallel resumable `aria2c`, a streamed RAM-free HTTP fallback with `Range` resume and smoothed speed/ETA, a 64 MiB disk HTTP cache, Flatpak `--no-related` installs with a once-per-session remote check, and a Downloads panel with live speed/ETA and working cancel for every active task. Verified by extended `test_store` unit tests (categories, search scoring, review parsing, resume helpers), a strict-warning build, and offscreen screenshot runs of Discover, Apps and Search.

- **Android 17 compatibility layer (`src/android/`, `tests/unit/test_android.cpp`)**: `finn-android` grew from an APK inspector into an execution layer: a full Dalvik bytecode VM (all opcodes incl. switches/catch tables/wide pairs, `<clinit>`, multi-DEX), a native `java.*`/`android.*` framework layer (Context, Activity, Intent, Bundle, PackageManager, persisted SharedPreferences, File/io, Settings, collections, reflection-lite), a JNI bridge that `dlopen`s host-ABI libraries and calls them through libffi (exported symbols + `RegisterNatives`), APK Signature Scheme v2 verification (content digests + RSA/ECDSA, own SHA-256/DER/bignum) with v1 digest-chain checks and tamper refusal at install, and pre-installed zero-payload microG provider packages (`com.google.android.gms`/`com.google.android.gsf`, `finn-android microg ensure|status|trust`) serving the modelled GMS/GCM/Firebase surface without forged tokens, locations or attestations. Install paths: CLI, Files double-click (MIME association), and Finn Store's Aurora/F-Droid handoff; splits and OBB payloads included. Unmodelled framework calls are defaulted and counted in every run report; non-host-ABI native libraries are reported, not translated. Verified by the extended host suite (VM/framework/microG/signature/JNI fixtures incl. an OpenSSL-signed APK and a compiled-at-test-time JNI library) and `make test`/`make test-unit`/`make lint`. See `docs/android-coverage.md`.
- **Display page redesign and system scaling (`apps/settings/ui/SettingsApp.qml`, `apps/settings/settings_controller.{hpp,cpp}`, `src/comp/server.{hpp,cpp}`, `src/shell/ui/desktop/DesktopShell.qml`, `src/shell/core/shell_corona.cpp`, `src/system/sys_files.{hpp,cpp}`)**: The Display page is now a Windows 11 Settings-inspired card layout with a centred content column, a monitor preview, display-reported mode list, native marker, custom-width/height/refresh entry, proportional scale preview, and honest empty/disabled states. Scale can be set from 75% to 300%: the shell dock and its input/blur regions scale and stay centred, compositor chrome and FinnUI apps update live, Wayland output scale switches at 200%, and new apps inherit `QT_SCALE_FACTOR`; running third-party apps need relaunch. Resolution, refresh rate, and scale now survive each other's saves in the shared settings file. The dock keeps its original centred position while scaling and eases scale changes; the monitor preview eases its aspect change during resolution switches.
- **Real display mode detection and validated switching (`src/system/display_modes.{hpp,cpp}`, `tools/finn_display.cpp`, `apps/settings/`, `tests/unit/test_display_modes.cpp`)**: Settings now lists only resolutions the connected DRM connector advertises, with refresh rates from EDID (including CTA-861 extensions) and the preferred timing marked **Native**. `finn-display --set WIDTHxHEIGHT[@HZ]` validates requests against the same probe, preserves the display scale, and rewrites `/etc/finn/kms.json` in place, which Qt's `eglfs_kms` backend reloads live. Host unit tests cover synthetic sysfs/EDID parsing and unsupported-mode rejection; live hardware modesets remain unverified.
- **First-class ARM64 (`aarch64`) ISO, Runtime, CI & OTA Release Pipeline (`base/mkfinniso`, `ota/build-slot-image`, `vm/finn-{install,chroot}.sh`, `.github/workflows/{ci,iso,runtime,ota-release,scheduled-release}.yml`, `docs/hardware.md`, `tests/test_release.py`)**:
  - Added native `aarch64` UEFI ISO generation (`build_native_aarch64` in `base/mkfinniso`) using `pacstrap`, `mkinitcpio-archiso`, `plymouth`, `systemd-bootaa64.efi` (`BOOTAA64.EFI`), and hybrid GPT + El Torito `xorriso` so ARM64 FinnOS ISOs boot directly in UTM, Parallels, VMware Fusion, QEMU/AAVMF, and bare-metal ARM64 UEFI hardware.
  - Updated `vm/finn-install.sh` and `vm/finn-chroot.sh` to recognize Arch Linux ARM's `/boot/Image` kernel alongside `vmlinuz-linux` and use `ttyAMA0` for `FINN_SERIAL=1` on `aarch64`.
  - Added `--arch` / auto-detection to `ota/build-slot-image` and wired native `ubuntu-24.04-arm` jobs across `ci.yml`, `iso.yml`, `runtime.yml`, `ota-release.yml`, and `scheduled-release.yml` so every future release builds, boot-checks, and publishes both `x86_64` and `aarch64` ISOs, runtime packages, and signed A/B OTA updates.

### Fixed

- **Wheel scrolling, Firefox keyboard input, CSD edge-resize, and maximized dock alignment across scales (`src/comp/server.cpp`, `src/comp/core/workspace_model.{hpp,cpp}`, `src/shell/core/shell_corona.{hpp,cpp}`, `src/shell/ui/desktop/DesktopShell.qml`)**: Forwarded wheel/trackpad scroll and keyboard events directly at seat level (bypassing the fullscreen `finn-shell` overlay for wheel events and mirroring `wl_keyboard` events to all sibling keyboard resources so dual-seat clients like Firefox receive every keystroke), enabled cursor edge/corner resizing on both CSD and SSD windows, and aligned maximized window height with the scaled docked taskbar across 100%–200%+ display scales with zero overlap.
- **Linux apps keep their native frames with all three window buttons, correct scaling, and no cropped right/bottom edges (`src/comp/fractional_scale.{hpp,cpp}`, `src/comp/CMakeLists.txt`, `src/comp/server.{hpp,cpp}`, `src/comp/qml/WaylandCompositorScene.qml`, `src/session/main.cpp`)**: Brave, Firefox, and VS Code now draw their own titlebars with working [minimize][maximize][close] buttons instead of a forced FinnOS bar or floating pill. Three root causes were stacked: finn-session forced `--force-device-scale-factor`, which makes Chromium lay its frame out at the forced scale into a buffer sized for the output scale — cropping the right and bottom of the window inside its own buffer; the Wayland scene divided `xdg_surface.set_window_geometry` (spec: surface-local coordinates) by the buffer/destination ratio, over-stretching every scaled surface; and the clients' native button layout comes from `org.gnome.desktop.wm.preferences/button-layout`, which nothing wrote, so they drew only the close button. finn-comp now serves `wp_fractional_scale_v1` itself (Qt 6.12 has no fractional-scale support) with the live UI scale so Chromium/GDK/Electron follow the OS scale exactly, finn-session writes the dconf button layout once per session and merges `custom_chrome_frame=true` into Chromium profiles, and the forced scale flag is gone. Verified on the Lima VM at 175% scale: Brave (native frame, all buttons click-tested, no cutoff), Firefox and VS Code (all three buttons shown), and FinnUI apps (no double-scaling). The same pass fixed a compositor segfault on window close (`sync_surface_size` captured a raw toplevel pointer while connected to surface signals, dereferencing it after the client destroyed the toplevel during the final unmap commit; now QPointer-guarded) — closing a system app after a Linux app, and changing display scale with one open, no longer crash or wedge the session.

- **Android runtime: real F-Droid/VLC apps now execute their full activity lifecycle (`src/android/`)**: A series of VM and framework bugs found by running real F-Droid APKs headless are fixed: `invoke-super` now starts dispatch at the referenced superclass (it previously skipped an override, e.g. `ComponentActivity.onCreate`); the DEX catch-handler parser now reads the try-table padding relative to the code item, negative handler sizes as `abs(size)` typed pairs, and catch-all addresses as absolute uleb128 (handlers after the first previously decoded as garbage); the `resources.arsc` parser now reads entry offsets from after the type-chunk header (F-Droid's table resolves 7,811 → 30,321 entries) and decodes style bags with parent chains for theme `TypedArray` resolution (platform-parent presence for `hasValue`, base-platform `windowActionBar` default); field reads fall back across declaring-class keys; array covariance and array `clone()` preserve element types; stub-adopted views run their constructors so fields initialize. Framework surface gained atomics and field updaters (Kotlin lazy/StateFlow publication), `TimeUnit`, `ServiceLoader` main-dispatcher discovery, `Collections` empty singletons, `Class` introspection (canonical/enclosing/declaring/superclass), `Handler.createAsync`, view tags, `Context.getApplication()` returning the real Application instance, interned `Class` objects, `System.getProperty(key, default)`, real VM-frame stack traces, and `Activity.attach()` base-context install. Verified: `org.fdroid.fdroid` and `org.videolan.vlc` complete `<init>`→`attach`→`onCreate`→`onStart`→`onResume` headless (exit 0); `net.minetest.minetest` installs/diagnoses (ELF native libs honestly reported on a macOS host); split `.apks` bundles install with per-split signature checks. Fossify Clock still fails inside obfuscated helper code (documented in `docs/android-coverage.md`). `make test`, `make lint`, CMake and the Android unit suite pass; `make test-unit` currently stops at an unrelated in-progress Darwin test file.
- **Resolution changes no longer close every open app; menus and lock screen follow display scale; unlock and touchpad input fixed (`tools/finn_display.cpp`, `src/comp/server.{hpp,cpp}`, `src/shell/`, `src/ui/qml/controls/FinnContextMenu.qml`, `src/system/desktop_services.cpp`, `apps/settings/settings_controller.cpp`)**: `finn-display` waited only 150 ms for Qt's live KMS reload and then restarted `finn-comp`, disconnecting every Wayland client — so changing resolution closed all apps. It now waits up to 5 s for live adoption and, if the backend rejects the mode, restores the previous config in place and reports failure, never restarting the compositor. Settings also no longer blocks its UI thread in `waitForStarted` when starting `finn-display`. `FinnContextMenu` gained a `scaleFactor` (desktop menu follows the live popover scale, SSD title-bar menus follow the compositor UI scale, in-app menus keep their frame scale), and the lock screen and notification stack now scale with the display setting (clamped to fit, eased over 240 ms). The compositor's session-locked flag was never cleared on unlock, which permanently disabled desktop right-click menus, click-to-focus and shortcuts after the first lock and left keyboard focus on the app behind the lock screen; `finn-shell` now signals unlock through `/run/finn/state/unlock`, the compositor clears the flag and routes keys to the lock overlay while locked. Built-in touchpads (only claimed by finn-comp's libinput context, whose handler discarded pointer events) now forward motion, buttons and two-finger scroll to the seat, with tap-to-click and clickfinger enabled on touchpad devices. Wi-Fi probes and connects gained timeouts and a single-flight guard so a hung `nmcli`/NetworkManager can no longer wedge network state or leave the UI connecting forever (GitHub #57, #58). On an output resize, normal windows that no longer fit are shrunk/moved fully inside the new output (and oversized first-map windows are fit-clamped) so titlebars stay reachable. Two further menu/display bugs found while verifying: `FinnContextMenu` closed itself (emitting `closed`, which cleared the host's pending callback) before emitting `triggered`, so every in-app context-menu action (Files, Notes, Terminal, search fields) silently never ran — it now emits `triggered` first; and the `FinnTheme.motionScrimIn`/`motionScrimOut` tokens were never exposed by the QML bridge, leaving overview/photo-picker scrim animations at zero duration with startup warnings — both properties now exist. The libinput pointer forwarding added for touchpads initially double-delivered events for devices Qt's evdev handler already claims (breaking MouseArea click pairing system-wide); forwarding now skips `ID_INPUT_MOUSE` devices. Monitor's process sampling reads `/proc` directly instead of blocking the UI thread on `ps` every 1.5 s, the shell no longer logs `QDir::mkpath` warnings at startup for watched system directories, and Store descriptions have provider whitespace normalised so About text no longer renders with glued words and stretched gaps. The lock overlay also re-asserts password-field focus periodically while locked (the one-shot focus on engage could be lost before surface activation settled, leaving typing nowhere to go), and a freshly started shell clears stale compositor lock state so a shell restart cannot strand the session locked. Backdrop refresh no longer bumps the backdrop version unconditionally (which invalidated every glass sample and re-blurred all windows on every surface redraw — a CPU/memory burn loop under the software renderer that could watchdog-kill the compositor); it now bumps only when the wallpaper, window metadata, or a surface thumbnail actually changed (verified by checksum). Recovery Mode also never started at boot: `finn-recovery.service` declared `Conflicts=finn-comp.service` while graphical.target wants both units, so transaction conflict-breaking cancelled recovery's start job (before conditions were even evaluated) and the machine booted to a black screen with `finn.recovery` on the cmdline. The conflict is removed (the kernel-command-line conditions are already mutually exclusive) and recovery now orders after getty@tty1 so it reliably wins tty1; verified by live-booting the Lima VM with `finn.recovery` (updated unit auto-starts, UI renders on tty1) and by normal boot afterwards.
- **Built-in touchpads work without an external mouse (`src/comp/server.{hpp,cpp}`, `base/airootfs/etc/udev/rules.d/99-finn-touchpad.rules`, `base/setup.sh`)**: Qt's seat-bound libinput backend registers laptop trackpads as touch devices, never pointer devices, and grabs them exclusively — so cursor motion, tap-to-click and two-finger scroll from the built-in pad never reached the desktop while USB mice worked. Touchpads are now excluded from the seat by udev rule and claimed by `finn-comp` through a libinput path context (hotplug rescanned via `/sys/class/input`), with tap-to-click and clickfinger enabled and pointer events forwarded to the seat; devices Qt already claims as mice are still skipped to avoid double delivery. Verified against a simulated uinput touchpad on the Lima VM (`eglfs_kms`): cursor motion and tap-to-click (dock launch) confirmed with the compositor holding the device via the path context, and libinput pointer events confirmed standalone; the simulator could not emit multi-slot multitouch for a live two-finger scroll check (two-finger scroll travels the same forwarding path as the verified motion/tap events). Physical-hardware confirmation still requested on the reporting laptop.
- **Trackpad two-finger scroll and missing maximize buttons in Linux apps (`src/comp/server.{cpp,hpp}`, `src/session/main.cpp`)**: Two Linux-app bugs reported together. Smooth two-finger scroll never reached Linux clients: libinput emits sub-mm deltas and the forwarding rounded each event to whole wheel detents, discarding almost all travel (accumulated movements rounded to zero), while discrete mouse-wheel input worked. Finger-scroll deltas now accumulate per axis and emit whole detents (~1 per mm) with the remainder carried over. CSD Chromium/Electron windows also hid their maximize button: finn-comp sent only 0×0 configures at map time and never followed up with the client's real size, which Chromium's maximizable state depends on; it now sends one configure with the client's destination size after the first commit, and third-party CSD windows get full controls: negotiated-CSD apps (Chromium/Electron/GTK4) get the FinnOS pill floated at their top-right corner aligned to their window geometry, while non-negotiated GDK windows (Firefox) get the integrated FinnOS titlebar itself; FinnUI apps draw their own controls and are unaffected. Chromium-family apps also follow the system scale via `--force-device-scale-factor` plus the system-titlebar preference merged into their profiles by finn-session, and finn-comp's configure sizing no longer divides integer buffer/destination ratios back out on every configure for them (that shrank Brave's window on each focus change). Qt/GTK3 windows keep their FinnOS SSD pill with all three buttons.
- **Windows `.exe`/`.msi` files open directly instead of going through Store (`src/session/main.cpp`, `apps/store/main.cpp`, `apps/store/store_controller.cpp`, `tests/test_windows_direct_open.py`)**: Opening a local Windows installer — double-clicking it in Files, `finn-open`/`APP.OPEN`, or the `finn-win` MIME handler — now runs it immediately and interactively in `finn-win` / Wine (`msiexec /i` for an MSI, the executable itself otherwise, no silent switches), and `finn-session` no longer diverts `.exe`/`.msi` to `finn-store --install` when Store is present. A legacy `finn-store --install <file.exe|.msi>` call likewise delegates straight to `finn-win` / Wine and exits without loading the Store UI, and Store's local-package sheet no longer accepts Windows installers (its file picker drops `*.exe`/`*.msi` and an installer handed to it is refused with directions to open the file directly). Other package types (Flatpak, Android, `.finnapp`, AppImage, macOS/OpenHarmony) still route as before; a missing Windows runtime is still reported as an error by the launch plan rather than guessed at.
- **System-wide performance pass: faster launches, transfers, and frames on HDD and SSD (`src/session/`, `src/compat/appimage_runner.cpp`, `src/comp/`, `src/shell/`, `apps/files/`, `apps/archive/`, `src/ota/`, `base/`, `CMakeLists.txt`)**: The session broker no longer reads its protocol one byte per syscall on either end (buffered line readers), rewrites the whole GTK/KDE/Qt theme config on every launch (memoized on dark/scale), or stats ~15 registry paths per request (250 ms throttle); AppImage inspection reads a 256 KiB prefix instead of up to 64 MiB per image per reload. OTA downloads hash while copying (64 KiB → 1 MiB chunks, sequential-access hints) and zstd decompression streams through the writer+hasher, eliminating two full re-reads of multi-gigabyte slot images per update; publish compresses with `zstd -19 -T0`. The compositor memoizes backdrop-blur samples per backdrop version, window springs settle at visual precision (0.5 px) instead of driving whole-scene repaints through an invisible 1e-4 tail, cursor hotspot evaluation is memoized, and idle fallback polls that duplicated filesystem watchers now run at 1–5 s. The shell compares blur-rect output before writing its IPC file (no 60–240 writes/s during animations) and no longer double-records recents the broker already wrote. Files debounces filter typing (150 ms) and fills folder-empty probes beyond the visible rows on idle ticks instead of blocking the first paint. Archive open/extract/create now run off the UI thread (window stays responsive, actions disable while busy) and backups are created as threaded `zstd -T0 -3` `.tar.zst` where available. The base image gained kernel tuning that was entirely absent (sysctl cache/network buffers, capped+compressed journald, HDD/SSD/NVMe/eMMC block scheduling and readahead rules, `lazytime` in the installed fstab, idle-IO priority for the background update check, 1 MiB squashfs blocks), and Release builds use link-time optimization. See `docs/performance.md` §5 for measurements and what still needs on-hardware verification.
- **Apps installed from the Store or anywhere else now appear in the Start Menu immediately (`src/shell/core/shell_corona.{hpp,cpp}`, `src/shell/ui/desktop/{HomeMenuPopover,SpotlightPopover}.qml`, `src/shell/catalog_watch.hpp`, `tests/unit/test_catalog_watch.cpp`)**: The Home Menu and Spotlight bindings only depended on `Qt.uiLanguage`, so they cached their app lists forever and a newly installed app stayed invisible until the shell restarted or the language changed. `AppCatalogModel` now exposes a `catalogVersion` property that is bumped and signalled on every reload, and both popovers read it so their favourites, folder grid, recents, category pages, and Spotlight recommendations re-evaluate when the catalogue changes. The catalogue watcher also no longer skips locations that do not exist yet: it attaches a target to its nearest existing ancestor, so the first install into a fresh `~/.local/share/flatpak/exports`, `~/Applications`, or Wine prefix is noticed, and it adds `/opt`, `/usr/local/share/applications`, and `/usr/share/applications` so AppImage and package-manager installs are seen too. Watches are re-armed after atomic writes, and `finn-session`'s registry cache also watches the Wine `.desktop` subdirectory so an app the Start Menu has just shown is launchable without a session restart.
- **Store install progress pill, single-bar layout, and live speed/ETA metrics (`apps/store/ui/StoreApp.qml`, `apps/store/store_controller.{hpp,cpp}`, `apps/store/providers/install_telemetry.hpp`, `tests/unit/test_store.cpp`)**: Removed the duplicate progress bar card on the Store app detail page so only the **Get** action pill displays progress, fixed the pill progress fill clipping so low percentages follow the capsule curvature without vertical sliver artifacts, and added live **Download Speed** (`MB/s`) and **ETA** metrics to the detail page's metrics strip backed by a non-interactive PTY for Flatpak and real telemetry from `aria2c` and HTTP transfers.
- **Mouse drag, text selection, clipboard copy/paste, and right-click context menus (`src/comp/server.cpp`, `src/shell/`, `src/ui/qml/controls/{FinnContextMenu,FinnApplicationWindow,FinnSearchField}.qml`, `apps/{files,notes,terminal,settings,flourish}/`)**:
  - Enabled `selectByMouse: true` across all QML `TextEdit` and `TextInput` controls, disabled touch-style mouse-drag scrolling on desktop `Notes` and `Files` views (replacing it with `WheelHandler` wheel/trackpad scrolling), added real mouse drag-and-drop moving of files and folders onto target folders in `Files` (`FilesController::moveItem`), and implemented mouse drag + double-click text selection with highlight rendering in `Terminal`.
  - Enabled `QWaylandQuickCompositor::setRetainedSelectionEnabled(true)` in `finn-comp` so clipboard selections persist across focus changes and client exits, fixed `Notes` editor text binding so editing/pasting preserves cursor and selection, synced `Files` Copy/Cut to the system clipboard with `Ctrl+C`/`Ctrl+X`/`Ctrl+V`/`F2` shortcuts, and wired `Terminal` `Ctrl+Shift+C`/`Ctrl+Shift+V` to selected text.
  - Added reusable `FinnContextMenu` to `FinnUI 1.0` + `FinnApplicationWindow.showContextMenuFor()`, wired desktop background right-click menus through `finn-comp` → `finn-shell` (`shell-action` `context-menu`), and added right-click context menus across `Files` (items and empty canvas), `Notes`, `Terminal`, `FinnSearchField`, and SSD window titlebars.
- **Terminal multi-tab close warning (`apps/terminal/ui/TerminalApp.qml`)**: Intercepted `onClosing` when more than one tab or a split pane is open and added an in-window modal confirmation dialog before closing all active terminal sessions.
- **System disk size auto-expansion (`tools/finn-growfs`, `base/finn-growfs.service`, `src/ota/finn_ota/backend.py`, `apps/settings/settings_controller.cpp`)**: Expanded ext4 filesystems to fill their partition after A/B OTA slot flashing (`resize2fs`), added a boot-time `finn-growfs.service` that safely expands the last partition and ext4 filesystem when a VM disk is enlarged, and reported combined `/` + `/data` usable storage on A/B installs in Settings.
- **3rd-party window chrome, SSD geometry, and theme polish (`src/comp/server.cpp`, `src/comp/qml/WaylandCompositorScene.qml`, `src/qtplugin/finn_style.cpp`, `assets/themes/FinnOS/`, `src/session/main.cpp`)**: Fixed SSD window height accounting in `sync_surface_size` and `sendToplevelConfigure` (eliminating vertical squashing and HiDPI scaling drift), added soft elevation shadows, focused/unfocused visual distinction, translucent frosted SSD headerbars, and titlebar context menus, synced GTK3/GTK4/`kdeglobals`/`qt-finn.qss` tokens to `ui/_tokens.fui` (`#0066DB`), fixed the GTK3 `headerbar box.right` pill selector, and added FinnOS `FinnStyle` primitives for Qt6 toolbars, status bars, tool buttons, and tab panes.
- **Display mode switching edge cases (`src/comp/main.cpp`, `src/comp/server.cpp`, `apps/settings/settings_controller.cpp`)**: Set `QT_QPA_KMS_CONFIG` and `QT_QPA_EGLFS_ALWAYS_SET_MODE=1` when `/etc/finn/kms.json` exists, resized `output_window_` on `QScreen::geometryChanged`, and added a kernel-DRM fallback in `probeDisplayModes()` when a virtual GPU's EDID lists only one mode.

- **FinnOS Recovery Mode uses the FinnOS pointer (`apps/recovery-mode`, `src/ui/finn/application.cpp`, `base/finn-recovery.service`, `base/mkfinniso`)**: Recovery runs standalone (`QT_QPA_PLATFORM=linuxfb`/`eglfs`, no `finn-comp`), so it previously fell back to Qt's own built-in cursor. `FinnApplication` now selects the FinnOS `finn-light`/`finn-dark` XCursor theme (`XCURSOR_THEME`, `XCURSOR_SIZE`) *before* Qt creates the QPA plugin, `finn-recovery.service` ships `XCURSOR_THEME=finn-light`, enables the framebuffer/eglfs cursor (`QT_QPA_FB_DRAW_CURSOR=1`, `QT_QPA_EGLFS_HIDECURSOR=0`), and `base/mkfinniso` builds `finn-cursors` and installs `finn-light`/`finn-dark` into the recovery image in both full and recovery-only builds.
- **Option rows no longer show right-side descriptions (`apps/recovery-mode`, `apps/oobe`)**: `OobeOptionRow` now carries only its title; the per-row `detail`/`meta` texts (hub summaries, drive sizes, partition tables, keyboard badges, Wi-Fi state, signal, connected …) were removed.
- **Higher text contrast in Recovery Mode and First-Time Setup (`apps/recovery-mode`, `apps/oobe`)**: previously `mute`-toned text is now `dim`, sub-captions/quiet actions are full-strength `ink`, disabled text uses `dim`, placeholders use `dim`, and focus rings use `on` (`#5CAEFF` on dark / `#0066DB` on light) instead of `dim`/`accent`.
- **Wi-Fi on first-time setup reliably offers a password prompt for encrypted networks (`src/system/desktop_services.cpp`, `src/system/nmcli_security.hpp`, `apps/oobe/main.cpp`)**: Whether a Wi-Fi network needs a password (and therefore shows the "Wi-Fi Password" prompt on the OOBE Wi-Fi step) is now decided by a single Qt-free `finn::sys::nmcli_security_is_secured()` helper. It treats an empty `nmcli` `SECURITY` field, `--`, `-`, `none`, `open`, `no security`, `insecure`, or `unencrypted` (trimmed, case-insensitive) as an open network and any other value — `WPA2`, `WPA1 WPA2`, `WPA3`, `WPA2 802.1X`, `WEP`, `802.1X`, … — as encrypted, so `nmcli` output-format differences can no longer silently hide the password prompt. `nmcli` is run with `LC_ALL=C`; passphrases are still piped to `nmcli --ask` over stdin, never on `argv`. The masked password prompt collects a passphrase and `nmcli dev wifi connect <ssid>` is invoked so NetworkManager can join the network; connectivity is then re-probed. Regression tests in `tests/unit/test_oobe.cpp`. On setup, clicking an encrypted network now reliably opens the password field and connects. Verified offscreen (Qt Widgets) against realistic `nmcli` output; not verified against physical Wi-Fi hardware/NetworkManager on FinnOS in this environment.
- Display resolution and refresh buttons no longer accept hardcoded presets, report success before the switch is applied, reset the user's display scale, or restart the session. Unsupported choices are refused, failures are reported, and Settings re-probes the actual compositor output after a request. Switches apply live through Qt's KMS config reload; when the compositor does not adopt a mode the previous config is restored live instead of restarting `finn-comp` (which closed every open app).
- Made the ARM64 ISO build pass its own release checks: the loader is now visible on the ISO9660 root as well as the embedded ESP, the EFI-menu check accepts the runner's 8.3 `BOOTAA64 EFI` name, QEMU verification has the virtio EFI ROM and boots the ISO kernel to the live root, and the ARM64 ISO is uploaded before the boot check so every build leaves a usable artifact.
- Bootstrap Homebrew's portable Ruby during VM deployment when the SSH user's home is private.
- Stop VM deployment before installation when the remote build fails, even when the log tail succeeds.

## 0.0.1B (2026-12-04 — First Public Release)

- **First Public ISO & `0.0.1A → 0.0.1B` OTA Release Pipeline (`.github/workflows/{ci,iso,runtime,ota-release,scheduled-release}.yml`, `base/profiledef.sh`, `ota/{build-slot-image,publish}`, `tests/{test_x86_boot,test_release}.py`)**:
  - Enabled public ISO generation and release publishing for `v0.0.1B` onward (keeping only private alpha `v0.0.1A` excluded), fixed ISO SHA-256 filename ordering before verification, switched squashfs compression in `base/profiledef.sh` to `xz` (`-Xbcj x86/arm -b 1M`) and `ota/build-slot-image` to multi-threaded `zstd -T0 -19` so both the ISO and A/B root slot image fit cleanly under GitHub Releases' 2 GiB asset limit, and included `qt6-webengine` (`finn-flourish`) in `runtime.yml`.
  - Added end-to-end Linux A/B OTA loopback verification (`ota/verify-ab-linux.sh`) to `CI` and added a full UEFI A/B (`finn.ab`) disk install + reboot check alongside Legacy BIOS in `QemuFullInstallTest`.
  - Added `--draft` / `--extra-asset` staging support to `ota/publish` and `ota-release.yml`, plus `.github/workflows/scheduled-release.yml` to publish the pre-verified `v0.0.1B` draft release and activate `ota-stable/latest-x86_64.json` (`min_version=0.0.1A`) on December 4, 2026 at 10:45 CET (09:45 UTC).
- **Google Chrome HiDPI Wayland Scaling, Default XDG User Directories & Cross-Platform Download Opening (`src/comp/server.cpp`, `src/comp/qml/WaylandCompositorScene.qml`, `src/session/main.cpp`, `tools/finn-xdg-open`, `tools/finn-win`, `tools/finn-oobe-apply`, `apps/files/`, `apps/notes/`, `assets/finn-{files,viewer,notes,archive,win,android,darwin,ohos,flatpak}.desktop`, `assets/mimeapps.list`, `assets/finnos-portals.conf`, `base/packages.{x86_64,aarch64}`, `vm/deploy.sh`, `Makefile`)**:
  - Advertised native `wl_output.scale=2` on HiDPI outputs (`width >= 2400`) in `finn-comp` with `bufferScale`-aware window sizing, `xdg_toplevel.configure` division, and `WaylandQuickItem` scaling (omitting `QWaylandViewporter` on the Qt software renderer where `wp_viewport.set_destination` clips SHM buffers), so Google Chrome, Chromium, Electron, Qt, and GTK apps all render at uniform, crisp 2x scale without half-size clipping.
  - Created standard Freedesktop XDG user directories (`~/Desktop`, `~/Documents`, `~/Downloads`, `~/Music`, `~/Pictures`, `~/Videos`, `~/Public`, `~/Templates`) and `~/.config/user-dirs.dirs` at session startup and during OOBE, added `Videos` to the `Files` sidebar, and symlinked Wine profile folders (`Desktop`, `Documents`, `Downloads`, `Music`, `Pictures`, `Videos`) to `$HOME` in both `finn-session` and `finn-win` so Linux, Flatpak, and Windows apps share the same user folders.
  - Fixed opening downloads from Flatpak browsers (Google Chrome, Firefox), native Linux apps, and Wine/Windows apps: installed `xdg-desktop-portal-gtk` + `xdg-user-dirs` + `/usr/share/xdg-desktop-portal/{finnos-,}portals.conf`, exported Wayland/desktop/theme variables to `systemd --user` / D-Bus via `dbus-update-activation-environment`, registered `finn-{files,viewer,notes,archive,win,android,darwin,ohos,flatpak}.desktop` + `/usr/share/applications/mimeapps.list` routing through `finn-open`, installed `/usr/local/bin/xdg-open` (`tools/finn-xdg-open`) for Wayland `xdg-open` callers, added `file://` percent-decoding, archive/PDF handlers, and target-arg forwarding in `finn-session`, and added external-file CLI opening in `finn-notes`.
- **Clearer first-time setup selections**: Choice rows now show a checkmark, and selecting a language, region or keyboard layout near the bottom brings it above the list fade.
- **Language & Keyboard Layout Settings (`apps/settings/settings_controller.{hpp,cpp}`, `apps/settings/ui/SettingsApp.qml`)**: Added a dedicated **Language & Keyboard** page in Settings (accessible from the sidebar and from General) with real system locale reading/persistence (`~/.config/finn/locale.conf` + non-blocking `localectl set-locale`), searchable world language and XKB keyboard layout pickers (`kb_layout` / `kb_variant` persisted via `FinnThemeManager::setKeyboardLayout` + `localectl set-x11-keymap`), layout variant selectors (`Standard`, `International`, `Dvorak`, `Colemak`, `No dead keys`, `Macintosh`), and a live keyboard test input field.
- **Bottom Dock UX, System Panel Rounding, GTK3/GTK4 Theme Overhaul, Windows Native Chrome & System-Wide Polish (`src/ui/qml/finn_qml_types.{hpp,cpp}`, `src/shell/`, `src/comp/`, `src/compat/desktop_entry.cpp`, `src/session/app_registry.cpp`, `assets/themes/FinnOS/`, `tools/finn-win`, `tests/unit/test_shell_dock.cpp`)**:
  - Added per-corner radius support (`topLeftRadius`, `topRightRadius`, `bottomRightRadius`, `bottomLeftRadius`) to `FinnSquircle`.
  - Rebuilt the Bottom Dock system controls pill (`Search`, `Home`, `Open Windows`) with exact segmented active/hover corner radii (outer-rounded / inner-square on Search and Overview, all-square on Home), full-height low-opacity grey hover highlights, and instant active switching (removing horizontal sliding background transitions while keeping overlay open/close animations).
  - Updated dock app icons to full-height (`40×44`) hover containers with non-overlapping 2 px spacing, anchored the right-hand pills so new open apps expand the dock strictly to the left (`dock_layout_x` in `dock_rule.hpp`), fixed Linux/Flatpak/Windows native icon matching in both the Bottom Dock and Start Menu, added drag-and-drop dock reordering + right-click pin/unpin/reorder context menus (both Dock and Start Menu), and fixed window hover preview hover-intent dismissal (continuous 22 px hover bridge + 420 ms grace timer).
  - Rounded bottom-left and bottom-right corners on the Start Menu, Control Center, and Notification Center footers to match their glass panel shells.
  - Enforced 12 dp rounded corners on Linux and Windows (Wine) windows in `finn-comp`, configured `finn-win` (`Decorated=N` / `Managed=Y`) + compositor SSD fallback for `.exe` Wayland clients so Windows apps receive native FinnOS top bars and window controls, and rebuilt the FinnOS GTK3 & GTK4/libadwaita themes (light and dark) to match `ui/_tokens.fui`.
  - System-wide audit fixes: fixed undefined `FinnTheme.motionFast` in `NotificationStack.qml`, added hover feedback to dock Hardware/Time pills, Control Center Network/Bluetooth cards, and Lock Screen user pills, added `dangerHover` to Lock Screen power button, added Up/Down/Escape keyboard navigation and icon padding in `SpotlightPopover.qml`, added Escape handling in `OverviewPopover.qml`, added hover-to-pause on `FinnToast.qml`, and added full focus/hover border feedback in `FinnSearchField.qml`.

- **Preinstalled Homebrew on `x86_64` and `aarch64` (`scripts/install-homebrew.sh`, `base/airootfs/etc/profile.d/homebrew.sh`, `base/packages.{x86_64,aarch64}`, `base/finn-session.service`, `base/mkfinniso`, `base/setup.sh`, `vm/finn-install.sh`, `vm/finn-chroot.sh`, `vm/deploy.sh`, `tools/finn-oobe-apply`, `scripts/build-runtime-pkg.sh`, `.github/workflows/iso.yml`, `src/common/paths.hpp`, `src/compat/desktop_entry.cpp`, `src/compat/linux_sandbox.cpp`, `src/shell/core/shell_corona.cpp`, `src/ui/finn/theme.cpp`)**: FinnOS now preinstalls Homebrew at its canonical Linux prefix (`/home/linuxbrew/.linuxbrew`) so precompiled bottles work out of the box on both `x86_64` and `aarch64`. Added `procps-ng` and `file` to both base package manifests (alongside existing `base-devel`, `curl`, and `git`), staged Homebrew and portable-ruby into live ISO builds with preserved executable permissions in `profiledef.sh` (verified by ISO CI under `FINN_REQUIRE_HOMEBREW=1`), wired non-root guarded shell integration (`/etc/profile.d/homebrew.sh`, `/etc/bash.bashrc`, and `finn-session.service` `PATH`/`HOMEBREW_*`/`XDG_DATA_DIRS`), wired live Home Menu `.desktop` and icon discovery for `/home/linuxbrew/.linuxbrew/share/{applications,icons,pixmaps}` in `finn-session`, `finn-shell`, and `libfinnui`, preserved/seeded `/home/linuxbrew` on offline installs and reinstalls, and transferred `/home/linuxbrew` ownership to the newly created primary account during first-boot OOBE (`tools/finn-oobe-apply`). Verified live on the `aarch64` Lima VM and covered in `tests/test_base.py`, `tests/test_x86_boot.py`, and `tests/test_oobe.py`.

- **Desktop privilege escalation unblocked (`base/finn-session.service`, `base/airootfs/etc/systemd/system/finn-session.service`, `apps/settings/settings_controller.cpp`, `tests/test_base.py`)**: `finn-session.service` set `NoNewPrivileges=yes`, and because `PR_SET_NO_NEW_PRIVS` is inherited irreversibly across `posix_spawnp`, every desktop app (`Terminal`, `Settings`) failed whenever it ran `sudo` (`The "no new privileges" flag is set`). `finn-session.service` now omits `NoNewPrivileges` (matching `finn-shell.service`). Also fixed `SettingsController::applyUpdate()` placing the `finn-update` binary path after `--json apply` instead of before it when invoking `sudo`.
- **Unified `%wheel` sudo policy and administrator password validation (`base/setup.sh`, `vm/finn-chroot.sh`, `vm/deploy.sh`, `tools/finn-oobe-apply`, `apps/settings/`, `apps/oobe/main.cpp`, `tests/test_oobe.py`)**: consolidated the four conflicting sudoers rules into a single canonical `/etc/sudoers.d/10-wheel` (`%wheel ALL=(ALL:ALL) ALL`, `0440`), with `/etc/sudoers.d/20-finn-dev` only for `FINN_DEV_VM=1` / `vm/deploy.sh`. `SettingsController::createUser()` now ensures `/etc/sudoers.d/10-wheel` exists for admin users and refuses empty passwords on administrator accounts (matching OOBE), because a `passwd -d` account cannot authenticate to `sudo`.
- **Audio access after first-time setup**: The primary account joins the audio group when available, matching the permissions provisioned for the default desktop account.
- **Background OTA auto-check/auto-download and desktop update notifications (`src/ota/finn_ota/cli.py`, `base/finn-update-check.service`, `src/shell/core/shell_corona.{hpp,cpp}`, `tests/test_ota.py`)**: wired `finn-update check --auto` to honor `auto_check` and pre-download verified artifacts when `auto_download=true`, and updated `ShellCorona::pollOtaStatus()` to poll every 30 minutes and notify when an eligible update is available (not only when a reboot is already pending).
- **Installing an update works from Settings (`apps/settings/settings_controller.{hpp,cpp}`, `apps/settings/ui/SettingsApp.qml`, `tests/test_release.py`)**: the update check succeeded and then the install always failed with `Update failed (exit 1)`. The button ran `finn-update apply` as an unprivileged `QProcess`, and apply decompresses the verified slot image and writes it to `/dev/disk/by-partlabel/FINNOS_<inactive>`, so it exited 1 on every machine. The install now goes through `sudo` (passwordless when the account has it, otherwise the page asks for the administrator password exactly as the Users page does), and a failure reports the `finn-update` JSON `error` instead of an empty stderr line.
- **The A/B slot entries are no longer part of the normal boot menu (`ota/grub-ab.cfg`, `src/ota/finn_ota/backend.py`, `tests/test_ota.py`)**: GRUB showed `FinnOS (Slot A)`/`FinnOS (Slot B)` next to the working entry, and selecting one gave an error because both pointed at `/boot/vmlinuz`, a path that never exists — a slot is a root filesystem, so its kernel and initramfs live on the ESP under `/finnos/<slot>/`. The slot entries are now written only while a trial boot is in flight (`finn_show_slots=1`, armed by `finn-update apply` and cleared by commit/rollback), so a normal boot shows the single installed `FinnOS Linux` entry; a slot is seeded from the running slot before it is armed, so either one boots a real kernel when watched from Recovery Mode. Covered in `tests/test_ota.py`.
- **Two install choices, A/B erase by default (`apps/recovery-mode/main.cpp`, `docs/install.md`)**: the install page offered five modes and defaulted to a plain single-root erase, which is the one layout the OTA updater cannot roll back. It now offers exactly two: **Erase disk**, selected by default and always partitioned into the A/B slots (`FINNOS_A`/`FINNOS_B`/`FINNOS_DATA`), and **Multi boot**, which resolves to free space or a resize of the existing OS. The MBR toggle is gone — the table now follows the firmware (GPT on UEFI, MBR on Legacy BIOS) — and the offline Recovery partition remains the only erase-time option.
- **A recovery session instead of a GRUB menu (`vm/finn-chroot.sh`, `apps/recovery-mode/main.cpp`, `tests/test_recovery_installer.py`)**: GRUB is now only a hidden chainloader (`GRUB_TIMEOUT_STYLE=hidden`, `GRUB_TIMEOUT=1`) so a GRUB-backed machine boots straight into FinnOS, like macOS, and holding Shift reveals the menu. The visible recovery environment is the macOS-inspired Recovery Mode: the menu's `Recovery` entry (renamed from `FinnOS Recovery`) boots `finn.recovery`, and the session itself now carries a top menu bar with its actions and the clock instead of footer links.
- **Interacting with a window raises it (`src/comp/core/workspace_model.{hpp,cpp}`, `src/comp/server.cpp`, `tests/unit/test_compositor.cpp`)**: pressing a window did not bring it above the others, because the Wayland client surface consumes the press before the QML hit-target behind it runs. `finn-comp` now resolves the topmost window under a left-button press or touch from the committed geometry (`WorkspaceModel::raise_window_at`) and focuses it, which restacks it in the scene stack. Covered in `tests/unit/test_compositor.cpp`.
- **Taskbar docks and unifies when a window reaches it (`src/shell/core/shell_corona.{hpp,cpp}`, `src/shell/dock_rule.hpp`, `src/shell/ui/desktop/{DesktopShell,DesktopDock}.qml`, `tests/unit/test_shell_dock.cpp`)**: the four floating pills now drop to the bottom edge and merge into one full-width glass bar whenever a window's bottom edge reaches the resting taskbar, and return when it no longer does. The shell reads window geometry from `windows.tsv`, and the pure rule is tested in `tests/unit/test_shell_dock.cpp`.
- **Pinned Dock app reordering**: A dragged icon follows the pointer as its neighbours move to make room. Releasing over the Dock saves the new position.
- **Docked taskbar sizing and alignment (`src/shell/dock_rule.hpp`, `src/shell/core/shell_corona.cpp`, `src/shell/ui/desktop/{DesktopShell,DesktopDock}.qml`, `tests/unit/test_shell_dock.cpp`)**: the docked bar was exactly the pill row's `44 px` and its contents sat `15 px` above it while it slid down, so icons poked out above the glass. The unified bar is now `52 px` (`44 px` row plus a `4 px` inset above and below), the glass and the row move as one so the items are inside the surface at every point of the slide, and the four pill fills cross-fade into the bar instead of blinking out. The bar's top edge, item row and height come from the pure rule in `dock_rule.hpp`, which the shell uses for its blur rects and input mask.
- **Screen Zoom**: Enable magnification in Settings → Display and use keyboard shortcuts to zoom up to 4× around the pointer.
- **Frame-synchronous backdrop blur (`src/comp/server.cpp`)**: blurred glass only refreshed on a 32-48 ms coalescing timer, so a window moving behind the taskbar (or any animating geometry) left its blur showing a stale position for two or three frames. Backdrop refreshes now run on the compositor's own frame while window geometry is animating, and client-content refreshes coalesce by a single frame. This makes the blur track motion at display rate; it is not a measured compositor performance claim.
- **Optional Dark Mode wallpaper dimming**: Appearance can keep the desktop wallpaper bright while using Dark Mode. The preference also applies to the wallpaper sampled by desktop glass.
- **Frosted glass lines up with its backdrop (`src/comp/core/backdrop_crop.hpp`, `src/comp/server.cpp`, `src/comp/backdrop_item.cpp`, `tests/unit/test_compositor.cpp`)**: the quarter-resolution backdrop crop was taken from the nearest whole quarter pixel and then stretched to the surface's size, so the sampled scene sat up to three pixels to the right of the content it was covering and crept sideways across any surface whose width was not a multiple of four. The crop is now taken on whole sampled pixels — QPainter snaps a 1:1 image blit to an integer position, so a fractional crop origin moved the scene instead of sampling it — the surface's sub-pixel offset from that grid is carried as a residual, and the sample is drawn back at exactly four screen pixels per sampled pixel with that residual applied, where the scale transform is sub-pixel accurate. The frost now shows the pixels underneath it. The crop geometry is pure and covered in `tests/unit/test_compositor.cpp`.
- **Home Menu neutral hover fades & paged enlarged category folders (`src/shell/ui/desktop/HomeMenuPopover.qml`, `src/ui/qml/finn_qml_types.cpp`)**: replaced the blue hover fill on All Apps folders with a neutral grey hover/press state and added `ColorAnimation` hover fades across folder tiles, favorites, recents, and folder items. Replaced the overflowing vertical category drill-down list with a clipped `260 × 208` enlarged folder displaying apps in horizontally paged 3 × 2 grids (6 per page) with pill page indicators, Left/Right/PageUp/PageDown/Esc keyboard navigation, horizontal 2-finger trackpad scrolling (`Qt.Horizontal`), and drag-to-page. Fixed dark-mode tinting for the `chevron-left` UI glyph.
- **OTA trust anchor (`ota/install-trust-key`, `ota/finnos-ota-pubkey.pem`, `base/setup.sh`, `vm/finn-chroot.sh`, `base/mkfinniso`, `Makefile`)**: `finn-update-check.service` is gated on `ConditionPathExists=/etc/finn/ota/pubkey.pem`, and nothing installed that file, so every machine reported `Up to date (local build)` and never checked a channel. The Ed25519 SPKI public key is now part of the tree and is staged into the live root, the installed machine and `make install`. A build with no key still says so rather than inventing a trust anchor.
- **Slot image builder (`ota/build-slot-image`, `.github/workflows/ota-release.yml`)**: `ota/publish` signs a root slot image and nothing produced one, so `ota-release.yml` required a hand-supplied `image_url` and the channel never had an artifact. `ota/build-slot-image` unsquashes the ISO's live root into a fresh ext4 filesystem with `mkfs.ext4 -d`, and the OTA workflow can now take `iso_artifact_run` to build the slot from a published ISO artifact.
- **Store install feedback**: Flatpak preparation keeps the interface responsive. Install percentages come from the installer, and failed operations leave an error on the app detail page.
- **Runtime package builds again (`apps/recovery-mode/finn_terminal_widget.cpp`)**: `-Werror=unused-result` under `_FORTIFY_SOURCE=3` rejected `(void)::chdir(...)` and `(void)::write(...)`, which failed the `v0.0.1A` tag build before it could publish anything. The `chdir` result is tested, and `writePty` now writes the whole buffer, retrying on `EINTR` and keeping the remainder of a short PTY write instead of dropping keystrokes.
- **SwiftUI descriptor blocks no longer leak (`src/darwin/swiftui/render_graph.cpp`)**: LeakSanitizer failed `test_darwin` on every re-registration, because `objects.clear()` abandoned the `calloc`'d nominal/protocol/method/metadata/witness/conformance blocks. They are memoised now, so a second registration reuses the first set and the pointers a previous symbol table holds stay valid.
- **Store detail navigation**: The Back button now displays the bundled left chevron beside its label.
- **Stale tests and a stale page (`tests/test_release.py`, `docs/hardware.md`)**: Three assertions described code that had moved on (`/mnt` before the installer used `$MNT`, a `readyReadStandardError` connection that is now a merged channel, and a hardware page that had dropped the development-VM reference). The assertions and the page now match the code.

## 0.0.1A (Private Alpha — OTA Runtime Only)

- **Version Reset to `0.0.1A` (`VERSION`, `src/ota/finn_ota/version.py`, `scripts/build-runtime-pkg.sh`, `.github/workflows/{runtime,iso}.yml`, `tests/test_release.py`)**: Reset versioning to `0.0.1A` (private alpha; OTA runtime package only, no public installer ISO until `0.0.1F`/`0.0.1G`, followed by `0.0.2+`). Added letter-suffix SemVer parsing/ordering (`0.0.1A < ... < 0.0.1G < 0.0.1 < 0.0.2`), updated `runtime.yml` & `build-runtime-pkg.sh` for the Qt 6 + PipeWire + polkit/backlight stack, and excluded `v0.0.1[A-E]` from public ISO builds.

### Low-Latency Motion, Real OS Hardware State, PipeWire Audio & Backlight Drivers

- **Zero-Latency IPC, Refresh-Matched Springs & Crisp Hover Motion (`src/comp/server.{hpp,cpp}`, `src/ui/qml/finn_qml_types.cpp`, `src/ui/qml/controls/FinnIconButton.qml`, `src/shell/`)**: Replaced polling latency on `/run/finn/state` with `QFileSystemWatcher` instant dispatch in both `finn-comp` and `finn-shell`, switched `FinnSpringValue` and compositor `frame_timer_` to `Qt::PreciseTimer` synced to display refresh rate with immediate first-frame stepping, removed dock icon hover morphing/scaling in `DesktopDock.qml`, and tightened popover transitions (`8px` glide, critically-damped).
- **Honest Live OS State in Dock, Control Center & Settings (`src/system/`, `src/shell/`, `apps/settings/`, `assets/icons/shell/`)**: Linked `FinnDesktopServices` directly into `finn-shell`, added HugeIcons SVGs (`ethernet`, `wifi-off`, `volume-mute`, `plug`, `battery-empty/low/medium/full/charging`), showed Ethernet via HugeIcons when Wi-Fi hardware is absent, showed dynamic battery percentage/charging/discharging icons or `"Plugged in"` AC power when no battery is present, hid Bluetooth tiles & Settings sidebar entry when no Bluetooth adapter exists, forwarded `--page` in `ShellCorona::openSettings()`, and added live PipeWire output volume/mute/sink switching + a Battery/Power page in `Settings`.
- **Full PipeWire Audio & Backlight Driver Wiring (`src/system/`, `base/`)**: Added `wpctl status` sink enumeration and `pactl` fallback with debounced volume/brightness writes, added `raw`/`platform`/`firmware` backlight priority + `systemd-logind` `SetBrightness` D-Bus + `brightnessctl` fallback, shipped `base/airootfs/etc/udev/rules.d/90-finn-backlight.rules`, added `pipewire-alsa` and `brightnessctl` to base package lists, added `finn` to the `audio` group, and enabled `pipewire.socket`, `pipewire-pulse.socket`, and `wireplumber.service` globally in `base/setup.sh`.

### Figma Morphing Pointers & Animated Loading Cursor

- **Figma Translucent Pointers, Continuous Vector Morphing & Self-Animating Loading Cursor (`src/comp/core/pointer_morph.{hpp,cpp}`, `src/comp/cursor_item.{hpp,cpp}`, `src/comp/server.{hpp,cpp}`, `src/comp/qml/`, `tools/finn_cursors.cpp`, `base/finn-comp.service`)**:
  - Replaced the hardware/QPA cursor in `finn-comp` (`QT_QPA_EGLFS_HIDECURSOR=1`, `Qt::BlankCursor`) with a GPU-composited `CompositorCursor` layer (`z: 9000`, above `SessionLock`) driven by a pure C++20 `PointerMorphController` (`finncomp_core`).
  - Matched the Figma `Pointers` component set (`2:7`) faithfully — including the translucent teardrop `Default` pointer (`#000@0.56` light / `#F4F6FA@0.62` dark with a delicate `0.9px` contrast rim) and exact `1.25`/`1.5` stroke geometries — and connected `QWaylandSeat::cursorSurfaceRequest` with canonical template classification so every pointer switch smoothly spring-morphs its vector contour, strokes, and hotspot (with C1 mid-flight retargeting and custom third-party cursor cross-morph fallback).
  - Made the 8-spoke graduated Figma `Loading` pointer continuously self-animate both inside `finn-comp` (`1.25 rev/s` clockwise, respecting reduced motion) and in `finn-cursors` (16-frame animated XCursor at `24/28/32/48` px). Verified under ASan/UBSan in `tests/unit/test_compositor.cpp`.

### Bare-Metal Smoothness, Power/Restart Fix, Display Refresh Rate, OTA Reporting & Unified Sound/About FinnUI Design

- **Bare-Metal Smoothness Across Compositor, Shell, OOBE & Recovery (`src/comp/`, `src/shell/`, `src/ui/`, `apps/oobe/`, `apps/recovery-mode/`)**: Eliminated the primary desktop lag sources on dual-core CPUs and integrated GPUs (e.g., Intel HD 4400 + HDD): cached compositor wallpaper loading instead of reading settings from disk per frame, skipped fullscreen/overlay surface redraws from triggering GPU-to-CPU `buf.image()` readbacks, coalesced backdrop refreshes (80 ms) and debounced `windows.tsv` writes during drags (100 ms), synced compositor `frame_timer_` to actual output refresh rate, rasterized `CompositorBackdropItem` at half texture resolution (skipping full-window CPU SDF refraction on large app windows), cached `nmcli`/`wpctl`/`bluetoothctl` lookups in `finn-shell`, tuned `FinnSpringValue` to 60 Hz and avoided unnecessary font scans & `QPixmapCache::clear()` thrashing, replaced per-scroll 6-pass CPU `ProgressiveBlurOverlay` and 120 Hz CPU-blurred page transitions in OOBE and Recovery Mode with lightweight 60 Hz gradient/slide rendering, and rendered OOBE's CPU 3D lamp at half resolution throttled to the frame timer.
- **Working Power & Restart Buttons (`base/airootfs/etc/polkit-1/rules.d/50-finn-power.rules`, `base/setup.sh`, `vm/finn-chroot.sh`, `src/session/main.cpp`, `src/shell/core/shell_corona.cpp`)**: Added a scoped polkit rule allowing `finn` and `wheel` to invoke `systemd-logind` reboot/poweroff/suspend/hibernate without interactive TTY auth when `finn-comp` manages the seat via `seatd`, wired `ShellCorona::reboot()` / `powerOff()` to call `org.freedesktop.login1.Manager` directly via D-Bus with `finn-session` fallback, and updated `finn-session` `POWER.ACTION` to run `systemctl --no-ask-password` / `loginctl` synchronously and report real exit failures instead of silently returning `OK done`.
- **Display Refresh Rate Selection & KMS Wiring (`tools/finn-display`, `src/comp/main.cpp`, `src/comp/server.cpp`, `apps/settings/`)**: Added EDID Standard Timing + Detailed Timing Descriptor parsing to `SettingsController::probeDisplayModes()` so real supported refresh rates are exposed per resolution (`availableRefreshRates`, `currentRefreshRate`, `applyRefreshRate`, `applyDisplayMode`), extended `tools/finn-display` to persist and write `WIDTHxHEIGHT@HZ` into `/etc/finn/kms.json`, wired `QT_QPA_EGLFS_KMS_CONFIG=/etc/finn/kms.json` in `src/comp/main.cpp` before `QGuiApplication` starts, and read real `QScreen::refreshRate()` into `OutputInfo::refresh_mhz`.
- **Honest Software Update Status Reporting (`apps/settings/settings_controller.cpp`, `src/ota/finn_ota/cli.py`)**: Fixed error masking in `SettingsController::checkForUpdates()` (now parses JSON stdout even on non-zero exit codes to surface the real OTA error or missing signing key instead of always printing `"Unable to reach update channel"`), fixed the `"update_available"` vs `"available"` JSON key mismatch, added startup `finn-update --json status` probing, and handled `PermissionError` gracefully in `_save_cache()` when `finn-update check` runs as unprivileged `finn`.
- **Unified Sound/About FinnUI Design Language & Settings Redesign (`src/ui/qml/controls/`, `src/ui/finn/components.{hpp,cpp}`, `apps/settings/ui/SettingsApp.qml`)**: Unified both QML `FinnUI 1.0` controls and C++ `libfinnui` widgets around the **Sound** and **About** settings philosophy (single-weight `Fixel Display` Regular, `r=6` surfaces, `0.5px` `hairSoft` borders, `30×18` toggles, flush `32px` grouped rows, `0.5px` dividers, disabled slider opacity). Redesigned **General**, **Wi-Fi** (with real SSID list + inline password connect), **Bluetooth** (with real device list + connect/disconnect), **Network** (dedicated page showing Ethernet, all interfaces, IPv4, link speed, MAC, DNS, and NetworkManager status even on machines without Wi-Fi), **Users** (fixing broken `FinnTheme.inkMute` references), **Appearance**, **Display** (with Resolution & Refresh Rate selectors), and **Software Update**.

### Offline Recovery Mode Rewrite, Universal GPT/MBR & Dual-Boot Installer, and Boot/OOBE Logo Parity

- **100% Offline Recovery Engine (`src/recovery/recovery_engine.{hpp,cpp}`, `tests/unit/test_recovery.cpp`)**: Rewrote the pure C++20 recovery planner and added offline image discovery (`discover_offline_image`), pure C++20 FIPS 180-4 SHA-512 sidecar verification (`sha512_hex`/`verify_offline_image`), `FirmwareMode` (`UEFI`/`LegacyBios`), `PartitionTableKind` (`GPT`/`MBR`), `InstallMode::DualBootFreeSpace`, `parse_parted_free_regions`, MBR-safe `parted` disk utilities (never calling `sgdisk` on MBR disks), and automatic remediation for every common installation failure: 100 MiB Windows ESPs (mounted at `/boot/efi` with GRUB UEFI), missing ESPs on UEFI (auto-created from free space or split off the target partition), unformatted ESPs (auto-formatted FAT32), missing GPT `bios_grub` partitions under Legacy BIOS, and MBR 4-primary slot pre-flight checks. Verified under ASan/UBSan (`test_recovery`).
- **Offline Installer, Chroot & Recovery Service (`vm/finn-install.sh`, `vm/finn-chroot.sh`, `base/finn-recovery.service`, `base/finn-comp.service`, `base/mkfinniso`, `base/setup.sh`, `base/packages.{x86_64,aarch64}`)**: Rewrote `vm/finn-install.sh` to install offline from local `airootfs`, `airootfs.sfs` (`unsquashfs`), `FINNOS_RECOVERY`, or `.tar.zst` with mandatory SHA-512 verification and zero network calls (`--offline-only`), optional on-disk `FINNOS_RECOVERY` partition creation, exact `ORIG_END_MB` bounds in `dualboot-resize` to protect trailing Windows Recovery (WinRE) partitions, automatic MBR extended+logical creation when 3 primaries exist, automatic target-partition splitting when UEFI has no ESP, automatic `bios_grub` carving for GPT+BIOS, and data-preserving `reinstall`. Updated `vm/finn-chroot.sh` to reuse pre-built binaries from offline images, preserve user accounts/hostname/timezone on reinstall, enable `os-prober` + deterministic `/etc/grub.d/40_finnos_dualboot` entries (FinnOS Recovery, Windows Boot Manager, macOS), and install `finn-recovery.service` (`ConditionKernelCommandLine=finn.recovery`, mutually exclusive with `finn-comp.service`). Verified end-to-end across 15 scenarios in `tests/test_recovery_installer.py`.
- **OOBE-Matched Recovery Mode UI (`apps/recovery-mode/main.cpp`) & Plain OOBE Completion (`apps/oobe/main.cpp`, `tools/finn-oobe-apply`, `base/setup.sh`, `vm/deploy.sh`)**: Rewrote Recovery Mode to share `apps/oobe/main.cpp`'s exact visual system (`OobeForm` Phone/Tablet/Desktop responsive layout, `OobeBrandingHeader`, `OobeGetStartedPill`, `OobeOptionRow`, `OobeToggleRow`, `OobeProgressiveList` + `ProgressiveBlurOverlay`, `OobeSlideTransitionOverlay`, real-step `OobeProgressBar`, and plain Finn-mark completion screen) with MBR/GPT selection, optional on-disk Recovery Partition creation, SHA-512 image integrity tab, Disk Utility, Bootloader Repair, World Keyboards, Network, and floating PTY Terminal. Removed the `SlinkyWave` spring animation from the end of OOBE and Recovery Mode in favor of a calm, minimal Finn-mark completion screen, fixed the first-boot OOBE completion failure caused by unprivileged `stat()` on `0750 /etc/sudoers.d/finn-oobe` (now probes `sudo -n -l /usr/local/libexec/finn-oobe-apply` directly, stages `/etc/sudoers.d/finn-oobe` in `base/setup.sh` and `vm/deploy.sh`, handles already-provisioned re-runs cleanly, and grants `%wheel` sudo + `SupplementaryGroups=finn` when provisioning a new user).
- **Boot Screen & OOBE Finn Logo Size Parity (`src/common/paths.hpp`, `src/ui/finn/components.cpp`, `base/airootfs/usr/share/plymouth/themes/finnos/mark.png`)**: Added `finn::kBootMarkSizePx = 72`, regenerated Plymouth's `mark.png` at 72 × 72 RGBA PNG (supersampled from `assets/icons/shell/finn-logo-light.svg`, up from 48 × 48), and updated `FinnRibbonAnimation::paintHiIntro` to draw OOBE's intro Finn logo at the exact same 72 px size and screen center. Guarded by `tests/test_base.py::BootChainTest::test_boot_mark_png_and_oobe_intro_logo_share_exact_size`.

### Pillar A & B Production Upgrade: First-Boot OOBE, Redesigned Recovery Mode, macOS-Style UEFI Bootloader, Cross-OS App Pipeline & Finn Store Rewrite

- **First-Boot-Only OOBE & System Provisioning (`apps/oobe/`, `src/shell/`, `tools/finn-oobe-apply`, `src/comp/`)**: Gated OOBE strictly to the first normal boot of an installed system (`/var/lib/finn/oobe_complete` + `~/.config/finn/oobe_complete`, skipped on live/recovery media) via `ShellCorona::maybeLaunchFirstBootOobe()`. Rebuilt the 10-step flow (`Welcome -> Language -> Region & Time Zone -> Keyboard Layout -> Wi-Fi -> Account & Hostname -> Appearance -> Accessibility -> Privacy -> Complete`), added live Wayland seat keymap sync in `finn-comp`, fixed 3D lamp cord sync and Wi-Fi offline row click, and added the audited one-shot root helper `tools/finn-oobe-apply` with self-expiring `/etc/sudoers.d/finn-oobe`. Verified with `tests/unit/test_oobe.cpp` and `tests/test_oobe.py`.
- **Redesigned Recovery Mode, USB Installer & Dual-Boot (`src/recovery/`, `apps/installer/`, `vm/finn-install.sh`, `vm/finn-chroot.sh`)**: Built a pure C++20 recovery engine (`parse_lsblk_json`, OS detection for Windows/macOS/FinnOS/Linux, non-destructive dual-boot resize for NTFS/ext4/btrfs with honest refusal for XFS/APFS/encrypted, target partition install, reinstall preserving data, and bootloader repair) and rebuilt `apps/installer/` (`finn-installer` / `finn-recovery`) in OOBE's macOS-inspired visual language with Recovery Hub, 4-step Install & Dual-Boot Wizard (zero user/hostname/timezone prompts), Visual Disk Utility, Bootloader Repair, and System Logs / Terminal. Switched UEFI primary installation to `systemd-boot` + `finn-boot`. Verified with `tests/unit/test_recovery.cpp`.
- **macOS-Style Graphical UEFI Bootloader (`src/boot/`, `tools/coff2efi.py`, `tests/test_uefi_boot_harness.py`)**: Built freestanding x86_64 & aarch64 UEFI GOP Startup Manager (`finn-bootx64.efi`, `finn-bootaa64.efi`) layered onto the `systemd-boot` / UAPI Boot Loader Specification (`/loader/loader.conf`, `/loader/entries/*.conf`, boot-counting, UKI `.osrel`/`.cmdline`, `EFI_LOAD_FILE2_PROTOCOL` multi-initrd, auto Windows/macOS/Firmware detection, systemd Boot Loader Interface EFI variables, keyboard + pointer navigation, and `T` text/debug fallback). Verified under ASan/UBSan (`test_bootloader`) and live in QEMU + EDK2 OVMF (`tests/test_uefi_boot_harness.py`).
- **Seamless Cross-OS App Integration (`src/compat/`, `src/android/`, `src/session/`, `src/shell/`, `src/ui/`, `apps/files/`, `assets/finnos-mime.xml`)**: Fixed third-party raster icon erasure in `FinnIcon`/`FinnThemeManager`, added live `QFileSystemWatcher` refresh in `finn-shell`, added `bplist00` binary `Info.plist` parsing in `macos_runner.cpp`, `.xapk`/`.apkm`/`.apks` & split-APK installation + adaptive icon fallback in `src/android/`, PE `RT_GROUP_ICON`/`.ico` extraction (`src/compat/pe_icon.{hpp,cpp}`) and Windows launcher deduplication, `.finnapp` install/uninstall (`src/compat/finnapp_installer.{hpp,cpp}`), AppImage auto-`chmod +x` integration, `assets/finnos-mime.xml`, `xdg-utils` in base packages, `Finn Files` `.app`/package double-click routing, and `finn-session` `APP.UNINSTALL`.
- **Finn Store Complete Rewrite (`apps/store/`)**: Rewrote Finn Store from scratch in Qt 6 / `FinnUI 1.0` with a macOS App Store-inspired UI (frosted sidebar, editorial Discover hero & shelves, dedicated Native FinnOS, Linux Flatpak / Flathub API v2, Android Aurora Play FDFE Protobuf -> `finn-android`, Windows `winget-pkgs` + SHA-256 -> `finn-win`, Updates & Installed, rich App Detail sheet, `--install <path>` sideload sheet, and `SessionClient::launch` launching). Verified with `tests/unit/test_store.cpp` and offscreen QML captures.

### Native C++20 / Qt 6 + Wayland Compositor, Unified Adaptive System UI & Core Apps Rewrite (`src/comp`, `src/ui`, `src/shell`, `apps/*`, `sdk/template`)

- **Figma Design System & HugeIcons Sync (`ui/_tokens.fui`, `tools/tokens.py`, `assets/icons/shell/`)**: Extracted live specs and SVG assets from Figma (`FinnOS - Abhi`) including Boot (`84:372`), Lock Screen (`84:389`), Settings - Sound (`71:54`), Settings - About (`20:98`), Desktop (`2:285`), Home (`4:24`), Search (`4:226`), Control Center (`11:19`), and Notifications (`2:169`). Extended `tools/tokens.py` to generate typography weights, motion, and TV tokens; persisted `form_factor` and Settings Sound fields in `src/system/sys_files.{hpp,cpp}` with ASan/UBSan test coverage.
- **Native Qt 6 QML + C++20 `FinnUI` Framework & `FinnSDK` (`src/ui/finn/form_factor.hpp`, `src/ui/qml/`, `FinnSDK::FinnUIQml`)**: Built a Kirigami/Breeze-inspired adaptive UI framework featuring `FinnThemeBridge`, 120 Hz analytic spring physics (`FinnSpring`), Figma superellipse (`cornerSmoothing=0.6`) `FinnSquircle`, HugeIcons `image://finn-icon/` provider, and 19 AOT-compiled `FinnUI 1.0` controls including `FinnApplicationWindow` (auto-adapting Desktop, Tablet, Mobile, and TV chrome).
- **Rewritten Qt 6 Wayland Compositor (`src/comp/`, `finn-comp`)**: Replaced legacy wlroots C code with a KWin-inspired C++20 + Qt 6 Wayland Compositor (`WorkspaceModel`, `InputRouter`, strict 8-layer `SceneLayer` stack, `CompositorScene.qml`, GPU Dual-Kawase blur shader `dual_kawase_blur.frag`, `Super+L`/idle lock triggers, zero app IDs). Verified with `tests/unit/test_compositor.cpp` under ASan/UBSan and offscreen scene captures.
- **Unified Adaptive "System UI" (`src/shell/`, `finn-shell`)**: Replaced legacy QWidget shell modules with a single Plasma Corona-inspired `ShellCorona` + Qt Quick `SystemUI` unifying Desktop (1:1 Figma 4-pill dock, Home Menu with icon folders, Spotlight, Control Center, 3-card receding Notification stack), Tablet (hybrid status bar + 56dp touch dock), Mobile (Plasma Mobile homescreen, pull-down Action Drawer, horizontal card Task Switcher, 134×4dp gesture pill), TV (Plasma Bigscreen 10-foot shelves, 1.5× typography, D-pad focus rings, Quick Settings drawer), and Lock Screen.
- **Rewritten Core System Apps & Developer SDK Template (`apps/{settings,files,terminal,notes,store,viewer,monitor}`, `sdk/template/`)**: Rewrote all 7 core system apps and the FinnSDK starter template onto `FinnSDK::FinnUIQml` + `FinnApplicationWindow` with real C++20 backends (real hardware probes, honest disabled states for missing hardware, POSIX PTY terminal with mobile/tablet soft-keys, local Markdown notes, live OS CPU/memory/process monitor, Figma About & Sound settings + live Form Factor switcher). Updated `Makefile`, `base/packages.{x86_64,aarch64}`, and synced `finn-comp.service` units.

### VMware Tools & VirtualBox Guest Additions support (`finn-guest-tools`, `src/system/guest_tools.*`, `src/comp`, `base/`)

- **Out-of-the-box x86_64 guest suites without GTK3/Xorg (`base/packages.x86_64`, `base/setup.sh`, `vm/finn-chroot.sh`, `vm/finn-install.sh`, `base/mkfinniso`)**: Added `open-vm-tools` (VMware Tools), `virtualbox-guest-utils-nox` (VirtualBox Guest Additions without GTK3), and `qemu-guest-agent` to the x86_64 base manifest and installer verification. Enabled `vmtoolsd.service`, `vmware-vmblock-fuse.service`, and `vboxservice.service` (each gated by systemd `ConditionVirtualization=` so bare-metal machines pay zero runtime cost), added `finn` to the `vboxsf` group, and prepared `/mnt/hgfs`.
- **On-demand CLI & Settings UI (`tools/finn-guest-tools`, `src/system/guest_tools.{hpp,cpp}`, `apps/settings/main.cpp`)**: Added honest DMI/PCI/module/service probing and one-click Install / Enable / Mount Shared controls in **Settings → Compatibility → Virtualization & Guest Tools**, plus `finn-guest-tools status|install|enable|mount-shared|uninstall` (including `--from-iso` support for mounted VirtualBox Guest Additions CD-ROMs). Documented honestly in `docs/guest-tools.md`, including the absence of X11/GTK3 clipboard plugins.
- **Compositor dynamic preferred-mode resize fix (`src/comp/server.{hpp,cpp}`)**: Separated explicit `resolution=` / `FINN_OUTPUT_MODE` overrides from auto mode so `finn-comp` follows DRM `wlr_output_preferred_mode()` updates (fixing both VMware `vmwgfx` / VirtualBox `vboxvideo` window resizing and 1 Hz mode-reset thrashing on non-1440×900 displays).
- **Software-renderer fallback for virtual GPUs without EGL (`src/comp/server.cpp`)**: VMware SVGA exposes DRM but no GLES2/EGL or Vulkan device when 3D acceleration is unavailable, which made `finn-comp` exit and leave the failure console. When no GPU renderer can be created it now logs the reason and falls back to wlroots' pixman renderer; the compositor, wallpaper, dock and apps then run normally at reduced rendering speed. Verified live in VMware Workstation 26.0.1 with 3D disabled.
- **Guest-tools row layout fix (`src/ui/finn/components.cpp`)**: Long row titles and subtitles with trailing controls (the "VMware Tools (open-vm-tools)" row in particular) used their full width as a minimum size hint and clipped the status badge behind the Reinstall button. Titles now wrap and both labels can shrink so badges and buttons stay visible; confirmed visually on the installed desktop.
- **VMware 3D acceleration enabled (`vm/create-dev-vm.sh`, `docs/guest-tools.md`)**: Added the host Vulkan/GL flags that make VMware 26 expose SVGA3D, with an optional `FINN_VM_VULKAN_DEVICE` override for hosts whose Vulkan driver cannot satisfy VMware's device limits (for example Mesa Haswell with `vulkan-swrast`/lavapipe). Verified live: VMware reports `svga.supports3D bool 1` and `finn-comp` creates an EGL 1.5 / GLES2 renderer on the `vmwgfx` driver (`GL renderer: SVGA3D; build: RELEASE; LLVM;`).
- **GPU-renderer backdrop-blur fix (`src/comp/backdrop_blur.cpp`)**: The CPU backdrop blur only has pixel access with the pixman renderer. It used to hide the glass layer surfaces on every output commit and never redraw them on a GPU renderer, which could make those surfaces disappear; it now renders the full scene directly whenever the renderer is not pixman.

### Clean-room Android 17 runtime (`src/android/`, `finn-android`)

- **`finn-android` replaces the Waydroid probe**: a native APK/ZIP reader (zlib, CRC-32, traversal rejection), binary `AndroidManifest.xml` AXML parser with real typed attributes, `resources.arsc` entry-key resolution, DEX header verification (Adler-32 + SHA-1), a table-driven Dalvik opcode decoder with honest unsupported-opcode offsets, ART-style class/method analysis, ELF ABI checks, a per-user APK installer with real icon extraction, and a Qt6/Wayland view bridge that uses the live FinnOS palette and tokens. `finn-android diagnose|install|uninstall|list|run|self-test` and the `android:` catalogues are real; there is no container, binder or Waydroid dependency.
- **Honest integration (`src/compat/android_runner.*`, `src/session/`, Finn Store, Finn Settings)**: the probe now checks for `finn-android` and reports target API 37, installed apps are discovered from the Android registry, `APP.LAUNCH` and COMPAT.STATUS carry Android state, `.apk` opens route to install, and the Waydroid rows/calls are gone. Coverage and limits are documented in `docs/android-coverage.md`; `tests/unit/test_android.cpp` runs `android_self_test()` plus host AXML/DEX/installer checks under ASan/UBSan.

### Real Windows app discovery, installation and launch (`src/compat/`, `tools/finn-win`)

- **One honest Wine prefix (`src/common/paths.hpp`, `tools/finn-win`, `src/session/app_registry.cpp`, `apps/files/main.cpp`)**: the default prefix is now the directory `finn-win init` actually creates (`~/.local/share/finn/wine`); the old `.../wine/default` reader path was wrong and made `COMPAT.STATUS` report `prefix_ready=0` on an initialised machine. `tests/test_wine_prefix_path.py` guards the shared value across C++ and Python. `COMPAT.STATUS` also reports `finn_win`, `prefix_ready` and `prefix`; the session cache watches the prefix so apps installed while it runs appear without a restart.
- **Per-app prefixes and honest diagnostics (`src/compat/wine_prefix.{hpp,cpp}`, `src/compat/wine_runner.{hpp,cpp}`)**: safe 64-character prefix ids, read-only on-disk prefix reports, `wineboot` init plans (never executed by C++), `WINEARCH` recommendations that refuse unsupported architectures, DLL-override planning tied to detected DXVK/VKD3D, and `diagnose_wine_target()` — a report-only API surfaced in a read-only pane in Finn Store's Windows tab.
- **Real installer plans (`src/compat/msi_installer.{hpp,cpp}`, `tools/finn-win`, Finn Store, Finn Files)**: `.exe`/`.msi`/`.msix`/`.bat`/`.cmd` detection; MSI install/uninstall plans (`msiexec /i|/x ... /qn /norestart`, optional log) built as argv rather than shell strings; honest EXE silent-switch caveats; MSIX detected and refused because Wine has no App Installer. `finn-win` gains `install`, `uninstall`, `diagnose` and `detect` verbs; report verbs never mutate. Registered apps' `args` are now forwarded as real argv at launch.
- **Uninstall-key discovery (`src/compat/windows_registry.{hpp,cpp}`, `src/session/app_registry.cpp`)**: text `.reg` parsing extracts InstallLocation/DisplayIcon, and a registry claim becomes an app only when its executable actually exists in the prefix. Minimal `.lnk` parsing states its limits; icon extraction remains unimplemented rather than faked. Coverage and gaps are documented in `docs/windows-app-coverage.md`.
- **Regression fix (`src/compat/desktop_entry.cpp`)**: `expand_embedded_codes` had started dropping every literal token, leaving desktop-launched apps with only the URL argument; it now preserves literals while expanding field codes.

### Native Linux apps: real AppImage/ELF diagnostics and honest launch planning

- **`src/compat/appimage_runner.{hpp,cpp}`**: AppImage Type 1, 2 and (detected but not run) Type 3 are identified from magic bytes and payload headers, not filenames. The ELF architecture is compared with the host and a foreign-architecture image is refused rather than emulated. FUSE is probed at runtime (`/dev/fuse` + `fusermount`); Type 2 images fall back to `--appimage-extract-and-run`, while a legacy Type 1 image without FUSE is reported as unrunnable. `--appimage-extract` is a separate, side-effecting plan. An optional bubblewrap wrapper is offered only when `bwrap` exists and is documented as a best-effort namespace, not an enforced permission sandbox.
- **`src/compat/desktop_entry.{hpp,cpp}` and `src/compat/linux_sandbox.{hpp,cpp}`**: `.desktop` actions are parsed and expanded through the same no-shell tokenizer; target arguments stay single argv elements and control characters never reach the child. Icon names are validated against traversal and outside-root paths. Third-party launches receive the FinnOS Qt theme/display environment while `LD_*` and plugin-path hijack variables are stripped. The absence of an OS sandbox and of a GTK theme is stated in diagnostics rather than implied.
- **`src/compat/linux_app_probe.{hpp,cpp}`, `docs/linux-app-coverage.md`**: ELF class, endianness, architecture, `PT_INTERP` and `DT_NEEDED` are read from bounded bytes; missing libraries and desktop-id collisions are reported by name. Added `COMPAT.PROBE <path>` to `finn-session` as a reporting-only verb. `finn-session` discovers verified AppImages, watches their directories for changes, enriches `COMPAT.STATUS` with AppImage/FUSE/env facts, and adds `fuse3` to both base package lists.
- **Verification**: `tests/unit/test_compat.cpp` covers magic-byte detection, architecture refusal, extraction plans, action expansion, env isolation and ELF dependency parsing. Firefox was launched through `finn-session --launch linux:firefox` three times in a row on the dev VM with `finn-comp` staying active and the window rendered.
- **Compositor crash fix (`src/comp/window.cpp`, `src/comp/internal.hpp`, `src/comp/server.cpp`)**: A client that requests maximize before its `xdg_surface` has completed its first commit used to abort `finn-comp` in `wlr_xdg_surface_schedule_configure`. Size, maximize and fullscreen requests received that early are now recorded and replayed on the first initialized commit instead of configuring an uninitialized surface. Firefox's maximize-on-create path was the reproducer.
- **Android AXML parser hang fix (`src/android/android_format.cpp`)**: Modified-UTF8 strings were decoded by passing an offset pointer together with an already-shortened length, so decoding stopped making progress once the offset passed half the string and the loop spun at 100% CPU. The bounded string is now decoded in one call.

### FinnOS-native UI for macOS and OpenHarmony apps, and live app discovery

- **Guest apps look like FinnOS apps (`src/compat/finn_qt_theme.hpp`, `src/darwin/appkit_bridge.cpp`, `src/ohos/arkui_bridge.cpp`)**: The macOS (`finn-darwin`) and OpenHarmony (`finn-ohos`) runtimes now apply the same live FinnOS palette, Fixel Display type, `finn` widget style and frameless rounded glass window chrome a native `FinnApplication`/`FinnWindow` gets. macOS `NSWindow` hosts use FinnOS bone/tile/ink surfaces, accent focus rings and rounded controls; ArkUI windows use `FinnWindow` with the OpenHarmony app icon. Theme changes follow the desktop without a restart. Added `ohos.svg` and `darwin.svg` app icons.
- **Apps installed while the session is running now appear immediately (`src/session/main.cpp`)**: The registry cache key now includes the macOS Applications directory and the OpenHarmony registry, so `finn-darwin install`/`finn-ohos install` no longer need a session restart for the app to show in Home Menu, Spotlight and `--list`.
- **Verified on the dev VM**: Real arm64 Mach-O `.app` bundles and API 23 `.hap` packs (multiple widget mixes) install through the runtimes, launch via `finn-session --launch`, and render with the FinnOS UI.

### Flatpak Installers, Easy Windows `.exe` Installation & Clean-Room macOS Runtime (`finn-darwin`)

- **Flatpak installer file formats (`src/compat/flatpak_installer.{hpp,cpp}`, `assets/finn-flatpak.desktop`)**: Added native `.flatpakref`, `.flatpak` bundle, and `.flatpakrepo` parsing and `--user` installation across `Finn Store` (`Install File...` + `--install <file>`), `Finn Files`, `finn-session`, and MIME handlers.
- **Easy Windows `.exe` / `.msi` installation & discovery (`apps/store/main.cpp`, `src/compat/desktop_entry.cpp`)**: Exposed the **Windows** tab in `Finn Store`'s sidebar with `Install / Run .exe`, `Add to Launcher`, and per-app removal; switched `.desktop` scanning to recursive traversal so Wine `winemenubuilder` shortcuts under `~/.local/share/applications/wine/Programs/` auto-register in Home Menu and Spotlight, and added user Flatpak/Wine icon lookup paths.
- **Clean-room macOS compatibility runtime (`src/darwin/` -> `finn-darwin`)**: Implemented a 64-bit Mach-O / Universal loader (`LC_DYLD_CHAINED_FIXUPS`, `LC_DYLD_INFO_ONLY`, bundled `@rpath` dylibs, pre-flight `diagnose`), Darwin `libSystem.B.dylib` ABI shim (POSIX, sockets, pthreads, CommonCrypto SHA-256), Objective-C 2.0 runtime (`objc_msgsend.S` for `aarch64`/`x86_64`, ABI v2 realization, `_objc_msgSend$<sel>` stubs), CoreFoundation/Foundation (`NSJSONSerialization`, file I/O, persisted `NSUserDefaults`, `NSError`, `NSDate`, `CF*` C APIs), CoreGraphics/QuartzCore (`CGBitmapContextCreate`, `CALayer`), core Swift runtime ABI shims, `AppKit-on-Qt6` bridge (`NSWindow`, `NSMenu`, `NSButton`, `NSTextField`, `NSTextView`, `NSScrollView`, `NSSlider`, `NSProgressIndicator`, `NSOpenPanel`/`NSSavePanel`, `NSTimer`, `NSPasteboard`, `NSWorkspace`, `NSImage`), XML/`bplist00` plist parser, `.icns` PNG extractor, and HTTP/HTTPS + local `.pkg`/`.dmg`/`.zip`/`.app` installer integrated into `AppSource::kMacos`, `finn-session`, `finn-shell`, `Finn Store`, and `Finn Files` (`tests/unit/test_darwin.cpp`).
- **Clean-room OpenHarmony 6.1 LTS runtime (`src/ohos/` -> `finn-ohos`, API Level 23)**: Implemented a native `zlib`-backed ZIP `.hap`/`.hsp`/`.app` App Pack & HTTP/HTTPS installer, `module.json`/`pack.info` JSON5 parser (supporting API 23 `allowSelfRedirect` and `LaunchParam.startupTimeMs`), `resources.index` + icon extractor, ELF `.so` ABI matching, ArkCompiler Panda `PANDA\0\0\0` (`modules.abc`) bytecode VM, `UIAbility` lifecycle + `@ohos.*` kits (`hilog`, `window`, `router`, persisted `preferences`, `file.fs`, `deviceInfo`), NAPI (`napi_*`) host bridge, and declarative `ArkUI-on-Qt6` widget bridge (with API 23 `onAttach`/`onDetach` hooks and `Grid` `multiSelect`), integrated into `AppSource::kOhos`, `finn-session`, `finn-shell`, `Finn Store`, and `Finn Files` (`tests/unit/test_ohos.cpp`).

### Audit, Security & Daily-Driver Fixes (`B6..B12`, `M9..M19`, `m5..m11`)

- **Lock screen & session security (`B6`, `B7`, `B12`, `M11`)**: Wired `ext-session-lock-v1` listener + WM shortcut gating while locked in `finn-comp`; restricted empty-password unlock in `LockScreenWindow` to `passwd -S` `NP` accounts only (blocking `L` locked accounts), made unlock verification async (`M13`), and fixed `loginctl activate <session-id>` user switching. Hardened `vm/finn-chroot.sh` to lock `root` (`passwd -l root`) instead of sharing `finn`'s password, and gated `NOPASSWD` sudo in `base/setup.sh` on `FINN_DEV_VM=1`. Set `FD_CLOEXEC`, `SO_RCVTIMEO`, `0600` socket permissions, and cached registry loading in `finn-session`.
- **Installer & OOBE (`B8`, `B9`, `B10`, `m11`)**: Fixed `finn-installer` CLI arguments (`--disk`, `--hostname`, `--timezone`, optional `--ab-slots`, `--yes`), stderr capture, exit-status checks, double-click lock, `/usr/share/zoneinfo` timezone list, and `ext4 + FAT32 ESP` labeling. Wired `finn-oobe` account setup (`account.conf`, async `pkexec chpasswd` via stdin, `chfn`, `localectl`), masked Wi-Fi password prompts (`FinnDialog::prompt` `password_mode` & `OobePasswordDialog`), avoided argv password leaks in `FinnDesktopServices::connectWifi`, and cached `ProgressiveBlurOverlay` blurs (`M19`).
- **Compositor, Terminal, Files, Notes & Apps (`M9`, `M10`, `M12`, `M14`, `M15`, `M17`, `M18`, `M19`, `B11`, `m5..m11`)**: Fixed XDG toplevel `wlr_scene_tree` leak (`M9`), fullscreen layer stacking (`M10`), `finn-notes` Save/Discard/Cancel close guard (`B11`), `finn-terminal` multi-arg `-e` + stateful `QStringDecoder` UTF-8 across PTY reads (`M12`), `finn-files` symlink/self-paste copy loop (`M14`), `finn-store` `kUserWindowsConfRel` / async updates / AppImage confirm (`M15`), `finn-monitor` PID-diffed process updates (`M19`), `finn-wallpaper` synchronous mask flush (`m9`), `finn-settings` RAM stat card (`m5`) + `nmcli -t` colon escaping (`m7`), `src/common/paths.hpp` centralization (`M17`), `NotificationServer` `replaces_id` timer fix (`m6`), `android_runner`/`wine_runner` PE >4 KB fix (`m10`), and `setAccessibleName` + keyboard focus rings (`M18`).

### Design System, Spring Motion & Adaptive Form Factors (`B2`, `M3`, `M8`, `m3`, `m8`)

- **Design Language & Token Expansion (`ui/_tokens.fui`, `tools/tokens.py`, `src/ui/generated_tokens.hpp`)**: Added semantic colors (`surface_canvas`, `surface_input`, `surface_hover`, `surface_pressed`, `danger`, `danger_hover`, `success`, `warning`), 4 px `spacing`, canonical `radii` + `corner_smoothing`, `blur`, `elevation`, and `breakpoints` (`bp_phone_max=599`, `bp_tablet_max=1024`), documented alongside the Figma audit in `docs/figma-audit.md`, `docs/figma-inventory.md`, and `docs/design-language.md`.
- **Spring Physics (`src/ui/finn/spring.hpp`, `<FinnSDK/Spring.hpp>`)**: Implemented analytic damped-harmonic-oscillator springs, `SpringAnimator` retargeting, `rubber_band` overscroll, `FinnSpringDriver` across `libfinnui` widgets/windows, live `FINN_REDUCED_MOTION`/settings `reduced_motion()` support, and `ReducedCrossfade` / static `FinnProgressRing` (`m8`).
- **Responsive Phone & Tablet Modes (`B2`)**: Added `FinnFormFactor` (`Desktop`/`Tablet`/`Phone`) and `FINN_SIM_*` sizing in `FinnWindow`/`FinnSidebar`, `src/shell/shell_layout.hpp` adaptive shell layouts, and `WLR_INPUT_DEVICE_TOUCH` / `WLR_INPUT_DEVICE_TABLET_TOOL` support in `finn-comp`.

### First-Party Repo Tooling, OTA A/B Updates & SDK (`B1`, `B3`, `B4`, `M1`, `M2`, `M4`, `m1`, `m2`, `m4`)

- **Rebrand & Repo (`repo/`, `base/pkgbuilds/finnos-keyring/`)**: Wired `tools/check-branding.sh` into `make lint`, cleaned remaining distribution copy in `Settings` and `Store`, added `[finnos]` repo signing/publishing scripts (`gen-signing-key.sh`, `publish.sh`, `finnos-mirrorlist`), and added offline `[finnos]` fallback in `base/mkfinniso`, `base/setup.sh`, `vm/finn-install.sh`, and `vm/finn-chroot.sh`.
- **A/B OTA System (`src/ota/finn-update`, `ota/`, `base/finn-{update-check,boot-health}.*`)**: Added stdlib Python 3 OTA CLI + `finn_ota` package with RFC 8032 Ed25519 manifest verification, HTTP Range download, `zstd --patch-from` deltas, `systemd-boot`/`GRUB` A/B slot switching, `--ab-slots` installer partitioning (`FINNOS_A`/`FINNOS_B`/`FINNOS_DATA`), systemd health-check commit/rollback units, and Settings System Update UI (`tests/test_ota.py`).
- **SDK Completeness (`tools/finn-sdk`, `sdk/schema/finn-app.schema.json`, `sdk/tests/test_sdk.py`)**: Added `validate`, `keygen`, deterministic Ed25519-signed `.finnapp` `package`/`verify`, and `simulate --form-factor phone|tablet|desktop` plus updated SDK documentation under `docs/sdk/`.

### FinnOS boot chain

- The boot now shows the Finn mark directly instead of a blinking text cursor.
  A `finnos` Plymouth theme draws the four-dot mark in the family accent on the
  `#0B0E14` field from inside the initramfs; the theme is installed on the live
  medium and on installed machines, and carried in both initramfs images.
- All boot entries pass `quiet splash vt.global_cursor_default=0`. Bootloader
  waits are three seconds (syslinux, systemd-boot, installed GRUB), and the
  install medium starts `finn-install` after three seconds instead of ten.
- Normal boots now show the Finn mark above a quiet, macOS-style progress bar.
  The bar fills only on real Plymouth boot-progress reports; until one arrives
  a short highlight sweeps the track without claiming a percentage.
- Boot entries pass `plymouth.ignore-serial-consoles`; otherwise a serial
  console makes Plymouth force its text "details" theme and print boot
  messages instead of the mark. The dev machine's initramfs loads `virtio_gpu`
  early so Plymouth has a DRM renderer.
- The ribbon "hi." animation is first-time setup only: `finn-oobe` plays it on
  its first step. `finn-shell` no longer draws `BootSplashWindow` over a
  completed desktop on every boot.
- The lock screen now opens on Super+L, on the idle timeout set in Settings,
  and before suspend when "Lock Screen on Sleep" is on. It keeps its real
  `/etc/passwd` users and `su` password check. Apps behind the overlay are
  not yet inhibited — `ext-session-lock-v1` is still future work.
- The lock screen is opaque and shows a cover-fitted wallpaper instead of the
  desktop behind it. A new Settings row, "Lock Screen Wallpaper", chooses or
  resets that image; with no image chosen it follows the desktop wallpaper.
- No visible boot or app surface names another distribution: the menus,
  console, splash theme, identity files, Settings and Store are FinnOS's.
  `mkfinniso --check`, the ISO workflow and `tests/test_base.py` now enforce it.
  Documentation still names the engineering base deliberately.

### Recovery mode redesign

- Recovery now speaks FinnOS instead of borrowing macOS Big Sur's recovery
  chrome: the OOBE brand lockup and wordmark, the same pure-black / warm-bone
  canvas, a single hairline card, generous quiet space and a circular next
  control. The install wizard has a four-segment step rail, the utility rows
  use one chevron instead of four repeated "Open" buttons, and the copy is
  shorter. No OOBE code was changed.

### Unslop pass across the apps, shell and desktop

- The default desktop wallpaper is now the warm-ivory artwork from the Figma
  Desktop frame, replacing the purple-to-red gradient blob that dominated every
  screenshot. `setup.webp` is untouched.
- Sidebar navigation uses one blue accent for the active or live row and one
  neutral for the rest, across Files, Settings, Store, Notes, Terminal, Viewer
  and Monitor. File types, app sources and presets are identified by their icon
  and metadata instead of six different saturated badge colours.
- The Finn Store's repeated blue "FinnSDK" badges became quiet mono source text;
  Monitor's CPU/RAM status badge became quiet mono text; "edited" replaced the
  bullet that marked a dirty note.
- `FinnHeroCard` keeps the one green-tinted identity surface but no longer
  runs a white-to-green hue gradient. The installer's three-stop dusk backdrop
  became a single neutral surface.
- `FinnLabel` now follows the Figma scale (16px header, 14px value, 11-12px
  meta) with weights 400/500; scrollbar QSS lives once in `libfinnui` instead
  of five private copies. Placeholder copy was shortened and uppercase section
  labels were put in sentence case.
- Every app window is now clipped to a rounded frame region, so scroll viewports
  and text canvases can no longer paint square corners over the window chrome.
  All four corners stay round in every first-party app.
- The Control Center panel is no longer pinned to the bottom-right corner: its
  right edge now lines up with the dock group's right edge, 74px above the
  bottom, as in Figma `11:19`. The margin is computed from the output width so
  the alignment holds when the display changes.
- Scope: every first-party app and the shell; the OOBE experience was left as it
  is. Both light and dark appearances were checked on the VM.
- The redline method is unslop by Damir Sokolovsky ([@heydamir](https://x.com/heydamir)),
  CC BY 4.0.

### 1:1 Figma FinnUX & FinnUI Toolkit Parity, Accessibility, Store, Installer & OOBE

- **Figma Design Sync & Asset Purge**: Replaced legacy `assets/figma/` assets with
  normalized SVGs directly exported from `"FinnOS - Abhi"` via `figwright` MCP,
  9 custom pointer SVGs (`assets/pointers/*.svg`), Hugeicons-matched fallbacks
  (`stroke-width="1.5"`), and landscape-oriented `default.webp` wallpaper.
- **FinnUI Toolkit (`libfinnui`)**: Added `ChromeMode::FigmaSplit`, `88×28` top-right
  `FinnWindowControls`, `250px` `FinnSidebar` with `26×26` circular icon badges and
  pill search bar, `FinnStatCard`, `FinnHeroCard`, `FinnNavRail`, `SpringValue`
  physics-based animations, and expanded `FinnTokens` (`nav_sel`, `hero_tint`,
  accessibility tokens, `pointerPixmap`).
- **FinnUX Shell & Multi-User Lock Screen (`finn-shell`)**: Rebuilt 4-pill Dock,
  Home Menu, Spotlight Search (`Recommendations` + `Recently asked`), Control Center,
  `340×80` Notification cards, and macOS-inspired multi-user `LockScreenWindow`
  with `/etc/passwd` user discovery and password verification.
- **Settings & Accessibility Suite (`finn-settings`)**: Rebuilt with `FigmaSplit`
  13-page navigation including `About` (`20:64` 1:1 parity) and Accessibility
  (Screen Reader, High Contrast, Color Filters, Text Scale, Reduced Motion,
  Sticky/Filter Keys, Pointer Size) + dynamic compositor `cursor_size` reload.
- **Finn Store & App Compatibility**: Rebuilt `finn-store` with Windows 11-style
  `FinnNavRail`, spotlight hero, app detail view, download/update manager, and
  `android_runner` (Waydroid) alongside Linux (Flatpak/AppImage) and Windows (Wine).
- **Standalone Installer & OOBE**: Added `finn-installer` (Bare-Metal GUI Installer)
  and `finn-oobe` matching Figma **First Time Setup** (`36:2`: `"hi."` `Bumbbled`
  script vector `36:37`, `"How do we talk?"` `36:53` with progressive bottom blur
  `37:96`, `56×56` circular chevron navigation buttons, Wi-Fi, account, appearance,
  and completion screen) plus `FinnRibbonAnimation` (6-ring 3D vortex-to-slinky
  epitrochoid coil animation) shared by the `finn-shell` boot splash (`BootSplashWindow`)
  and `finn-oobe`.

### Qt6 + C++20 migration, FinnSDK and seven native apps

- The UI, shell and apps moved from the software `Canvas`/FinnUX toolkit to
  Qt6 + C++20. `libfinnui` is now `FinnSDK::FinnUI` (`FinnApplication`,
  `FinnWindow`, `FinnLayerWindow`, `FinnThemeManager`, `FinnTokens` and the
  `Finn*` widgets), with `libfinnplatformtheme.so` (`QT_QPA_PLATFORMTHEME=finn`)
  and `libfinnstyle.so` (`QT_STYLE_OVERRIDE=finn`) so stock Qt apps follow the
  palette in `ui/_tokens.fui` and Fixel Display.
- Developer SDK: `find_package(FinnSDK)`, `<FinnSDK/FinnSDK.hpp>`, the
  `finn-sdk` CLI (`new`, `build`, `run`, `register`, `check`), `sdk/template`
  and `docs/sdk.md`.
- Native apps: Settings, Finn Files, Finn Terminal, Finn Notes, Finn Store,
  Finn Viewer, Finn Monitor, plus the `finn-wallpaper` layer. `finn-shell` has
  the dock with running indicators, Spotlight search, Home menu, Control Center
  and notifications; Wi-Fi, Bluetooth, battery and audio come from
  NetworkManager, BlueZ, UPower and PipeWire, and are shown as absent when the
  machine has none.
- Compatibility: XDG `.desktop` and Flatpak discovery, `finn-open`, on-demand
  Xwayland in `finn-comp`, PE inspection and per-app Wine prefixes. Wine is
  reported as unavailable where it is not installed (no ARM64 package here).
- `finn-session --list` and `--launch <id>` are clients of the running broker
  again; the docs already described them.
- Fixes found by looking at the VM: the installed icon directory is flat, so
  shell glyphs were never found and drew nothing; monochrome glyphs are now
  tinted with the theme ink and coloured icons keep their colours; the WebP
  wallpaper needs `qt6-imageformats` (added to the package lists); the terminal
  grid no longer trips `-Warray-bounds` on GCC 16; Finn Files links
  `desktop_entry.cpp`.
- Not done: `finnd`, the app sandbox, compositor-level backdrop blur,
  multi-monitor, screen lock. Keyboard input into app windows is not driven by
  any automated test.

### Serious-OS polish: honest states, stagger, proper scaling

- Shell honesty: dock slots, home-menu favorites and search recommendations
  for apps that are not installed are drawn muted and refuse presses with
  "<name> is not installed" instead of launching something missing. Only
  installed rows launch; search results already filtered to installed.
- Control Center honesty: Wi-Fi, Bluetooth, brightness, volume and media are
  drawn as disabled "Not available" / "Nothing playing" indicators, matching
  `docs/architecture.md` (no `finnd` in v1). Dark-appearance toggle still
  works and writes the settings file. Same 444x300 layout.
- More animation, same layout: `ease_out_back` overshoot helper plus
  `stagger(progress, index, count)` in `src/ui/finn/animation.hpp`; home-menu
  favorites arrive 60 ms apart; dock/menu/control-center/search timelines
  unchanged otherwise. `FINN_REDUCED_MOTION=1` still makes everything instant.
- Proper scaling: logical pixels already divide by the `wl_output` scale;
  `src/finnux/shell.hpp` now also clamps the 713px dock group, 585px menu
  and 444px control center so narrow surfaces never push chrome off-screen.
  One output and one scale in v1 stays: no multi-monitor claim.
- Not built here: browser, Store, sandbox, `finnd`, package manager, screen
  lock, multi-monitor. The code, `docs/architecture.md` and `docs/roadmap.md`
  all say so.

### FinnUX: one Qt-derived toolkit for shell, apps and wallpaper

- Added `src/finnux/` (`finnux.hpp`, `theme.hpp`, `widget.hpp`, `app.hpp`,
  `shell.hpp`, `compositor.hpp`, `docs/design/finnux.md`): FinnUX is the
  compositor adaptation, desktop and UI toolkit. API is Qt-derived
  (`Object`, `Button`, `Toggle`, `Slider`, `App`, `LayerApp`) and adapted
  for FinnOS; backend today is `libfinnui` `Canvas` so the tree builds
  without Qt. A Qt6 backend keeps the same headers.
- `finn-shell`, `finn-wallpaper`, Finn Files and Settings now derive from
  `finnux::App` / `finnux::LayerApp` and use `finnux::shell` geometry +
  `finnux::glass_tint()` + `finnux::Button` honesty rules. No behaviour
  change: same Wayland sockets, same scene order, same tokens.
- `src/comp/server.hpp` includes the FinnUX compositor boundary;
  `tests/unit/test_finnux.cpp` covers theme, dock/menu/control-center
  geometry and disabled-refuses-press without a display.
- Not yet verified on hardware: full `make` + `vm/deploy.sh` +
  `vm/shot.sh` light/dark + pointer/keyboard matrix on the Arch VM.
  See `docs/design/finnux.md` and `docs/testing.md`.

### Alt+Escape no longer quits the session

- Removed the compositor's `Alt+Escape` binding. It was the tinywl example's
  shutdown chord, sat next to `Alt+Tab`, and ended `finn-comp` and every open
  window without a prompt. Restarting the compositor is now a deliberate
  `systemctl restart finn-comp` (or `vm/restart-compositor.sh`); `Alt+F1`
  still cycles windows.
- `docs/architecture.md` says which window-management keys exist, and which
  do not.

### A dev VM on an Apple Silicon Mac

- Added `vm/lima-setup.sh` and `vm/lima.yaml`: one command creates an Arch
  Linux ARM VM under Lima and QEMU, upgrades the 2022 cloud image, deploys the
  tree and starts the session in a window.
- `vm/deploy.sh`, `vm/shot.sh` and `vm/restart-compositor.sh` take
  `FINN_SSH_OPTS`, extra options for `ssh` and `scp`, so they can reach a VM
  through an ssh config file instead of an address.
- `vm/shot.sh` removes its capture as `finn`; it failed on a VM whose ssh
  user is not `finn`, because the file is `finn`'s in a sticky `/tmp`.
- `vm/restart-compositor.sh` restarts the compositor. It named `finnd`, a
  unit that does not exist, and systemd refuses the whole request when one
  unit in it is missing, so nothing was restarted.
- `docs/hardware.md` records what was seen there: the session on
  `virtio-gpu`, the stale blocks the GLES2-on-llvmpipe renderer shows in the
  QEMU window (Pixman does not), a pointer click, and the Escape key.
### Search finds installed apps

- Typing in the shell's search field now does something. The field showed a
  placeholder and ignored the keyboard; the query was never written.
- A query lists the installed apps it matches, best first (a name that starts
  with it, then a word that does, then a name or id that contains it), up to
  five rows. Enter launches the first row; a click launches any row.
  Backspace removes one character. A query that matches nothing says
  "No installed app matches" instead of suggesting something else.
- Only installed apps are results: a row that can be pressed is one
  `finn-session` can launch.
- The matching and editing rules are in `src/shell/search.cpp`, with
  `tests/unit/test_search.cpp`.
- Not changed: the card shown before anything is typed. Its "Recommendations"
  and "Recently asked" entries are still fixed, and three of them (Arc,
  Terminal, Notes) name apps that are not in the catalogue.

### Figma Desktop design refresh and HiDPI output resolution

- Integrated the updated Figma design export (`finnos_-_abhi_20261101-181515.zip`):
  - Converted the new high-resolution wallpaper asset (`image_9b926d601e27c4a5c897d2df2e024cc13d5da006.png`) to `/usr/share/finn/wallpaper/default.webp` and updated `Desktop.jpg`.
  - Rebuilt the bottom taskbar with 4 glass pills: Apps pill (254x44, 6 app slots with active indicators and click-to-launch), Home Buttons pill (130x44: Search, Home, and View-open-windows), Hardware Options pill (130x44: Volume, Wi-Fi, and Battery indicators with active selection toggle), and Time pill (154x44 with live formatted date and time `%a %d %b  %H:%M`).
  - Implemented the Home Menu popover (585x460) with "Your favorite apps" grid (10 slots), category cards in "All Apps", "Recent activity" grid, and bottom profile bar with user avatar ("Abhi"), restart, and power controls.
  - Implemented the Spotlight Search overlay (300x44 search bar with interactive input and 350x228 recommendations card with recommended apps and recent queries).
  - Implemented the Control Center popover (444x300) with Wi-Fi, Bluetooth, Media player card (progress bar and timestamp), interactive Brightness and Volume sliders, and functional Dark Appearance toggle.
- Upgraded compositor output resolution in `src/comp/server.cpp`:
  - Added support for `FINN_OUTPUT_MODE`, `FINN_OUTPUT_WIDTH`, and `FINN_OUTPUT_HEIGHT`.
  - Defaults headless and virtual displays to 2560x1664 HiDPI (1280x832 logical at 2x scale), matching the native MacBook Air Figma canvas, eliminating blurry low-resolution rendering.
  - Automatically selects the highest available resolution mode on DRM outputs.
- Updated `assets/figma/SPEC.md` with complete design measurements and layout specifications.


### App IDs and Figma-aligned Settings and Files windows

- Added `App(std::string title, int width, int height, std::string app_id)` overload
  to `libfinnui`, plumbing the app id through `Client::init_xdg` to `xdg_toplevel_set_app_id`
  with fallback to a lowercase-hyphenated form of the title. `files` and `settings`
  now pass their canonical registry ids.
- Updated `sdk/template` and `docs/apps.md` to document passing the catalogue registry id.
  Reworded header comment in `assets/apps.registry` to clarify that the installer
  writes `/var/lib/finn/installed`.
- Rebuilt `apps/settings` layout per Figma frame `186:3863`: translucent glass sidebar
  (`Canvas::glass`) with reserved top-left app name, collapsible sidebar with `Sidebar_Toggle.svg`,
  and sections for Appearance (functional dark appearance toggle) and About (FinnOS info card,
  real RAM, Storage, Architecture, and Compositor specs). Non-existent services (Wi-Fi, Bluetooth)
  omitted per rule against faking capabilities.
- Rebuilt `apps/files` layout per Figma generic window `240:269`: glass sidebar listing
  real directories in `$HOME` verified with `stat`, collapsible sidebar with `Sidebar_Toggle.svg`,
  toolbar with disabled back button when at home root, and scrollable files list.

### Touch, HiDPI and cleanup

- `finn-comp` forwards touch (`wl_touch`) to the surface under the finger and
  advertises the capability when a touch device exists. Not tested: the VM
  has no touch device.
- Integer output scale: 2x for panels 2400 px wide or more, forced with
  `FINN_OUTPUT_SCALE`. `libfinnui` binds `wl_output`, sets the buffer scale and
  draws in logical units; checked in the VM at 1x and a forced 2x.
- `libfinnui` maps the first touch point to the pointer path.
- The installed list moved to `/var/lib/finn/installed`; `docs/rewrite/` is
  `docs/design/` and `tests/rewrite` is `tests/unit`. The removed `finnd`,
  `finnctl` and `finnpkg` appear only as roadmap items.
- Figma exports and measured values are in `assets/figma/`.

### Motion, wallpaper and the Figma source

- One motion language in `src/ui/finn/animation.hpp`: 140 ms for controls,
  220 ms for surfaces, 320 ms for the dock, `ease_out_cubic` for entrances
  and an interruptible `approach` for state. `FINN_REDUCED_MOTION=1` makes it
  instant.
- Widgets animate hover, press, toggle and slider state; text fields animate
  their focus border; the dock and status pill enter from below; the app menu
  slides; app windows enter with a 220 ms slide. The shell requests frames
  while a timeline is running, so motion is smooth without a fixed frame rate.
- `finn-wallpaper` is a `layer-shell` background client: it decodes the WebP
  in the userland, dims it in the dark appearance and takes no input. The
  compositor's solid background remains the fallback.
- The dock/status geometry follows the Figma file: 42 px glass pills, 8 px
  radius, 26 px task icons, a 139 px status pill. Windows gained a functional
  maximize button and restore path.
- Figma access is documented in [docs/design.md](docs/design.md); Figwright
  is configured as a local MCP server. The file has no baked Figma Motion
  timelines, so the presets (`Position`, `Scale`, `Opacity`, `OUT_CUBIC`)
  were translated to the shorter durations above.
- Fixed the session client reusing a socket after the one-request broker
  closed it, which made the shell's app list disappear; the shell now retries
  the list and the menu keeps its empty state inside the panel.
- Added a code map and a motion spec so a new developer can follow a click
  from the dock to a window and from a key to the focused surface.

### The userland is a C++/wlroots rewrite

The previous C userland entries below describe the earlier architecture.

- `finn-comp` is now a small wlroots 0.20 compositor instead of a hand-written
  display server. It serves xdg-shell, layer-shell in ordered scene trees,
  screencopy and xdg-output, and it runs as root through `seatd` with the
  display socket at `/run/finn/wayland-0`.
- `libfinnui` is the app runtime: a software canvas with rounded shapes, Fixel
  text, SVG icons and widgets, plus the Wayland client, buffers and input. An
  app is one class with a `draw` method.
- `finn-session` owns the catalogue, the installed list and app launch as the
  user. It replaces app launch from the root daemon; there is no `finnd` in
  v1.
- `finn-shell` is a layer-shell overlay with a dock, clock and app menu.
- Finn Files and Settings are rebuilt on `libfinnui`. Settings writes the
  appearance to the user's config; the shell, apps and compositor pick it up
  without a restart.
- The palette is generated from `ui/_tokens.fui`; `make lint` fails when the
  checked-in header is stale. The compositor no longer contains app ids and
  `make lint` enforces it.
- Removed with the old tree: `finnd`/`finnctl`, `finnpkg`, the `.fui`
  compiler and `.fbin` runtime, the Python SDK, the MCP adapter, the browser,
  Flatpak/Wine/winget paths, and their tests. [docs/roadmap.md](docs/roadmap.md)
  lists what replaces them.

### The shell is drawn at one scale, from the Figma frames

- `finn_ui_scale()` is now the one density factor for every surface:
  `min(width / 1280, height / 832)`. The dock, menu, Control Center, boot,
  setup, window, Finn Files and Finn Store no longer carry private scales, and
  the design units in the C sources line up with the 1280 × 832 Figma canvas
  again.
- The Start Menu is rebuilt around the frames: a split `Apps | Pinned` header,
  rows 36 high on a 41 pitch, a `View all` action, Recent activity, the
  account row, and three views — Home, All Apps and Search. The right panel's
  two grey placeholders are now a clock/date widget and a machine-status
  widget, because a blank card claimed a capability the design did not have.
- The Control Center matches `Desktop - Control Center`: the 345 × 35
  brightness row, the 35-unit appearance circle, the 385 × 35 volume row and
  the `edit-01` pen in the footer. The pen opens Settings' Personalization
  page.
- Settings matches the Settings frame: a 250-unit sidebar with its 220 × 30
  search field, opaque content paper, `#F9F9F9` cards, and the About hero and
  statistic tiles. Missing sensor data is reported as "Not reported", never
  as an invented model name.
- The window body is the frame's 70% glass; the dark appearance lays the same
  glass at 84% so it stays glass without losing the ink. Settings, Finn Files
  and Finn Store keep that sheet on their sidebars instead of laying a second
  frost, and Settings' pages and the Files listing draw opaque paper on the
  content column so a wallpaper stripe cannot run through a row of text.
- Finn Store and Finn Files align with the Settings (`186:3941`) shell language:
  a 250-unit glass sidebar with 220 × 30 search pills and 41-pitch navigation
  rows, an opaque `#FFFFFF` content sheet on the right (`#1A1D24` in dark mode)
  with `#F9F9F9` (`#232730` dark) 5 px cards, and unified 24-unit headers.
  Finn Store's titlebar is now draggable across its empty header space just like
  Settings and Finn Files.
- Control Center and Settings sliders now clip their fill bars against the
  outer pill radius (`finn_fill_rrect_clipped_left`), keeping both the low-end
  left cap and 100% right cap cleanly rounded, and omit the white fill circle
  when a slider is at `0%` or unavailable (`pct <= 0`). Sliders also respond to
  mouse-wheel scrolling (`±5%` per notch) and snap immediately while dragging
  without waiting on the 2 Hz `/run/finn/state` poll.
- Multi-window compositing caches each open window in its own layer slot with
  an incremental blurred-backdrop cache in `finnwindow.c`, so dragging or
  interacting with one window with multiple apps open no longer re-blurs and
  rerasters every background window each frame.
- Dark mode renders consistently across the taskbar (`finndock`), Notification
  Center (`finnclock`), and Settings sidebar: dark pill fills, active wells,
  hover states, and calendar cells replace hardcoded white fills, and
  notifications posted while the clock panel is closed initialize their text
  alpha so they appear legible on first open.
- The dock's focused tile is the frame's 34 × 34 white well behind the 26 px
  icon, with the 4 × 1.5 blue indicator. With no weather source, the 139-wide
  time pill keeps its width and shows the date in the second column.
- Recent activity is real: `finnd` records a launch only after it starts the
  app, in `/run/finn/state/recent`, newest first and deduplicated.

### A launch no longer stalls the frame that shows the window

- The compositor used to wait on the control plane's `app.launch` reply on its
  event loop. `finnd` starts apps through a transient systemd unit, which can
  take hundreds of milliseconds, so the window appeared only after the unit
  was up. The request is now written to the socket and its reply is collected
  on a later loop pass; the window appears first and the notification still
  reports what `finnd` actually said.

### The GPU path asks the machine what it can scan out

- `finngpu` negotiates XRGB8888 or ARGB8888 against the CRTC's planes instead
  of assuming XRGB, and picks the EGL config that matches the chosen visual.
- Framebuffers are built with `drmModeAddFB2WithModifiers` first, so a tiled
  buffer is accepted on drivers that require its modifier; linear AddFB2,
  legacy AddFB and a dma-buf import are the fallbacks.
- The EGL display tries `eglGetPlatformDisplayEXT`, the core EGL 1.5 entry
  point, and `eglGetDisplay`, so a driver that ships only one of them still
  gets the accelerated path.

### The documentation is rewritten around the system that exists

- `README.md`, `CONTRIBUTING.md` and `AGENTS.md` are rewritten as a front
  door, a contributor guide and a working agreement, with the tree, the dev
  loop and the rules stated once each.
- `docs/` gains an index (`docs/README.md`) and four new pages: `install.md`
  (the disc, the stick, the installer, recovery), `testing.md` (the suites,
  CI, and what only hardware proves), `security.md` (authority, audit, the
  gaps) and `troubleshooting.md` (boot, session, input, graphics, updates).
- `docs/ota.md` is now `docs/updates.md`, because the page describes a
  runtime package and an OTA frontend, not a stub.
- The old working-OS review moves to
  `docs/audits/2026-10-working-os-review.md` and carries a historical banner;
  it is no longer mistaken for current documentation.
- Claims that had drifted from the code are corrected: the control plane is
  enabled and local-only rather than "off by default"; the runtime update path
  exists; `finnpkg` is not a stub; Flatpak is in both package manifests; the
  compositor has a limited in-process Wayland host.
- `ui/_targets.fui` and `ui/Desktop.fui` no longer say there is no window
  manager or keyboard. The Desktop target names the window manager and the
  keyboard that exist; the other three targets remain specifications.
- The syslinux menu's help line no longer says "erase the first disk", which
  the installer has not done since it started requiring a named disk.

### `fuic new` writes a manifest `finnpkg` can read

- The template is now `manifest.toml` with `key = value` pairs, the shape
  `finnpkg install` reads, instead of a pipe-separated `.manifest` that
  nothing read and that still called the package manager a stub.

### The deploy script can prepare a bare rootfs

- `vm/deploy.sh` initializes the pacman keyring and sync database, installs
  the build dependencies, creates `finn`, and installs and enables the
  units. A fresh Arch Linux ARM rootfs no longer needs those steps by hand
  before the first deploy.

### The install medium boots with a console and asks for its disk

- The install entries put the kernel on `tty0` and mirror the console to
  `ttyS0`, so a serial log shows the boot and the installer instead of a
  blank screen.
- The installer mirrors its own output through a FIFO instead of a process
  substitution, so it still starts on a live root that does not carry
  `/dev/fd`; the console it was started from keeps its copy.
- The disc turns systemd's first-boot wizard off. The live root carries an
  uninitialized machine-id, and the wizard used to take `tty1` and ask for a
  timezone instead of letting the installer start.
- Booting **Install FinnOS** without a disk now lists the disks and asks
  for one, then asks again before writing. It no longer exits with usage
  on the disc's own default entry.
- The disk layout names the BIOS boot partition by its GPT type GUID. The
  short `B` alias is a DOS type, and `sfdisk` refused to add the partition,
  so the install stopped at the disk step.
- The installer mounts the new root before creating `/mnt/boot`, so the
  ESP mount point is on the new root instead of being covered by it.
- The mount step lists `/mnt` and `/mnt/boot` with one `findmnt` call each.
  `findmnt` takes a single target, and passing both made the step exit
  without a message before the base system was installed.
- The disk checks no longer use process substitutions. A live root without
  `/dev/fd` leaves such a loop with no input, so a partition already
  mounted or in use as swap was not refused.
- The chroot installs the icons from `assets/icons/shell` and
  `assets/icons/apps`, where the tree keeps them. It looked in
  `src/compositor/icons`, so it fell back to fetching a stale list from
  the host and stopped at the payload step on a machine with no host
  server.
- The live root mounts `/etc/pacman.d/gnupg` on a tmpfs and populates the
  keyring at boot, before the `tty1` autologin starts the installer. The
  squashfs is read-only and carries no keyring, so the installer's first
  signed `pacman -Sy` used to fail.
- The installer no longer answers a broken keyring by writing
  `SigLevel = Never`. It initializes an empty keyring when it can, and
  stops with a message instead of installing unverified packages.

### The installed app list matches the catalogue

- An installed machine marks Settings, Files and Store as installed: the
  three catalogue entries whose launchers the image actually ships.

### The installed machine does not call itself a live medium

- The login issue and motd on an installed system now come from
  `base/installed`, not the install medium's `base/airootfs`. The old
  files told the user to run `finn-install` on the machine they had just
  installed.

### The installed disk is booted, not just written

- An install driven over a serial console keeps that console: the installed
  GRUB and systemd-boot entries carry `console=ttyS0`, and the serial getty
  is enabled. An install from a screen gets no serial console.
- The opt-in full-install CI job now detaches the ISO, boots the disk the
  installer wrote, and waits for the installed system's login prompt. A
  disk that installs but does not boot fails the run instead of passing on
  the installer's own checks.

### Host-side tools follow the icon layout

- `vgtest` takes `assets/icons` and resolves both `shell/` and `apps/`, so
  the sheet covers the catalogue's icons and no longer looks for
  `settings-app.svg` under `shell/`. `docs/development.md` names the same
  path.

### The ISO is FinnOS, built from this tree

- There is no downloaded base image and no remaster path. `vm/build-iso.sh`
  is gone; `base/mkfinniso` natively (or CI, which runs the same native
  build in a privileged Arch container) is the only way to write the
  medium, from the profile, the package list, the live root and the boot
  menus in `base/`.
- CI verifies the native disc: the `/finn` live root, the FinnOS syslinux
  and systemd-boot menus, the payload, and the boot-to-installer QEMU run.
- The VMware dev-VM script takes the one FinnOS disc; the stock-Arch
  two-disc fallback is gone.

### Wayland client frame copies

- Reuse each external window's owned pixel allocation when its buffer dimensions stay the same, instead of allocating and freeing the full SHM surface on every commit.
- Copy opaque, unscaled SHM content through row-sized `memcpy` spans, retaining the rounded lower corners and clipping at screen edges. Alpha surfaces and resized/scaled content keep the general blend path.

### x86-64 runtime coverage

- Both architecture manifests now include `wpa_supplicant` for NetworkManager Wi-Fi; the installer fallback package set stays consistent.

### Shared theme tokens stay in step

- The compositor's shared palette now follows the checked-in light/dark tokens, including the active tile and dark accent values.
- Frosted panel and tile passes now match the theme's 0.65 panel weight and 0.85 effective tile density; a regression test checks both the values and the compounding math.
- Figma's Window and Home effects are now measured and rendered: a black 3% shadow at (0, 4), blur 100, plus the 15-unit backdrop blur. Home's material now matches its measured 65% fill instead of 84%; the shadow remains scoped to those surfaces, not treated as a global elevation token.
### Multi-catalog App Store registry

- **Flatpak and Windows catalogue entries.** The registry carries entries
  whose `source` is `flatpak` or `winget`, including x86_64 and ARM64
  Flatpak entries; the Store's Linux and Windows pages render them, with
  live install state from the control plane.
- **No browser placeholder.** The registry no longer lists Finn Browser:
  there is no browser view and no `finn-browser` launcher, so the entry
  could only ever be shown as unavailable. It joins the catalogue when its
  view is real.

### Finn Store, and a package manager with one owner

- **A store that lists what the OS actually has.** Finn Store reads the
  same registry as the Start Menu. Installed is finnpkg's answer, re-read
  after every action; an entry whose launcher is missing is shown as
  unavailable instead of offering an install that would fail.
- **Installing goes through the control plane.** `app.install` and
  `app.remove` validate the id, confirm the catalogue knows it, and run
  `finnpkg`; the Store never edits the install list. finnpkg's refusal
  is passed back in its own words rather than replaced by a generic
  failure.
- **Removing asks twice.** The first press turns the button into
  "Remove?"; the second performs it. Installing is one press, because it
  changes only the install list.
- **The catalogue ships with the system.** This build does not download
  native packages, and the Store says so rather than drawing a progress bar for
  a network it does not have.
- **Flatpak package management and launch go through the audit log.** `finnd`
  exposes system list/search, queues install/remove transactions as systemd
  jobs, verifies installed state and starts installed apps as Finn in the
  Wayland session. Finn Store passes each search row's remote through the
  validated install job; Library entries offer Open. `finnpkg flatpak run`
  now delegates through the same audited verb instead of refusing launch or
  starting a process itself. The x86_64 base manifest includes Flatpak and
  setup attempts to configure canonical system Flathub; the aarch64 manifest
  does not include Flatpak.
- **A limited in-process Wayland client host joins the window stack.**
  `finn-comp` implements xdg-shell toplevels backed by `wl_shm`, with
  compositor-managed configure, focus, pointer, keyboard, frame and close
  routing. Current sources build on an ARM Linux VM. An installed GNOME
  Calculator launched through the Flatpak control path rendered a 410×666
  surface; after activation and frame callbacks, pointer and keyboard input
  changed its display to `78`. This used a standalone test server, not a booted
  FinnOS desktop. Popups, subsurfaces, dmabuf, touch, scaling, clipboard and
  drag-and-drop remain unsupported; x86_64 hardware and real Wine GUI behavior
  are not verified.
- **Three source filters.** FinnOS Native, Flatpak Apps and Windows Apps are
  selectable in the Store. The Windows Apps Library lists validated Wine
  registrations and opens them through `finnd wine.run`. `finnpkg wine install`
  now creates a private prefix and starts a chosen installer through finnd;
  `wine set` selects the installed executable for later launches. Setup and
  executable selection remain CLI steps, and real Wine GUI validation is still
  outstanding on FinnOS.
- **Launching a native app does not invoke a shell.** `finnd` passes the
  catalogue's executable path to `systemd-run` as one argument. A regression
  test verifies shell metacharacters remain inert, while preserving the
  transient, user-owned systemd unit.


### Finn Store, Microsoft-Store-style redesign

- **Nav rail, Home, Apps and Library.** The Store now opens on a navigation
  rail with Home, Apps and Library destinations, matching the shape a
  person already knows from the Microsoft Store, while keeping FinnOS
  material, type and colour.
- **Detail page and icons.** Selecting a catalogue entry opens a full
  product page; app icons are loaded from the shared icon set so the
  Store shows the same glyphs as the Start Menu.

### Finn Files, reading the machine as the person at it

- **A real browser of the real filesystem.** Finn Files opens on the
  desktop user's home, lists folders and files, sorts folders first, and
  navigates by click, double-click, keyboard, the up button or the places
  sidebar. It hides dotfiles and caps a listing at 512 entries, saying so
  when it does.
- **It reads as the user, not as the compositor.** The compositor is root
  because it owns DRM. Every directory read in Files drops the filesystem
  uid to the session user for the duration, so the kernel's permissions
  decide what can be seen: `/etc/shadow` is not a preview.
- **Text previews, honestly bounded.** Selecting a file shows its name,
  size, date and the first screenful of text. A binary or oversized file
  says there is no text preview instead of drawing noise. The preview does
  not claim to render images.
- **Read-only, and it says so.** The compositor's home mount is read-only,
  so the footer says "Read-only" rather than offering a delete that would
  fail. Copy, move and rename are not implemented.
- **The wheel works.** `finn_pointer` already collected wheel notches;
  they now go to the window under the pointer, and `pointer.scroll` queues
  one for a test. The Files list scrolls, and the control plane can open a
  folder with `files.open`, read the view with `files.get`, and select an
  entry with `files.select`.

### Windows that can be arranged, and a Meta key with two jobs

- **A window resizes from any edge or corner.** The border under the pointer
  is the handle; a drag applies every move to the edge the gesture started
  on, clamps at a minimum that still fits the titlebar controls, and stops at
  the dock. There is no separate grip drawn on the glass.
- **Dragging a window to the edge snaps it.** The top edge maximises, the
  left and right halves tile, and the corners tile a quarter. The commit
  happens on release, so the window stays under the pointer while it is
  carried; the same edge twice, or `window.restore`, puts back the floating
  rect it came from.
- **The titlebar is a gesture.** A second click within 400 ms toggles
  maximize and back. A snapped window is not un-snapped by a click that
  never moves.
- **Super+arrow tiles the focused window.** Left and right are halves,
  Shift+Left and Shift+Right the top quarters, Up maximises and Down
  restores. Meta therefore opens the Start Menu on *release*: a press that
  is followed by another key is a modifier, not a menu key.
- **The control plane can arrange windows too.** `window.resize`,
  `window.snap`, `window.restore` and `window.get` join the existing window
  verbs, and `window.list` reports a snapped window as `snapped` rather than
  as a normal one.

### Settings that are the Figma frame, and glass that knows what is behind it

- **Every surface frosts the desktop, not the wallpaper.** `finnblur` now
  keeps a live, blurred copy of what the compositor has actually drawn —
  windows included — and every frosted rect samples it. A window opened over
  another window shows the one underneath through its glass; the Start Menu
  over a window shows that window; the dock shows whatever it is docked over.
  The blur is built at 1/8 scale with three 2px box passes and is rebuilt only
  when the desktop under it changes, so an idle shell still costs nothing.
- **Settings is drawn in the frame's own units.** The app's layout is the
  900x500 frame, and `ui_scale()` maps one design unit onto the compositor's
  pixels at a fixed ratio, so a 250px sidebar is 28% of the window and a 13px
  label is a 13px label. Previously the sidebar took 34% of the window while
  its contents were drawn at 78% — some things too big, some too small, and a
  fifth of the content column unused.
- **A maximised window gets more room, not larger text.** The scale no longer
  follows the window's current width: maximising keeps every size and lets
  the content column grow to 780 design units and stop, left-aligned under the
  sidebar, instead of zooming the whole page off the screen.
- **The clock pill is only as wide as the clock.** It is authored 139 wide to
  hold time and weather; on a machine with no weather source that second half
  was empty air beside the time. The pill now measures its own text when
  `read_weather()` finds nothing, and goes back to 139 the moment a source
  appears — the width is part of the dock's build key.
- **The titles came down and up a size.** "Settings" and the page's own title
  share one baseline at 60, a size above the frame's 16, and the rows sit on a
  36px pitch instead of 40 — the frame's airiness at the frame's width, not at
  a window's worth of empty space. Card heights follow their rows.
- **One sheet, three depths.** The sidebar is the body glass laid down at 92%,
  a card is the body at 72% with a hairline, and the page behind them is the
  window's own 62%. The sidebar no longer paints itself opaque white over
  glass, which is what made the window read as two windows.
- **Cards have a rhythm.** Every page is a column of cards on the same grid:
  a 10px caption at 22, rows 38 tall with their value flush right, a hairline
  inset by the card's padding, and a quiet well for the sentence a page has
  instead when there is nothing to list. Wi-Fi and Bluetooth gained an
  interface/controller card that reports the device the compositor actually
  found, and About's system card uses the same rows.
- **The sidebar is the frame's sidebar.** 250 wide, the 17px title at 15,42,
  a 30px search field with the magnifier at its left, 18px circular accent
  chips, 32px rows on a 40px pitch, and group captions 18 above their first
  row. Wider than the frame's own spacing, because the frame is drawn at 1280
  and the window renders at 0.9 of it.
- **Focus is visible.** The search field keeps the accent ring while it holds
  the caret, so a click that lands in it says so.
- **The Start Menu is a sheet of paper.** Its panel is 84% rather than the
  shell's 60%: over a window, 60% let the window's labels read through the
  menu. The blur still comes through; the text does not.
- **Finn Files uses the asset that was drawn for it.** `assets/icons/apps/files.svg`
  is the file manager's icon in the dock and the menu, and every icon the
  shell draws now lives under `assets/icons/` — `shell/` for the chrome,
  `apps/` for applications — installed flat into `/usr/share/finn/icons`.

### A window that closes is a window that dissolves

- **Close no longer animates an empty layer.** The 180ms close track dissolved
  the body layer, but the window was taken out of the array before the first
  frame of it: the window vanished at once and the track spent itself on glass
  that no longer held it. The last visible window now keeps its place until the
  track lands, so the scatter, its warm embers and the 92% settle are seen.
  A window brought back mid-close (focus, or its own app opened again) stays.
- **The Window Options pill is the design's pill.** 72x24 at a 10px inset with
  15.43px boxes at 12, 36 and 60, at 50% white over the body's 70% — it had been
  thinned to 20px and carried the shared 85% tile weight, which composited to a
  near-white chip. The three controls keep Figma's own navy (#141B34) instead of
  the neutral label ink, and are placed by their 15.43px box rather than by their
  ink, so the row is spaced evenly.
- **Settings' magnifier is the glyph, not its frame.** Figma's 18px frame holds a
  13.5px drawing; blitting 18 drew the frame, a third larger and heavier than the
  field's design.

### Pixel-accurate Start Menu and Control Center

- **Start Menu (Figma 4:172 / 8:20).** 800x500 logical, r=8 frosted glass at 65%
  white, anchored 15px above the dock and horizontally centered on screen:
  - Scrim removed: the desktop behind the open menu remains bright and clean.
  - 385x480 r=4.14 Right Panel at (405, 10) in 85% white frosted glass.
  - 385x40 r=4.14 Account Options bar at (10, 450) displaying 30x30 avatar,
    real session user name capitalized dynamically from session state / passwd,
    and interactive Restart and Shutdown action buttons.
  - "View all" pill (88x26) with vector `chevron-right.svg` glyph.
  - Single application row for Settings with 26x26 app icon, 14px label gap,
    and active hover/press washes that launches the Settings desktop app.
- **Control Center (Figma 9:63 / 9:82).** 405x500 logical, r=8 frosted glass at 65%
  white, anchored 15px above dock and centered over Pill 4 (Status tray):
  - Inset 188x40 Wi-Fi and Bluetooth status tiles with honest state reporting
    ("Not available" with muted status disc when hardware is absent; inert when absent).
  - Knob-less filled pill sliders (385x35) for Brightness and Volume.
  - Volume slider is interactive and draggable, updating real system volume via ALSA.
  - Brightness slider honestly reports "Not available" with crisp inert styling when
    backlight hardware is absent.
  - Footer bar (385x40 at y=450) with battery percentage / Mains indicator,
    disabled `edit-01.svg` glyph, and interactive `settings-02.svg` button that opens
    the Settings desktop app.

### Pixel-perfect window chrome and Settings desktop application

- **Pixel-perfect window chrome (Figma 14:247/14:236).** 500x300 r=8 frosted
  glass window with top-right 72x24 r=4.14 Window Options pill (10px inset)
  carrying 15.43px expand, minus-sign, and close vector glyphs, and centered
  12px Fixel Display Regular "Empty window" label at 70% opacity.
- **Settings desktop application (Figma 14:330/14:289).** A 900x500 window
  centered on the desktop, draggable by its titlebar and maximizable /
  minimizable / closable. Features a 250px shared-glass sidebar with r=8 outer
  corners, "Settings" title at (15, 44), interactive search field at (15, 70)
  with active focus ring, blinking caret, backspace filtering, and the Figma
  section headers (NETWORK, PERSONALIZATION, SYSTEM).
- **The five visible Settings pages follow the Figma frame:**
  - *Wi-Fi:* hardware presence, connection state, and functional toggle.
  - *Bluetooth:* controller status, honest absent state, and toggle.
  - *Network:* live interface link state from sysfs; configuration remains read-only.
  - *Personalization:* display scale and Light/Dark appearance toggle persisted
    to `/var/lib/finn/settings`.
  - *System Information:* kernel release, device name, system uptime, total RAM,
    root-storage and CPU details; GPU telemetry is unavailable.
  - Legacy Display, Sound and Power pages remain searchable and control-addressable.
- **Control protocol navigation.** Added `settings.page name=<page>` and
  `settings.get` to `finn-comp`, proxied by `finnd`, with CLI support in
  `finnctl` and SDK client methods.

### A session you can configure

- **First boot is gated on the marker.** `/var/lib/finn/setup-done` is now
  written atomically (settings, fsync, rename) and only after the language
  is stored. Its absence opens setup on every boot until it completes;
  `setup.complete` reports a failed write instead of claiming success.
  `FINN_SETUP_SKIP=1` is the positive development escape and
  `FINN_SETUP_FORCE=1` shows the screen again.
- **One versioned settings store.** `/var/lib/finn/settings`, `key=value`
  with a `version=1` first line, written through a temporary file and a
  rename. Volume, appearance and the setup language live there. The mixer
  is the truth for volume; a machine with no mixer and no remembered level
  reports `-1` instead of inventing 50%.
- **A keyboard.** `finnkbd` reads evdev directly, derives modifiers and
  locks from held keys, handles `SYN_DROPPED`, and grows its device list as
  keyboards are plugged in. Setup is navigable with Tab/arrows and
  Enter/Space; `Esc` closes the open panels; Super opens the Start Menu;
  `Alt+Tab` cycles windows; `Ctrl+Alt+F1..F6` switches VT.
- **A way out and a way back.** `getty@tty2` is the rescue console, the
  compositor drops DRM master when another VT takes the screen and takes it
  back with a full modeset when it returns, and `base/setup.sh` enables
  `graphical.target` rather than leaving the desktop off.

### Failure is visible

- **A flip that does not land is repaired or ends the session.** A page flip
  is bounded, a failure tries `drmModeSetCrtc`, and five failures in a row
  exit non-zero so systemd can restart the compositor. A buffer is released
  only after the frame replacing it landed.
- **A watchdog on the frame loop.** `finn-comp.service` has
  `WatchdogSec=15`; the compositor sends `WATCHDOG=1` during start-up and
  every five seconds after, so a process that is alive but no longer
  painting is restarted. `finn-failure.service` puts the reason and the
  rescue-console chord on the console the compositor was using.
- **The card is found, not assumed.** The compositor enumerates
  `/dev/dri/card*` and uses the one with a connected display; the unit waits
  for the DRM device unit rather than testing `card0` once.

### The one door

- **`comp.sock` is root-only.** Mode `0600`, and `finn-comp` checks
  `SO_PEERCRED` on every connection. `finnctl` and the SDK lost their
  automatic fallback; `--direct` is an explicit development flag that says
  on stderr what it bypasses.
- **The control plane frames lines.** `finn_conn` buffers per connection, so
  a request split across packets is not executed twice, an overlong line is
  answered and skipped, and one connection can carry many requests.
- **The actuators tell the truth.** `sound.set`, `display.set` and
  `radio.set` report the hardware's result; `power` accepts only
  reboot/restart/shutdown/poweroff, and answers after `systemctl`; the audit
  log is `0600` and escapes peer text.

### The installer

- `finn-install` requires `--disk`, refuses the live medium, asks for typed
  confirmation (or `--yes`), and runs under `set -euo pipefail`. The root
  UUID comes from the mounted target, not the new root's empty directory.
- The chroot image has no default password and no passwordless sudo. The
  account's password is generated randomly and printed once; sshd is off by
  default; `sudo` requires a password.

### The tests

- `make test-c` builds and runs the C tests under ASan and UBSan: line
  framing against a socket pair, and the settings store against a temporary
  directory.

### The Figma Redesign: Centered Navigation & Floating Islands Dock

- **Centered Navigation Pill (`finndock`)**: The middle navigation island
  (Search, Home launcher, and Window Manager) is strictly anchored to the
  exact screen center `(screen_w - p2_w) / 2`, keeping the primary navigation
  balanced regardless of open taskbar items or status chip changes.
- **4-Island Floating Dock Architecture**:
  - Pill 1 (Taskbar): Quick-launch app chips (`settings`, `files`, `arc`)
    with active indicator dots, plus running app pills displaying icon, title,
    and close button.
  - Pill 2 (Navigation): Centered Search, Home launcher (with active 42x42 well
    indicator when Start Menu is open), and Window Manager overview icon.
  - Pill 3 (Clock & Weather): Live time (`HH:MM`), formatted date, and weather
    chip (sun icon + temperature).
  - Pill 4 (Status & Quick Controls): Wi-Fi/Ethernet, Bluetooth, and battery
    percentage (`▮ 100%`) opening the Control Center.
- **Native Vector Icon Suite & Gradient Preservation**:
  - Full-color brand chips (`app_arc`, `app_files`, `app_settings`, `avatar`,
    `sun_weather`) render with native SVG fills and multi-stop gradients
    preserved (`active = 0, inactive = 0` bypasses tinting).
  - Clean cubic Bézier arcs (`M/L/C/Z`) replacing elliptical arc commands
    (`A/a`) unsupported by `finnvg`.
  - Secondary stroke/fill tinting for two-tone system glyphs (`windows`,
    `battery`, `volume`, `power`).
  - App registry and installed state synchronized with Figma app suite
    (`settings`, `files`, `arc`, `window`).
  - Start Menu user avatar header matching Figma `9:51` with gradient avatar chip
    and user handle.

### The Figma Shell & Window Manager

- **Boot splash (`finnboot`)**: the 4-shape FinnOS mark and progress track
  over `#000000`, stepped through compositor initialization (`ui/Boot.fui`).
- **First-boot setup (`finnsetup`)**: full-screen onboarding with the
  rounded left hero card (`setup.webp`), ambient `LAYER_BLUR` glow,
  language selector pill, accessibility appearance toggle, and `Start`
  action in both Light and Dark appearances (`ui/Setup.fui`), plus
  `setup.get`, `setup.show`, and `setup.complete`.
- **Frosted windows (`finnwindow`)**: `500x300` (`r=15`) frosted glass
  windows with the top-right `72x24` (`r=8`) window controls pill
  (expand, minimize, close), titlebar drag clamped above the dock band,
  a focus/raise model, `Alt+Tab` cycling, and an empty-window state
  (`ui/Window.fui`), plus `window.list`, `window.open`, `window.close`,
  `window.focus`, `window.minimize`, `window.maximize`, and `window.move`.
  The ninth window is refused rather than silently replacing one.
  There are no built-in app views: an app tile opens an empty window, and
  the client surface protocol that would fill it does not exist yet.
- **A dock that makes room.** A maximized window now fills the screen above
  the dock, edge to edge. When a window is maximized or reaches the dock's
  resting band, the dock sinks flush to the bottom edge and its three
  bubbles close into one surface with the controls drawn closer together.
  When the window leaves, the dock rises back to its floating position.
- **Control Center (`finncontrol`) & Notification Center (`finnclock`)**:
  aligned 1:1 with the Figma `260x260` (`r=15`) frosted panels, with the
  2-tile connectivity row, brightness and volume sliders, battery/edit/
  settings footer row (`ui/ControlCenter.fui`), and inline time + date
  header, notification cards, and `Clear all` pill
  (`ui/NotificationCenter.fui`).
- **Base OS (`base/`) & FinnSDK (`sdk/finnsdk`)**: self-contained FinnOS
  rootfs, bootloader configs (systemd-boot, GRUB, syslinux), `finn-install`
  installer, and `mkfinniso` builder in `base/`; renamed `sdk/findsdk` to
  `sdk/finnsdk` per `NAMING.md`.

### The Start Menu

The shell had a dock, a Control Center and a clock page, and no way in to
the system's apps at all. There is now a fourth surface.

- **The Start Menu** (`finnmenu`): a centred card holding the app grid,
  each app's own state, and the power row. It opens from the dock's
  launcher button, and the desktop dims behind it.
- **The application registry** (`finnapps`): the catalogue the OS ships
  and the install list the package manager owns, kept apart so that one
  can change without the other. The Start Menu draws the catalogue; the
  control plane launches what is installed.
- **Honest states.** An app that is not installed is a muted plate with
  "Not installed" under its name, and pressing it says so.
- **One way in.** The menu asks the control plane to launch a program; it
  never spawns anything itself.

### The control plane

- `app.list` and `app.launch <id>`. The control plane is the only place in
  the system that starts user programs, so the shell, a script and an
  agent all go through the same audit trail.
- `finnd` now gives its socket to the `finn` group itself, and runs in
  root's own group. systemd takes `CAP_SETUID` away from a service whose
  group it had to change, and the control plane needs that capability to
  start an app as the user rather than as root.

### The SDK

- **`fuic`**, the `.fui` compiler: `.fui` in, `.fbin` out. The binary
  format is specified byte for byte in `sdk/finnsdk/fuic/FORMAT.md`, and
  the writer and the reader are the same code, so the two cannot drift.
- **The dialect the tree actually uses.** Calls with named or positional
  arguments, `+` for composition, `->` for a per-target mapping, `@` for
  an attenuation, `;` as a statement separator, comma-continued values,
  and the theme and target declaration forms. Every `.fui` file in the
  tree compiles with no warnings.
- **A client library.** `finnsdk.FinnClient` turns the protocol's verbs
  into calls, and `finn-sdk` puts the same verbs on the command line.
- **App templates**, and `fuic new` to make an app from one.
- **The MCP adapter** gained `finn_app_list` and `finn_app_launch`, so an
  agent can see the catalogue and start an app.
- Two client bugs fixed: the state field is `battery_pct` and not
  `battery`, and the device's `] ` separators were being left on the end
  of every app name and notification title.

### The tree

- `src/core`, `src/compositor`, `src/control`, `src/pkg`, `src/tools`: the
  tree now says what it is. The core is a library and knows nothing about
  the two binaries that use it.
- `finncc` is now `finncontrol`. "cc" was an abbreviation, and the house
  rule is that a module is named for what it renders.
- `fvtest` is now `vgtest`, and it draws a sheet of the whole icon set.
- The build artefacts that were committed into the tree are gone, and so is
  `compositor/desktop.rules` — it described a Wayland compositor with
  damage regions and AVIF wallpapers, which is not the system that
  exists. `docs/architecture.md` replaces it.
