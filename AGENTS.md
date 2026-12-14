# AGENTS.md — AI Agent Guide for FinnOS

This file is the single entry point for every AI coding agent working on FinnOS. Read this file first. You do not need to read five other documents before making a targeted change; follow links under [Documentation Map](#documentation-map) only when touching that subsystem.

---

## 1. Environment Detection & OS Interaction (MCP First)

The **default way to inspect, test, and operate a live FinnOS desktop** is the built-in MCP server, **`finn-mcp`** (`/usr/local/bin/finn-mcp`). It speaks JSON-RPC 2.0 over stdio, connects to `finn-comp` via the `finn_desktop_v1` Wayland extension and to `finn-session` via its UNIX socket, and requires no background daemon, network listener, or API key.

Before building or verifying a change, determine where you are running:

### Case A: Running natively on FinnOS (`/etc/os-release` has `ID=finnos`)
- Build, install, and test directly on this machine (`make`, `sudo make install`, `make lint`, `make test`, `make test-unit`).
- Connect MCP clients directly to `/usr/local/bin/finn-mcp` over stdio (no SSH).

### Case B: Running on macOS, Windows, or another Linux host (VM workflow)
The host is an editor; **a FinnOS Linux VM is the build and verification machine** (it has DRM/KMS, Qt 6 Wayland, `wayland-scanner`, `libpam`, and `finn-mcp`).

1. **Discover whether a FinnOS VM is already configured and running:**
   - Check `FINN_HOST` / `FINN_SSH_OPTS` (default target in `Makefile` and `vm/deploy.sh` is `finn@10.211.55.6`).
   - On Apple Silicon macOS, check Lima: `limactl list`. If `finnos` exists and is `Stopped`, start it with `limactl start --tty=false finnos`. Its SSH config lives at `$(limactl list --format '{{.Dir}}' finnos)/ssh.config` (host `lima-finnos`).
   - On x86_64 macOS / Windows / Linux, check whether a VMware Fusion/Workstation or QEMU VM is reachable over SSH (`ssh -o BatchMode=yes -o ConnectTimeout=3 <user>@<host> true`).
2. **Connect to the VM over SSH and use `finn-mcp`:**
   - Deploy and build: `FINN_HOST=<user>@<host> [FINN_SSH_OPTS="..."] vm/deploy.sh`
   - Run MCP over SSH (one persistent stdio session, non-interactive `BatchMode=yes`, clean stdout):
     ```json
     {
       "mcpServers": {
         "finnos": {
           "command": "ssh",
           "args": ["-T", "-o", "BatchMode=yes", "finn@10.211.55.6", "/usr/local/bin/finn-mcp"]
         }
       }
     }
     ```
     For a Lima VM, add `"-F", "<lima-instance-dir>/ssh.config"` before `"lima-finnos"`.
   - Use `desktop_state`, `screenshot`, `list_apps`, `launch_app`, and `desktop_actions` to verify live UI changes.
3. **If no VM is installed, running, or known to you:**
   - **Do not assume a VM is running and do not invent an IP.**
   - Tell the user clearly that no reachable FinnOS VM was detected, and offer the exact setup command:
     - Apple Silicon macOS: `vm/dev.sh` (requires `brew install lima qemu`; starts, deploys, and watches).
     - x86_64 VMware Workstation/Fusion: `vm/create-dev-vm.sh [vm-name] [finnos.iso]`.
     - Or ask for the VM's SSH `user@host` (`FINN_HOST`).
   - Still run every host-runnable check locally (`make lint`, `make test`, `make test-unit` where supported) and explicitly state in your report that live VM / DRM / UI verification could not run.

For full MCP schemas, coordinate scaling, batch limits, and VM setup details, see [docs/mcp-and-vm.md](docs/mcp-and-vm.md).

---

## 2. Non-Negotiable Engineering Rules

1. **Never fake a capability.**
   A missing value is absent, not a fabricated default. A disabled control refuses input. A missing font, icon, hardware device, or runtime is reported as missing. If a feature is unimplemented or unverified, say so in code, docs, and replies.
2. **The compositor never knows app IDs.**
   `src/comp` must contain zero first-party app IDs (`settings`, `files`, `terminal`, etc.). An app is a Wayland client with an `xdg_toplevel`; `assets/apps.registry` names it; `finn-session` launches it. Enforced by `make lint`.
3. **One source of truth for paths, tokens, and units.**
   - Shared filesystem paths and socket names live exclusively in `src/common/paths.hpp`.
   - Palette and design tokens live in `ui/_tokens.fui`. Regenerate `src/ui/generated_tokens.hpp` with `python3 tools/tokens.py ui/_tokens.fui src/ui/generated_tokens.hpp` — never hand-edit the generated header. Enforced by `make lint`.
   - Systemd units in `base/` and `base/airootfs/etc/systemd/system/` plus `base/finn-tmpfiles.conf` must match verbatim. Enforced by `base/mkfinniso --check`.
4. **Strict authority boundaries.**
   - `finn-comp` runs as `root:finn` on `tty1` (`LIBSEAT_BACKEND=seatd`) with display socket `/run/finn/wayland-0` (`0660 root:finn`).
   - `finn-login-auth` runs as `root` on `/run/finn/login.sock` (`0660 root:greeter`) for PAM login only.
   - `finn-session` runs as the **signed-in user** on `$XDG_RUNTIME_DIR/finn/session.sock` (`0600`), verifies `SO_PEERCRED`, and spawns apps with `posix_spawnp`. It has no root authority. There is no `finnd` daemon and no TCP listener.
   - `finn-mcp` runs as the signed-in user; `finn-comp` verifies the Wayland peer UID against `/run/finn/login-user` and refuses root, other users, locked sessions, or pending logouts.
5. **Single Z-order stack & click-through masks.**
   All compositor Z-ordering uses the 8-layer `SceneLayer` enum in `src/comp/core/scene_stack.hpp`:
   `Background → LayerBackground → LayerBottom → Toplevels → LayerTop → Fullscreen → LayerOverlay → SessionLock`.
   `finn-shell` is a fullscreen overlay that uses `QWindow::setMask()` to pass clicks through to apps — a missing mask blocks all pointer input.
6. **Line-oriented internal IPC.**
   `finn-session` and `finn-login-auth` use line-oriented text protocols. JSON belongs only at external boundaries (MCP, Flathub, OTA manifests, `finn-emulator report`, `--json` CLI flags). Read-only verbs must never have side effects.
7. **Live theme updates.**
   `finn-comp`, `libfinnui`, `libfinnui_qml`, and `libfinnplatformtheme` watch `/var/lib/finn/settings` and `~/.config/finn/settings` for live dark/light, accent, and reduced-motion changes. Never require a session restart for theme changes.
8. **Keep inference opt-in.**
   DeepSystem starts CoreAI only on request. No weights ship in the image. See [DeepSystem](docs/deepsystem.md).
9. **Branding and naming hygiene.**
   Follow [NAMING.md](NAMING.md) (plain-noun app names like `Settings` and `Files`, never `Finn Settings`). Never introduce upstream distribution branding into user-visible strings or docs; `tools/check-branding.sh` (via `make lint`) enforces this.
10. **Keep docs synchronized with code.**
    When you change behavior, update the relevant doc in the same commit. Comments in code explain *why*, never *what*.

---

## 3. Repository Layout

| Path | Role |
| :--- | :--- |
| `src/boot` | `finn-boot`: freestanding UEFI GOP bootloader (`x86_64`, `aarch64`), BLS/UKI parser |
| `src/comp` | `finn-comp`: Qt 6 `QWaylandQuickCompositor`, `SceneLayer`, workspaces, input, `finn_desktop_v1` |
| `src/session` | `finn-session`: unified `AppRegistry`, `SO_PEERCRED` launch broker, `SessionClient` |
| `src/shell` | `finn-shell`: adaptive Qt Quick System UI (desktop/tablet/mobile/TV shells, lock screen, OOBE, search) |
| `src/ui` | `libfinnui` & `libfinnui_qml` (`FinnSDK`, `FinnUI 1.0` QML controls, theme/tokens, springs, i18n) |
| `src/qtplugin` | `libfinnplatformtheme.so` & `libfinnstyle.so` (Qt 6 platform theme and style plugins) |
| `src/system` | `sys_files`, `desktop_services` (D-Bus/NM/BlueZ/PipeWire), `accounts`, `login_session`, `display_modes`, `guest_tools` |
| `src/recovery` | Pure C++20 zero-Qt recovery & dual-boot planner with SHA-512 verification |
| `src/ota` | `finn-update` & `finn_ota`: Ed25519 A/B OTA updater, HTTP Range resume, zstd deltas |
| `src/compat` | Linux (`.desktop`/Flatpak/AppImage/ELF/sandbox), Windows (PE/MSI/Wine/`wl_clamp`), runtime bridges |
| `src/darwin` | `finn-darwin`: clean-room 64-bit Mach-O loader, ObjC/Foundation/AppKit-on-Qt6 runtime |
| `src/ohos` | `finn-ohos`: clean-room OpenHarmony 6.1 LTS (`.hap`/`.hsp`/`.app`, Panda VM, ArkUI-on-Qt6, NAPI) |
| `src/android` | `finn-android`: clean-room Android 17 APK/AXML/DEX runtime & microG provider |
| `src/common` | `paths.hpp` (shared paths/IPC names) and `liquid_glass.hpp` (CPU SDF glass renderer) |
| `src/protocol` | Custom Wayland protocol XML (`finn-desktop-v1.xml`) |
| `apps/` | 12 registry apps (`deepsystem`, `settings`, `files`, `terminal`, `notes`, `store`, `viewer`, `monitor`, `calculator`, `archive`, `capture`, `flourish`) + 4 system apps (`greeter`, `oobe`, `recovery-mode`, `wallpaper`) |
| `tools/` | `finn-mcp`, `finn-sdk`, `finn-emulator`, `finn-win`, `finn-display`, `finn-open`, `finn-cursors`, `finn-accounts`, `finn-login-auth`, `finn-guest-tools`, `finn-apple-wifi`, `finn-wifi-join`, `finn-proxy`, `finn-vpn`, `finn-growfs`, `finn-oobe-apply`, `tokens.py`, `check-branding.sh` |
| `ui/_tokens.fui` | Single source of truth for palette, spacing, radii, typography, and motion tokens |
| `assets/` | `apps.registry`, `app-alternatives.tsv`, fonts (`Fixel Display`), icons, pointers, 3D models, wallpapers, MIME/GTK themes |
| `base/` | ISO builder (`mkfinniso`), systemd units, Plymouth theme, package lists, PKGBUILDs, `setup.sh` |
| `vm/` | Dev VM scripts (`deploy.sh`, `lima-setup.sh`, `create-dev-vm.sh`, `shot.sh`, `test-boot.sh`), offline installer (`finn-install.sh`, `finn-chroot.sh`) |
| `ota/` | OTA `keygen`, `publish`, `build-slot-image`, `grub-ab.cfg`, `verify-ab-linux.sh` |
| `repo/` | First-party `[finnos]` pacman repository signing and publishing scripts |
| `sdk/` | `finn-app.schema.json`, app template, SDK host tests |
| `tests/` | Host Python test suite (`make test`) and C++20 ASan/UBSan unit tests (`tests/unit`, `make test-unit`) |

---

## 4. Essential Commands

```sh
# Build (on Linux / FinnOS VM)
make                 # Full build: session, compositor, Qt6 plugins, FinnUI, shell, apps, tools
make boot            # UEFI bootloader (finn-bootx64.efi, finn-bootaa64.efi)
make darwin          # finn-darwin macOS compatibility runtime
make ohos            # finn-ohos OpenHarmony compatibility runtime
make android         # finn-android Android compatibility runtime
make login-auth      # PAM login daemon (requires libpam)

# Verify (host-runnable without a display)
make lint            # Diff hygiene, stale token check, zero app IDs in src/comp, branding & alternatives check
make test            # Python test suite (base, OOBE, OTA, recovery, Wi-Fi, release, MCP, UI wiring)
make test-unit       # C++20 unit tests under ASan/UBSan
make bench           # Host-only shell shadow blur microbenchmark

# VM Dev Loop (from macOS / Windows / Linux host)
vm/dev.sh            # Apple Silicon macOS: start VM, deploy, and watch source edits
vm/lima-setup.sh     # Create/upgrade Lima VM and deploy once
vm/deploy.sh         # Sync repo to VM, build, install, restart session
vm/shot.sh out.png   # Capture VM desktop screenshot (fallback when not using finn-mcp)
```

---

## 5. Documentation Map

| Topic | File |
| :--- | :--- |
| Overview & quickstart | [README.md](README.md) |
| **MCP server & VM workflow** | [docs/mcp-and-vm.md](docs/mcp-and-vm.md) |
| Architecture, IPC, security & what is not here yet | [docs/architecture.md](docs/architecture.md) |
| Apps, FinnUI, design tokens & SDK | [docs/apps-and-sdk.md](docs/apps-and-sdk.md) |
| Compatibility runtimes (Linux, Windows, macOS, OHOS, Android) | [docs/compatibility.md](docs/compatibility.md) |
| Hardware support & verification status | [docs/hardware.md](docs/hardware.md) |
| Networking, Wi-Fi, proxy & VPN | [docs/networking.md](docs/networking.md) |
| Apple iMac Broadcom Wi-Fi (opt-in) | [docs/apple-wifi-broadcom-wl.md](docs/apple-wifi-broadcom-wl.md) |
| Intel MacBook & Touch Bar support | [docs/macbook-support.md](docs/macbook-support.md) |
| Apple Silicon (M1–M4 & MacBook Neo) | [docs/apple-silicon.md](docs/apple-silicon.md) |
| A/B OTA updates & publishing | [docs/ota.md](docs/ota.md) |
| Package repository (`[finnos]`) | [docs/repo.md](docs/repo.md) |
| Testing & verification matrix | [docs/testing.md](docs/testing.md) |
| Naming & brand rules | [NAMING.md](NAMING.md) |
| Contributor workflow | [CONTRIBUTING.md](CONTRIBUTING.md) |
| Base image & ISO details | [base/README.md](base/README.md) |
| VM & hypervisor reference | [vm/README.md](vm/README.md) |
| Repo tooling reference | [repo/README.md](repo/README.md) |
