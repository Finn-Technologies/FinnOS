# FinnOS Architecture

FinnOS is a modular Qt 6 / Wayland desktop operating system designed around strict process isolation, a single source of truth for shared state, and zero hidden daemons.

---

## 1. Boot Chain

1. **Firmware & Bootloader (`src/boot`):**
   - `finn-boot` (`finn-bootx64.efi`, `finn-bootaa64.efi`) is a freestanding C UEFI GOP bootloader with a BLS/UKI parser (`/usr/share/finn/boot/`). The black startup picker draws volume icons and Fixel Display Medium entry names with a selection arrow. The automatic boot timer runs without a visible countdown. To regenerate the printable ASCII glyph atlas from the bundled OTF, run `python3 tools/boot-font.py` with Pillow installed. Firmware text mode uses the firmware font.
   - BIOS systems and 100 MiB Windows-shared ESPs use GRUB (`ota/grub-ab.cfg` for A/B slot switching).
2. **Kernel & Plymouth Splash:**
   - Standard boot entries pass `quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles`.
   - Plymouth renders the 72×72 white Finn mark (`finn::kBootMarkSizePx`) on `#0B0E14` in the initramfs so there is no console flash or cursor blink before the compositor starts.
   - Passing `finn.recovery` boots `finn-recovery.service` (`recovery-mode`) instead of `finn-comp.service`.
3. **Graphical Session Startup:**
   - `seatd` and `finn-comp.service` (`root:finn` on `tty1`) start the Wayland display at `/run/finn/wayland-0` (`0660 root:finn`).
   - `finn-login-auth.service` (`root`) listens on `/run/finn/login.sock` (`0660 root:greeter`).
   - Before OOBE completes (`/var/lib/finn/oobe_complete` absent), the provisioning session starts `finn-oobe` (only on installed systems — never on live/recovery media; governed by `finn::should_run_oobe_on_boot()` in `src/common/paths.hpp`).
   - After OOBE completes, `finn-greeter.service` (`greeter:greeter`, `Alias=display-manager.service`) presents the login screen. On successful PAM auth, `finn-login-auth` writes the two-line tmpfs login marker `/run/finn/login-user` and starts the signed-in user's `finn-session`, `finn-shell`, and `finn-wallpaper`.

---

## 2. Core Subsystems

### Compositor (`src/comp` → `finn-comp`)
- Built on Qt 6 `QWaylandQuickCompositor` with a pure C++20 core (`finncomp_core`: `SceneLayer`, `WorkspaceModel`, `InputRouter`, `PointerMorphController`, `SnapLayout`).
- **Zero app IDs:** `src/comp` never hardcodes or inspects first-party app IDs (`make lint` enforces this).
- **8-Layer `SceneLayer` stack (`src/comp/core/scene_stack.hpp`, 1000 Z-slots per layer):**
  ```
  Background (0) → LayerBackground (1) → LayerBottom (2) → Toplevels (3)
    → LayerTop (4) → Fullscreen (5) → LayerOverlay (6) → SessionLock (7)
  ```
- **Wayland protocols:** `xdg-shell`, `xdg-decoration-v1`, `text-input-v3`, `viewporter`, `wp_fractional_scale_v1`, `zwp_pointer_gestures_v1`, and `finn_desktop_v1` (`src/protocol/finn-desktop-v1.xml`, used by `finn-mcp`).
- Runs on `QT_QPA_PLATFORM=eglfs` (`eglfs_kms`) with `LIBSEAT_BACKEND=seatd`; `vm/deploy.sh` configures a `linuxfb` software fallback when a QEMU virtio-gpu lacks virgl.

### Session Broker (`src/session` → `finn-session`)
- Runs as the **signed-in user** (no root privileges) on `$XDG_RUNTIME_DIR/finn/session.sock` (`0600`), authenticates callers with `SO_PEERCRED`, and launches programs via `posix_spawnp`.
- Aggregates installed applications from `assets/apps.registry` (`/usr/share/finn/apps.registry`), `/var/lib/finn/installed`, `.desktop` files, Flatpak, AppImages (`~/Applications`, `~/.local/share/finn/appimages`, `/opt`), Homebrew (`/home/linuxbrew/.linuxbrew`), Windows/Wine, macOS (`finn-darwin`), OpenHarmony (`finn-ohos`), and Android (`apklayer`), with a 250 ms stat cache.
- Syncs GTK 3/4 theme settings, dconf window-button layout, Chromium `custom_chrome_frame`, and D-Bus activation environment.
- **Line-oriented protocol (4096-byte line cap):**
  - `PING` → `OK pong`
  - `QUIT` → `OK bye`
  - `APP.LIST` → `OK count=<N>` followed by `<N>` pipe-delimited lines (`id|installed|name|icon|source|category|note`)
  - `APP.LAUNCH <id>[\t<arg>]` → `OK launched`
  - `APP.OPEN <path-or-url>` → `OK opened`
  - `APP.UNINSTALL <id>` → removes supported app types
  - `COMPAT.STATUS` / `COMPAT.PROBE <path>` → read-only runtime and ELF diagnostics
  - `WIN.RUN <exe>[|<prefix>]` → launches Windows executable via Wine
  - `LOGOUT` → atomically writes `/run/finn/state/logout-request` and exits
  - `POWER.ACTION <reboot|poweroff|suspend>` → invokes `systemctl --no-ask-password` (fallback `loginctl`)

### System UI (`src/shell` → `finn-shell`)
- Adaptive Qt Quick overlay (`ShellCorona`, `AppCatalogModel`, `NotificationListModel`, search, dock, top bar, lock screen, OOBE flow).
- Uses `QWindow::setMask()` to pass pointer events through transparent regions to application windows underneath.
- Polls `/run/finn/state/macos-menu-<pid>.tsv` to display active `finn-darwin` application menus in the top bar.
- Lock screen verifies passwords via `unix_chkpwd` and coordinates lock/unlock state through `/run/finn/state/{lock-request,session-lock,unlock}`.

### Notifications (`src/shell/core/notification_*`)
`finn-shell` serves `org.freedesktop.Notifications` (spec 1.2) on the **session bus** only. It already runs as the signed-in user and owns the notification model, so there is no new daemon, socket, or privilege: the session bus admits only that UID, and nothing is exported on the system bus. If another daemon owns the name, `finn-shell` logs a warning and keeps serving its own notifications.

| Piece | Role |
| :--- | :--- |
| `NotificationListModel` | Single model for the top-right stack and the Notification Center. Owns ids, replacement, expiry, the 6-item cap, and `closed(id, reason)`. |
| `NotificationService` | Maps the D-Bus methods onto the model and sanitises untrusted input. |
| `NotificationsAdaptor` | Thin `QDBusAbstractAdaptor` exporting `/org/freedesktop/Notifications`. |

- **Notify:** `replaces_id` replaces a live notification in place (same id and position, age and expiry restart); an unknown id gets a fresh one, so a client never picks an id. `expire_timeout` `0` never expires, `-1` is the 5 s default, and a `critical` urgency with `-1` never expires.
- **Close reasons** reported through `NotificationClosed`: `1` expired, `2` dismissed in the shell UI (including Clear all), `3` `CloseNotification`, `4` evicted by the cap. `CloseNotification` for an unknown id is a no-op.
- **Capabilities:** only `body`. Actions are accepted and ignored, `ActionInvoked` is never emitted, and markup is reduced to text (`<b> <i> <u> <a> <img> <br>` stripped, entities decoded).
- **Bounds:** app name 64, summary 160, body 600 characters. Icons must be plain theme names; paths, URLs, and `..` fall back to the `desktop-entry` hint and then `info`, so a client cannot make the shell load a file or a remote image.
- The age label (`now`, `5m`, `3h`, `2d`) refreshes every 30 s while notifications are shown.

### System Services, Login & Accounts (`src/system`, `tools/`)
- `src/system`: `sys_files` (`/proc`, `/sys`, settings), `desktop_services` (D-Bus probes for NetworkManager, BlueZ, PipeWire/WirePlumber, MPRIS, backlight), `accounts`, `login_session`, `display_modes`, `guest_tools`.
- `finn-login-auth` (`/usr/local/libexec/finn-login-auth`): root PAM daemon on `/run/finn/login.sock` (`LIST`, `AUTH`, `CHPASS`, `POWER`).
- `finn-accounts` (`/usr/local/libexec/finn-accounts`): root local-account helper (no shell invocation; `list`, `create`, `import`, `set-role`, `set-enabled`, `passwd`, `delete`).
- `finn-oobe-apply` (`/usr/local/libexec/finn-oobe-apply`): one-shot root provisioning helper that permanently disables itself and removes `/etc/sudoers.d/finn-oobe` after writing `/var/lib/finn/oobe_complete`.

---

## 3. Shared Paths & Single Sources of Truth

All paths shared by two or more modules live in `src/common/paths.hpp`:

| Path | Mode / Owner | Purpose |
| :--- | :--- | :--- |
| `/run/finn/wayland-0` | `0660 root:finn` | Wayland display socket |
| `/run/finn/state/` | `0775 root:finn` | Compositor/shell coordination (`lock-request`, `unlock`, `session-lock`, `logout-request`, `windows.tsv`, `dock-targets.tsv`, `capture-request`, `macos-menu-*.tsv`) |
| `/run/finn/login.sock` | `0660 root:greeter` | PAM login socket (`finn-login-auth`) |
| `/run/finn/login-user` | tmpfs, root-written | Active logged-in user marker (cleared on reboot) |
| `$XDG_RUNTIME_DIR/finn/session.sock` | `0600` user | `finn-session` broker socket |
| `/usr/share/finn/apps.registry` | `0644` | Shipped first-party app catalogue |
| `/var/lib/finn/{installed,settings,oobe_complete,primary_user}` | system state | Installed app IDs, system defaults, OOBE & primary user markers |
| `~/.config/finn/{settings,locale.conf,oobe_complete}` | user config | Live-watched user theme/settings and locale |
| `~/.local/share/finn/{wine,macos,ohos,apps,wallpapers}` | user data | Compatibility prefixes and user app data |

Design tokens live in `ui/_tokens.fui` and compile to `src/ui/generated_tokens.hpp` via `tools/tokens.py`.

---

## 4. Security Boundaries

- **No `finnd` daemon and no TCP listeners.** All local IPC uses UNIX domain sockets (`SO_PEERCRED` / `wl_client_get_credentials`) or tmpfs state files.
- **Root is minimized:** only `finn-comp` (DRM/input), `finn-login-auth` (PAM), `finn-accounts` (user management), `finn-oobe-apply` (one-shot setup), and `finn-update` (block-slot writes) require root.
- **Live vs. installed separation:** `base/airootfs` is the live medium; `base/installed` carries installed-system branding; OOBE never runs on live or recovery boots.

---

## 5. What Is Not Here Yet

These gaps are intentional, documented truths of the current `0.0.3` codebase:

- **Compositor & display:**
  - XWayland launcher does not yet start XWayland automatically (`startXwaylandIfEnabled` does not invoke `start()`).
  - GPU Dual-Kawase backdrop blur (`blur_glass: 35`) is not yet wired to the live compositor pipeline; current glass uses three quarter-resolution CPU blur passes with SDF rendering (`backdrop_item.cpp`, `liquid_glass.hpp`).
  - Native `wlr-layer-shell` / `ext-session-lock-v1` Wayland protocols are not implemented; shell coordination uses `/run/finn/state/` files.
  - Multi-monitor arrangement, mixed per-output HiDPI, global shortcut routing, and `seatd`-mediated libinput open are incomplete.
- **Shell & desktop services:**
  - `TabletShell`, `MobileShell`, and `TvShell` are minimal stubs.
  - The notification service is plain-text only: no actions, no inline images, no sounds, and no history once a notification closes (see [Notifications](#notifications)).
  - Single active graphical user at a time (no fast user switching).
- **Security & sandboxing:**
  - User applications currently run unsandboxed as the signed-in user (`linux_sandbox` is environment-only).
  - [Owner-signed Secure Boot](secure-boot.md) is experimental on x86_64 UEFI with a separate USB builder and a clean GPT install. The default ISO remains unsigned. There is no `dm-verity` or TPM2 attestation.
  - No live public `repo.finnos.org` host yet (`finnos-keyring` uses placeholder keys until release hosting is provisioned).
- **Accessibility, telephony, i18n & AI:**
  - `color_filter`, `sticky_keys`, `filter_keys`, `orca` screen reader, and `ModemManager`/cellular telephony are not implemented.
  - Localization covers English, Turkish (`tr.json`), and partial German (`de.json`).
  - [DeepSystem](deepsystem.md) starts CoreAI on demand. No model weights are bundled.

### Floating window frames

Floating Wayland windows use the shared large corner radius. The compositor
clips the frame after translating client shadow margins into the visible
window geometry. Maximized and fullscreen clients settle on square edges.
The compositor animates the frame from its current position and requests the
final client size once. All four edges follow a single curve
that peaks in speed a quarter of the way through and settles over 440 ms
when expanding or 400 ms when restoring. The live surface stays attached.
Qt advances motion with the output frames and scales the painted layers
together to avoid per-frame texture allocations. Reduced motion skips
the animation. Late configure acknowledgements cannot reverse a newer request. Leaving
fullscreen restores the previous floating, maximized or snapped layout.
Clients negotiating server decorations get a 44 dp header with the same
8 dp vertical and 10 dp right inset used by FinnUI window controls. Clients
that supply their own decorations retain their controls and input regions.

A single translucent header tint reveals the live compositor backdrop.
FinnUI uses translucent desktop surfaces and a lighter sidebar tint. Opaque
client content, including web pages, keeps its original opacity.
