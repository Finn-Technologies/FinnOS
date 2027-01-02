# Changelog

All notable user-visible changes to FinnOS are recorded here. For granular commit history prior to `0.0.3`, inspect `git log`.

---

## [0.0.3] — Current

### Highlights
- x86_64 installers and installed systems now include Intel and AMD processor updates in the early boot image, including on owner-signed media.
- Signing out of a second, short-lived session no longer takes down the desktop's audio, session bus and application launcher.
- The boot health check waits for setup or sign-in before starting its 60-second deadline. Time spent at the greeter leaves a trial update pending.
- Fresh offline installations keep NetworkManager in charge at first boot. This prevents a second network service waiting two minutes for links it does not manage.
- The background update check creates its state directory on a fresh installation before entering its sandbox.
- First setup starts the new account's background services, including the session bus and audio, and retires the temporary account's background manager.
- Choosing Turkish Q during first setup keeps the Turkish Q console map selected by the installer.
- First-boot setup reloads the new account's session configuration before restarting the desktop. If the reload or restart request fails, setup remains available for another attempt.
- Recovery identifies drives by device path and capacity. Disk Utility asks before changing partitions or formatting data and keeps the live medium and read-only drives out of the writable choices.
- Standard installation media restore the live serial installer on ttyS0 and ttyAMA0. Unattended installs start once on tty1.
- Owner-signed Recovery shows the supported single-system GPT installation, its 1 GiB EFI partition and the signed UEFI boot path. Keep the signed USB for diagnostics.
- Recovery applies Turkish Q and other keyboard layouts to text fields and Terminal. Use Ctrl+Alt+K from the hub to choose a layout and Ctrl+Alt+T to toggle Terminal. Exiting the shell starts a fresh session.
- Recovery and the live installer keep touchpads, mice and pointing sticks available to Qt on standard and owner-signed media.
- **[Intel T2 MacBooks](docs/apple-t2.md)** have an experimental x86_64 installer profile with early keyboard and trackpad drivers, model-specific audio profiles and a local Wi-Fi and Bluetooth firmware importer. Physical testing is pending.
- **MCP Desktop Automation (`finn-mcp`):** Native JSON-RPC 2.0 stdio MCP server backed by the `finn_desktop_v1` Wayland extension (`desktop_state`, `screenshot`, `list_apps`, `launch_app`, `desktop_actions`) for both native FinnOS and remote SSH VM workflows.
- **Stage 2 Login & Local Accounts:** `finn-greeter` + `finn-login-auth` (PAM over `/run/finn/login.sock`), `finn-accounts` root helper, and per-user `finn-session` isolation.
- **Unified Qt 6 Stack:** `finn-comp` (`QWaylandQuickCompositor`, 8-layer `SceneLayer`, workspaces, snap layouts, fractional scaling), `finn-shell` (adaptive Qt Quick System UI), `libfinnui` / `FinnUI 1.0` QML controls, and `libfinnplatformtheme` / `libfinnstyle`.
- The backdrop blur now moves and fades with Home, Search, Quick Settings, Notifications and Overview. It stays aligned when you change display scale with a panel open.
- **Twelve First-Party Apps:** `DeepSystem`, `Settings`, `Files`, `Terminal`, `Notes`, `Store`, `Viewer`, `Monitor`, `Calculator`, `Archive`, `Capture`, and `Flourish`.
- **DeepSystem** keeps earlier replies available after local commands and workspace previews. The commands and previews stay out of requests to CoreAI and API providers. Chat follows the latest reply as text arrives or the window resizes. Scroll up to hold your place.
- DeepSystem has a provider preset for AI API (aiapi.network).
- **Multi-Platform Compatibility:** Linux (`.desktop`, Flatpak, AppImage, ELF probe), Windows (`finn-win`, Wine/Hangover, MSI), macOS (`finn-darwin` Mach-O/ObjC/AppKit-on-Qt6), OpenHarmony (`finn-ohos` Panda VM/ArkUI-on-Qt6), and Android (`finn-android` APK/AXML/DEX/microG).
- **Networking & Hardware:** NetworkManager settings, `finn-wifi-join` (WPA2/WPA3/Enterprise/hidden), `finn-proxy`, `finn-vpn` (WireGuard/VPN), and opt-in `finn-apple-wifi` (`b43` / `broadcom-wl`).
- **[Apple Silicon](docs/apple-silicon.md)** development builds now include M5 and M6 profiles, keyboard backlight controls, Caps Lock indicator updates and trackpad gestures. Lock-screen Touch ID is off by default. These changes still need testing on physical Macs. The installer blocks the M6 iMac (J833ct) because its device tree lacks internal storage support.
- **A/B OTA & Recovery:** `finn-update` (Ed25519 signatures, HTTP Range resume, zstd deltas, systemd-boot/GRUB rollback), `recovery-mode` offline installer, and `finn-boot` freestanding UEFI GOP bootloader (`x86_64`, `aarch64`).
- **Documentation Overhaul:** Replaced fragmented legacy markdown files with a concise, zero-repetition, AI-agent-ready documentation suite centered on `AGENTS.md` and `docs/mcp-and-vm.md`.
