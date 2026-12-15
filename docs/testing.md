# Testing & Verification

A compositor, shell, or app change that compiles is not proven to work. Run the static suites on every change, and verify live desktop behavior via **`finn-mcp`** whenever touching visual or runtime code.

---

## 1. Automated Suites

| Command | Scope | Runs Without Display? |
| :--- | :--- | :---: |
| `make lint` | `git diff --check`, `ui/_tokens.fui` → `src/ui/generated_tokens.hpp` freshness, zero app IDs in `src/comp`, `tools/check-branding.sh`, `tools/check-app-alternatives.py`, Python bytecode compile check | Yes (macOS & Linux) |
| `make test` | Host Python suite (`tests/test_*.py`): base wiring, OOBE, OTA, offline recovery installer, Apple Wi-Fi, Wi-Fi join, proxy, VPN, accounts, login/greeter, lock screen, MCP, store/settings UI wiring, icons, release workflows, UEFI boot harness | Yes (note: `test_ota.py` E2E tests require Linux `zstd` + OpenSSL Ed25519) |
| `make test-unit` | C++20 unit tests (`tests/unit`) under AddressSanitizer + UndefinedBehaviorSanitizer (`app_registry`, `animation`, `spring`, `compositor`, `display_modes`, `session_client`, `search`, `compat`, `windows_modules`, `darwin`, `ohos`, `android`, `sys_files`, `oobe`, `recovery`, `bootloader`, `store`, `shell_dock`, `catalog_watch`, and, where Qt6 D-Bus is installed, `notifications`, which also round-trips a real session bus when `dbus-run-session` is available and prints when it skips that step) | Yes (Linux / macOS with C++20 toolchain) |
| `make bench` | Host-only CPU shell shadow blur microbenchmark (`bench/blur_bench.cpp`, no Qt required) | Yes |
| `base/mkfinniso --check` | Verifies systemd unit parity between `base/` and `base/airootfs/etc/systemd/system/` plus image wiring | Yes (Linux) |
| `sudo ota/verify-ab-linux.sh` | Loopback ext4 A/B OTA update, zstd delta, Ed25519 tamper rejection, and boot-tries rollback (runs in GitHub CI) | Yes (Linux root) |
| `python3 -m unittest discover -s tests -p test_arm64_picker.py` | Forces the fallback COFF linker and checks the ARM64 EFI picker framebuffer before the kernel starts. This cannot verify physical input devices. | Yes (AArch64 QEMU and EDK2) |
| `vm/test-boot.sh finnos.iso` | Boots an `x86_64` ISO under QEMU and waits for systemd userspace on `ttyS0` | Yes (QEMU) |

On Linux, `make test-unit` also runs the [DeepSystem tests](deepsystem.md#host-verification)
when CMake and Python 3 are installed and `pkg-config` can find Qt 6 Test,
Network and Widgets. Qt Quick Test adds an offscreen transcript check.
Local inference requires an explicit `FINN_TEST_GGUF` path.
With `build/tools/finn-mcp` present, `make test` also verifies that the
text-only workspace snapshot rejects a screenshot request.

---

## 2. Live Desktop Verification (`finn-mcp`)

For compositor, shell, Qt plugin, or app UI changes:
1. Deploy to your FinnOS VM (`vm/deploy.sh`) or install locally on native FinnOS (`sudo make install`).
2. Connect via `finn-mcp` (natively or over SSH; see [mcp-and-vm.md](mcp-and-vm.md)).
3. Inspect window layout with `desktop_state`, launch the target app with `launch_app`, exercise controls with `desktop_actions`, and inspect rendered pixels with `screenshot` (or `vm/shot.sh out.png`).

If no running FinnOS VM or display is available, run `make lint`, `make test`, and `make test-unit`, and state explicitly in your commit or reply that live desktop verification was not run.

---

## 3. Known Verification Gaps

The following paths are **not** covered by automated CI and remain unverified unless manually tested on target hardware:
- Bare-metal DRM/KMS rendering, monitor hot-plug, and discrete GPU drivers (Intel/AMD/NVIDIA).
- Physical touchscreens, styluses, and S0ix/S3 suspend-resume.
- Physical eMMC/SD boot and real-disk power-loss A/B OTA rollback.
- Physical Apple iMac Broadcom Wi-Fi association (`b43` / `broadcom-wl`).
- Mutating `finn-accounts` operations and interactive `aarch64` VM graphical login flows.
