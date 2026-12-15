# Shell Search & Quick Settings Polish

This document summarizes the bug fixes, keyboard navigation improvements, accessibility semantics, and layout polish applied to the desktop search (`SpotlightPopover.qml`) and quick settings (`ControlCenterPopover.qml`) surfaces in `src/shell`.

## 1. Bugs Fixed

### Search (`SpotlightPopover.qml`, `search.cpp`, `shell_corona.{hpp,cpp}`)
- **Inline math results could not be activated:** Previously, clicking or pressing `Enter` on an inline calculation result (`kind === "math"`) was a no-op and rendered with a generic magnifying-glass icon (`search-01`). `ShellCorona::copyToClipboard()` now copies the evaluated result to the clipboard, the row uses the `calculator` icon, and activating the row displays an inline `Copied` confirmation badge.
- **Prefix and multi-word quick-action matching:** `AppCatalogModel::searchQuery()` previously required the full English words `dark`, `light`, or `theme` (or exact whole-word localized matches). A prefix-aware keyword matcher now surfaces real built-in actions (`Toggle Dark / Light Appearance`, `Quick Settings`, `Lock Screen`, and `Network`, `Sound`, `Power`, and `Display` Settings pages) from partial queries while keeping installed apps and math first and enforcing the 8-item result limit.
- **Word-boundary matching, whitespace trimming, and case-insensitive sort:** `finn::search_apps()` in `src/shell/search.cpp` now trims tabs/newlines alongside spaces, treats `-`, `_`, and `/` as word boundaries for word-prefix ranking, and breaks equal-rank ties case-insensitively.
- **Stale selection index after catalog reloads:** `SpotlightPopover.qml` now clamps `selectedIndex` in `onLiveResultsChanged` so live catalog updates never leave the selection pointing past the end of `liveResults`.
- **Spotlight viewport clamping** keeps the results card above the taskbar and the search field below the top inset. `DesktopShell.qml` positions both surfaces.
- **Popover backdrop transitions** follow Home, Search, Quick Settings, Notifications and Overview. After Qt updates each frame, `ShellCorona` reads the visible glass surfaces in scene coordinates, including both parts of Search. This keeps the blur aligned during a display scale change or a switch between panels. The sixth column of `blur-rects.tsv` carries opacity. The compositor accepts older five-column records as fully opaque. The shell drops each blur at 5% opacity to avoid a trailing frame.

### Quick Settings (`ControlCenterPopover.qml`, `shell_corona.cpp`)
- **Broken slider bindings after first interaction:** `FinnSlider` assigns `root.value = v` during mouse drag and key navigation, which severed declarative `value:` bindings on the Brightness and Volume sliders after the first user interaction. `ControlCenterPopover.qml` now explicitly resynchronizes both sliders via `Connections` on `ShellCorona.statusChanged` (and on panel open), ensuring Mute toggles, media keys, Settings changes, and periodic polls always update the UI.
- **Input allowed while closing:** `ControlCenterPopover` lacked `enabled: shown`, allowing pointer/focus interaction during the close spring transition. Both `enabled: shown` and `focus: shown` are now set.
- **Wayland overlay focus return:** `ShellCorona::closePanels()` previously called `yieldOverlayFocus()` only when closing `search`. It now yields overlay focus whenever any shell panel closes so the previously focused application regains keyboard input immediately.
- **Immediate hardware refresh on open:** `ShellCorona::togglePanel("control")` and `ShellCorona::openPanel("control")` now invoke `refreshHardwareStatus()` immediately instead of waiting for the 12-second status timer.
- **Unclamped media progress & untranslated `"Idle"` state:** `mediaProgress` is now clamped to `[0.0, 1.0]` in both `ShellCorona::syncFromDesktopServices()` and QML, and the media card displays localized `Playing`, `Paused`, or `Idle` status instead of a hardcoded `"Idle"` string when an active player omits an artist.

## 2. Keyboard Navigation

### Search (`SpotlightPopover.qml`)
- Opening Search clears stale state and focuses `FinnSearchField`; clicking the clear (`x`) button restores focus to the search field.
- **Live query results:** `Up`/`Down`, `Ctrl+P`/`Ctrl+N`, `Tab`/`Shift+Tab`, and `PageUp`/`PageDown` move selection through results without interfering with `Left`/`Right`/`Home`/`End` cursor movement inside the text field; `Return`/`Enter` activates the selected item; `Escape` dismisses the popover.
- **Empty-query view:** Pressing `Down` or `Tab` moves from the search field into the **Recommendations** app row and **Quick actions** 2×2 grid. Arrow keys traverse within and between sections (`Up` from Recommendations returns to the search field), `Return`/`Space` activates the focused tile, and `Tab`/`Shift+Tab` wraps cleanly inside the popover.

### Quick Settings (`ControlCenterPopover.qml`)
- Opening Quick Settings automatically focuses the first available interactive control (`Network` tile).
- Every interactive control participates in a focus-trapped `Tab`/`Shift+Tab` loop in top-to-bottom reading order:
  1. Network tile (`Enter`/`Space` toggles Wi-Fi or opens Network Settings)
  2. Bluetooth tile, when hardware is present (`Enter`/`Space` toggles Bluetooth)
  3. Media Previous / Play-Pause / Next transport buttons, when a media player is active
  4. Brightness slider, when backlight hardware is present (`Left`/`Right`/`Up`/`Down`/`Home`/`End`)
  5. Mute button, when audio is available (`Enter`/`Space` toggles mute)
  6. Output volume slider, when audio is available (`Left`/`Right`/`Up`/`Down`/`Home`/`End`, plus `M` / `VolumeMute` to toggle mute)
  7. Battery / Power status pill (`Enter`/`Space` opens Power Settings)
  8. Dark / Light appearance toggle (`Enter`/`Space` toggles live theme immediately)
  9. Appearance settings button (`Enter`/`Space` opens Appearance Settings)
  10. Settings button (`Enter`/`Space` opens Settings)
- `Escape` dismisses the popover from any focused control and returns keyboard focus to the underlying window.

## 3. Accessibility Improvements

- Added `Accessible.role`, `Accessible.name`, `Accessible.description`, `Accessible.checked` (for toggles), `Accessible.selected` (for search results), and `Accessible.onPressAction` across:
  - `SpotlightPopover.qml` (pane container, search input, headings, recommendation buttons, quick-action buttons, results list/items, and empty state).
  - `ControlCenterPopover.qml` (pane container, Network and Bluetooth toggle tiles, Media grouping and transport buttons, Brightness and Volume sliders with live percentage/muted/unavailable descriptions, Mute toggle button, Battery/Power pill, Dark mode toggle, Appearance button, and Settings button).
  - `DesktopDock.qml` (Search segment button and Quick Settings hardware pill).
- Added visible `FinnFocusRing` indicators to every custom interactive tile (`recTile`, `qaTile`, `netCard`, `btCard`, `muteBtn`, `batteryPill`) while preserving `FinnTheme.reducedMotion` for all color and opacity transitions.

## 4. Layout & Visual Polish

- **Search card (`350×228`):** Adjusted inner margins (`12px`) and vertical spacing (`10px`) with clipping so focus rings and larger text scales fit cleanly without overflow. Recommendation tiles now size dynamically from `Math.min(5, recApps.length)` with padded text widths, quick actions compute dynamic 2-column widths and use plain-noun labels (`Settings`, `Terminal`, `Monitor`), and live result rows display a right-aligned action hint badge (`Open`, `Copy`, `Copied`, `Toggle`, `Lock`) with non-overlapping text elision.
- **Quick Settings panel (`444×256`):** Aligned Network and Bluetooth tile insets (`leftMargin: 6`, `rightMargin: 10`), icon badge sizes (`30px` stacked / `40px` expanded), and `Font.Medium` title weights with dynamic column widths and text elision. Vertically centered the media metadata and transport stack with a full-width progress bar. Added high-contrast right-aligned readout pills on the Brightness and Volume sliders (`XX%`, `Muted`, or `Unavailable` when hardware is absent). Clamped the Battery/Power footer pill width (`maxWidth: 280`) with elided text and added a live Dark/Light mode button (`sun-01` / `moon`) to the 50px footer without changing popover bounds or compositor blur rectangles.

## 5. Local Verification

- Verified `src/shell/search.cpp` against `tests/unit/test_search.cpp` compiled under ASan/UBSan (`-std=c++20 -Wall -Wextra -Wpedantic -Werror -fsanitize=address,undefined`).
- Verified `src/shell/core/shell_corona.cpp` and `src/shell/search.cpp` syntax cleanly against Qt 6 headers (`-fsyntax-only`).
- Verified edited QML files (`SpotlightPopover.qml`, `ControlCenterPopover.qml`, `DesktopShell.qml`, `DesktopDock.qml`) with `qmllint`.
- Verified diff hygiene (`git diff --check`) and branding compliance (`tools/check-branding.sh`).
- With Qt Quick available, `make test-unit` checks the two Search surfaces, changes in scale and position, interrupted fades and the blur cutoff in `test_popover_blur`.
- On a 1440×900 ARM64 Lima desktop, `finn-mcp` screenshots and `blur-rects.tsv` confirmed all five popovers at 100% and 150% scale. Switching from Home to Search retained both transitions. Reduced motion skipped the fade, and Escape returned focus to the open app.
