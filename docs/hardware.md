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

## Apple iMac Wi-Fi (2006–2015)

iMacs use Broadcom Wi-Fi. The kernel drivers `b43` and `brcmsmac` cover the
2006–2012 models and are part of Arch's `linux` package (`GPL-2.0`).
`linux-firmware-broadcom` carries the redistributable `brcmsmac` firmware
(`brcm/bcm43xx-0.fw`, Broadcom licence; not MIT). The `b43` firmware is
proprietary and is **not** in the image: Settings → Network → **Apple Wi-Fi**
downloads it only when the user asks and accepts that it is not MIT. The
Settings page and the `finn-apple-wifi` helper are MIT, like the rest of
FinnOS's own code.

Some 2006–2012 iMacs use b43 cards, which need the proprietary firmware; the
others use brcmsmac, whose firmware ships in `linux-firmware-broadcom`.

The late-2013 to 2015 iMacs (iMac14,x and iMac15,1) are a special case: their
BCM4360 (`14e4:43a0`) has no in-kernel driver. Only Broadcom's proprietary
`broadcom-wl` makes it work, and FinnOS does not ship that. Settings detects
the card, names the requirement, and offers an opt-in install that installs
`broadcom-wl-dkms` through pacman after a licence step. Ethernet or a USB Wi-Fi
adapter also work. The manual path for a user who accepts Broadcom's licence is
in [apple-wifi-broadcom-wl.md](apple-wifi-broadcom-wl.md).

Newer iMacs use other Broadcom parts: the BCM43602 (late 2015) runs on
`brcmfmac` with `linux-firmware-broadcom`, and the BCM4364 (2019) is a
`brcmfmac` part with Apple firmware from a newer `linux-firmware`; the page
names both and offers no `wl` install for them. This page does not
handle them.

This path is not verified on a physical iMac here. Settings → Network shows the
detected chip, the bound driver and the next step; the line at the bottom of
the page states which part is MIT and which part is not. The page ships with a
Turkish and a German catalogue (`src/ui/i18n/{tr,de}.json`); other locales fall
back to English. The VM build and fake-hardware recipe are in
[apple-wifi-vm-test.md](apple-wifi-vm-test.md); the screenshots are in
[`docs/apple-wifi/`](apple-wifi/).

Network settings and the driver/firmware policy are described in
[network-settings.md](network-settings.md) and
[network-drivers.md](network-drivers.md).

## Storage

The desktop install needs **12 GiB**. A/B rollback needs **14 GiB** and a 1024 MiB EFI partition.

eMMC, SD, and non-rotational USB flash under 64 GiB use a single-system layout from **8 GB** (8,000,000,000 bytes) with a 256 MiB EFI partition. Recovery Mode offers that layout by default on those drives. A USB hard disk, and a USB SSD of 64 GiB or larger, stay on the 12 GiB floor. The block queue for USB flash and UFS is deadline scheduling with a 512 KiB readahead; eMMC and SD keep deadline scheduling with a 1 MiB readahead.

This layout is covered by the recovery planner tests and the installer harness. Booting it from a physical eMMC or SD card is not verified.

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
