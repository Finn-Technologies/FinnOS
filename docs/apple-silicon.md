# Apple Silicon Support (M1–M4 & MacBook Neo)

FinnOS includes an Apple Silicon (`aarch64`, 16 KiB kernel page size) bring-up stack covering hardware classification, display notch safe-area insets in `finn-shell`, an Apple Silicon base image profile, `m1n1` + U-Boot boot-chain staging, firmware extraction wrappers, a 16 KiB ELF/source audit tool, and a safe macOS-side dual-boot inspector and installer.

> **Verification status:** Hardware classification (`src/system/apple_silicon_profile.hpp`), notch safe-area insets (`src/shell/display_insets.hpp`), `tools/finn-apple-silicon-setup`, `tools/finn-mac-install` (read-only `--inspect`, `--plan`, `--collect-firmware` on MacBook Air 13" M4 `J713`, plus `--prepare-stub` / `--fetch-release` dry-run & local-IPSW tests), `vm/build-apple-silicon-rootfs.sh`, `base/apple-silicon/` boot/firmware helpers, `tools/finn-16k-audit`, and systemd unit parity are unit-tested on host. Full Qt6/Wayland `aarch64` builds (`finn-shell` notch UI, `finn-comp`, `finn-bootaa64.efi`, and 30/30 compiled ELF binaries passing 16 KiB `PT_LOAD` alignment) are **verified in the `aarch64` Lima VM**. Live bare-metal boot and peripheral bring-up on physical Apple Silicon hardware is **not yet verified**.

---

## 1. Supported Apple Silicon Models & Honest Status

| Model | Board / Model ID | SoC | Device Tree | Display Notch | Kernel Track | Status |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **MacBook Air 13" (M4)** | `j713` / `Mac16,12` | `t8132` (M4) | `t8132-j713.dtb` | Yes (`64×360` px @ 2x) | `aurora-edge` | **Experimental** |
| **MacBook Air 15" (M4)** | `j715` / `Mac16,13` | `t8132` (M4) | `t8132-j715.dtb` | Yes (`64×360` px @ 2x) | `aurora-edge` | **Experimental** |
| **MacBook Pro 14"/16" (M4/Pro/Max)** | `j604`, `j614*`, `j616*` | `t8132` / `t6040` / `t6041` | `t8132-j604.dtb` / `t604*-j61*.dtb` | Yes (`74×360` px @ 2x) | `aurora-edge` | **Experimental** |
| **Mac mini (M4/Pro)** | `j773*` | `t8132` / `t6040` | `t8132-j773.dtb` | No | `aurora-edge` | **Experimental** |
| **MacBook Neo** | `j700` | `t8140` (A18 Pro) | `t8140-j700.dtb` | No | `aurora-stable` | **Supported** (unverified on bare metal in FinnOS) |
| **MacBook Air / Pro (M3)** | `j613`, `j615`, `j504`, `j514*`, `j516*` | `t8122` / `t6030` / `t6031` | `t8122-j61*.dtb` / `t603*-j51*.dtb` | Yes | `aurora-stable` | **Beta** |
| **MacBook Air / Pro (M1 / M2)** | `j313`, `j413`, `j415`, `j293`, `j493`, `j314*`, `j316*`, `j414*`, `j416*` | `t8103` / `t8112` / `t600*` / `t602*` | `t8103-*.dtb` / `t8112-*.dtb` | M2 Air & 14"/16" Pro | `asahi-stable` | **Supported** (unverified on bare metal in FinnOS) |

> **M4 (`t8132`, `j713`/`j715`) caveats:** Upstream kernel device trees currently cover foundational boot, console, and basic framebuffer. Full GPU acceleration, built-in speaker/mic DSP, Wi-Fi/BT firmware, Touch ID, and deep sleep are active work on the `aurora-edge` / Asahi bring-up tracks. FinnOS never fabricates missing drivers or reports them as working.

---

## 2. Boot Chain Architecture

Apple Silicon Macs do not boot generic UEFI ISOs from USB. FinnOS uses the standard Apple Silicon chain:

```text
iBoot (Stub macOS APFS volume, approved once in Recovery OS / 1TR via kmutil)
  -> m1n1 (stage 1 + stage 2 payload with Device Tree + U-Boot)
    -> U-Boot (UEFI runtime on dedicated 512 MiB ESP)
      -> EFI/BOOT/BOOTAA64.EFI (finn-bootaa64.efi or GRUB)
        -> FinnOS Linux kernel (16 KiB pages, linux-aurora or linux-asahi)
```

Key components in this repository:
- **Base package profile & repos:** `base/packages.apple-silicon` (used via `base/setup.sh apple-silicon`) and `base/apple-silicon/finn-apple-silicon.pacman.conf` (`[aurora]` / `[asahi]` ARM64 repositories for `linux-aurora`, `linux-asahi`, `m1n1`, `uboot-asahi`, `mesa`, `vulkan-asahi`, `speakersafetyd`).
- **Early-boot initramfs:** `base/apple-silicon/mkinitcpio-apple-silicon.conf` (Apple Silicon M1–M4 early-boot modules including `apple_dcp`, `nvme_apple`, `spi_hid_apple_of`, `hid_apple`, `macsmc*`, `apple_dart`, and the `asahi` firmware hook).
- **Stage-2 boot payload builder:** `base/apple-silicon/finn-m1n1-stage.sh` concatenates `m1n1.bin` + one or more `.dtb` files + U-Boot into `$ESP/m1n1/boot.bin` and stages `EFI/BOOT/BOOTAA64.EFI`.
- **Vendor firmware & ICC collector/extractor:** `tools/finn-mac-install --collect-firmware DIR` collects local macOS Wi-Fi/BT/multitouch firmware into `vendorfw/firmware.cpio` plus factory Retina `.icc` profiles (read-only on macOS); `base/apple-silicon/finn-apple-fwextract.sh` stages it into `/usr/lib/firmware` inside FinnOS. FinnOS never redistributes proprietary Apple firmware.
- **Audio, power & display stack:** `base/apple-silicon/pipewire-j713-j715-dsp.conf` (`speakersafetyd` + 4/6-speaker MacBook Air M4 DSP guard + 3-mic array + high-impedance 3.5mm jack), `base/apple-silicon/logind-apple-silicon.conf` (`s2idle` lid-switch policy), and `base/apple-silicon/mesa-agx-env.sh` (Retina Wayland scaling + safe AGX DRM probe).

---

## 3. macOS-Side Dual-Boot Inspector & Installer (`finn-mac-install`)

`tools/finn-mac-install` runs on macOS and defaults to **100% read-only inspection**:

```sh
# 1. Inspect this Mac (100% read-only, never modifies disks)
tools/finn-mac-install

# 2. Preview the default 48 GiB non-destructive dual-boot plan (still read-only)
tools/finn-mac-install --plan

# 3. Collect local Apple Wi-Fi/BT/multitouch firmware + Retina ICC profile (read-only)
tools/finn-mac-install --collect-firmware /tmp/finn-vendorfw

# 4. Preview automatic Apple IPSW stub & FinnOS ARM64 release fetching (read-only)
tools/finn-mac-install --prepare-stub /tmp/finn-stub --dry-run
tools/finn-mac-install --fetch-release /tmp/finn-release --board j713 --dry-run

# 5. Simulate a full dual-boot install without writing anything
tools/finn-mac-install --install --size-gb 48 --i-understand-dual-boot-risks --dry-run

# 6. View clean uninstall & APFS space-reclamation steps
tools/finn-mac-install --uninstall-plan
```

### Building Apple Silicon RootFS & Boot Bundles
On a Linux `aarch64` machine (or via `.github/workflows/apple-silicon-release.yml` on `ubuntu-24.04-arm`):

```sh
# Preview the 7-stage rootfs + m1n1 bundle build plan (host-safe)
vm/build-apple-silicon-rootfs.sh --board j713 --dry-run

# Build finnos-apple-silicon-j713-rootfs.img.zst + m1n1-bundle-j713.tar.zst + SHA256SUMS
sudo vm/build-apple-silicon-rootfs.sh --board j713 --out-dir out/apple-silicon
```

### Hard Safety Invariants
- **Read-only by default:** Running `tools/finn-mac-install` (or `tools/finn-mac-install-bootstrap.sh`) with no flags only inspects hardware, APFS free space, and FileVault status.
- **macOS headroom floor:** Enforces at least **40 GiB** of free space remaining on macOS *after* APFS container resize, and defaults to **48 GiB** for FinnOS (`2.5 GiB` Stub APFS volume + `1024 MiB` ESP so the ~705 MiB Apple Wi-Fi/BT firmware archive + `m1n1` fit comfortably + `44.5 GiB` root partition).
- **Protected containers untouched:** Never modifies macOS System, Preboot, Recovery, VM, `Apple_APFS_ISC`, or `Apple_APFS_Recovery` volumes.
- **FileVault respected & no auto-reboot:** Leaves FileVault intact, never attempts to bypass it, and never automatically reboots your Mac.
- **Explicit confirmation:** Real `--install` requires `--i-understand-dual-boot-risks`, root privileges, existing `--rootfs-image`, `--m1n1-bundle`, and `--ipsw-stub` artifacts, and interactive confirmation (`INSTALL FINNOS`).

---

## 4. Runtime Setup, Display Notch & 16 KiB Page Audit

Inside FinnOS on Apple Silicon:

```sh
# Detect board from /proc/device-tree/compatible
finn-apple-silicon-setup detect --json

# Check live kernel, page size, firmware, speakersafetyd, and Mesa AGX
finn-apple-silicon-setup status

# Write modprobe, modules-load, udev, libinput quirks, and shell notch metadata
sudo finn-apple-silicon-setup apply

# Revert all overrides cleanly
sudo finn-apple-silicon-setup revert
```

- **Boot-time service:** `finn-apple-silicon-quirks.service` (`ConditionPathExists=/proc/device-tree/compatible`) runs `finn-apple-silicon-setup apply-runtime` on Apple Silicon hardware only and is a silent no-op elsewhere.
- **Display notch safe area:** `src/shell/display_insets.hpp` exposes `hasNotch`, `notchHeight`, and `notchWidth` on `ShellCorona`, raising `MacOSMenuBar.qml` to cover the notch band and reserving a centered cutout clearance on notched MacBooks while staying a zero-change no-op on non-notched displays.
- **16 KiB page audit:** Run `tools/finn-16k-audit [PATH...]` to verify ELF64 `PT_LOAD` `p_align >= 16384` and flag hardcoded `4096` / `PAGE_SIZE` assumptions in source trees.
