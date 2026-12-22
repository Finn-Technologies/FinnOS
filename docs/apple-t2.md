# Intel MacBooks with Apple T2

The 2020 Intel MacBook Air (`MacBookAir9,1`) uses the experimental **x86_64 T2** profile. It also covers the other [Intel T2 MacBook profiles](macbook-support.md). Check [Apple's model list](https://support.apple.com/en-us/103265) if unsure. The M1 Air uses the [Apple Silicon image](apple-silicon.md).

A regular PC image can identify the Air and still lack its built-in keyboard and trackpad. Those devices connect through the T2 chip. The optional image includes the [t2linux kernel](https://wiki.t2linux.org/guides/postinstall/) and loads the virtual USB controller, `hid-apple` keyboard driver and [patched `hid-magicmouse` trackpad driver](https://github.com/t2linux/linux-t2-patches) before the installer needs input. The same drivers and kernel options carry through to the installed system and Recovery.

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

Preview the file first. If the Bluetooth pair is missing, Wi-Fi can still be installed separately. To install, confirm that the applicable terms permit local use on this Mac.

```sh
finn-t2-firmware ~/Downloads/firmware.tar
sudo finn-t2-firmware ~/Downloads/firmware.tar --install --accept-license
```

The helper reads a local archive, checks the detected MacBook and selects files for its radio family. It refuses conflicting files and never reloads active drivers. Restart, then test Wi-Fi association and Bluetooth pairing. Changes made only in a live session disappear at reboot. Use 5 GHz Wi-Fi if Bluetooth audio breaks up on 2.4 GHz.

## Build the image

Use a clean checkout on a native x86_64 Linux builder with the usual [ISO prerequisites](../base/README.md). The packages and repository database must be signed by a key the builder already trusts. Keep signing keys and artifacts outside the checkout.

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

The T2 profile uses the native builder. Both the media build and the offline installer check the resulting initramfs for the early T2 modules. The build repository URL is local to the builder. Provision the signed repository separately for installed system updates.

### Tested kernel provenance

The [7.3.8.arch1-2 binary](https://github.com/NoaHimesaka1873/linux-t2-arch/releases/tag/v7.3.8.arch1) used for verification had SHA-256 `d91949c8ba278253468552ec119cbfefad8a3bb86bf54e5495d661d9eb2d1997`. Its `.BUILDINFO` recipe hash matched the [revision 2 packaging files](https://github.com/NoaHimesaka1873/linux-t2-arch/tree/36a011a4d7cc12dd2f9cabcb48e4e255a6d8b515) with [this patch set](https://github.com/t2linux/linux-t2-patches/tree/b0de84161e5e39c1eaa8b32d63c6fe82f97e9db0). For another version, match the recipe hash again before archiving the corresponding sources. The release tag alone can point to an earlier package revision.

## Verification limits

Host tests cover the model profiles, staged boot menus, initramfs checks and synthetic firmware imports. In x86_64 QEMU, a diagnostic image with a reduced package set booted from a virtual USB drive. The installed system’s normal and Recovery entries also booted the T2 kernel through both FinnOS’s EFI loader and systemd-boot. These checks used a diagnostic process and the `MacBookAir9,1` model identifier. QEMU lacks the physical T2 controller, so the virtual USB driver deferred initialization.

Keyboard, trackpad, camera, audio routing, Wi-Fi, Bluetooth and suspend/resume still need physical testing. Touch ID on Intel Macs is outside this profile. See the [upstream hardware matrix](https://wiki.t2linux.org/state/).
