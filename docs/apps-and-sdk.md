# Applications and the FinnOS SDK

---

## 1. Applications

### Registry Applications (`assets/apps.registry`)
Every registry app uses its registered display name (see [NAMING.md](../NAMING.md)). Except for Elaris, registry apps install under `/usr/local/bin/finn-<id>`:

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
| `elaris` | Elaris | `elaris` | External Ladybird-based browser |

### System Applications (Non-Registry)
- **`finn-greeter`** (`apps/greeter`) — login screen running as `greeter:greeter` against `finn-login-auth`.
- **`finn-oobe`** (`apps/oobe`) — first-boot setup wizard; runs once on installed systems via `finn-oobe-apply`.
- **`recovery-mode`** (`apps/recovery-mode`) — offline OS installer, dual-boot/A-B planner, and disk utility backed by zero-Qt `src/recovery`.
- **`finn-wallpaper`** (`apps/wallpaper`) — desktop wallpaper surface on `LayerBackground`.

### Printing

Use **Ctrl+P** or the printer button in Viewer and Notes. In Files,
select a PDF, image, plain text or Markdown file and press **Ctrl+P** or
right-click and choose **Print…**. Viewer also accepts `finn-viewer --open print issue.pdf`.
Opening the sheet never submits a job.

- Viewer uses the current PDF page or the image with its rotation and flips.
  Files and Viewer support JPEG, PNG, WebP, GIF (first frame), BMP and SVG.
  Protected PDFs cannot be printed. Files accepts UTF-8 text up to 8 MiB.
- Notes includes unsaved edits. Switch to Markdown preview to print formatted
  text. Printing skips remote and local Markdown image links.

Choose all pages, the current page or an ascending range such as `1–3, 5, 8`.
Use the arrows to proof the selected pages. The preview sits beside the
controls on wide displays. On a narrow screen tap **Preview** to enlarge it.
**Fit to page** scales the artwork to the printable area. **Actual size**
keeps its physical size and clips anything outside that area. The selected
paper and orientation apply to every page. Color, copies and edge binding
depend on what the queue reports. **Save as PDF…** writes one copy of the
selected pages, including the chosen color mode, even without a printer.
Choose **PDF only** in the printer menu to use standard paper sizes and
color options independently of a connected printer.

The **Printer** menu lists installed queues and compatible printers that
advertise on your local network, including over Wi-Fi. The sheet keeps
looking while you have no selection. Choose a printer to load its paper
sizes, color modes and two-sided options. **Refresh printers** checks again
on demand. A printer that appears later never takes over your selection.

Open **Printer options** with the sliders beside the printer menu. Use
**Connect by address…** if a driverless printer does not appear automatically.
Enter a unique queue name and the printer’s full `ipp://` or `ipps://` URI
without credentials. The sheet selects it and saves the address for your account.
Selecting it again can recreate an expired temporary queue. **Forget**
removes the saved address. CUPS may continue to show a temporary queue
until it expires. **Set as default** changes your own default for installed
queues. To check or cancel an unfinished job, open the sheet again and
look under **Printer options → Your print jobs**. Only your account’s active
jobs appear. A queued job ID confirms acceptance by CUPS.

The private `finnprinting` library in `src/printing` uses Qt PDF, qpdf and
libcups. Preview and submission share a page layout and a private document
snapshot. The user session needs no printer administration rights.
The images include the CUPS socket and filters, Ghostscript, Avahi and
on-demand IPP over USB. Existing source builds need those packages plus qpdf
and libcups before rebuilding. Enable the services with
`sudo systemctl enable --now cups.socket cups.path avahi-daemon.service`.
Older printers may need an administrator to install a model-specific driver
and queue. The sheet does not collect printer passwords. Third-party apps
use their own print dialogs or the GTK Print portal.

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

## Staged Rust applications

On Linux, build the eleven first-party registry clients with `make rust-apps`.
They share `rust/native` for Wayland windows, Fixel Display, rendering and
input. Missing glyphs use the SDK's fallback fonts. `make rust-apps-gtk`
still builds the older previews. Elaris has separate external packaging.

Use an empty, private directory for a trial installation. The shell requires
GTK 3 and gtk-layer-shell development packages. The smoke test needs Python
with Pillow, `ldd`, `fc-match`, and the three release tools below.

```sh
stage=$(mktemp -d)
make install-native DESTDIR="$stage"
cargo build --locked --release --manifest-path rust/Cargo.toml \
    -p finn-comp-rs -p finn-session-client -p finn-tools-rs \
    --bin finn-comp-rs --bin finn-session-rs --bin finn-mcp
python3 tests/check-sdk-apps.py rust/target/release "$stage" "$stage/windows" --with-shell
python3 tests/check-sdk-apps.py rust/target/release "$stage" "$stage/windows2" --with-shell --scale 2
python3 tests/check-sdk-apps.py rust/target/release "$stage" "$stage/shell" --shell
python3 tests/check-sdk-apps.py rust/target/release "$stage" "$stage/shell2" --shell --scale 2
```

For a complete disposable image, `make install FINN_NATIVE=1 DESTDIR="$stage"`
installs the regular build first. Use a fresh directory for this command.
The native step preserves existing executables under `-classic` names,
then installs the clients at the paths in `assets/apps.registry`. Settings
uses the preserved executable for unported pages. A standalone staged root
lacks that fallback. The overlay is installed alongside the system shell as
`finn-shell-rs`. Run it on the private test compositor. Its desktop mode does
not yet handle the session's lock requests or provide the notification service.
The installed shell, compositor, login, setup, recovery and session services
retain their existing installation paths and implementations.

`rust/native-apps` provides Files, Notes, Monitor, Store, Archive, Capture,
Viewer and Terminal. The clients cover common operations. Advanced editing,
terminal features, file management, media, printing and process management
still need work. Viewer uses the document engine for supported paged files;
verify those with a trusted engine installed. DeepSystem is integrated from
revision `0dfd9c85cce9eaac2907ea013bfe9c9b19cc07aa` and uses the local SDK.
Inference remains opt-in.

The shell uses the nine-column launcher in `183:169`. Search remembers up
to four successful destinations until the shell exits. Control Center uses
Ctrl+H for Handshake. In Settings, Ctrl+O reveals live output controls in
Sound. The five interface sound rows are read-only pending playback support.
The headless compositor exercises layer placement, click-through and focus;
hardware output and installed session security require separate verification.

## Rust SDK preview

See [component repositories](repositories.md) for the standalone FinnOS SDK for Rust.
Run `cargo run --manifest-path rust/Cargo.toml -p finn-ui --example hello` to try
the [sample application](../rust/ui/examples/hello.rs). The
[component API](../rust/ui/src/components.rs) provides windows, headers, stack
navigation, sidebar, search, cards, rows, buttons, fields, switches, empty states
and errors. Use the GTK re-export through `finn_ui::gtk` to extend these controls.
The existing Qt SDK and manifest tooling remain available.

Use the SVG filename from `assets/apps.registry` with `finn_ui::app_icon_at`.
The SDK renders the shared `assets/icons/apps` artwork directly at 24 pixels
for headers, 32 for the dock, 40 for Store rows and 64 for the launcher.
The existing 42-pixel helper remains available. Missing names and unsupported
sizes return `None`. Reserve the icon slot while displaying a missing asset
diagnostic so neighboring labels stay aligned. Run the graphical icon and
window checks using `cargo test --manifest-path rust/Cargo.toml -p finn-ui --example hello -- --ignored`.

Use the Files tile as the outline reference for registry icons. Keep the
64-unit rounded body centered on a 72-unit square canvas, including its
four-unit transparent margin. The graphical SDK test compares the rendered
silhouettes at every supported size. Use `FinnAvatar` in Qt to keep profile
artwork inside its circular mask even on SVG backends without clip paths.

### Elaris

The FinnOS launcher keeps Elaris window controls visible with
`ELARIS_LINUX_TITLEBAR=always` unless the caller overrides it. Leave
decorations on Auto. The system frame in Elaris 0.1.0 triggered a Wayland
shared-memory buffer error on ARM64. Floating windows use the compositor's
rounded clip, while maximized windows fill the available area.

The default HTTP, HTTPS, HTML and XHTML handler is elaris.desktop. The
registry launches /usr/local/bin/elaris. Keep the upstream libexec, lib and
resource directories together with the executable. The native renderer is
a separate process.

The install step retrieves [Elaris 0.1.0](https://github.com/obliqueco/elaris/releases/tag/v0.1.0)
for aarch64 or x86_64. For an offline build, pass ELARIS_ARCHIVE with the
absolute path of the matching Linux tar.gz to make install. Both paths check
the pinned SHA-256 before extraction. A missing or mismatched archive stops
installation. Review upstream license and source distribution requirements
before publishing images.

On a signed-in guest, launch Elaris from the dock and run
`xdg-open https://www.elarisbrowser.com/`. Check navigation, text input,
scrolling, downloads and relaunch. Guest testing is pending.

The session broker delegates web links and unhandled file types to GIO.
Calling the FinnOS xdg-open wrapper from the broker would send the same
request back to finn-open. Elaris manages its own caption buttons by default.

## Display scaling

Settings → Display shows the output mode and the workspace dimensions in
logical units. Scale changes in 25 percentage point steps from 75% to 300%.
The resolution picker lists modes from the display probe. A mode change
can require a restart on physical outputs.

On FinnOS Wayland, specify window sizes and input regions in logical units.
The compositor converts XDG geometry into output pixels once and sends the
inverse size in configure events. Fractional scale selects buffer density.
Clients that render at 1× still resize and may look softer. Session launches
keep toolkit zoom at 1, including Flatpak and D-Bus activation. For example,
an 800 × 540 window takes 1400 × 945 pixels at 175% when space permits.
The cursor size preference also uses logical units. The shell accounts for
its fullscreen surface scale before fitting lock controls to the output.

## Desktop wallpaper

The desktop uses the light Figma crop in `assets/wallpaper/default.webp` when
there is no explicit wallpaper selection. The dark crop and previous desert
photo are installed as `dark.webp` and `dunes.webp`. To regenerate the two
Figma crops from the original fills on Linux, run
`cargo run --locked --manifest-path rust/Cargo.toml -p finn-tools-rs --example desktop_wallpaper`.
The packaged WebP files avoid a full-size rotation during login.
