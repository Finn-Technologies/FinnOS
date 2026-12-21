# Multi-Platform Compatibility Runtimes

FinnOS discovers and launches applications from five ecosystems through `finn-session` (`src/session`) and shared helpers in `src/compat`, plus two clean-room runtimes (`finn-darwin` and `finn-ohos`) and optional apklayer.

---

## 1. Linux Apps (`src/compat`)

- **Sources:** Standard `.desktop` entries, Flatpak (`flathub` remote configured automatically), AppImages (scanned in `~/Applications`, `~/.local/share/finn/appimages`, `/opt`), and Homebrew (`/home/linuxbrew/.linuxbrew`).
- **Diagnostics:** `finn-session` exposes `COMPAT.STATUS` and read-only `COMPAT.PROBE <path>` (ELF architecture, dynamic interpreter, needed shared libraries, and missing library report).
- **App Alternatives:** `assets/app-alternatives.tsv` (510 entries, verified by `tools/check-app-alternatives.py` in `make lint`) maps popular non-native apps to native FinnOS, Linux, or web alternatives in `Store`.
- **Current limit:** `linux_sandbox` is environment-only; full namespace/seccomp sandboxing is not yet implemented.

### GTK applications

The session writes GTK settings, CSS and the color preference for the signed-in user. Native, Flatpak and D-Bus launches leave the [GTK theme override](https://docs.gtk.org/gtk4/running.html#gtk_theme) unset unless explicitly configured. A forced override can leave libadwaita dialogs transparent. To check Pika Backup, open a light document behind it and start the backup setup. The choices for a new or existing repository should be readable on an opaque background.

### X11 applications

After login, the session broker reserves a local display and supplies `DISPLAY` and `XAUTHORITY` to launched programs and D-Bus activation. The first X11 connection starts Xwayland as that user. X11 windows share a resizable Wayland window. The server exits with its last client, and the next connection starts it again. Native Wayland applications can run without opening an X server. Flatpak applications still require X11 access in their own permissions.

The broker links against libXau and uses the image's `xorg-xwayland`, the system's sticky `/tmp/.X11-unix` directory and the user's private runtime directory. Each login gets a fresh local authorization cookie. TCP listening is disabled. Clients on one X display share X11's trust model. Use `FINN_DISABLE_XWAYLAND=1` in the session service to disable automatic activation. The broker leaves an externally supplied display alone.

In `COMPAT.STATUS`, `xwayland_activation=1` means the broker has reserved the display. `xwayland=1` means its server confirmed startup. The status query never starts the server. The broker allows up to 30 seconds for Xwayland to confirm startup while continuing to handle other requests. If startup fails, the broker disconnects waiting clients and logs the cause to `journalctl -u finn-session`. Resolve the error and sign in again. Verify with an X11 client such as `xdpyinfo` from a terminal launched in the session.

---

## 2. Windows Apps (`tools/finn-win`, `src/compat`)

- **Runtime:** Uses Wine / Proton (with DXVK/VKD3D when installed) on `x86_64` and Hangover (`scripts/install-hangover-arm64.sh`) on `aarch64`.
- **Default prefix:** `~/.local/share/finn/wine` (`finn::kWinePrefixRel` — directly here, with no `default/` subdirectory; checked by `tests/test_wine_prefix_path.py`).
- **Wayland helper:** `libfinn_wl_clamp.so` (`src/compat/wl_clamp.c`) clamps Wayland surface sizing quirks for Wine clients.
- **CLI:**
  ```sh
  finn-win status [--json]     # Check Wine/Hangover/DXVK availability and prefix state
  finn-win init                # Initialize ~/.local/share/finn/wine
  finn-win install <file>      # Install .exe or .msi and register shortcuts
  finn-win uninstall <id>      # Remove a registered Windows app
  finn-win detect              # Scan prefix for installed Windows apps
  finn-win diagnose <file>     # Inspect PE architecture, icon, and runtime requirements
  finn-win <path.exe|.msi>     # Run directly
  ```

---

## 3. macOS Apps (`src/darwin` → `finn-darwin` v0.2.0)

Clean-room 64-bit Mach-O / Universal binary loader and runtime built on Qt 6 / Wayland:
- **Implemented:** `LC_DYLD_CHAINED_FIXUPS` & `LC_DYLD_INFO` relocation, `libSystem.B`, `libobjc.A` (ABI v2 + `objc_msgsend.S`), CoreFoundation, Foundation, CoreGraphics, QuartzCore, Swift core ABI, partial AppKit-on-Qt6 bridge, global menu bar IPC (`/run/finn/state/macos-menu-<pid>.tsv`), and `.dmg`/`.pkg`/`.zip`/`.app` installation (`~/.local/share/finn/macos/Applications`).
- **CLI:** `finn-darwin <status | list | diagnose <target> | install <url|path> | uninstall <id> | run [--allow-missing] <target> [args...]>`
- **Current limits:** No Metal GPU shader execution, no full SwiftUI/private Apple frameworks, and no cross-ABI translation (host architecture only).

---

## 4. OpenHarmony Apps (`src/ohos` → `finn-ohos`)

Clean-room OpenHarmony 6.1 LTS (API 23) runtime for `.hap`, `.hsp`, and `.app` packages (`~/.local/share/finn/ohos`):
- **Implemented:** ArkCompiler Panda `.abc` bytecode VM, UIAbility lifecycle, NAPI host bridge, declarative ArkUI-on-Qt6/Wayland bridge.
- **Bridged kits:** `@ohos.hilog`, `UIAbility`, `window`, `router`, `preferences`, `file.fs`, `deviceInfo`, `util`, `bundleManager`, `app`, `curves`, `matrix4`.
- **CLI:** `finn-ohos <status | diagnose <pkg> | install <path|url> | uninstall <bundle> | list | run <target> [--headless]>`
- **Current limits:** `ArkWeb`, `DistributedDataObject`, `Telephony`, `NFC`, `Camera`, `Sensor`, and `MapKit` are not bridged.

---

## 5. Android apps with apklayer

**Install only APKs you trust as much as a Linux program.** By default apps can
access your files and network as your user. Android permissions do not provide
a host security boundary. Upstream sandbox mode is experimental and opt-in.

Full FinnOS images and runtime packages install the setup helper via CMake.
No boot job installs software. On a writable x86_64 Arch installation run

```sh
sudo /usr/local/bin/finn-apklayer-setup --host
finn-apklayer-setup
apklayer setup --check
```

The first command installs the pinned host with pacman (including JDK 25).
Run the second command as the signed-in user. It passes a local runtime to
`apklayer setup --bundle`, using userspace binder without GApps or microG.
The helper checks SHA-256 from the [0.5.22 release](https://github.com/erfanoabdi/apklayer/releases/tag/v0.5.22)
for the host and CPU-specific 0.5.21 runtime. Set FINN_APKLAYER_CACHE to a
directory containing those exact filenames for offline staging. Pacman also
needs its dependencies cached. Existing upstream instances are reused.
Upstream is AGPL-3.0-or-later with separately licensed third-party components.
See [source, notices and redistribution terms](https://github.com/erfanoabdi/apklayer/tree/v0.5.22).
FinnOS does not embed those binaries in its MIT source distribution.

### ARM64 prerequisites

There is no stock ARM64 host installer for this release. The published ARM64
download is the runtime only. Both setup modes reject kernels with page sizes
other than 4096 bytes before downloading anything. Check with `getconf PAGESIZE`.
On a 16 KiB ARM64 development guest, native Android services failed to load.

On a 4 KiB system, use a trusted aarch64 build of the upstream
[Arch package](https://github.com/erfanoabdi/apklayer/blob/v0.5.22/arch/PKGBUILD)
installed through pacman (apklayer 0.5.22-1). Run only the desktop-user step.
The helper checks the package version and ownership of the executable.
It does not install a foreign package or change device permissions.

The signed-in session must have read/write access to a DRM device. The
selected driver also needs to allocate GBM buffers. Some virtual GPUs expose a
render node but cannot allocate these buffers with software rendering.
If setup fails, inspect `apklayer gpus` and the instance's `allocator.log` under
`~/.local/state/apklayer/`. Use a supported GPU or a software device such as
vkms. A working desktop alone does not establish Android graphics support.

### Installing apps

Open a trusted universal APK in Files or use `finn-open "/path/My App.apk"`.
Confirm in Store, then select the installed app in the launcher. Store also
supports removal. For diagnosis use `apklayer list`, `apklayer run PACKAGE`
and `apklayer logs PACKAGE`. Split bundles are unsupported by this flow.
Installed apklayer apps also appear under Store → Installed.
Existing ~/.local/share/finn/android data is untouched and not imported.

Verify two apps concurrently in the signed-in Wayland session. Check two
independent toplevels, focus, resize and close, then remove one and check
launcher refresh. apklayer-shell creates per-app xdg-shell windows. finn-comp
provides xdg-shell and viewporter. DMA-BUF import depends on the Qt graphics
backend and GPU. Upstream also has a shared-memory copy path. Neither path
has been verified on FinnOS hardware.

With upstream 0.5.22, an Android confirmation dialog can hide its buttons
behind the Android navigation bar on desktops with server-side decorations.
This affects the upstream desktop dialog layout. If a prompt is clipped,
maximise it to inspect the requested action. Dismiss it if the controls are
unclear. The native Store package confirmation is separate.

Store lists local Android launchers (including with an absolute
`XDG_DATA_HOME` override). Removing an app dismisses its Store details.
Store does not resolve a local launcher ID into a remote Android install.

### Rust transition

Full `make install` builds prefer the Rust cursor generator when Cargo and
the locked dependencies are cached. `make cursor-themes DESTDIR=/tmp/stage`
tests that path without installing the desktop. Set `CURSOR_BACKEND=rust` to
require Rust or `CURSOR_BACKEND=qt` to use the Qt fallback. The standalone
Qt utility and recovery-only builder remain available. The Rust display
tool uses different arguments, the accounts tool only plans mutations, and
the update verifier does not implement the full OTA updater.

Native Linux builds with rustc 1.74+ default to Rust finn-open. Both
implementations passed APP.OPEN socket parity on x86_64 and ARM64.
Use `-DFINN_RUST_OPEN=OFF` to select C++ explicitly. Cross builds and
hosts without a suitable compiler use C++ by default. The Rust session
broker opens ordinary files, HTTP(S) URLs (including APK links) and installed IDs, but APK installation
and runtime discovery require the production broker. The Rust compositor and
GTK preview apps have no verified end-to-end Store, window and shell parity.
The production session, compositor, apps and privileged tools stay unchanged.
