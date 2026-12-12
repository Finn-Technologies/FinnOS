# Roadmap

What has shipped in FinnOS as of now, and what remains next. Every item below reflects the current tree honestly.

## Shipped

- **Custom Graphical UEFI Bootloader (`src/boot/`)**: Freestanding C `finn-bootx64.efi` and `finn-bootaa64.efi` Startup Manager with GOP framebuffer UI, UAPI BLS Type #1 (`/loader/entries/*.conf` + boot-counting) and Type #2 (UKI `.osrel`/`.cmdline`), auto Windows/macOS/Firmware detection, `EFI_LOAD_FILE2_PROTOCOL` multi-initrd handoff, systemd BLI EFI variables, and `T` text fallback — verified under ASan/UBSan and QEMU + OVMF.
- **Silent Boot Chain & 100% Offline Recovery Mode (`base/`, `src/recovery/`, `apps/recovery-mode/`)**: `finnos` Plymouth theme (72 × 72 px mark matching `finn::kBootMarkSizePx`), `finn-recovery.service` (`finn.recovery`), pure C++20 recovery planner with FIPS 180-4 SHA-512 image verification, universal GPT/MBR and UEFI/Legacy BIOS support, non-destructive dual-boot resize, A/B slot partitioning, data-preserving reinstall, Disk Utility, Bootloader Repair, World Keyboards, Wi-Fi, System Logs, and embedded PTY terminal.
- **First-Boot-Only OOBE (`apps/oobe/`, `tools/finn-oobe-apply`)**: 10-step onboarding gated to the first normal boot of an installed machine (`/var/lib/finn/oobe_complete` + `~/.config/finn/oobe_complete`), responsive across Desktop/Tablet/Phone, with interactive 3D pendant lamp and audited one-shot root provisioning.
- **Qt 6 Wayland Compositor (`src/comp/`, `finn-comp`)**: Migrated off wlroots onto C++20 / Qt 6 `QWaylandQuickCompositor` (`xdg-shell`, `xdg-decoration`, `text-input-v3`, `wp_viewporter`), 8-layer `SceneLayer` stack, 4 virtual desktops (`WorkspaceModel`), `InputRouter`, 120 Hz analytic spring animations, CPU backdrop blur + Liquid Glass SDF refraction (`CompositorBackdropItem`), multi-finger trackpad gestures, `/run/finn/state/` IPC, and zero app IDs (`make lint` enforced).
- **`FinnUI` & `FinnSDK` (`src/ui/`, `src/qtplugin/`, `sdk/`)**: `libfinnui` (`SOVERSION 1`, 29 C++ widgets) and `libfinnui_qml` (`SOVERSION 1`, 19 AOT-compiled `FinnUI 1.0` QML controls including adaptive `FinnApplicationWindow`), `QT_QPA_PLATFORMTHEME=finn` & `QT_STYLE_OVERRIDE=finn`, generated tokens (`ui/_tokens.fui`), 120 Hz analytic spring physics (`spring.hpp`), `AdaptiveFormFactor` (`Desktop`/`Tablet`/`Mobile`/`TV`), `finn-sdk` CLI (scaffolding, validation, signed `.finnapp` packaging, simulator), and CMake/pkg-config packaging.
- **Qt Quick Desktop Shell (`src/shell/`, `finn-shell`)**: `ShellCorona` + `DesktopShell.qml` featuring the 4-pill floating dock, Home Menu with folders and recents, Spotlight search with inline arithmetic, Control Center, receding 3-card Notification stack, workspace Overview, current-user Lock Screen (`unix_chkpwd` over stdin, `PrepareForSuspend`), and first-boot OOBE launch.
- **11 Native Registry Apps + 3 System Surfaces (`apps/`)**: **Settings**, **Finn Files**, **Finn Terminal**, **Finn Notes**, **Finn Store** (Curated, live Flathub API v2, Aurora/Play FDFE + F-Droid, `winget-pkgs` manifests parsed at install time, and local package sideloading), **Finn Viewer**, **Finn Monitor**, **Finn Calculator**, **Finn Archive**, **Finn Capture**, optional **Flourish** (`Qt6::WebEngineQuick`), plus `finn-wallpaper`, `finn-oobe`, and `recovery-mode`.
- **Local Account Management (`src/system/accounts.*`, `tools/finn-accounts`, `apps/settings/ui/AccountsPage.qml`)**: Settings → Users hides service accounts with one shared UID/shell/home filter, shows administrator and standard roles, enables and disables accounts, resets passwords with an optional forced change, creates accounts singly or in bulk with generated passwords, and keeps a deleted account's home directory unless deletion is explicit. Every Settings mutation runs through the root `finn-accounts` helper with argv-only exec, passwords on a pipe, current/primary/last-enabled-admin guards, and rollback of a failed batch.
- **One-Machine Login & Logout (`src/system/login_session.*`, `tools/finn-login-auth.cpp`, `apps/greeter/`, `apps/settings/`)**: a native greeter signs in any enabled local account that has a password and proven state (passwordless or unprovable accounts are neither listed nor signed in); `finn-login-auth` owns PAM, the login marker and the `10-login-user.conf` drop-in, and restarts `finn-session`, `finn-shell` and `finn-wallpaper` as that account. An expired password is changed on the change screen before the session starts; disabled and wrong passwords answer alike; failures are rate-limited in memory. Settings → Users has **Log out…**, which ends the session through `LOGOUT`/`logout-request` and returns to the greeter. One account is signed in at a time: there is no fast switching or concurrent session, and login and logout both clear the compositor's lock state. See `docs/login.md`.
- **A/B OTA Updates & First-Party Repo Tooling (`src/ota/`, `ota/`, `repo/`)**: `finn-update` / `finn_ota` with pure-Python RFC 8032 Ed25519 signing/verification, resumable HTTP Range downloads, `zstd --patch-from` deltas, `systemd-boot` and `GRUB` A/B slot backends, `finn-boot-health.service`, `ota/publish`, and `[finnos]` pacman repository scripts.
- **Multi-Ecosystem Compatibility (`src/compat/`, `src/darwin/`, `src/ohos/`, `src/android/`)**: Native Linux (`.desktop`, Flatpak, AppImage Type 1/2, ELF probe, `.finnapp`), Windows (PE/ICO/MSI/Wine/Proton/Hangover ARM64 WoW64 + `wl_clamp.c`), clean-room macOS partial runtime (`finn-darwin`, including [compiled main nibs and basic storyboard windows](darwin-framework-coverage.md#compiled-main-nibs)), clean-room OpenHarmony 6.1 LTS partial runtime (`finn-ohos`), and clean-room Android 17 compatibility layer (`finn-android`: in-process DEX VM, native framework layer, JNI host-ABI bridge, pre-installed microG provider — no container or system image).
- **Virtualization Guest Integration (`finn-guest-tools`, `src/system/guest_tools.*`)**: Honest hypervisor detection and VMware Tools, VirtualBox Guest Additions (`-nox`), and QEMU Guest Agent integration.

## Next

### 1. Finish wiring the Qt 6 compositor (`finn-comp`)
- Complete `startXwaylandIfEnabled()` so `Xwayland -rootless -noreset` actually starts and publishes `/run/finn/xdisplay`.
- Wire `src/comp/shaders/dual_kawase_blur.frag` into a QML `ShaderEffect` to move backdrop blur off CPU onto the GPU when GL/Vulkan is available (retaining CPU fallback for software rendering).
- Connect `CompositorServer::handleShortcutKey()` to keyboard/event-filter input, handle `SwitchVT2`, and reset `session_locked_` cleanly on unlock.
- Implement or bind native Wayland protocols (`wlr-layer-shell`, `wlr-screencopy`, `wlr-foreign-toplevel-management`, `ext-session-lock-v1`) so `finn-shell`, `grim`, and `finn-capture` no longer rely on `/run/finn/state/` file IPC.
- Route `libinput` device opens through `seatd` rather than direct `::open()`, and add multi-monitor arrangement + mixed per-output HiDPI scaling.

### 2. Complete adaptive `finn-shell` & desktop services integration
- Implement `TabletShell.qml`, `MobileShell.qml`, and `TvShell.qml` (currently empty 6-line `Item` stubs).
- Link `FinnDesktopServices` (`src/system/desktop_services.cpp`) into `finn-shell` so Control Center Bluetooth, MPRIS media, and real Wi-Fi SSID display work in the shell (matching `Settings` and `OOBE`).
- Add an `org.freedesktop.Notifications` D-Bus daemon to `finn-shell` so external apps can post notifications.
- Forward `pageId` in `openSettings(pageId)` so shell actions open the exact Settings pane.

### 3. Privilege boundary (`finnd`) & native app sandbox
- Introduce a minimal root control daemon (`/run/finn/control.sock`, `0660 root:finn-authority`, `SO_PEERCRED`, no TCP, no app launch) for audited sysfs brightness, power, network, and system update operations.
- Run native apps in transient systemd user units or enforced user-namespace/seccomp profiles with enforced `finn-app.json` permissions instead of `linux_sandbox=env-only`.

### 4. Production trust, verified boot & hosted infrastructure
- Provision real GPG/Ed25519 production keys outside git, replace the empty placeholder keyring in `base/pkgbuilds/finnos-keyring/`, and host `repo.finnos.org` + signed OTA channels.
- Add UEFI Secure Boot (Shim/SBAT), `dm-verity`, and TPM2 sealing to `finn-boot` and A/B slots, and verify real-disk A/B power-cycle rollback on target hardware.

### 5. Accessibility, localization, telephony & deeper compatibility
- Enforce `color_filter`, XKB `sticky_keys`/`filter_keys`, `orca` screen reader packaging, `QTranslator` localization bundles, and `ModemManager` telephony for mobile hardware. (`text_scale` is already clamped, persisted, and applied live.)
- Expand `finn-darwin` (storyboard transitions, general Auto Layout, additional AppKit controls, Swift stdlib/SwiftUI, Metal-over-Vulkan, WebKit, CoreData, Security/Keychain), `finn-ohos` (full ArkTS execution and hardware/distributed kits), and `finn-android` (broader modelled framework surface beyond the counted defaults, cross-ABI native translation, SurfaceFlinger-style rendering for Compose/GL apps, multi-activity navigation, runtime permission consent).

### 6. School account network (Stage 3)
- Add the LAN hub that pushes managed accounts to 2–10 FinnOS machines and exports one shared folder, with an offline-first client that can sign in from the last synced bundle. Stage 2's one-machine login is the prerequisite and is shipped.
- Upgrade to a real directory (Samba AD or similar) only if a school outgrows the hub (Stage 4). See `docs/accounts.md` and `docs/login.md`.

## What "done" means

A change is done when:
- `src/comp` contains zero app IDs (`make lint`);
- host tests (`make test`, `make test-unit`, `make lint`, `base/mkfinniso --check`) pass;
- visual changes are verified with actual captures;
- documentation accurately states both what works and what remains missing.
