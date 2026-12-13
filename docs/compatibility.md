# Multi-Platform Compatibility Runtimes

FinnOS discovers and launches applications from five ecosystems through `finn-session` (`src/session`) and shared helpers in `src/compat`, plus three clean-room native runtimes (`finn-darwin`, `finn-ohos`, `finn-android`). Every runtime reports its exact capabilities and gaps honestly via `<tool> status` and `<tool> diagnose`.

---

## 1. Linux Apps (`src/compat`)

- **Sources:** Standard `.desktop` entries, Flatpak (`flathub` remote configured automatically), AppImages (scanned in `~/Applications`, `~/.local/share/finn/appimages`, `/opt`), and Homebrew (`/home/linuxbrew/.linuxbrew`).
- **Diagnostics:** `finn-session` exposes `COMPAT.STATUS` and read-only `COMPAT.PROBE <path>` (ELF architecture, dynamic interpreter, needed shared libraries, and missing library report).
- **App Alternatives:** `assets/app-alternatives.tsv` (510 entries, verified by `tools/check-app-alternatives.py` in `make lint`) maps popular non-native apps to native FinnOS, Linux, or web alternatives in `Store`.
- **Current limit:** `linux_sandbox` is environment-only; full namespace/seccomp sandboxing is not yet implemented.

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

## 5. Android Apps (`src/android` → `finn-android`)

Clean-room Android 17 APK runtime and installer (`~/.local/share/finn/android`) with no container, no Waydroid, and no binder kernel module:
- **Implemented:** Native zlib APK reader, binary AXML manifest/layout parser, `resources.arsc`, APK signature verification, Dalvik DEX VM, host-ABI JNI loader, built-in microG provider (`Gms`/`Gsf`), and Qt 6 / Wayland UI bridge.
- **CLI:** `finn-android <status | self-test | diagnose <apk> | install <local.apk> | uninstall <pkg> | list | run <target> [--headless] | microg [ensure|status|trust <pkg>]>`
- **Current limits:** Host-ABI native `.so` libraries only (no cross-ABI translation), local `.apk` files only (remote URLs are rejected), and unmodelled framework APIs return safe defaults that are counted in diagnostic reports.
