# Architecture

The processes, shared libraries, boot chain, compatibility layers, and honest current limits of FinnOS.

| Component | Owns | Runs as |
|---|---|---|
| `finn-boot` (`src/boot/`) | Freestanding UEFI GOP graphical Startup Manager (`finn-bootx64.efi`, `finn-bootaa64.efi`): UAPI BLS Type #1/#2 (UKI), boot-counting, Windows/macOS/Firmware detection, `EFI_LOAD_FILE2_PROTOCOL` multi-initrd, systemd BLI EFI vars | UEFI firmware |
| `finn-comp` (`src/comp/`) | Qt 6 `QWaylandQuickCompositor`: `xdg-shell`, `xdg-decoration`, `text-input-v3`, `wp_viewporter`, 8-layer `SceneLayer` stack, 4 virtual desktops (`WorkspaceModel`), `InputRouter`, CPU backdrop blur + Liquid Glass SDF (`CompositorBackdropItem`), `/run/finn/state/` IPC, systemd watchdog, zero app IDs | root |
| `libfinnui` & `libfinnui_qml` (`FinnSDK`) | Qt 6 C++20 + QML UI framework (`SOVERSION 1`): generated tokens from `ui/_tokens.fui`, `FinnThemeBridge`, 120 Hz analytic spring physics (`spring.hpp`), `AdaptiveFormFactor` (`Desktop`/`Tablet`/`Mobile`/`TV`), `FinnSquircle`, HugeIcons `image://finn-icon/`, 29 C++ widgets, 19 AOT-compiled `FinnUI 1.0` QML controls | shared libraries |
| `libfinnplatformtheme` & `libfinnstyle` | Custom Qt 6 `QPlatformTheme` and `QProxyStyle` injected via `QT_QPA_PLATFORMTHEME=finn` & `QT_STYLE_OVERRIDE=finn` | Qt 6 plugins |
| `finn-session` (`src/session/`) | Unified `AppRegistry` across 7 sources, `SO_PEERCRED` line-oriented launch/uninstall/compat broker (`posix_spawnp`) | `finn` |
| `finn-shell` (`src/shell/`) | Qt Quick System UI (`ShellCorona` + `DesktopShell.qml`): 4-pill dock, Home Menu, Spotlight search + inline math, Control Center, receding 3-card Notification stack, workspace Overview, multi-user Lock Screen, first-boot OOBE launch | `finn` |
| `finn-wallpaper` (`apps/wallpaper/`) | Standalone WebP wallpaper surface (`background` layer; on Wayland under `finn-comp`, the compositor renders the wallpaper directly unless `FINN_WALLPAPER_STANDALONE=1`) | `finn` |
| `finn-update` (`src/ota/`) | A/B OTA client (`finn_ota`): pure-Python RFC 8032 Ed25519 manifest verification, resumable HTTP Range downloads, `zstd --patch-from` deltas, `systemd-boot` & `GRUB` slot switching, `finn-boot-health.service` | root (units) / `finn` (read-only status) |
| `finn-darwin` (`src/darwin/`) | Clean-room 64-bit Mach-O/Universal loader, `objc_msgSend` asm, subset `libSystem`/Foundation/CoreGraphics/Swift/SwiftUI, `AppKit-on-Qt6` bridge, `.app`/`.pkg`/`.zip`/`.dmg` installer | `finn` |
| `finn-ohos` (`src/ohos/`) | Clean-room OpenHarmony 6.1 LTS (API 23) `.hap`/`.hsp`/`.app` installer, host-ABI NAPI `.so` loader, subset Panda `modules.abc` VM, `ArkUI-on-Qt6` + static bytecode UI reconstruction | `finn` |
| `finn-android` (`src/android/`) | Clean-room Android 17 (API 37) APK/split-APK installer, binary AXML & `resources.arsc` parser, DEX verifier/disassembler, 14-widget Qt 6 AXML layout previewer, 16-opcode integer micro-interpreter (no Waydroid) | `finn` |
| First-party apps (`apps/`) | 11 registry apps (`finn-settings`, `finn-files`, `finn-terminal`, `finn-notes`, `finn-store`, `finn-viewer`, `finn-monitor`, `finn-calculator`, `finn-archive`, `finn-capture`, optional `finn-flourish`) plus `finn-oobe` and `recovery-mode` | `finn` (or root for `recovery-mode` on live/recovery boot) |

`finnd` — a bespoke privileged system daemon — is not written. FinnOS integrates directly with standard upstream Linux mechanisms (systemd `logind`, `NetworkManager`, `BlueZ`, `PipeWire`/`wpctl`, `UPower`, sysfs, and audited one-shot helpers like `finn-oobe-apply`) when present, and marks missing hardware or services honestly disabled when absent.

## The boot chain

Firmware → `finn-boot` (or GRUB/syslinux) → kernel → Plymouth → `finn-comp` → `finn-shell`. Every visible part is FinnOS's:

- **UEFI graphical bootloader (`src/boot/`)**: `finn-bootx64.efi` and `finn-bootaa64.efi` render a GOP 32-bit BGRA Startup Manager on UEFI machines, parsing `/loader/loader.conf`, `/loader/entries/*.conf` (with systemd-boot boot-counting), and `/EFI/Linux/*.efi` UKIs, auto-detecting Windows/macOS/Firmware entries, exposing systemd Boot Loader Interface EFI variables, and offering a `T` text/debug fallback.
- **Boot menus & kernel parameters**: Live ISO menus (syslinux on x86_64 BIOS, systemd-boot on UEFI) and installed GRUB/systemd-boot configs pass `quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles`. `quiet` suppresses kernel console text, `splash` hands the framebuffer to Plymouth in the initramfs, `vt.global_cursor_default=0` hides the blinking cursor, and `plymouth.ignore-serial-consoles` prevents serial consoles (such as `ttyAMA0` on ARM VMs) from forcing Plymouth's text details theme.
- **Plymouth splash (`base/airootfs/usr/share/plymouth/themes/finnos/`)**: Draws the 72 × 72 px white Finn mark (`mark.png`, matching `finn::kBootMarkSizePx` in `src/common/paths.hpp`) on `#0B0E14` with `ShowDelay=0` and a progress-driven bar beneath it. Both live and installed initramfs images carry the theme and assets.
- **Recovery boot**: Passing `finn.recovery` on the kernel command line starts `finn-recovery.service` instead of `finn-comp.service` (`ConditionKernelCommandLine=!finn.recovery`), launching the offline `recovery-mode` installer and repair environment directly on `tty1`.
- **First-time setup (`finn-oobe`)**: Runs strictly on the first normal boot of an installed system (when `/var/lib/finn/oobe_complete` and `~/.config/finn/oobe_complete` are absent and the kernel command line is not a live/recovery boot). Its intro step draws the Finn mark at the exact same 72 px size and screen centre as the boot splash before playing the ribbon "hi." animation; normal boots go straight to the desktop.
  - **First-time setup selections**: Language, region and keyboard rows show the selected choice in a rounded rectangle with a checkmark. The fill is white in light mode and gray in dark mode. Selecting a row in the bottom fade scrolls it into the readable area. Keyboard focus has its own ring.
- **Rescue console**: `Ctrl+Alt+F2` opens `getty@tty2`. What the firmware draws before the kernel starts is outside this tree.

## Setup keyboard

Setup uses the chosen language and region to suggest a layout, scrolls it into view, and preserves a manually selected layout.

## The display & compositor (`finn-comp`)

`finn-comp` (`src/comp/`) is a C++20 / Qt 6 `QWaylandQuickCompositor` built around a pure C++20 core (`finncomp_core`: `SceneLayer`, `WorkspaceModel`, `InputRouter`).

- **Display backend**: Runs on Qt QPA (`QT_QPA_PLATFORM=eglfs` with `LIBSEAT_BACKEND=seatd` on DRM/KMS Linux hardware, or `linuxfb`/`offscreen`). On non-Linux hosts without `Qt6WaylandCompositor` (e.g. macOS), `finn-comp` builds into a `--preview` Qt Quick harness (`CompositorScene.qml`).
- **Wayland protocols implemented**: `xdg-shell`, `xdg-decoration` (prefers client-side decoration; renders SSD chrome in QML when requested), `text-input-v3`, and `wp_viewporter`.
- **8-layer scene stack (`src/comp/core/scene_stack.hpp`)**:
  ```
  background → background layer → bottom layer → app toplevels → top layer → fullscreen → overlay → lock
  ```
- **Workspaces, cursors & motion**: 4 virtual desktops, MRU focus, snap left/right/quarters, maximize/minimize/fullscreen, show desktop, KWin-style Overview grid, multi-finger trackpad gestures (via Qt gestures and optional `libinput`), 120 Hz (60 Hz on software backend) analytic spring animations (`SpringAnimator`), and a compositor-rendered Figma vector pointer (`CompositorCursor` + `PointerMorphController`) at `z: 9000` (with `QT_QPA_EGLFS_HIDECURSOR=1`) that classifies `QWaylandSeat::cursorSurfaceRequest` buffers, spring-morphs every pointer switch with C1 mid-flight retargeting, and continuously animates the 8-spoke Figma Loading spinner.
- **Backdrop blur & Liquid Glass**: `CompositorServer::sampleBlurredBackdrop()` composites quarter-resolution wallpaper and lower window buffers through a 2-pass CPU separable box blur, and `CompositorBackdropItem` runs CPU SDF refraction (`finn::glass::render_liquid_glass()`) at half resolution. The crop is taken on whole sampled pixels (pure rule in `src/comp/core/backdrop_crop.hpp`) because QPainter snaps a 1:1 image blit to an integer position, the surface's sub-pixel offset from that grid is carried as a residual, and the sample is drawn back at exactly four screen pixels per sampled pixel with the residual applied, so the frost shows the pixels it covers rather than snapping them a few pixels sideways. The wallpaper scrim and all backdrop samples use the same animated opacity. Backdrop refreshes happen on the compositor's frame while window geometry animates, and coalesce by one frame for client content, so glass follows what moves behind it instead of a fixed 30 Hz timer. (`src/comp/shaders/dual_kawase_blur.frag` is compiled via `qt6_add_shaders` when available, but is not yet wired into QML.)
- **File-based IPC in `/run/finn/state/` (`0775 root:finn`)**:
  - `windows.tsv` & `window-cmd` (`focus`, `minimize`, `toggle`, `close`) — live window list and dock control
  - `capture-request` — triggers `output_window_->grabWindow()` PNG capture + `<png>.done`
  - `lock-request` — triggers `finn-shell` Lock Screen on idle or lock requests
  - `shell-action` (`home`, `search`) & `blur-rects.tsv` — shell triggers and live frosted-glass regions
- **Display modes**: `src/system/display_modes.{hpp,cpp}` reads the connected DRM connector's kernel-advertised `modes` and EDID (base block, CTA-861 extensions, and the CTA video identification code table). Settings shows modes the display reports, including high-resolution CTA timings, with the preferred timing marked **Native**; the active kernel mode is retained when it is the only source. If no connector reports modes, Settings shows the current session mode and says so.
- **System scale**: Settings → Display offers 75–300% scaling. `FinnThemeManager::setScale()` persists `scale=` and updates FinnUI tokens live; `finn-comp` reads the same value for compositor chrome; `wl_output.scale` deliberately stays 1 (raising it would double-scale the env-scaled clients below and break live switches), so `finn-session` passes the scale to newly launched apps per toolkit: `QT_SCALE_FACTOR` for Qt and `GDK_DPI_SCALE` (+ `gtk-xft-dpi`) for GTK/Firefox. Chromium/Electron apps ignore both env vars and follow `wl_output.scale`, so they render at 1× until fractional-scale support lands (passing `--force-device-scale-factor` was tried and reverted: against finn-comp's configure sizing it shrinks and clips their windows). The shell dock and its input/blur regions follow `FinnTheme.scale` live; the dock keeps its original centred position while scaling and eases scale changes when reduced motion is off. The desktop and SSD title-bar context menus (`FinnContextMenu.scaleFactor`), the lock screen columns, and the notification stack follow the same live scale, clamped so they never overflow the output. Apps already running outside FinnUI keep their old factor until relaunched. Output resolution remains a separate control.
- **Mode switching**: `finn-display --set WIDTHxHEIGHT[@HZ]` validates the request against that probe, preserves the user's display scale, and writes `/etc/finn/kms.json` in place with Qt's output name for that connector (`Virtual-1` becomes `Virtual1`). Qt's `eglfs_kms` backend watches that file and applies the new mode without restarting `finn-comp` when the backend can reallocate its framebuffer; the helper waits up to 5 s for live adoption and, if the compositor does not adopt the requested geometry, restores the previous config in place (also reloaded live) and reports failure — it never restarts `finn-comp`, because that would disconnect every Wayland client and close all open apps. On an output resize the compositor reconfigures fullscreen/maximized windows to the new geometry and shrinks or moves normal windows that no longer fit fully inside the output, so titlebars stay reachable. `finn-comp` follows `QScreen` geometry and refresh-rate changes and updates `/run/finn/state/windows.tsv`; Settings re-probes that file after the request and reports whether the compositor actually adopted the mode. `finn-display --custom --set WIDTHxHEIGHT@HZ` can request a modeline the driver does not advertise; the helper restores the previous config if the compositor rejects it. Independent per-monitor layouts and scaling remain unimplemented.

## The lock screen

`LockScreenOverlay.qml` in `finn-shell` paints an opaque, cover-fitted lock wallpaper (falling back to the desktop wallpaper, then `/usr/share/finn/wallpaper/default.webp`), a real user list (`/var/lib/finn/primary_user` + `getpwent` UID 500..65533), and real authentication via `unix_chkpwd` (current user), `passwd -S` (`NP` passwordless check), or `su` over a POSIX PTY (other users), plus reboot/poweroff via `finn-session`.

Triggers:
- **Manual**: Home Menu / Lock action.
- **Idle / Compositor request**: `finn-comp` writes `/run/finn/state/lock-request`; `finn-shell` watches `/run/finn/state/`, opens the overlay, and consumes the file.
- **Suspend**: `finn-shell` listens for systemd-logind's `PrepareForSuspend` D-Bus signal and locks before sleep when `lock_on_sleep` is enabled.
- **Unlock**: after a successful password check `finn-shell` writes `/run/finn/state/unlock`; `finn-comp` consumes it, clears its session-locked state, and restores keyboard focus to the previously focused app. Locks initiated from the shell UI (`/run/finn/state/session-lock`) are signalled back the same way. While locked, the compositor routes keyboard focus to the fullscreen lock overlay surface (identified generically as the mapped fullscreen window), never to apps behind the lock screen.

## Authority

- **Display socket**: `/run/finn/wayland-0` (`0660 root:finn`). `finn-comp` runs as root so it can access DRM/KMS and input devices; user apps run as `finn` and connect using an absolute `WAYLAND_DISPLAY=/run/finn/wayland-0`.
- **State directory**: `/run/finn/state` (`0775 root:finn`) for lock, capture, window-control, and blur-rect IPC.
- **Session socket**: `$XDG_RUNTIME_DIR/finn/session.sock` (`0600`, user `finn`), enforced via `SO_PEERCRED` (`uid == getuid() || uid == 0`), spawning apps with `posix_spawnp`.
- **One-shot OOBE helper**: `tools/finn-oobe-apply` is invoked once by `finn-oobe` via a scoped `/etc/sudoers.d/finn-oobe` rule that retires itself upon writing `/var/lib/finn/oobe_complete`.
- There is no TCP listener and no hidden second door.

## Screen Zoom

The compositor can magnify the desktop and its applications without changing output resolution. Enable **Screen Zoom** in the Accessibility step of first-time setup or in **Settings → Display**. Use **Ctrl+Alt+=** or **Ctrl+Alt+-** to zoom from 1× to 4×, and **Ctrl+Alt+0** to reset. The view follows the pointer. Zoom starts at 1× when the compositor restarts.

## Audio output

Settings queries WirePlumber for detected outputs and uses an explicit output when the default is missing. The PulseAudio interface is a fallback. Settings distinguishes an audio service that can be reached from a service with no detected output. VM deployment ensures the active account belongs to the audio group and refreshes the account’s user manager if it started with older group membership.

## The app model & compatibility

An app in FinnOS is any program opening an `xdg_toplevel`. Nothing under `src/comp` knows any app id (`make lint` enforces this).

`finn-session` aggregates seven real sources into one launcher model (`AppRegistry`, cached with filesystem mtime invalidation):
1. **First-party native apps** from `/usr/share/finn/apps.registry` + `/var/lib/finn/installed`.
2. **Third-party `FinnSDK` apps** registered in `~/.local/share/finn/apps/` (`.finnapp` bundles installed via `src/compat/finnapp_installer` or `finn-sdk register`).
3. **Linux applications** discovered recursively from Freedesktop `.desktop` directories (including Wine `winemenubuilder` shortcuts), Flatpak exports (plus `.flatpakref`/`.flatpak`/`.flatpakrepo` via `flatpak --user`), and verified AppImages in `~/Applications`, `~/.local/share/finn/appimages`, and `/opt`. `src/compat/appimage_runner` validates Type 1/2 magic bytes and host CPU architecture, probes FUSE, and falls back to `--appimage-extract-and-run` for Type 2. See [docs/linux-app-coverage.md](linux-app-coverage.md).
4. **Windows executables** (`.exe`/`.msi`; `.msix`/`.appx` detected and refused) via `finn-win` + Wine/Proton/Hangover ARM64 WoW64 (`scripts/install-hangover-arm64.sh`) and `src/compat/wl_clamp.c`, with MZ/PE inspection, real `RT_GROUP_ICON`/`.ico` extraction (`pe_icon.cpp`), per-app prefixes, and Uninstall-key registry discovery. A local `.exe`/`.msi` file opens directly in that runner (Files double-click, `finn-open`/`APP.OPEN`, MIME handler) — Finn Store is not involved in installing it. See [docs/windows-app-coverage.md](windows-app-coverage.md).
5. **macOS applications** (`.app` bundles in `~/.local/share/finn/macos/Applications` or `~/Applications`) launched via **`finn-darwin`** (`src/darwin/`): clean-room 64-bit Mach-O/Universal dynamic loader (`LC_DYLD_CHAINED_FIXUPS`, `LC_DYLD_INFO_ONLY`, `@rpath` dylibs), aarch64/x86_64 `objc_msgSend` assembly trampolines, subset `libSystem`/CoreFoundation/Foundation/CoreGraphics/QuartzCore/Swift/SwiftUI, `AppKit-on-Qt6` bridge whose main menu renders in the screen-top global menu bar (`finn-shell`, from finn-darwin's per-pid state file), and `.app`/`.pkg`/`.zip`/`.dmg` installer. See [docs/darwin-framework-coverage.md](darwin-framework-coverage.md).
6. **OpenHarmony 6.1 LTS applications (API Level 23)** installed in `~/.local/share/finn/ohos/` and launched via **`finn-ohos`** (`src/ohos/`): native zlib `.hap`/`.hsp`/`.app` + HTTP/HTTPS installer, `module.json`/`pack.info`/`resources.index` parser, host-ABI NAPI `.so` `dlopen` bridge, subset Panda `modules.abc` VM (`UIAbility` + core `@ohos.*` kits), and `ArkUI-on-Qt6` renderer with static bytecode/manifest UI reconstruction fallback. See [docs/ohos-kit-coverage.md](ohos-kit-coverage.md).
7. **Android 17 applications (API 37)** installed in `~/.local/share/finn/android/` and inspected/previewed via **`finn-android`** (`src/android/`): native zlib APK/split-APK (`.apk`/`.xapk`/`.apkm`/`.apks`) installer, binary AXML & `resources.arsc` parser, DEX verifier/disassembler, 14-widget Qt 6 AXML layout previewer, and 16-opcode integer micro-interpreter — no Waydroid. See [docs/android-coverage.md](android-coverage.md).

## Custom Qt 6 stack, tokens & motion

Both `FinnSDK` apps and unpatched third-party Qt 6 apps run with:
- `QT_QPA_PLATFORMTHEME=finn` (`libfinnplatformtheme.so`): applies the palette generated from `ui/_tokens.fui`, loads `Fixel Display`, maps icons from `/usr/share/finn/icons/`, and watches `/var/lib/finn` + `~/.config/finn` for live theme, accent, and reduced-motion updates without restarting apps.
- `QT_STYLE_OVERRIDE=finn` (`libfinnstyle.so`): custom `QProxyStyle` painting tokenized radii, 1 px hairlines, pill sliders, capsule scrollbars, and vector indicators.
- `src/ui/finn/spring.hpp`: analytic damped-harmonic-oscillator spring solver (`SpringAnimator`, `kSnappy`/`kSmooth`/`kBouncy`/`kGentle`/`kOverscroll`, rubber-band overscroll) exposed to both C++ widgets and QML (`FinnSpringValue`), with live reduced-motion fallbacks.
- `src/compat/finn_qt_theme.hpp`: applies the live FinnOS palette, typography, and `finn` widget style to `finn-darwin` and `finn-ohos` windows.

## Desktop language

FinnOS uses the user’s language preference, the system locale, and `LANG` in that order. The shell and built-in apps using FinnUI watch the preference and refresh their translated text in place. The Turkish catalog includes app names and Spotlight results, shell dates, Settings status text, and built-in app controls. Spotlight accepts both the translated and original app names. Untranslated text uses English. The session broker passes the selected locale to newly launched third-party apps, which provide their own translations.

## What is not here yet

- **Compositor gaps (`finn-comp`)**:
  - `startXwaylandIfEnabled()` creates a `QProcess` for `Xwayland -rootless -noreset` but does not yet call `start()` or write `/run/finn/xdisplay`.
  - `dual_kawase_blur.frag` is compiled when `Qt6ShaderTools` is present, but is not yet wired to a QML `ShaderEffect` — backdrop blur and Liquid Glass run on CPU.
  - `wlr-layer-shell`, `wlr-screencopy`, `wlr-foreign-toplevel-management`, and `ext-session-lock-v1` are not bound (`src/protocol/*.xml` are unused); file-based IPC under `/run/finn/state/` is used instead.
  - Global compositor keyboard shortcuts (`handleShortcutKey()`) are not yet connected to QML/event-filter input.
  - Physical DRM/KMS (`eglfs_kms`) multi-monitor arrangement, mixed per-output HiDPI, and `seatd`-mediated libinput opening (`startLibinputGestures()` currently calls `::open()` directly) remain incomplete. Built-in touchpads are retagged onto an unused seat by the `99-finn-touchpad` udev rule (`ID_SEAT=seat99`) so seat-bound contexts skip them — Qt's seat-bound backend registers them as touch devices, never pointer devices, and grabs them exclusively (`LIBINPUT_IGNORE_DEVICE` cannot be used: path contexts honour it too) — and `finn-comp` instead claims them through a libinput path context (`scanTouchpadDevices()`), enables tap-to-click/clickfinger there, and forwards pointer motion/buttons/scroll to the seat. Devices Qt claims as mice are skipped by that forwarding so their events are never delivered twice.
- **Shell gaps (`finn-shell`)**:
  - `TabletShell.qml`, `MobileShell.qml`, and `TvShell.qml` are currently 6-line empty `Item` stubs; only `DesktopShell.qml` is implemented (while `FinnApplicationWindow`, `finn-oobe`, and `recovery-mode` do adapt across form factors).
  - There is no `org.freedesktop.Notifications` D-Bus daemon yet; `NotificationListModel` is in-process only.
- **Android execution (`finn-android`)**: Parses and verifies real APKs and previews classic AXML layouts in Qt 6, but does **not** execute real third-party Android apps (no ART, Binder, Zygote, JNI, Jetpack Compose runtime, or GMS; only a 16-opcode integer micro-interpreter exists). No Waydroid fallback.
- **macOS (`finn-darwin`) & OpenHarmony (`finn-ohos`) coverage**: `finn-darwin` runs simple same-arch 64-bit Mach-O C/ObjC/AppKit (and trivial SwiftUI) binaries, with the app's main menu in the screen-top global menu bar; `NSStatusItem` popup menus are not bridged there yet, and Metal, WebKit, CoreData, Combine, Security/Keychain, and full SwiftUI are unimplemented. `finn-ohos` installs `.hap`/`.hsp`/`.app`, loads host-ABI NAPI `.so`, and runs a subset Panda VM / static UI reconstruction; hardware/distributed kits (`ArkWeb`, Telephony, NFC, Camera, Sensor, MapKit) are unbridged.
- **No OS-level native app sandbox or enforced `.finnapp` permissions**: Native apps run with user `finn` privileges (`linux_sandbox=env-only`). `linux_sandbox` strips loader/plugin hijack variables and can plan an optional `bwrap` command if `bwrap` is installed, but this is not an enforced permission sandbox. AppImages are not signature-verified. Third-party GTK3/GTK4 and Qt6 apps receive the FinnOS theme (`assets/themes/FinnOS/`, `libfinnplatformtheme`/`libfinnstyle`), unified display scaling, and `:maximize,minimize,close` window button order.
- **Verified boot, hosted repo & production OTA keys**: `finn-boot`, `finn-update`, and `repo/` scripts are implemented, but Secure Boot / Shim / SBAT, `dm-verity`, TPM2 sealing, and live `repo.finnos.org` hosting (`finnos-keyring` ships an empty placeholder keyring) are not yet implemented. The OTA release key exists: its public half is `ota/finnos-ota-pubkey.pem` in the tree and its private half is only the `FINN_OTA_SIGNING_KEY` repository secret.
- **Partial accessibility & localization**: High Contrast and Reduced Motion apply live; `text_scale`, `color_filter`, `sticky_keys`, `filter_keys`, `orca` screen reader integration, localization catalogs beyond Turkish and full coverage of first-party apps, and cellular modem/telephony (`ModemManager`) are not yet implemented.
- **No bespoke `finnd` daemon and no weather backend**: Privileged system-wide `pacman` installs are not driven by `Finn Store` (which supports Curated, Flathub/Flatpak, Android APKs, `winget`, and local sideloading); for CLI and developer packages, **Homebrew** comes preinstalled at `/home/linuxbrew/.linuxbrew` (`scripts/install-homebrew.sh`, `/etc/profile.d/homebrew.sh`, `finn-session.service`) and is handed off to the primary user during OOBE. The clock pill displays real local time without fabricated weather.
- **No AI in the tree**: FinnAI is reserved, off by default, and not implemented.
