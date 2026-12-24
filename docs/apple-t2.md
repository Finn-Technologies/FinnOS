# Intel MacBooks with Apple T2

The 2020 Intel MacBook Air (`MacBookAir9,1`) uses the experimental **x86_64 T2** profile. The same profile covers the other [Intel T2 MacBook models](macbook-support.md). Check [Apple's model list](https://support.apple.com/en-us/103265) if the model name is unclear. The M1 Air uses the [Apple Silicon image](apple-silicon.md).

A regular PC image can identify the Air and still lack its built-in keyboard and trackpad because those devices connect through the T2 chip. The T2 image includes the [t2linux kernel](https://wiki.t2linux.org/guides/postinstall/) and loads the virtual USB controller, the `hid-apple` keyboard driver and the [patched `hid-magicmouse` trackpad driver](https://github.com/t2linux/linux-t2-patches) before the installer needs input. The installed system and Recovery use the same drivers and kernel options.

**Keep macOS on the Mac.** It supplies the wireless firmware, Disk Utility and a recovery route. Make a verified backup on another disk. Export the [radio firmware](#wi-fi-and-bluetooth) before changing partitions.

## Prepare a dual boot

1. Read [Apple's Startup Security Utility](https://support.apple.com/en-us/102522) and the [T2 preinstallation guide](https://wiki.t2linux.org/guides/preinstall/). Booting this experimental medium needs **No Security** and **Allow booting from external or removable media** in macOS Recovery. Both settings lower startup protection. Record the original policy and keep any firmware password available. The [owner-signed PC image](secure-boot.md) does not support T2 machines.
2. Open Disk Utility, show all devices and select the physical disk. Create a **partition** for FinnOS and keep the existing APFS container and EFI partition. An extra APFS volume shares container space and cannot serve as the install target. Use a disposable exFAT partition with a clear label, or leave unallocated space. Stop if Disk Utility cannot make room. A separate empty drive also works.
3. Hold **Option** at startup and select **EFI Boot**. If the entry is missing, check the startup policy, image checksum and USB connection. Try a direct port or a narrow stick that leaves the nearby port free.
4. In the live shell, run `lsblk -o PATH,SIZE,MODEL,FSTYPE,PARTTYPE,LABEL`. Match the target by size and label. Choose **partition** for the prepared exFAT target. Its contents are erased. Choose **dualboot-free** for unallocated space. The installer cannot shrink APFS. Make sure the selected EFI partition belongs to the same disk. Keep it FAT formatted and select **share-boot-efi** when you reuse it.
5. Check that the plan keeps macOS. On a new T2 dual boot with an existing ESP, the installer mounts the ESP at `/boot/efi` and keeps the kernel on the FinnOS partition. This fits a Mac ESP smaller than 300 MiB. Boot macOS and FinnOS separately from the startup picker once before you rely on the install.

The installer checks the model and the selected payload before it writes a partition table. It rejects a generic image on a T2 Mac, whole-disk erasure of an APFS container, APFS as a system target and reformatting an existing T2 EFI partition. Keep an external keyboard and mouse nearby for boot repair, and use current T2 media.

## Try the live system first

1. Back up the Mac, keep macOS available for firmware export and review the [t2linux startup policy and external boot prerequisites](https://wiki.t2linux.org/guides/preinstall/). FinnOS makes no changes to the Mac's startup security policy.
2. Use a T2 build from a trusted builder. Keep a USB keyboard, mouse and wired network adapter available. Select **FinnOS live shell** in the boot menu to test without installing.
3. Run the checks below. Look for the correct model, loaded `t2bce_vhci`, the internal keyboard and trackpad in the input list, and an `AppleT2xN` audio card. A loaded driver alone does not prove a device works.

```sh
finn-macbook-setup detect
finn-macbook-setup status
cat /proc/bus/input/devices
cat /proc/asound/cards
```

Test actual typing, pointer movement and clicking before choosing an install target. Use a single system slot. Generic A/B images lack the T2 kernel. Keep the signed T2 package source available for kernel updates. Installing the stock `linux` package alongside this profile would give two packages the same boot filenames.

## Closing the lid

New T2 images configure [logind](https://www.freedesktop.org/software/systemd/man/latest/logind.conf.html) to request a lock on battery or external power, ignore a docked lid and leave idle suspend off. The computer stays awake and can still draw power and produce heat. **Shut down before putting it in a bag.** [Suspend and resume remain experimental](https://wiki.t2linux.org/state/) and can require a forced shutdown. Save your work before any sleep test.

On an installed T2 desktop, `finn-t2-lid.service` relays an undocked lid close to the signed-in shell. It ignores a dock or multiple connected displays. Opening the lid never requests an unlock. The live root console has no desktop lock screen. Keep the live machine attended.

After signing in on the installed machine, check the service and effective policy. Save your work, disconnect the dock and external screens, close the lid, then reopen it. Verify that the lock screen requires authentication. Repeat on AC power. Record any failure before relying on the lock.

```sh
systemctl status finn-t2-lid.service
systemd-analyze cat-config systemd/logind.conf
```

`finn-macbook-setup apply --dry-run` previews the model-specific files. `sudo finn-macbook-setup apply` also writes the lid policy on a T2 Mac. The helper alone cannot add the installed desktop service to an older image. `sudo finn-macbook-setup revert` removes the generated MacBook overrides and leaves an edited lid file intact. Restart after applying or reverting. Removing the policy can restore automatic suspend.

## Power, Thunderbolt and audio

FinnOS leaves T2 fan curves and SMC power limits to the platform. It installs no T2 fan controller. Keep vents clear and stop a sustained test if the machine becomes unusually hot. Power-saving utilities cannot enforce the missing SMC limits.

For a Thunderbolt issue, first capture a baseline report. If GRUB offers menu editing, select **FinnOS live shell**, press **e**, append `pcie_ports=native` to the `linux` line and boot with **Ctrl+X** for a single trial. Reboot without the edit afterwards. Avoid combining it with `pcie_ports=compat`. The [kernel parameter reference](https://www.kernel.org/doc/html/latest/admin-guide/kernel-parameters.html) warns that forcing native PCIe services can conflict with firmware. Leave `pci=noaer` off for normal use. It disables PCIe Advanced Error Reporting and can hide the very errors needed to diagnose a slow resume. Neither option is a verified fix for this Air.

The [T2 audio profiles](https://wiki.t2linux.org/guides/audio-config/) provide routing. They supply no model-specific speaker protection or microphone processing. **Keep the internal speakers muted for initial testing.** A safe maximum playback level has not been established. Use an external audio device for playback. The internal microphone can be quiet even when the correct profile is selected.

As the signed-in user, run `wpctl status`. Find the built-in microphone under **Sources** and substitute its numeric ID below. Note the original level, record a short sample, then increase the input one step and compare. The [WirePlumber limit](https://pipewire.pages.freedesktop.org/wireplumber/man/wpctl.html) here caps the **microphone** at 100%. Reduce the level if the sample clips. Leave output gain unchanged.

```sh
wpctl get-volume "${MIC_ID:?set the microphone source ID}"
wpctl set-volume --limit 1.0 "${MIC_ID:?set the microphone source ID}" 5%+
wpctl get-volume "${MIC_ID:?set the microphone source ID}"
```

## Wi-Fi and Bluetooth

Keep macOS available on the same Mac for firmware export and recovery. The 2020 Air uses BCM4377. The in-kernel `brcmfmac` driver needs Wi-Fi firmware from macOS. For Bluetooth on this Air and on `MacBookPro15,4` and `MacBookPro16,3`, use macOS Monterey or later. The [Bluetooth driver](https://github.com/torvalds/linux/blob/master/drivers/bluetooth/hci_bcm4377.c) uses a `.bin` and a `.ptb` with the same variant name.

On macOS, follow **Method 2** in the [t2linux firmware guide](https://wiki.t2linux.org/guides/wifi-bluetooth/). Download the [export script](https://wiki.t2linux.org/tools/firmware.sh) to Downloads and inspect it first. Check that you have Python 3 and move any earlier `firmware.tar` out of the way. Run the reviewed script as your own account.

```sh
cd "$HOME/Downloads"
python3 --version
bash ./firmware.sh create_archive
tar -tf firmware.tar
```

Copy only `firmware.tar` to the installed system using private storage. Keep it out of the source tree, ISO and diagnostic reports. To see filename patterns before exporting, run `finn-t2-firmware --model MacBookAir9,1 --expect` on FinnOS. The radio selects the board and antenna variant. The archive preview lists the exact matching filenames for its family.

Preview the archive first. If the Bluetooth pair is missing, the helper can still install Wi-Fi. The install command writes files only after you confirm that the license permits local use on this Mac.

```sh
finn-t2-firmware ~/Downloads/firmware.tar
sudo finn-t2-firmware ~/Downloads/firmware.tar --install --accept-license
```

The helper checks the local archive and the detected MacBook, then selects files for the radio family. It accepts the flat archive from the official script and files under a leading `brcm/` prefix. Unrelated entries are ignored. Duplicate radio files, path traversal, links to missing entries and conflicting installed files stop the import.

The preview and `--status` list each radio variant and name missing `.txt`, `.clm_blob`, `.txcap_blob` or Bluetooth `.ptb` files. The helper does not reload active drivers. Restart, then test Wi-Fi association and Bluetooth pairing. Firmware installed in a live session is gone after reboot. Use 5 GHz Wi-Fi if Bluetooth audio breaks up on 2.4 GHz.

## Capture a hardware report

Run `finn-macbook-setup report --redact` on the Mac. The command detects the model, prints to the terminal and makes no network request. Redirect the output to a new file in your home directory if you need a copy. Review the text before you share it. Keep raw kernel messages and the firmware archive private.

The report lists driver states, missing boot options, the numeric kernel version, Apple input IDs and device classes, T2 audio profiles and counts of matching firmware files. Bluetooth needs a `.bin` and a `.ptb` with the same variant. Zero pairs means you need another export. A positive count does not prove which variant the hardware requests. `finn-t2-firmware --status` prints the radio counts and variant details.

The report counts kernel error lines by driver. Access restrictions can hide the kernel log. An unavailable suspend job means that the system has no retained result to report. The job result and kernel counters do not measure how well the display, input and network recovered. Record those observations separately.

### MacBookAir9,1 test record

Use a copy of this table with the report. Record the image revision, live or installed session, then enter pass, failure or untested for each check. An external peripheral cannot verify the built-in device.

| Check | Observation needed | Physical result |
| --- | --- | --- |
| Early input | Type with the internal keyboard in Recovery and after an update | Untested |
| Trackpad | Move, click, scroll and type with a palm near the surface | Untested |
| Display | Check brightness adjustment and reconnect an external screen | Untested |
| Lid | Authenticate after reopening on battery and AC, then check docked behavior | Untested |
| Audio | Check jack routing and play back a short microphone recording | Untested |
| Wi-Fi and Bluetooth | Connect, pair and reconnect after reboot | Untested |
| Camera | Preview locally without uploading a recording | Untested |
| Manual suspend | Record resume time and recheck input, display and radios if attempted | Untested |

The [USB touchpad rule](../base/airootfs/etc/libinput/local-overrides.quirks) matches Apple vendor `05ac`, USB and a touchpad classification. The report checks those selectors against the input and udev records. A match leaves the actual pressure response to be tested. [Upstream](https://wiki.t2linux.org/state/) lists limits on palm rejection and Force Touch. FinnOS has no T2 Force Click or haptic driver.

## Build the image

Use a clean checkout on a native x86_64 Linux builder with the usual [ISO prerequisites](../base/README.md), a C++20 compiler and libsystemd development files for the lid monitor. The packages and repository database must be signed by a key the builder already trusts. Keep signing keys and artifacts outside the checkout.

1. Build or review a current [linux-t2 package](https://github.com/NoaHimesaka1873/linux-t2-arch) with the split `t2bce_dma`, `t2bce_core`, `t2bce_vhci` and `t2bce_audio` modules. Keep the exact kernel sources, configuration, patches and build scripts with any distributed binary. See [NOTICE](../NOTICE).
2. Build the pinned [MIT audio profiles](https://github.com/kekrby/t2-better-audio) as an ordinary user. The recipe installs the PipeWire mixer profiles, udev rule and license without running the interactive upstream installer.
3. Stage both packages with [the signing tools](../repo/README.md). The example assumes your signing account can write to `/srv/finn-t2` and the builder can read it. Set `FINN_GPG_KEY` and `T2_KERNEL_PKG` to your signing fingerprint and reviewed kernel package path.

```sh
work=$(mktemp -d)
cp base/pkgbuilds/apple-t2-audio-config/PKGBUILD "$work/"
(cd "$work" && makepkg)
audio_pkg=$(cd "$work" && makepkg --packagelist)
repo/publish.sh --arch x86_64 --gpg-key "$FINN_GPG_KEY" --repo-dir /srv/finn-t2 \
    "$T2_KERNEL_PKG" "$audio_pkg"
sudo FINN_REPO_URL=file:///srv/finn-t2/finnos/os/x86_64 \
    base/mkfinniso --arch=x86_64 --t2 finnos-x86_64-t2.iso
```

The T2 profile uses the native builder. The media build and the offline installer both check the initramfs for the early T2 modules. The build repository URL works only on the builder. Set up the signed repository separately for updates on the installed Mac.

### Write the image to a USB stick

Put the ISO on a USB stick before you start the Mac. On Linux, check the device name first. `/dev/sdX` must be the USB stick, not an internal disk.

```sh
lsblk -o NAME,SIZE,MODEL
sudo dd if=finnos-x86_64-t2.iso of=/dev/sdX bs=4M status=progress conv=fsync
```

On macOS, use the raw device name from `diskutil list`:

```sh
diskutil list
diskutil unmountDisk /dev/diskN
sudo dd if=finnos-x86_64-t2.iso of=/dev/rdiskN bs=4m status=progress
```

## Update a single-slot installation

Ask the image builder for the signed repository containing `linux-t2` and `apple-t2-audio-config` and its public certificate. The [editorial package channel](repo.md) does not supply the T2 kernel. Check the base mirrors and initialize a missing system keyring as described in that guide. Confirm the **builder's** full signing fingerprint through an independent channel before trusting it. Stop if the certificate differs.

For a certificate saved as `t2-builder.asc`, inspect the primary fingerprint and set `T2_FINGERPRINT` to the independently verified value before running the remaining commands.

```sh
gpg --show-keys --with-fingerprint t2-builder.asc
sudo pacman-key --add t2-builder.asc
sudo pacman-key --finger "${T2_FINGERPRINT:?set the verified primary fingerprint}"
sudo pacman-key --lsign-key "${T2_FINGERPRINT:?set the verified primary fingerprint}"
```

Back up `/etc/pacman.conf`. For a local copy of the repository tree built above, use the following section before the base repositories. For a hosted copy, use the builder's HTTPS URL. Keep just one section per database name. If an existing channel also uses `[finnos]`, ask the builder for a distinct signed database or a combined repository before proceeding.

```ini
[finnos]
SigLevel = Required TrustedOnly
Server = file:///srv/finn-t2/$repo/os/$arch
```

Save a backup and keep working T2 media nearby. Check the current installation, review the transaction, then check the result before restarting.

```sh
sudo finn-macbook-setup t2-boot --check-live
sudo pacman -Syu
sudo finn-macbook-setup t2-boot --check-live
```

New T2 installations check the configured boot mount and preset before kernel transactions and refuse a competing stock kernel. An initramfs post hook (`man mkinitcpio`) checks the primary initramfs on rebuild. A package hook (`man alpm-hooks`) also runs after kernel and image builder updates. The check compares the packaged kernel to the boot copy and looks for all five early input drivers under the newly installed kernel release. It works before that kernel is running. These hooks report failures after a write and cannot roll back a transaction.

**If a check fails, keep the machine running.** Confirm the mount against `/etc/fstab` and review the reported package or preset. Repair the package from the trusted repository, rebuild with `sudo mkinitcpio -p linux-t2` and rerun the check. If the installed keyboard is already unavailable, boot the T2 live shell with external input, identify the FinnOS root with `lsblk -f` and mount it at `/mnt`. Read `/mnt/etc/fstab`, mount any separate boot partition at the corresponding path below `/mnt`, then run `arch-chroot /mnt`. Use the same repair steps there as root. Leave the macOS partitions untouched. Restart only after the check succeeds.

### Tested kernel provenance

The [7.3.8.arch1-2 binary](https://github.com/NoaHimesaka1873/linux-t2-arch/releases/tag/v7.3.8.arch1) used for verification had SHA-256 `d91949c8ba278253468552ec119cbfefad8a3bb86bf54e5495d661d9eb2d1997`. Its `.BUILDINFO` recipe hash matched the [revision 2 packaging files](https://github.com/NoaHimesaka1873/linux-t2-arch/tree/36a011a4d7cc12dd2f9cabcb48e4e255a6d8b515) with [this patch set](https://github.com/t2linux/linux-t2-patches/tree/b0de84161e5e39c1eaa8b32d63c6fe82f97e9db0). For another version, match the recipe hash again before archiving the corresponding sources. The release tag alone can point to an earlier package revision.

## Verification limits

Host tests cover the model profiles, staged boot menus, initramfs checks and synthetic firmware imports. In x86_64 QEMU, a diagnostic image with a reduced package set booted from a virtual USB drive. The installed system’s normal and Recovery entries also booted the T2 kernel through both FinnOS’s EFI loader and systemd-boot. These checks used a diagnostic process and the `MacBookAir9,1` model identifier. QEMU lacks the physical T2 controller, so the virtual USB driver deferred initialization.

An isolated x86_64 guest rebuilt and reinstalled the pinned kernel and rejected an image lacking `hid-magicmouse`. The lid monitor was exercised with synthetic events on a private bus. These checks leave the physical test record above open. This profile has no support for T2 Touch ID, AVE video encoding, automatic hybrid graphics switching or hibernation.
