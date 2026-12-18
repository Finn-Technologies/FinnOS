# Applications, FinnUI & FinnSDK

---

## 1. First-Party Applications

### Registry Applications (`assets/apps.registry`)
Every registry app uses its registered display name (see [NAMING.md](../NAMING.md)) and installs under `/usr/local/bin/finn-<id>`:

| ID | Display Name | Binary | Purpose |
| :--- | :--- | :--- | :--- |
| `settings` | Settings | `finn-settings` | System, display, network, Wi-Fi, accounts, updates, and Apple Wi-Fi settings |
| `files` | Files | `finn-files` | File manager with MIME and compatibility launcher integration |
| `terminal` | Terminal | `finn-terminal` | Terminal emulator |
| `deepsystem` | DeepSystem | `finn-deepsystem` | [Local and provider chat](deepsystem.md) |
| `notes` | Notes | `finn-notes` | Notes and text editor |
| `store` | Store | `finn-store` | Software store (curated catalogue, Flathub, winget, Aurora Play providers) |
| `viewer` | Viewer | `finn-viewer` | PDF, image, and SVG viewer |
| `monitor` | Monitor | `finn-monitor` | System activity and process monitor |
| `calculator` | Calculator | `finn-calculator` | Standard and scientific calculator |
| `archive` | Archive | `finn-archive` | Zip and tar archive manager |
| `capture` | Capture | `finn-capture` | Screen capture and screenshot utility |
| `flourish` | Flourish | `finn-flourish` | Chromium/QtWebEngine web browser (built when `Qt6WebEngineQuick` is present) |

### System Applications (Non-Registry)
- **`finn-greeter`** (`apps/greeter`) — login screen running as `greeter:greeter` against `finn-login-auth`.
- **`finn-oobe`** (`apps/oobe`) — first-boot setup wizard; runs once on installed systems via `finn-oobe-apply`.
- **`recovery-mode`** (`apps/recovery-mode`) — offline OS installer, dual-boot/A-B planner, and disk utility backed by zero-Qt `src/recovery`.
- **`finn-wallpaper`** (`apps/wallpaper`) — desktop wallpaper surface on `LayerBackground`.

---

## 2. Design Language & Tokens (`ui/_tokens.fui`)

`ui/_tokens.fui` is the single source of truth for FinnUX visual tokens. `tools/tokens.py` generates `src/ui/generated_tokens.hpp` (checked into git and verified by `make lint`).

- **Palette (light / dark pairs):** `bone` (`#FBFBFD` / `#0B0D12`), `tile` (`#FFFFFF` / `#171B24`), `ink` (`#0F141A` / `#F5F7FA`), `accent` (`#0066DB`), `glass` (`#FBFBFD` / `#11151E`), plus semantic `danger`, `success`, `warning`, `notif_glass`, and `lock_pill`.
- **Typography:** `Fixel Display` (weights 400, 500, 600, 700; fallback `DejaVu Sans, sans-serif`), TV scale `1.5×`, minimum TV size `32sp`.
- **Spacing & Radii:** 4 px base grid (`sp_half` 2 px, `sp_0`..`sp_16`); radii `r_xs` (4), `r_sm` (6), `r_md` (8), `r_lg` (12), `r_folder` (14), `r_xl` (20), `r_hero` (39), `r_pill` (999), corner smoothing `0.6`.
- **Adaptive Breakpoints:** Phone `≤ 599dp`, Tablet `600–1024dp`, Desktop `≥ 1025dp`, TV `≥ 1920dp`.
- **Glass & Motion:** `glass_panel` opacity `0.65`, `glass_tile` `0.85`; blur targets `blur_glass` (35), `blur_notification` (15), `blur_progressive` (20); standard timings `surface_open` (240 ms), `surface_close` (160 ms), `theme` (360 ms). All theme, accent, and reduced-motion preferences update live without restarting apps.

---

## 3. FinnUI Toolkit (`src/ui`, `src/qtplugin`)

- **Libraries:** `libfinnui` (C++20 widgets, tokens, theme watcher, spring physics, `FormFactor`) and `libfinnui_qml` (QML module `FinnUI 1.0`).
- **Build integration:** CMake targets `FinnSDK::FinnUI` and `FinnSDK::FinnUIQml`; pkg-config files `finnsdk.pc` and `finnui.pc`.
- **QML Controls (`FinnUI 1.0`, 20 components):**
  `FinnApplicationWindow`, `FinnGlassPanel`, `FinnCard`, `FinnHeroCard`, `FinnStatCard`, `FinnButton`, `FinnIconButton`, `FinnToggle`, `FinnSlider`, `FinnSearchField`, `FinnSettingRow`, `FinnNavItem`, `FinnIcon`, `FinnBadge`, `FinnDivider`, `FinnFocusRing`, `FinnWindowControls`, `FinnEmptyState`, `FinnToast`, `FinnContextMenu`.
- **Qt 6 Platform Plugins (`src/qtplugin`):** `libfinnplatformtheme.so` and `libfinnstyle.so` apply FinnOS palette, font, and widget styling automatically to standard Qt 6 applications. GTK 3/4 apps receive the FinnOS CSS theme installed to `/usr/share/themes/FinnOS`.

---

## 4. FinnSDK CLI (`tools/finn-sdk`)

`finn-sdk` (v0.2.0) scaffolds, builds, validates, signs, packages, and simulates third-party FinnOS apps (`.finnapp` bundles validated against `sdk/schema/finn-app.schema.json`, template in `sdk/template/`).

```sh
finn-sdk new <app-id>        # Scaffold a new C++/QML app from sdk/template/
finn-sdk build               # Configure and build with CMake/Ninja
finn-sdk run                 # Launch the built app against the active FinnOS display
finn-sdk check               # Run manifest and static checks
finn-sdk validate <manifest> # Validate finn-app.json against sdk/schema/finn-app.schema.json
finn-sdk register            # Register app locally in ~/.local/share/finn/apps
finn-sdk keygen              # Generate signing keys for .finnapp packages
finn-sdk package             # Build a signed .finnapp archive
finn-sdk verify <pkg>        # Verify package signature and contents
finn-sdk simulate            # Launch form-factor preview (note: responsive FINN_FORM_FACTOR adaptation is still evolving)
```

For Linux/macOS/Windows host validation of the SDK tooling itself, run `python3 -m unittest discover -s sdk/tests`.

### Display schedules and trackpad clicks

In Settings → Appearance, Eye Care adds a warm, input-transparent tint across
the desktop. Eye Care and Dark Mode have separate daily start and end times in
local 24-hour time. Both schedules start disabled, with editable defaults of
20:00–07:00. The end time is exclusive. A manual selection turns off that
mode's schedule. FinnUI checks the clock every ten seconds while running.

In Settings → Mouse & Touchpad, turn off Tap to click to require a physical press.
Supported libinput devices pick up the choice immediately and on reconnect.
Physical clicks remain available in both modes. This setting does not change
the hardware force threshold. Pointer motion requests an output update even
when desktop animations are idle. Visible frame rate depends on display
refresh and render load.

## Rust SDK preview

See [component repositories](repositories.md) for the standalone FinnUI package.
Run `cargo run --manifest-path rust/Cargo.toml -p finn-ui --example hello` to try
the [sample application](../rust/ui/examples/hello.rs). The
[component API](../rust/ui/src/components.rs) provides windows, headers, stack
navigation, sidebar, search, cards, rows, buttons, fields, switches, empty states
and errors. Use the GTK re-export through `finn_ui::gtk` to extend these controls.
The existing Qt SDK and manifest tooling remain available.
