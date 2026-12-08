# FinnOS in VMware Fusion

## Release 0.0.2 on Fusion 26.0.1

On 8 December 2026 the ARM64 release installed with a workaround on Apple
Silicon. Both the published checksum and the GitHub asset digest matched the
downloaded ISO. The ARM64 firmware reported “No Media” for the connected SATA
CD-ROM. Its EFI shell listed a CD-ROM block device without a filesystem. The
Linux kernel had not started, and the serial log was empty at that point.

The release has a 195 MiB EFI image and a zero sector count in its El Torito
catalog. A diagnostic copy with only the count changed to 65,532 reached the
systemd-boot menu, then returned to firmware. A separate, read-only CD with a
16 MiB FAT16 boot image and standalone ARM64 GRUB loaded the original ISO's
kernel and initramfs using the release GRUB menu.

The VM used four CPUs, 6144 MiB of RAM, UEFI with Secure Boot off, NAT
with an e1000e adapter, serial output to a file and the PCI bridges shown
below. The only writable drive was a new 64 GiB NVMe disk created with
`vmware-vdiskmanager`. The boot helper occupied SATA 0:0 and the unmodified
release ISO occupied SATA 0:1. Recovery identified the target as
`/dev/nvme0n1`. **Install FinnOS → Erase disk** installed the offline
system and displayed “FinnOS is installed.” After shutdown, both CD-ROMs
were detached. The NVMe boot reached first-time setup and detected Ethernet.

After account setup the desktop started with the shipped renderer. On restart,
the operator pressed Return on the highlighted **FinnOS (A)** entry and
unlocked the session. The desktop returned. The following checks ran in
Terminal on that boot.

| Guest check | Observed result |
| --- | --- |
| `uname -m` and `systemd-detect-virt` | `aarch64` and `vmware` |
| `finn-update status` | FinnOS 0.0.2 stable, committed slot A, systemd-boot A/B layout |
| `systemctl is-active finn-comp finn-session finn-shell` | All three active |
| `systemctl --failed` | Zero failed units |
| `ip -br -4 addr` | `enp2s0` up with a NAT IPv4 address |
| `ls -l /etc/udev/rules.d/99-finn-touchpad.rules` | File present, 926 bytes |

### Reproduce the 0.0.2 boot helper

In an ARM64 Linux checkout with GRUB, dosfstools, mtools and xorriso installed,
build a separate optical image from the release menu. The helper carries no
installation payload. Its volume label must differ from the release's
`FINNOS` label so GRUB finds the original CD.

```sh
helper_dir=$(mktemp -d)
git show v0.0.2:base/boot/grub/grub.cfg > "$helper_dir/grub.cfg"
mkdir -p "$helper_dir/cd/boot"
(
    cd "$helper_dir" || exit 1
    grub-mkstandalone -O arm64-efi --locales='' --fonts='' --themes='' \
        --modules='part_gpt part_msdos fat iso9660 search search_label normal linux' \
        -o BOOTAA64.EFI "boot/grub/grub.cfg=$PWD/grub.cfg" &&
    truncate -s 16M cd/boot/esp.img &&
    mkfs.fat -F 16 -n FINNHELP cd/boot/esp.img &&
    mmd -i cd/boot/esp.img ::/EFI ::/EFI/BOOT &&
    mcopy -i cd/boot/esp.img BOOTAA64.EFI ::/EFI/BOOT/ &&
    xorriso -as mkisofs -V FINNHELP -e boot/esp.img -no-emul-boot \
        -o finnos-boot-helper.iso cd &&
    xorriso -indev finnos-boot-helper.iso -report_el_torito plain
)
```

The tested helper's UEFI entry reported 32,768 sectors. Copy
`$helper_dir/finnos-boot-helper.iso` to the Mac. Create a new guest using
the ARM64 VMX below and a fresh disk in its bundle. The disk creation command
was `vmware-vdiskmanager -c -s 64GB -a lsilogic -t 0 FinnOS.vmdk`. The
VMX attaches this file to `nvme0:0`. Connect the helper and original ISO
as SATA CD-ROM images at power on, with the helper first in the CD boot
order. Verify the installer names only the new NVMe disk before choosing
**Erase disk**. After it reports completion, shut down, disconnect both CD
devices and start the guest from the disk.

[Download FinnOS 0.0.2](https://github.com/Finn-Technologies/FinnOS/releases/tag/v0.0.2)

## Release 0.0.1B through Lima disk conversion

FinnOS 0.0.1B (`857fab9`) was verified on an Apple M5 with Fusion 26.0.1.
The guest booted from its virtual NVMe disk, acquired an IPv4 address over NAT,
and displayed the first-time setup welcome screen after both boot and restart.
The VM uses a single system partition and Qt software rendering. Verification
covered boot, networking and the welcome screen. The account setup, accelerated
graphics and the installer’s A/B recovery and update workflow are outside this
check.

### Build 0.0.1B in a copy of the Lima guest

Start with the ARM64 development VM from the [Lima instructions](README.md#on-an-apple-silicon-mac-aarch64).
Shut it down before cloning. Use a development disk without completed
first-time setup if you want to see the welcome screen on first boot in Fusion.

Run these commands on the Mac from a FinnOS checkout. `finnos` is the source
Lima instance and `finnos-fusion-build` is the disposable copy.

```sh
git fetch --tags origin
git worktree add --detach ../finnos-0.0.1B v0.0.1B
limactl clone --tty=false --mount-none finnos finnos-fusion-build
limactl start --tty=false finnos-fusion-build
builder_dir=$(limactl list --format '{{.Dir}}' finnos-fusion-build)
(
    cd ../finnos-0.0.1B
    FINN_HOST=lima-finnos-fusion-build \
        FINN_SSH_OPTS="-F $builder_dir/ssh.config" \
        FINN_REMOTE='~/finnos-0.0.1B' \
        vm/deploy.sh --no-restart
)
```

If package downloads return HTTP 404 for old versions, bring the staging VM
up to date with a full `sudo pacman -Syu` and retry `vm/deploy.sh`. The Lima
setup keeps the `NoExtract` exclusions for device trees and the compressed
kernel so the kernel upgrade fits on its small EFI partition. If the space
check still counts the excluded files, verify the space required for the kernel
and initramfs and see the one-transaction space-check workaround in
[`vm/lima-setup.sh`](lima-setup.sh).

### Prepare the copied 0.0.1B disk for Fusion

Enter the staging guest with `limactl shell finnos-fusion-build`. Run the
following in that guest. The Lima disk has a FAT EFI partition mounted at
`/boot` and a Btrfs root. The boot entry uses the filesystem UUID so it boots
when Fusion presents the disk as NVMe. The wired DHCP configuration matches
the guest kernel’s `e1000e` driver.

```bash
sudo bash <<'GUEST'
set -euo pipefail
root_uuid=$(findmnt -n -o UUID /)
test -n "$root_uuid"
test "$(findmnt -n -o FSTYPE /boot)" = vfat
test -s /boot/Image
test -s /boot/initramfs-linux.img

mkdir -p /boot/EFI/BOOT /boot/loader/entries
cp /usr/lib/systemd/boot/efi/systemd-bootaa64.efi /boot/EFI/BOOT/BOOTAA64.EFI
cat > /boot/loader/loader.conf <<'EOF'
default finnos.conf
timeout 0
editor no
EOF
cat > /boot/loader/entries/finnos.conf <<EOF
title FinnOS (ARM64)
linux /Image
initrd /initramfs-linux.img
options root=UUID=$root_uuid rw console=ttyAMA0,115200 console=tty0
EOF

install -d /etc/systemd/network /etc/mkinitcpio.conf.d
cat > /etc/systemd/network/05-fusion.network <<'EOF'
[Match]
Driver=e1000e

[Network]
DHCP=ipv4
EOF
cat > /etc/mkinitcpio.conf.d/40-fusion.conf <<'EOF'
MODULES+=(vmwgfx)
EOF
mkinitcpio -p linux-aarch64

install -d /etc/systemd/system/finn-comp.service.d
cat > /etc/systemd/system/finn-comp.service.d/renderer.conf <<'EOF'
[Service]
Environment=QT_QPA_PLATFORM=linuxfb
Environment=QT_QPA_FB_DRM=1
Environment=QT_QPA_FB_HIDECURSOR=1
Environment=QT_QUICK_BACKEND=software
EOF

hostnamectl set-hostname finnos-fusion
touch /etc/cloud/cloud-init.disabled
systemctl disable lima-guestagent.service
sync
GUEST
```

### Create the Fusion VM for the converted 0.0.1B disk

Return to the Mac shell, stop the staging guest and convert its quiescent
QCOW2 disk. The block looks up the staging disk again, so it also works in a
new terminal. Use an unused destination path for the new VM bundle.

```sh
builder_dir=$(limactl list --format '{{.Dir}}' finnos-fusion-build)
bundle="$HOME/Virtual Machines.localized/FinnOS ARM64.vmwarevm"
fusion_tools='/Applications/VMware Fusion.app/Contents/Library'
limactl stop finnos-fusion-build &&
    mkdir -p "$(dirname "$bundle")" &&
    mkdir "$bundle" &&
    qemu-img convert -f qcow2 -O vmdk -o subformat=monolithicSparse \
        "$builder_dir/disk" "$bundle/FinnOS.vmdk" &&
    "$fusion_tools/vmware-vdiskmanager" -e "$bundle/FinnOS.vmdk"
```

Save the following as `FinnOS ARM64.vmx` in the new bundle. The PCI bridges
and slot assignments are part of the working configuration. Fusion rejected
the Ethernet adapter before boot when the hand-written VMX lacked them.

```ini
.encoding = "UTF-8"
config.version = "8"
virtualHW.version = "22"
virtualHW.productCompatibility = "hosted"
displayName = "FinnOS ARM64"
guestOS = "arm-other7xlinux-64"
firmware = "efi"
uefi.secureBoot.enabled = "FALSE"
pciBridge0.present = "TRUE"
pciBridge0.pciSlotNumber = "17"
pciBridge4.present = "TRUE"
pciBridge4.virtualDev = "pcieRootPort"
pciBridge4.functions = "8"
pciBridge4.pciSlotNumber = "21"
pciBridge5.present = "TRUE"
pciBridge5.virtualDev = "pcieRootPort"
pciBridge5.functions = "8"
pciBridge5.pciSlotNumber = "22"
pciBridge6.present = "TRUE"
pciBridge6.virtualDev = "pcieRootPort"
pciBridge6.functions = "8"
pciBridge6.pciSlotNumber = "23"
pciBridge7.present = "TRUE"
pciBridge7.virtualDev = "pcieRootPort"
pciBridge7.functions = "8"
pciBridge7.pciSlotNumber = "24"
numvcpus = "4"
cpuid.coresPerSocket = "4"
memsize = "6144"
nvram = "FinnOS ARM64.nvram"
nvme0.present = "TRUE"
nvme0.pciSlotNumber = "224"
nvme0:0.present = "TRUE"
nvme0:0.fileName = "FinnOS.vmdk"
ethernet0.present = "TRUE"
ethernet0.pciSlotNumber = "160"
ethernet0.startConnected = "TRUE"
ethernet0.connectionType = "nat"
ethernet0.addressType = "generated"
ethernet0.virtualDev = "e1000e"
usb.present = "TRUE"
usb.pciSlotNumber = "32"
usb_xhci.present = "TRUE"
usb_xhci.pciSlotNumber = "192"
sound.present = "TRUE"
sound.pciSlotNumber = "33"
sound.virtualDev = "hdaudio"
sound.autoDetect = "TRUE"
mks.enable3d = "FALSE"
svga.present = "TRUE"
svga.autodetect = "TRUE"
serial0.present = "TRUE"
serial0.fileType = "file"
serial0.fileName = "serial.log"
serial0.startConnected = "TRUE"
```

Start it from the Mac shell or open the bundle in Fusion.

```sh
"$fusion_tools/vmrun" -T fusion start "$bundle/FinnOS ARM64.vmx" gui
```

In the guest, `uname -m` should print `aarch64` and `systemd-detect-virt`
should print `vmware`. `findmnt -n -o SOURCE /` shows the NVMe root device.
Check `networkctl status` for an IPv4 address and verify that `finn-comp`,
`finn-session` and `finn-shell` are active with `systemctl is-active`. Use the
Fusion window to check first-time setup, and look at `serial.log` in the VM
bundle if the graphical session stalls before the welcome screen.

The converted disk carries the Lima guest’s development accounts, SSH keys
and any development sudo rules. After completing first-time setup, use your
new administrator account to remove temporary access you no longer need.
