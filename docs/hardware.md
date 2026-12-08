# Hardware

Verified virtualized environments and honest bare-metal hardware limits.

## Supported architectures

- **`x86_64`** — Primary target: live ISO (`bios.syslinux` + `uefi.systemd-boot`), `finn-bootx64.efi`, Wine/Proton/DXVK/VKD3D, VMware/VirtualBox/QEMU guest tools, and GitHub Actions CI, runtime, ISO, and OTA release builds.
- **`aarch64`** — First-class target: live UEFI ISO (GRUB for optical boot and systemd-boot on the appended disk partition, built by `base/mkfinniso --arch=aarch64`), `finn-bootaa64.efi`, GitHub Actions ARM64 CI, runtime package, ISO, and OTA release builds, the aarch64 development VM (Apple Silicon Lima/QEMU), and optional Hangover ARM64 WoW64 (`scripts/install-hangover-arm64.sh`).

32-bit `x86` and 32-bit `arm` are not supported (`base/packages.x86` and `base/packages.arm` are compatibility symlinks only).

## Verified environments

| Environment | Graphics / Display | Notes |
|---|---|---|
| **VMware Workstation / Fusion (`x86_64`)** | `vmwgfx` (SVGA3D with 3D enabled, or software fallback) | `open-vm-tools` pre-installed in `packages.x86_64`; see [docs/guest-tools.md](guest-tools.md) |
| **VMware Fusion on Apple Silicon (`aarch64`)** | `vmwgfx` with Qt software rendering | FinnOS 0.0.1B source build reached the welcome screen on Apple M5 and Fusion 26.0.1 after boot and restart. See the [Fusion guide](../vm/vmware-fusion.md). |
| **UTM on Apple Silicon (`aarch64`)** | UTM's ARM64 UEFI VM | User-reported working with the CI-built `finnos-aarch64.iso` on 2026-12-05. The UTM version and guest configuration were not recorded. |
| **QEMU / KVM + Lima (`aarch64` & `x86_64`)** | `virtio_gpu` / `virgl` / software | Primary dev VM (`vm/lima.yaml`); QEMU + EDK2 OVMF verifies `finn-bootx64.efi` |
| **VirtualBox (`x86_64`)** | `vboxvideo` / VMSVGA | `virtualbox-guest-utils-nox` pre-installed in `packages.x86_64` |
| **macOS Host (preview / offscreen)** | Qt 6 offscreen (`--preview`) | Runs host Python tests, C++20 ASan/UBSan unit tests, and QML visual verification |

## Honest bare-metal & hardware limits

**Not verified** is the state of every row below: these are untested claims, not
supported configurations.

- **Bare-metal GPUs (Intel, AMD, NVIDIA)**: Not broadly verified on physical machines yet. `finn-comp` relies on Qt 6 QPA (`eglfs` / `linuxfb`); proprietary NVIDIA GBM/EGLStreams quirks are untested. DRM/EDID mode detection and mode validation are covered by host unit tests, but live resolution and refresh-rate switching through Qt's KMS config reload has not been verified on physical hardware.
- **Multi-monitor & mixed HiDPI**: No graphical display arrangement editor or mixed per-output fractional scaling yet. The Display page's 75–300% scale changes app UI size; compositor `wl_output` scale is still width-derived.
- **Touchscreens, styluses & mobile radios**: `InputRouter` handles touch/gesture events in software, but physical touchscreens, pen tablets, and cellular modems (`ModemManager`) are untested/unimplemented.
- **Power & suspend/resume**: `LockScreenOverlay.qml` listens for `logind` `PrepareForSuspend`, and `Settings` reads real sysfs backlight/battery and `NetworkManager`/`BlueZ`/`PipeWire`, but physical laptop S0ix/S3 suspend-resume reliability is not yet verified across hardware models.
- **Audio, cameras & printers**: Sound in Settings uses PipeWire via `wpctl`. First-time setup adds the primary account to the `audio` group when present so the boot-started user session can access ALSA devices. See [Sound is unavailable in a VM](troubleshooting.md#sound-is-unavailable-in-a-vm) for guest checks. Camera privacy controls and CUPS printer management are planned.


The ARM64 native builder gives optical firmware a 16 MiB FAT16 boot image with
32,768 sectors in the El Torito catalog. GRUB reads the full kernel and initramfs
from the ISO9660 volume. The appended FAT32 partition retains systemd-boot and
both payloads for disk-style boot. The v0.0.2 release used a 195 MiB EFI image
for both paths. Fusion 26.0.1 reported “No Media” for its zero-count optical
entry. Changing only the count to 65,532 exposed systemd-boot but bounded
access before the full payload. A 16 MiB optical helper booted the release
kernel and reached FinnOS Recovery on the same VM.
