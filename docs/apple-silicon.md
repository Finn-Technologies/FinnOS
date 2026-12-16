# Apple Silicon Macs

FinnOS builds a native AArch64 filesystem and a matching boot bundle for Apple Silicon. The kernel uses 16 KiB pages.

> [!NOTE]
> FinnOS's Apple Silicon M1–M6 and MacBook Neo hardware support is built directly on **[Aurora Silicon](https://aurorasilicon.org)** ([`github.com/aurora-silicon`](https://github.com/aurora-silicon))—including `linux-aurora`, `aura`, `uboot-aurora`, `aurora-audio`, `speakerguardd`, `aurora-sep`, `aurora-installer` board metadata, and `mesa-aurora` / `vulkan-aurora`—building on foundational upstream work from **[Asahi Linux](https://asahilinux.org)**.

These are development images. A successful build or QEMU boot leaves physical boot, display, input, radio, sleep, audio and biometric behavior to be checked on each model.

## Board coverage

The generic image uses Aurora. It includes 65 Mac device trees matching the [upstream board list](https://github.com/aurora-silicon/aurora-installer/blob/b66f90d6fb32f4956eff341505799f727dfe1ecc/macOS/scripts/supported-models.json). A machine uses only its own tree. The C++ classifier, Linux setup tool, macOS inspector, builder and release workflow are checked together by [the profile tests](../tests/test_apple_silicon.py).

| Family | Board profiles | Selection and limitations |
| --- | ---: | --- |
| M1 | 11 | Individual builds default to the separate Asahi track. |
| M2 | 12 | Includes Pro, Max, Ultra and the Mac Pro. Individual builds default to Asahi. |
| M3 | 12 | Includes both Max variants and the Ultra. The Aurora track is in beta. |
| M4 | 12 | Includes J713 and J715 Air, Pro, mini, Studio and iMac. T8132 needs runtime NVMe resource setup by Aura. |
| M5 | 14 | T8142 covers J704, J813 and J815. The T6050 family covers J714, J716, K114, K116, J775 and J873s variants. Experimental. |
| M6 | 3 | T8152 covers J804, J873g and J833ct. The iMac J833ct has no internal NVMe node in this kernel. Installation and publishing a dedicated image are blocked. |
| A18 Pro | 1 | MacBook Neo J700. No keyboard backlight is described in its device tree. |

The kernel's compatible string can describe a family of chips. Keep the full board suffix. An exact board ID takes precedence over a missing model number. A conflict between known model and board IDs stops the installer. The labels `Supported`, `Beta` and `Experimental` describe the selected platform track. Physical FinnOS results require independent verification.

[Reports for the M5](https://github.com/aurora-silicon/linux/discussions/142) and [J804 display work](https://github.com/aurora-silicon/linux/pull/4574) describe particular upstream configurations. A matching device tree alone cannot establish working panel output, GPU acceleration, USB, camera, sound or sleep. Do not use a neighboring model's device tree as a substitute.

## Read-only checks on macOS

Run from the FinnOS checkout as a regular user. The inspection and plan commands do not change partitions, select a startup disk or enroll a boot object. The offline bundle check with an explicit board needs no Mac hardware.

```sh
tools/finn-mac-install --inspect --json
tools/finn-mac-install --plan --json
tools/finn-mac-install --check-bundle out/apple-silicon/m1n1-bundle-generic \
  --board j704 --rootfs-image out/apple-silicon/finnos-apple-silicon-generic-rootfs.img.zst
```

Use `--board j804` for the 14-inch M6 MacBook Pro or `--board j713` for the 13-inch M4 Air. `--check-bundle` checks the selected boot files, their manifest digests, the 16 KiB ARM64 image header and the DT's storage identifier in U-Boot. The optional `--rootfs-image` checks the raw ext4 size, signature and digest. A compressed image requires `zstd` and checks both the archive and the expanded data. The check streams the contents in memory. Add `--ipsw-stub DIR` or `--vendor-firmware DIR` to validate local inputs without writing to a disk device. A report of `unchecked` means that input was omitted. Checksums confirm consistency with the supplied manifest. Use a trusted source for the manifest itself.

A real deployment changes internal storage and needs Recovery authorization. Keep a separate backup and use dedicated test hardware. The installer checks the machine and restore build, the active APFS volume group, free space, boot files and converted local firmware before requesting confirmation. It checks the new partitions, reads back the expanded root image and pairs the stub with the EFI partition UUID before selecting it. A failed deployment can still leave a changed partition layout.

The default layout reserves 40 GiB of free space inside macOS, a 1 GiB ESP (minimum 512 MiB) and at least 21 GiB for the Linux root. The paired restore uses a 5,722 MiB boot stub for macOS 26 and later, following [Aurora's size selection](https://github.com/aurora-silicon/aurora-installer/blob/b66f90d6fb32f4956eff341505799f727dfe1ecc/macOS/Sources/AuroraAppleInstaller/NativeFirmwareSelection.swift). Older restores keep the 2.5 GiB stub. The total includes the stub and ESP. The optional `--use-free-space` plan keeps the macOS container unchanged and counts only the contiguous gap after its physical store. Both layouts limit the Linux partition to the confirmed size. T8142, T8152 and K114/K116 require at least macOS 27.2 for this path. Always match the local restore build.

## Boot chain and builds

The native path starts with the Mac's authorized Stage 1. It loads a board-specific Stage 2 from the EFI System Partition (ESP), then U-Boot starts `EFI/BOOT/BOOTAA64.EFI`. The FinnOS EFI loader reads the kernel, the target's firmware archive and the initramfs from the ESP. The kernel finds the filesystem by partition UUID. The loader supports kernels up to 128 MiB and a combined firmware and initramfs payload up to 512 MiB. A generic ARM64 ISO does not contain this chain.

* On T8132, T6040, T6041, T8140, T8142, T6050 and T8152 the [Aura boot object](https://github.com/aurora-silicon/aurora-installer/blob/b66f90d6fb32f4956eff341505799f727dfe1ecc/macOS/Recovery/Sources/Account/AuraStage1.swift) uses an execute window and `m1n1/boot-ctxr.bin`. The payload must fit in 16 MiB. Other Aurora boards use the standard Mach-O and `m1n1/boot.bin`. Stage 1 is personalized with the ESP UUID and a checksum.
* The dedicated Asahi track for earlier hardware uses its own raw chainloading Stage 1. `vm/build-apple-silicon-rootfs.sh --board j313 --dry-run` previews an M1 build. Use `--kernel-track aurora-edge` with the pinned platform packages to build an individual M1/M2 Aurora image.
* The development packages pin [Aura](https://github.com/aurora-silicon/aura/tree/1844d21440192aa9d0e2b8a5f1908867cef8b685), [U-Boot](https://github.com/aurora-silicon/u-boot/tree/cc63a5f1e1826c34a043ee2c8f6a251d927e03c9) and [Linux](https://github.com/aurora-silicon/linux/tree/a4aa1bbabc84e3e8bc52431a7eebb85a5fe470d6). Source hashes and build options live in [the recipes](../base/apple-silicon/platform/). They include the T8152 display, G18 graphics, Apple NVMe, DockChannel HID, MTP, PWM LED and Centauri radio drivers. Use the three packages together for M5, M6 and generic builds.

Use a disposable AArch64 Linux builder with a package manager providing `makepkg` and `pacstrap`, loop devices and mount privileges. The [workflow](../.github/workflows/apple-silicon-release.yml) lists build dependencies. Allow at least 12 GiB RAM with swap and about 80 GiB of free disk for a clean build. Run the first command as a regular user. The second creates a loop-mounted image inside the builder.

```sh
vm/build-apple-silicon-platform.sh --out-dir out/apple-silicon-platform
sudo vm/build-apple-silicon-rootfs.sh --board generic \
  --platform-dir out/apple-silicon-platform --size-mb 14336 --out-dir out/apple-silicon
cd out/apple-silicon
sha256sum -c SHA256SUMS
tar -xf m1n1-bundle-generic.tar.zst
zstd -d --sparse finnos-apple-silicon-generic-rootfs.img.zst -o generic.img
```

Each builder has a `--dry-run` option. The filesystem builder checks the installed FinnOS binaries with `tools/finn-16k-audit --strict`. It records boot package versions and raw and compressed filesystem digests in `manifest.json`. On both tracks, the kernel, Stage 2 loader and U-Boot are held back from routine upgrades. The booted kernel lives on the ESP while its modules live on the root filesystem. A new kernel, including a security update, requires a new matching image and boot bundle. These development builds have no automatic ESP updater.

The image builder checks repository package signatures using the distribution’s ARM64 keyring and the selected vendor's pinned [Omarchy](https://github.com/omacom/omarchy/tree/quattro/default/pacman) or [Asahi Alarm](https://github.com/asahi-alarm/asahi-alarm-keyring/blob/main/asahi-alarm-trusted) public key. Package database signatures remain optional. Local platform packages use the matching SHA-256 list supplied by the trusted builder. First boot creates a fresh package keyring from the installed public keys. NetworkManager supplies DNS. The growth service expands only the mounted ext4 filesystem to its partition boundary and leaves the GPT alone.

## Local firmware

Use the Mac that will run the image. With Python 3, the macOS developer tools and [the pinned Aurora installer checkout](https://github.com/aurora-silicon/aurora-installer/tree/b66f90d6fb32f4956eff341505799f727dfe1ecc) available locally, run from the FinnOS checkout.

```sh
tools/finn-apple-firmware --bundle out/apple-silicon/m1n1-bundle-generic \
  --aurora-source /path/to/aurora-installer
```

The tool hashes the selected Swift converters before compiling them in a temporary directory. It matches the running system's restore identity and component digests. It converts available controller, ProRes, multitouch and radio files, checks the newc archive and prints a summary. The default keeps the package in memory. It does not access fingerprints, start a sensor, collect biometric calibration or run the upstream installer.

An explicit `--out-dir` writes `firmware.cpio` and `manifest.txt` inside a new private directory on the target. Keep these files private and machine-local. The N1 image uses the target's ticket. J873g receives both its device-tree filename and the driver's legacy filename. A missing required trackpad image, invalid HIDF header, corrupt archive, unsafe path or mismatched manifest stops validation. A missing optional file can leave its device unavailable. A diagnostic archive from `--collect-firmware` contains raw inputs and cannot substitute for the converted package.

On a fresh install, if diskutil cannot mount the new EFI partition, the installer retries with a private FSKit FAT mount. It checks the partition identity before staging files and unmounts on failure.

The EFI entry passes `/vendorfw/firmware.cpio` first and the compressed initramfs second. The early Asahi hook then copies the unpacked files into a temporary filesystem under `/usr/lib/firmware/vendor` before the desktop starts. The ASMedia controller file is also made available to U-Boot when present. The public image excludes this Mac-specific package. Build-time warnings about `apple/tpmtfw-*.bin` are expected until the target provides its local firmware.

## Keyboard, trackpad and screen

* **Settings → Language & Keyboard → Keyboard brightness** appears when a writable keyboard light is present. Shift with the display brightness keys moves it by ten percentage points. Dedicated keyboard brightness and toggle keys also work. On the Apple panel, unmodified display keys move screen brightness five points.
* The compositor follows the Wayland keyboard's locked modifiers. It updates Caps Lock LEDs on attached and newly connected keyboards and leaves Num Lock and Scroll Lock alone.
* The early image carries SPI HID, DockChannel, Apple keyboard, multitouch and supported MTP haptic drivers. A usable trackpad depends on the board-specific transport and local firmware. An internal keyboard and an external one can have different light devices.
* With no saved display selection, the compositor prefers an attached Apple DCP panel over a boot framebuffer. The shell reads [the active panel geometry](https://github.com/aurora-silicon/linux/blob/a4aa1bbabc84e3e8bc52431a7eebb85a5fe470d6/Documentation/ABI/testing/sysfs-class-drm-apple-cutout) for camera clearance, scanout cropping and rounded corners. An external-only display needs no camera gap. Older kernels use the board profile when no live geometry is available.

## Touch ID

**The Secure Enclave driver is disabled by default on the Aurora image.** Loading it can write shared xART storage and provision a Linux identity keybag. Read [the maintainer's safety notes](https://github.com/aurora-silicon/linux/blob/a4aa1bbabc84e3e8bc52431a7eebb85a5fe470d6/tools/aurora-sep/XART-SAFETY.md) before any physical testing. Use a spare test machine with a verified backup and the owner's explicit consent. The VM test needs neither SEP access nor enrollment.

On compatible hardware, `finn-apple-touch-id.service` is the explicit opt-in for the matching loader. It requires a physical Apple boot, the supported kernel and the documented device paths. Fingerprint discovery never starts that unit. When the owner explicitly enables it, the service allows up to 50 seconds for the driver to attach the sensor and restore its state before exposing the reader to the shell. This moves the first activation out of the lock screen, where [a delay has been reported on J704](https://github.com/aurora-silicon/linux/issues/4706). The helper leaves the upstream storage safeguards in place. A blocked or failed restore leaves password access available. Keep the service disabled on an unqualified machine. The [driver documentation](https://github.com/aurora-silicon/linux/blob/a4aa1bbabc84e3e8bc52431a7eebb85a5fe470d6/tools/aurora-sep/README.md) covers device calibration and Linux enrollment. Some models may obtain calibration directly from the machine. Presence of a driver or a calibration file alone does not mean the sensor can match a finger.

FinnOS uses `libfprint` and `fprintd`. It requires a separate Linux enrollment for the signed-in user. Once a compatible reader is present, `fprintd-list "$USER"` can check the account. Lock with Command-L or Control-Command-Q. **Use Touch ID** appears only for an enrolled Apple sensor. A rejected scan, unavailable reader, cancellation or timeout leaves password entry available. Submitting a password cancels a pending scan. The initial login and administrative prompts retain their password policy.

## Verification

From the repository root, these checks run without deploying an operating system.

```sh
make lint
make test
make test-unit
base/mkfinniso --check
base/mkfinniso --check --arch=aarch64
python3 tests/test_apple_silicon.py -v
python3 tests/test_touch_id.py -v
```

The fingerprint integration test requires Linux, Python GObject and `dbus-run-session`. Its fake device runs on a private bus. The production helper connects only to the system bus.

For the pinned development kernel, supply QEMU's AArch64 EDK2 firmware file and extracted artifacts. Omit `--kernel-tests` on the separate Asahi track. On that track the session checks exercise password access without a simulated fingerprint reader.

```sh
vm/test-apple-silicon-boot.py --board j704 --kernel-tests --session-tests --gpt \
  --rootfs out/apple-silicon/generic.img \
  --bundle out/apple-silicon/m1n1-bundle-generic \
  --firmware /path/to/edk2-aarch64-code.fd
```

The test uses a temporary ESP and a writable overlay with 256 MiB of room for expansion. With `--gpt`, it also makes a sparse temporary disk with 4 KiB sectors and boots the fifth partition by PARTUUID. Allow about 8 GiB of extra scratch space for a typical build. The guest checks both copies of the partition table and the neighboring test partitions against their original hash after the filesystem grows.

For a full disk test, replace `--gpt` with `--fat-esp`. This requires the mtools utilities `mformat` and `mcopy`. The test includes a 512 MiB FAT32 EFI partition on the same virtual disk, exercises the default boot picker and verifies a 64 MiB synthetic firmware file after handoff. For a U-Boot test, supply the QEMU ARM64 port of U-Boot as the firmware and use `--accel tcg --timeout 480`. The Apple-specific U-Boot binary in the bundle requires a Mac.

All modes check first-boot expansion, package trust, DNS, a synthetic firmware archive in RAM, the compositor, virtual keyboard lights, Caps Lock on two keyboards and panel brightness controls. The driver tests compare the bundled device trees with the installed trees, verify storage, keyboard and PWM module aliases, and check KUnit results and kernel warnings. Alias matching includes nodes that the boot stages may enable later. It cannot determine whether a device actually started. The J713/J715 legacy-loader fixture requires an actual hardware handoff and is reported separately when skipped.

The session tests create a disposable user and send three-finger swipes through virtual MTP and SPI trackpads. On Aurora they also simulate a fingerprint reader in the guest, check the service permissions, and exercise rejection, matching, cancellation, a late match and password fallback. The sensor and simulated user are confined to that test. No firmware, private data, host disk devices or network adapters are passed through.

QEMU supplies its own virtual device tree. The board argument selects boot assets to validate. QEMU cannot exercise iBoot, the Apple boot stages, panel, actual keyboard controller, radio, speaker protection, battery or Secure Enclave.

On a separately authorized hardware test machine, record `finn-apple-silicon-setup detect --json` and `finn-apple-silicon-setup status`. Check the internal screen, keys, LEDs, trackpad, Wi-Fi, Bluetooth, camera, external display, power, lid and resume individually. Keep internal speakers muted until the machine has the correct audio profile and the card's protection service is active. J713 (13-inch M4 MacBook Air) uses `speakersafetyd` with the shipped `j713.conf` profile and a WirePlumber override that enables Aurora's `j413/graph-j713.json` speaker route. J700 (MacBook Neo) and 13-inch M5 MacBook Air (`j813`) use Aurora Silicon's [`speakerguardd`](https://github.com/aurora-silicon/speakerguardd) (`lsm2` protection path) with the host Mac's extracted macOS speaker tuning bundle. Other supported profiles use `speakersafetyd`. Several M5 and M6 audio profiles are still missing. Record untested devices separately from those that failed. Do not publish firmware, serial numbers, keys, fingerprint identifiers or raw boot logs containing private data.

### J713 input recovery for direct Aura boots

On macOS, run `tools/finn-j713-input build` with the original J713 release
bundle in `~/finnos-apple-silicon-staging/release/m1n1-bundle-j713` (or use
`--bundle PATH`). This targets a direct `stage2.bin` with a PARTUUID root.
It embeds the manifest-matched DTB and compressed Aurora U-Boot before
the ESP option. The bundled EFI bootflow uses FinnOS's EFI application
and its boot entry for the kernel command line.
U-Boot must start MTP and publish the live RTKit state before Linux can
adopt it. Never add a live handoff marker to a static tree.

With the ESP unmounted, `tools/finn-j713-input install` requests administrator
access to switch stage two using a private FSKit FAT mount. It requires a unique byte-matched
stage2.bin or boot.bin and saves a sibling .direct-backup before switching.
The installer keeps the manifest-matched `EFI/BOOT/BOOTAA64.EFI` in place.
It checks the ARM64 EFI stub header, initramfs presence and the paths and
root PARTUUID in `loader/entries/finnos.conf`. If no entries exist, it creates
that entry with console logging. Rollback leaves this entry in place, restores
direct boot and handles the renamed EFI loader from the first trial.
Keep the original bundle.
To revert from macOS, run `tools/finn-j713-input rollback`.

The J713 owner verified input and lighting with the supplement below. Check the kernel log for MTP retention,
RTKit timeouts and DART faults, then check actual keyboard, trackpad motion,
clicks and keyboard lighting separately.

If the U-Boot trial stalls, return to macOS and run the rollback command
before another trial. Rollback also prints selected Aura log lines if present.
Gravity's [J713 U-Boot patch](https://github.com/GravityLinux/packages/blob/HEAD/uboot-tools/gravity-t8132-mtp-handoff.patch)
uses `apple,rtkit-live-handoff`. The Aurora bundle uses `apple,rtkit-handoff`
with `mtp-live-v1`. The two protocols require matching kernel support.

For offline diagnostics, `tools/finn-j713-logs` requires a local
`finnos` Lima VM (started automatically if stopped) and a Python environment with `dissect.extfs` installed
at `~/finnos-apple-silicon-staging/log-tools`. It opens the unmounted ext4
partition read-only and sends up to two recent system journals per machine
to temporary storage in the local VM for journalctl. It prints selected
diagnostics. Check timestamps because a stalled boot may have no journal.

### Updating the J713 EFI trial

For a J713 already running the EFI trial, use `make boot` followed by
`tools/finn-j713-input update-picker` from macOS. This requires the original
stage-two backup and a matching input supplement in the release bundle.
The command checks the EFI loader, kernel, original initramfs and root
partition. It leaves stage two and the original initramfs intact. It backs up
the loader and entry as sibling `.before-picker` files, installs the ARM64
picker and adds a second initrd. The entry uses lowercase GPT UUID digits
because mkinitcpio preserves the case of the by-partuuid lookup. The trial
uses rootwait and removes quiet and splash to expose Linux boot failures.
The picker itself shows only boot entries and the selected arrow.

To regenerate the local supplement, use Python with `dissect.extfs` installed
and run `python3 tools/finn-j713-initrd ROOTFS.img BUNDLE_DIR` on macOS with
the uncompressed ext4 root image and its matching staged bundle. The helper
checks kernel identity and module versions. It packages the local J713
trackpad firmware and DockChannel, RTKit and HID modules in a separate gzip
cpio archive with a hook for the staged mkinitcpio configuration. Keep the
firmware local. The emergency hook lists partition links and selected kernel
messages if root fails to mount. The J713 owner confirmed keyboard and trackpad input.
The owner also confirmed keyboard illumination and Caps Lock indication.
The compositor now delivers relative motion synchronously so consecutive
samples accumulate. Adjacent motion events are combined before rendering. Trackpads use default
libinput acceleration and start at 85% tracking speed. Mouse tracking,
trackpad tracking, wheel speed and two-finger scrolling have separate sliders.

### Internal speakers (J713)

FinnOS ships a J713 speaker profile and speaker route:

- `/usr/share/speakersafetyd/apple/j713.conf` models the two woofers and two
  tweeters and limits coil and magnet temperature.
- `/etc/udev/rules.d/96-finn-j713-speakers.rules` starts `speakersafetyd.service`
  when the `AppleJ713` sound card appears. The stock upstream rule does not list
  this card.
- `/etc/wireplumber/wireplumber.conf.d/99-z-finn-j713-speakers.conf` turns off
  Pro Audio for this card, re-enables only the HiFi speaker PCM at 48 kHz and
  attaches Aurora's `/usr/share/asahi-audio/j413/graph-j713.json` filter. The
  stock aurora-audio rules keep both raw speaker PCMs muted.

These files come from the hardware-tested upstream J713 configuration in
[omarchy-pkgs#4599](https://github.com/omacom/omarchy-pkgs/issues/4599). The
profile uses the J413/J613 speaker models with the measured J713 tweeter magnet
constant (`tau_magnet = 25.0`). Upstream reviewers note that it is less
conservative than Apple's own tuning in some ranges. They were not re-tested on
this FinnOS image. The planned replacement is Aurora Silicon's
[`speakerguardd`](https://github.com/aurora-silicon/speakerguardd) v2 with the
Mac's own extracted macOS speaker tuning; it is not in the package repository
used by FinnOS yet. Do not raise the limits in `j713.conf` by hand.

After an update, reboot, or run `sudo udevadm control --reload-rules`,
`sudo udevadm trigger --subsystem-match=sound` and
`systemctl --user restart wireplumber` once. Then check with
`systemctl status speakersafetyd` and `finn-apple-silicon-setup status`. The
Sound page shows a warning while the profile is missing. External outputs
(3.5mm headphones, USB-C, HDMI/DP, Bluetooth) stay selectable in all cases.
Built-in microphone support (`aurora-audio` / AOP) is packaged in the Apple
Silicon image but not yet verified on physical FinnOS J713 hardware, and Touch ID
(`aurora-sep` via `finn-apple-touch-id.service`) remains opt-in per
`XART-SAFETY.md`.

`tools/finn-j713-input rollback` restores direct boot and restores the EFI
loader and entry when the installed and backup hashes match the trial record.
It retains the unused supplemental archive and backups on the ESP.


To replace an earlier picker after rebuilding, rerun
`tools/finn-j713-input update-picker`. The update checks both current files
and their original backups against the previous installation record, then
replaces only changed files and refreshes the record. A mismatched record
stops the update. Keep the original bundle and backups for rollback.


### Updating keyboard lighting on an existing J713

After building the ARM64 desktop and passing the strict 16 KiB audit, stage
the matching binaries and libraries on the build guest.

```sh
DESTDIR="$PWD/led-stage" cmake --install build
tools/finn-j713-lights "$PWD/led-stage/usr/local" > FinnLights.run
```

Copy your trusted local build to the Air. From its directory in FinnOS,
run `sudo bash FinnLights.run` and reboot after success. The updater checks
the board, payload digest and dynamic linking, then backs up six desktop
files under `/var/backups/finn-j713-lights`. It sets the built-in keyboard
light to half brightness once if it was off. An existing backup blocks a
second install. To restore those six files, run
`sudo bash FinnLights.run rollback` and reboot. Adjust brightness separately
in Settings. Neither operation changes boot files or firmware.

Check the slider at 0, 50 and 100 percent, then return to 50. Type
`a`, toggle Caps Lock, type `a`, toggle again and type `a`. Expect `aAa`
and an off, on, off LED sequence. If either light fails, capture
`finn-apple-silicon-setup status` as the desktop user.
