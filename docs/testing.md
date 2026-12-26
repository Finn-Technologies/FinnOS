# Testing & Verification

A compositor, shell, or app change that compiles is not proven to work. Run the static suites on every change, and verify live desktop behavior via **`finn-mcp`** whenever touching visual or runtime code.

---

## 1. Automated Suites

For the optional x86_64 Secure Boot profile, also run the
[enforcement and disk boot checks](secure-boot.md#verification-checklist).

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

For the [managed ARM64 install](managed-install.md#repeat-the-arm64-installation-check),
set `FINN_MANAGED_ARM_ISO` to the image under test. If the live system copied
itself to RAM and released the ISO, the test verifies the read-only device,
label and filesystem before remounting the medium. A guest failure reports
the script line number even when serial reads split the message.
Set `FINN_MANAGED_AB=1` for the A/B layout. The test checks the separate
data partition on disk and confirms new accounts use the shared home
directory after a disk-only reboot.

Run `PYTHONPATH=tests python3 -m unittest test_installer_image` to check
offline image inspection, including a mismatched CPU, missing package
records and truncated archives. Install `zstd` and `squashfs-tools` for
the compressed image cases. The tests run without disk privileges.

With `bsdtar` installed, run
`FINNOS_ISO=finnos.iso python3 -m unittest tests.test_x86_boot.InitramfsTest`
on the x86_64 ISO. Both vendor payloads must be present in the first
uncompressed archive. On hardware, inspect `journalctl -k -b -g microcode`
for the running revision. An up-to-date processor may need no early update.

For a standard ISO with graphical Recovery, run
`FINNOS_ISO=finnos.iso FINN_REQUIRE_LIVE_RECOVERY=1 python3 -m unittest tests.test_x86_boot.QemuBootTest`.
Check both the serial installer prompt and the tty1 startup message, then
interact with Recovery to verify rendering and input. With `FINNOS_FULL_INSTALL=1`,
the separate `QemuFullInstallTest` checks unattended installations and disk-only
boots on single-slot BIOS, A/B BIOS and A/B UEFI systems. Each disk must
reach the serial login prompt after removal of the ISO and direct kernel.
These guests use the local serial log and run with networking disabled.
The UEFI test keeps the guest's firmware variables across the reboot. Use
`OVMF_CODE` and `OVMF_VARS` to select a matching firmware pair when needed.
The full install check extracts the kernel and initramfs with xorriso or bsdtar.
The installer harness also checks the generated Recovery entries. With a
separate `/boot` partition, GRUB locates the kernel by that partition’s UUID
and mounts the system by its root UUID. On an A/B disk both firmware paths
use slot A’s kernel and initramfs for that original root.

The offscreen Recovery UI test uses duplicate drive names and isolated stub
tools. It checks that canceling a disk change runs no helper, a confirmed
operation reaches the stub, controls recover from failure, and a read-only
disk cannot advance to installation review. In a disposable VM, compare
the paths and capacities with `lsblk` before selecting any target.

The same test loads the embedded German catalog, checks language selection
and drive labels, and cancels a German deletion warning before reopening
Recovery in English. On a short screen it also scrolls a German install
plan and verifies that the confirmation starts unchecked. A stub installer
reports a step, then exits without a completion marker. Recovery must
show the translated step, keep the original log and refuse success.
`python3 tests/test_recovery_language.py` checks placeholders, diagnostic
line breaks and coverage of the installer’s progress labels.
With Qt Linguist tools installed
it also compares the catalog with a fresh extraction in a temporary folder.
Use `recovery-mode --language de --page install --screenshot install-de.png`
to inspect the German install options in the VM.

Keyboard translations are keyed by XKB layout and optional variant in
`apps/recovery-mode/recovery_keyboards_de.ts`. Only discovered layouts are
shown. In the German picker, enter `Deutsch` and press Return. The physical
US Y key should type `z`. Test Turkish Q with `tr` and the international
US variant with `us-intl`. The offscreen Linux test covers these selections
and the system-name fallback for an unknown variant.

The x86_64 OVMF test starts with a hidden menu and a missing default
kernel. It waits up to 20 seconds for the picker to reopen, views empty
kernel options, then selects a working alternative. Both architectures
boot a test payload and
check the selected entry, loader identity and actual EFI path over serial.
The payload also checks that its own loaded image points to the ESP
filesystem and requested file. The C harness verifies that a kernel with
required options never starts if firmware cannot attach its arguments.
The ARM64 test uses the fallback linker and the picker countdown. The
loader reports the UEFI revision from the system table and omits the image
identifier when firmware supplies no usable file path. These checks
exercise the generic bootloader. Test the
[owner-signed USB](secure-boot.md) separately with Secure Boot enabled.

`test_efi_initrd` checks the picker against simulated EFI settings. The
one-shot timeout and entry take priority for one boot, followed by the
persistent settings and `loader.conf`. A one-shot zero waits for input.
A persistent zero hides the menu unless a key is pressed at startup.
An override that firmware refuses to clear is ignored.

The x86_64 trial test boots the same writable FAT image twice. The last
attempt renames `finnos-a+1.conf` to `finnos-a+0-1.conf`. On the next boot
the loader skips the exhausted entry and selects B. Explicit EFI choices
and manual selection can still retry an exhausted entry. A failed counter
write stops the trial before loading its kernel. FinnOS leaves slot
confirmation to `finn-boot-health.service` after login.

On a fresh installed disk, choose a username other than `finn` during
first-boot setup. Before rebooting, open Terminal and compare `id -un`,
`cat /var/lib/finn/primary_user`, and the first line of `/run/finn/login-user`.
All three must name the new account. Check `systemctl show -p User -p NeedDaemonReload finn-session finn-user-runtime finn-shell finn-wallpaper`
for the same user and `NeedDaemonReload=no` on each service. Check that
`systemctl is-active "user@$(id -u).service"` prints `active`, the session
bus exists in `$XDG_RUNTIME_DIR`, and `wpctl status` can reach PipeWire.
The temporary account should have no entry in `/var/lib/systemd/linger`. Verify that
the new account can lock, unlock and sign in after a restart. The handoff
tests use service doubles to check reload order and setup retry on failure.

On a disposable VM with the default logind timeout, open an app and check
`/proc/<app-pid>/cgroup` for `finn-session.service`. Run
`sudo systemd-run --wait --pipe /usr/bin/runuser -u "$(id -un)" -- /usr/bin/id`
from Terminal to open and close a separate PAM session. Wait 20 seconds.
Check the bus, `wpctl status` and a new app launch again. Confirm
`loginctl show-user "$(id -un)" -p Linger` returns `Linger=no`. Sign out.
From a separate administrative account, verify the app exited, the old
runtime directory disappeared and `finn-user-runtime.service` is inactive
at the greeter.

For [shared workstations](shared-workstations.md), run
`sudo env FINN_TEST_SHARED_LOGIN=1 python3 tests/test_session_restart.py -v`
from an administrative SSH session on a disposable VM showing the greeter.
The test creates two temporary accounts, signs in immediately after logout,
alternates accounts, checks the desktop services and removes both accounts.
At each return to the greeter, it checks that the previous session's boot
health check has stopped. Install the login binary, runtime unit and boot
health unit from this revision together.

For Turkish Q, select Turkish again during setup if the region suggests a
different layout. Confirm `kb_layout=tr` in `/var/lib/finn/settings` and
`KEYMAP=trq` in `/etc/vconsole.conf` after the first boot. The console
name should appear in `localectl list-keymaps`.

On a fresh offline installation with NetworkManager, check `systemctl is-enabled NetworkManager systemd-networkd systemd-networkd-wait-online`
after first boot. Only NetworkManager should be enabled. Check `nmcli device`
for the actual link state. The installer writes a first-boot preset on new
targets with NetworkManager and leaves the live image and reinstalls alone.

On Linux, `make test-unit` also runs the [DeepSystem tests](deepsystem.md#host-verification)
when CMake and Python 3 are installed and `pkg-config` can find Qt 6 Test,
Network and Widgets. This Makefile gate is shared with older build environments.
DeepSystem itself uses Cargo and the native SDK. Its Rust suite checks the
transcript offscreen and its Python provider fixture drives the writing CLI.
The [desktop events test](desktop-events.md) uses an isolated Wayland session.
Local inference requires an explicit `FINN_TEST_GGUF` path.
With `build/tools/finn-mcp` present, `make test` also verifies that the
text-only workspace snapshot rejects a screenshot request.

The Linux `make test-unit` target also runs `tests/printing` with Qt Quick,
Qt PDF, Qt SVG, Qt Test, libcups and qpdf installed. Ghostscript enables the
grayscale export test. The tests use an unavailable CUPS socket. They cover
page selection, vector text, crop and trim boxes, orientation, image edits,
invalid input, saved addresses, discovery during preview, queue errors,
closing the sheet during a request and PDF export.
`make test` also launches Viewer with the matching Qt style and platform
theme when the application and both plugins have been built.

---

## 2. Live Desktop Verification (`finn-mcp`)

For compositor, shell, Qt plugin, or app UI changes:
1. Deploy to your FinnOS VM (`vm/deploy.sh`) or install locally on native FinnOS (`sudo make install`).
2. Connect via `finn-mcp` (natively or over SSH; see [mcp-and-vm.md](mcp-and-vm.md)).
3. Inspect window layout with `desktop_state`, launch the target app with `launch_app`, exercise controls with `desktop_actions`, and inspect rendered pixels with `screenshot` (or `vm/shot.sh out.png`).

If no running FinnOS VM or display is available, run `make lint`, `make test`, and `make test-unit`, and state explicitly in your commit or reply that live desktop verification was not run.

### Print to a local IPP test device

In a disposable VM with CUPS and Avahi running, start a loopback printer
in a private temporary directory. The following command keeps the received
files for inspection and disables DNS-SD advertising.

```sh
spool=$(mktemp -d)
echo "$spool"
ippeveprinter -n localhost -r off -p 18863 -d "$spool" -k -2 -s 40,30 \
    -f application/pdf,image/pwg-raster "Newsroom Proof"
```

In Files, right-click a test PDF and choose **Print…**. Use **Printer
options → Connect by address…** beside the printer menu to add
`ipp://127.0.0.1:18863/ipp/print` under a unique name. Verify that the sheet
selects it. Print pages 1 and 3 of a test PDF with two copies,
A4 and long-edge binding. Check the two-page PDF under `$spool` and inspect
the job ID from the toast with
`ipptool -tv ipp://localhost/jobs/ID /usr/share/cups/ipptool/get-job-attributes.test`.
Reopen the sheet and check **Printer options → Your print jobs**. Verify
cancellation with a held job created by `lp -H hold -d QUEUE issue.pdf`. Forget the test
address, stop the test device and remove the temporary files after testing.

For discovery, open **Print…** with no printer selected, set a page range,
then start advertising an IPP Everywhere test printer on an isolated network.
Verify that **Select printer** appears without refreshing or reopening the
sheet, the range stays intact and **Print** remains disabled until selection.
Select the printer and check the received PDF and job attributes as above.

With **Printer options** expanded, change the display scale until the sheet
switches between side-by-side and compact layouts. Check that the printer
label fits, the selection stays in place and the app logs no QML binding loops.

---

## 3. Known Verification Gaps

The following paths are **not** covered by automated CI and remain unverified unless manually tested on target hardware:
- Bare-metal DRM/KMS rendering, monitor hot-plug, and discrete GPU drivers (Intel/AMD/NVIDIA).
- Physical touchscreens, styluses, and S0ix/S3 suspend-resume.
- Physical printer output, USB passthrough, printer-specific drivers and network discovery on a real LAN.
- Physical eMMC/SD boot and real-disk power-loss A/B OTA rollback.
- Physical Apple iMac Broadcom Wi-Fi association (`b43` / `broadcom-wl`).
- Mutating `finn-accounts` operations and interactive `aarch64` VM graphical login flows.
