"""End-to-end hermetic tests for FinnOS offline Recovery Mode installer.

Executes the REAL vm/finn-install.sh across every installation scenario using
an isolated fake-tool + real-filesystem harness (no root, no internet):
  - Clean Erase GPT (UEFI+BIOS hybrid) + FINNOS_RECOVERY offline partition
  - Clean Erase MBR (Legacy BIOS)
  - Clean Erase A/B OTA slots (GPT)
  - Dual-Boot Resize Windows 11 GPT with 100 MiB ESP (/boot/efi) & trailing WinRE
  - Dual-Boot Resize Windows 10 MBR with 3 primary partitions (extended+logical)
  - Dual-Boot Free Space (macOS APFS + unallocated gap + auto-generated ESP)
  - Target Partition on UEFI GPT with NO ESP (auto-splits into 512M ESP + root)
  - Target Partition on Legacy BIOS GPT with NO BIOS Boot (auto-carves ef02)
  - Reinstall Preserve Data (keeps /home, passwd, hostname, oobe_complete)
  - Bootloader Repair (auto-formats broken ESP, rebuilds boot entries)
  - Offline SHA-512 integrity check (valid passes, 1-byte tamper rejected)
  - Zero internet guarantee (mock curl FAILS immediately if ever invoked!)
  - Live USB erase protection & recovery systemd unit wiring.
"""

import gzip
import hashlib
from pathlib import Path
import re
import os
import stat
import subprocess
import tarfile
import tempfile
import unittest


ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
INSTALLER = os.path.join(ROOT, "vm", "finn-install.sh")
MIB = 1024**2


def _partition(number, first, limit, details):
    return f"{number}:{first}B:{limit - 1}B:{limit - first}B:{details};\n"


def _free_range(first, limit):
    return f"1:{first}B:{limit - 1}B:{limit - first}B:free;\n"


class _InstallerHarness:
    """Hermetic fake block-device & tool environment for running vm/finn-install.sh."""

    def __init__(self, tmp_dir, *, pttype="gpt", disk_bytes=64 * 1024**3,
                 live_disk="/dev/sdb", existing_parts=None,
                 parted_print="", parted_free="", esp_size_bytes=512 * 1024**2,
                 create_live_image=True, tamper_sfs=False, use_sfs_only=False):
        tmp_dir = os.path.realpath(tmp_dir)
        self.tmp = tmp_dir
        # The installer archives its payload. A concurrent unit build must not
        # change the archive mid-test or copy local files into a simulated root.
        self.source = Path(tmp_dir) / "source"
        (self.source / "vm").mkdir(parents=True, exist_ok=True)
        (self.source / "vm/finn-chroot.sh").write_bytes((Path(ROOT) / "vm/finn-chroot.sh").read_bytes())
        self.bin_dir = os.path.join(tmp_dir, "bin")
        self.dev_dir = os.path.join(tmp_dir, "dev")
        self.mnt_dir = os.path.join(tmp_dir, "mnt")
        self.airootfs = os.path.join(tmp_dir, "live", "airootfs")
        self.bootmnt = os.path.join(tmp_dir, "live", "bootmnt")
        self.recovery_mnt = os.path.join(tmp_dir, "live", "recovery")
        self.sys_efi = os.path.join(tmp_dir, "sys_efi")
        self.state_dir = os.path.join(tmp_dir, "state")
        self.calls_log = os.path.join(self.state_dir, "calls.log")
        self.sfdisk_log = os.path.join(self.state_dir, "sfdisk.log")
        self.mounts_file = os.path.join(self.state_dir, "mounts.txt")
        self.parts_file = os.path.join(self.state_dir, "parts.txt")
        self.parted_print_file = os.path.join(self.state_dir, "parted_print.txt")
        self.parted_free_file = os.path.join(self.state_dir, "parted_free.txt")
        self.log_file = os.path.join(tmp_dir, "install.log")

        for d in (self.bin_dir, self.dev_dir, self.mnt_dir,
                  self.recovery_mnt, self.sys_efi, self.state_dir):
            os.makedirs(d, exist_ok=True)

        self.disk = os.path.join(self.dev_dir, "nvme0n1")
        with open(self.disk, "wb") as f:
            f.write(b"FAKE_DISK")

        # Create pre-existing partition device nodes.
        self.existing_parts = existing_parts or []
        with open(self.parts_file, "w", encoding="utf-8") as pf:
            for p in self.existing_parts:
                pnode = os.path.join(self.dev_dir, p["name"])
                with open(pnode, "wb") as f:
                    f.write(b"PART")
                parttype = p.get("parttype", "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"
                                 if p.get("fstype") == "vfat" else "0fc63daf-8483-4772-8e79-3d69d8477de4")
                pf.write(f"{pnode}|{p['name']}|{p.get('fstype','')}|{p.get('size',0)}|"
                         f"{p.get('partn',1)}|{parttype}\n")

        with open(self.parted_print_file, "w", encoding="utf-8") as f:
            f.write(parted_print)
        with open(self.parted_free_file, "w", encoding="utf-8") as f:
            f.write(parted_free)
        open(self.mounts_file, "w", encoding="utf-8").close()
        open(self.calls_log, "w", encoding="utf-8").close()

        # Create realistic offline live image + SHA-512 checksum.
        arch = os.uname().machine
        if create_live_image:
            sfs_dir = os.path.join(self.bootmnt, "finn", arch)
            boot_dir = os.path.join(self.bootmnt, "finn", "boot", arch)
            os.makedirs(sfs_dir, exist_ok=True)
            os.makedirs(boot_dir, exist_ok=True)
            with open(os.path.join(boot_dir, "vmlinuz-linux"), "wb") as f:
                f.write(b"FAKE_KERNEL")
            with open(os.path.join(boot_dir, "vmlinuz-linux-aarch64"), "wb") as f:
                f.write(b"FAKE_KERNEL")
            sfs_payload = b"hsqs_FAKE_FINNOS_SQUASHFS_IMAGE_CONTENT_1234567890"
            sfs_path = os.path.join(sfs_dir, "airootfs.sfs")
            with open(sfs_path, "wb") as f:
                f.write(sfs_payload)
            digest = hashlib.sha512(sfs_payload).hexdigest()
            with open(os.path.join(sfs_dir, "airootfs.sha512"), "w", encoding="utf-8") as f:
                f.write(f"{digest}  airootfs.sfs\n")
            if tamper_sfs:
                with open(sfs_path, "wb") as f:
                    f.write(b"hsqs_TAMPERED_IMAGE_CONTENT_1234567890")

            self._populate_rootfs(Path(self.state_dir) / "sfs" if use_sfs_only else self.airootfs)

        self._install_mock_tools(pttype=pttype, disk_bytes=disk_bytes,
                                 live_disk=live_disk, esp_size_bytes=esp_size_bytes)

    def _system_binaries(self, root_dir, arch):
        machine = 62 if arch == "x86_64" else 183
        for name in ("usr/bin/bash", "usr/lib/systemd/systemd"):
            binary = Path(root_dir) / name
            binary.parent.mkdir(parents=True, exist_ok=True)
            binary.write_bytes(b"\x7fELF\x02\x01" + bytes(12) + machine.to_bytes(2, "little"))
            binary.chmod(0o755)

    def _populate_rootfs(self, root_dir):
        for rel in (
            "usr/bin",
            "usr/local/bin",
            "var/lib/pacman/local/base",
            "usr/lib/modules/test",
            "var/lib/finn",
            "etc/systemd/system/graphical.target.wants",
            "etc/systemd/system/getty@tty1.service.d",
            "root",
        ):
            os.makedirs(os.path.join(root_dir, rel), exist_ok=True)
        self._system_binaries(root_dir, os.uname().machine)
        (Path(root_dir) / "etc/os-release").write_text("ID=finnos\n")
        (Path(root_dir) / "var/lib/pacman/local/base/desc").write_text("base\n")
        (Path(root_dir) / "usr/lib/modules/test/modules.dep").write_text("module\n")
        for b in ("finn-comp", "finn-session", "finn-shell", "finn-wallpaper", "recovery-mode"):
            bp = os.path.join(root_dir, "usr/local/bin", b)
            with open(bp, "w", encoding="utf-8") as f:
                f.write("#!/bin/sh\nexit 0\n")
            os.chmod(bp, 0o755)
        # Live-ISO markers that installer MUST strip on installed root.
        for port in ("ttyS0", "ttyAMA0"):
            unit = Path(root_dir) / "etc/systemd/system" / f"serial-getty@{port}.service.d"
            unit.mkdir(parents=True, exist_ok=True)
            (unit / "autologin.conf").write_text("live\n")
        for frel in ("root/.zprofile", "root/.bash_profile", "root/.hushlogin", "etc/machine-id",
                     "etc/systemd/system/getty@tty1.service.d/autologin.conf",
                     "var/lib/finn/oobe_complete"):
            with open(os.path.join(root_dir, frel), "w", encoding="utf-8") as f:
                f.write("live\n")

    def _write_tool(self, name, body):
        path = os.path.join(self.bin_dir, name)
        with open(path, "w", encoding="utf-8") as f:
            f.write("#!/bin/bash\nset -euo pipefail\n" + body + "\n")
        os.chmod(path, 0o755)

    def _install_mock_tools(self, *, pttype, disk_bytes, live_disk, esp_size_bytes):
        st = self.state_dir
        dev = self.dev_dir
        disk = self.disk

        # STRICT ZERO-INTERNET GUARD: if curl is EVER called, fail the test immediately!
        self._write_tool("curl", f"""
echo "NETWORK_CALL_FORBIDDEN: curl $*" >> "{st}/calls.log"
echo "ERROR: curl invoked during offline installation!" >&2
exit 99
""")

        self._write_tool("lsblk", f"""
echo "lsblk $*" >> "{st}/calls.log"
args="$*"
if [[ "$args" == *"-nrpo FSTYPE,LABEL"* ]]; then
    if [ -f "{st}/filesystems" ]; then cat "{st}/filesystems"; fi
    exit 0
fi
if [[ "$args" == *"-dno TYPE"* ]]; then
    echo "disk"
    exit 0
fi
if [[ "$args" == *"-bno SIZE -d"* ]]; then
    echo "{disk_bytes}"
    exit 0
fi
if [[ "$args" == *"-nrdpo PKNAME,PARTTYPE"* ]]; then
    target="${{@: -1}}"
    awk -F'|' -v p="$target" '$1==p{{print "{disk}",$6; exit}}' "{st}/parts.txt"
    exit 0
fi
if [[ "$args" == *"-dnro PARTTYPE,PARTLABEL,LABEL"* ]]; then
    target="${{@: -1}}"
    awk -F'|' -v p="$target" '$1==p{{print $6,$7,$8; exit}}' "{st}/parts.txt"
    exit 0
fi
if [[ "$args" == *"-bno SIZE"* || "$args" == *"-dnbo SIZE"* ]]; then
    target="${{@: -1}}"
    sz=$(awk -F'|' -v p="$target" '$1==p{{print $4; exit}}' "{st}/parts.txt" 2>/dev/null || true)
    echo "${{sz:-{esp_size_bytes}}}"
    exit 0
fi
if [[ "$args" == *"-brno TYPE,PARTN,PARTTYPE,SIZE,FSTYPE"* ]]; then
    echo disk
    awk -F'|' '{{print "part",$5,$6,$4,$3}}' "{st}/parts.txt"
    exit 0
fi
if [[ "$args" == *"-rno TYPE,PARTN,PARTTYPE"* ]]; then
    echo disk
    awk -F'|' '{{print "part",$5,$6}}' "{st}/parts.txt"
    exit 0
fi
if [[ "$args" == *"-dnro START"* ]]; then
    target="${{@: -1}}"
    n=$(awk -F'|' -v p="$target" '$1==p{{print $5; exit}}' "{st}/parts.txt")
    awk -F: -v n="$n" '$1==n{{printf "%.0f\\n", $2/512; exit}}' "{st}/parted_print.txt"
    exit 0
fi
if [[ "$args" == *"-no PARTN"* || "$args" == *"-dnro PARTN"* ]]; then
    target="${{@: -1}}"
    n=$(awk -F'|' -v p="$target" '$1==p{{print $5; exit}}' "{st}/parts.txt" 2>/dev/null || true)
    if [ -z "$n" ]; then
        n=$(printf '%s' "$target" | sed -E 's/.*[^0-9]([0-9]+)$/\\1/')
    fi
    echo "$n"
    exit 0
fi
if [[ "$args" == *"-srno PATH"* ]]; then
    target="${{@: -1}}"
    echo "$target"
    if [[ "$target" == "/dev/mapper/live" ]]; then
        echo "/dev/mapper/luks"
        echo "{disk}p1"
        echo "{disk}"
    elif [[ "$target" == "{live_disk}"* ]]; then
        echo "{live_disk}"
    else
        echo "{disk}"
    fi
    exit 0
fi
if [[ "$args" == *"-rno PATH,TYPE,RO,MOUNTPOINTS"* ]]; then
    if [ -f "{st}/block-tree" ]; then
        cat "{st}/block-tree"
    else
        echo "{disk} disk 0"
        awk -F'|' '{{print $1 " part 0"}}' "{st}/parts.txt"
    fi
    exit 0
fi
if [[ "$args" == *"-lno PATH,TYPE"* ]]; then
    echo "{disk} disk"
    awk -F'|' '{{print $1 " part"}}' "{st}/parts.txt"
    exit 0
fi
if [[ "$args" == *"-lno NAME,TYPE"* ]]; then
    echo "$(basename "{disk}") disk"
    awk -F'|' '{{print $2 " part"}}' "{st}/parts.txt"
    exit 0
fi
if [[ "$args" == *"-lno NAME"* ]]; then
    echo "$(basename "{disk}")"
    awk -F'|' '{{print $2}}' "{st}/parts.txt"
    exit 0
fi
echo "NAME SIZE TYPE"
""")

        self._write_tool("blkid", f"""
echo "blkid $*" >> "{st}/calls.log"
args="$*"
if [[ "$args" == *"-s PTTYPE"* ]]; then
    echo "{pttype}"
    exit 0
fi
if [[ "$args" == *"-s UUID"* ]]; then
    if awk -F'|' -v p="${{@: -1}}" '$1==p && $3=="vfat"{{vfat=1}} END{{exit !vfat}}' "{st}/parts.txt"; then
        echo "A123-BC45"
        exit 0
    fi
    echo "11111111-2222-3333-4444-555555555555"
    exit 0
fi
if [[ "$args" == *"-s TYPE"* ]]; then
    target="${{@: -1}}"
    t=$(awk -F'|' -v p="$target" '$1==p{{print $3; exit}}' "{st}/parts.txt" 2>/dev/null || true)
    echo "${{t:-ext4}}"
    exit 0
fi
exit 0
""")

        self._write_tool("sfdisk", f"""
echo "sfdisk $*" >> "{st}/calls.log"
if [ "$1" = "-d" ]; then
    echo "label: {pttype}"
    exit 0
fi
body="$(cat)"
printf '%s\\n' "$body" > "{st}/sfdisk.log"
# Create partition nodes p1..p6 corresponding to lines in sfdisk spec.
: > "{st}/parts.txt"
idx=0
while IFS= read -r line; do
    [ -n "$line" ] || continue
    case "$line" in label:*) continue ;; esac
    idx=$((idx + 1))
    pnode="{disk}p${{idx}}"
    : > "$pnode"
    echo "$pnode|$(basename "$pnode")|raw|1000000000|$idx" >> "{st}/parts.txt"
done <<< "$body"
""")

        self._write_tool("parted", f"""
echo "parted $*" >> "{st}/calls.log"
args="$*"
if [[ "$args" == *" set "* ]] && [ -e "{st}/reject-flags" ]; then
    exit 1
fi
if [[ "$args" == *"print free"* ]]; then
    cat "{st}/parted_free.txt"
    exit 0
fi
if [[ "$args" == *"print"* ]]; then
    cat "{st}/parted_print.txt"
    exit 0
fi
if [[ "$args" == *" resizepart "* ]]; then
    n="${{@: -2:1}}"
    end="${{@: -1}}"
    end=$((${{end%MiB}} * 1048576))
    if [ -e "{st}/skip-resize" ]; then exit 0; fi
    awk -F: -v n="$n" -v end="$end" 'BEGIN{{OFS=":"}} $1==n{{
        limit=$3+1; $3=sprintf("%.0fB",end-1); $4=sprintf("%.0fB",end-$2);
        printf "1:%.0fB:%.0fB:%.0fB:free;\\n",end,limit-1,limit-end > "{st}/parted_free.txt";
        print $4 > "{st}/new-size"
    }} {{print}}' "{st}/parted_print.txt" > "{st}/layout.tmp"
    mv "{st}/layout.tmp" "{st}/parted_print.txt"
    size=$(tr -d B < "{st}/new-size")
    awk -F'|' -v n="$n" -v sz="$size" 'BEGIN{{OFS="|"}} $5==n{{$4=sz}} {{print}}' "{st}/parts.txt" > "{st}/parts.tmp"
    mv "{st}/parts.tmp" "{st}/parts.txt"
    exit 0
fi
if [[ "$args" == *"mkpart"* ]]; then
    # Allocate next partition number and create fake device node
    max_n=$(awk -F'|' 'BEGIN{{m=0}} {{if($5+0>m) m=$5+0}} END{{print m}}' "{st}/parts.txt")
    next_n=$((max_n + 1))
    if [[ "$args" == *"logical"* ]] && [ "$next_n" -lt 5 ]; then
        next_n=5
    fi
    pnode="{disk}p${{next_n}}"
    : > "$pnode"
    type=0x83
    if [[ "$args" == *"mkpart extended"* ]]; then
        type=0xf
        first="${{@: -2:1}}"
        limit="${{@: -1}}"
        first=$((${{first%MiB}} * 1048576))
        limit=$((${{limit%MiB}} * 1048576))
        echo "$next_n:${{first}}B:$((limit-1))B:$((limit-first))B:::lba;" >> "{st}/parted_print.txt"
    fi
    echo "$pnode|$(basename "$pnode")|raw|20000000000|$next_n|$type" >> "{st}/parts.txt"
    exit 0
fi
exit 0
""")

        self._write_tool("mkfs.vfat", f"""
echo "mkfs.vfat $*" >> "{st}/calls.log"
target="${{@: -1}}"
awk -F'|' -v p="$target" 'BEGIN{{OFS="|"}} $1==p{{$3="vfat"}} {{print}}' "{st}/parts.txt" > "{st}/parts.tmp" && mv "{st}/parts.tmp" "{st}/parts.txt"
""")

        self._write_tool("mkfs.ext4", f"""
echo "mkfs.ext4 $*" >> "{st}/calls.log"
target="${{@: -1}}"
awk -F'|' -v p="$target" 'BEGIN{{OFS="|"}} $1==p{{$3="ext4"}} {{print}}' "{st}/parts.txt" > "{st}/parts.tmp" && mv "{st}/parts.tmp" "{st}/parts.txt"
""")

        self._write_tool("mount", f"""
echo "mount $*" >> "{st}/calls.log"
src="${{@: -2:1}}"
dst="${{@: -1}}"
mkdir -p "$dst"
printf '%s|%s\\n' "$dst" "$src" >> "{st}/mounts.txt"
""")

        self._write_tool("umount", f"""
echo "umount $*" >> "{st}/calls.log"
awk -F'|' -v t="${{@: -1}}" '$1!=t' "{st}/mounts.txt" > "{st}/mounts.tmp"
mv "{st}/mounts.tmp" "{st}/mounts.txt"
""")

        self._write_tool("findmnt", f"""
echo "findmnt $*" >> "{st}/calls.log"
args="$*"
target="${{@: -1}}"
if [[ "$args" == *"-lno TARGET"* ]]; then
    echo /
    cut -d'|' -f1 "{st}/mounts.txt"
    exit 0
fi
if [[ "$args" == *"-no ID -M"* ]]; then
    awk -F'|' -v d="$target" '$1==d{{id=NR}} END{{if(id)print id;else exit 1}}' "{st}/mounts.txt"
    exit 0
fi
if [[ "$args" == *"-no SOURCE -T"* ]]; then
    if [ "$target" = "{self.bootmnt}" ] || [ "$target" = "{self.airootfs}" ]; then
        echo "{live_disk}1"
        exit 0
    fi
    src=$(awk -F'|' -v d="$target" '$1==d{{s=$2}} END{{print s}}' "{st}/mounts.txt" 2>/dev/null || true)
    echo "$src"
    exit 0
fi
if [[ "$args" == *"-no UUID"* ]]; then
    echo "11111111-2222-3333-4444-555555555555"
    exit 0
fi
if [[ "$args" == *"-rno TARGET -S"* ]]; then
    exit 0
fi
echo "TARGET SOURCE FSTYPE"
""")

        self._write_tool("genfstab", f"""
echo "genfstab $*" >> "{st}/calls.log"
echo "UUID=11111111-2222-3333-4444-555555555555 / ext4 rw,relatime 0 1"
if grep -q '/data|' "{st}/mounts.txt"; then
    echo "UUID=aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee /data ext4 rw,relatime 0 2"
fi
""")
        self._write_tool("df", "echo Filesystem; echo 'esp 524288 0 524288 0% /boot'")

        self._write_tool("arch-chroot", f"""
echo "arch-chroot $*" >> "{st}/calls.log"
root="$1"
# Simulate successful chroot configuration, enabled units, and bootloader entries!
mkdir -p "$root/etc/systemd/system/graphical.target.wants" "$root/boot/grub" "$root/boot/loader/entries"
for u in finn-comp.service finn-session.service finn-shell.service finn-wallpaper.service; do
    touch "$root/etc/systemd/system/graphical.target.wants/$u"
done
echo "linux /vmlinuz-linux root=UUID=${{ROOTUUID}} rw quiet splash" > "$root/boot/grub/grub.cfg"
case "$(uname -m)" in
    arm64|aarch64) fallback=BOOTAA64.EFI; grub=grubaa64.efi; suffix=aa64 ;;
    *) fallback=BOOTX64.EFI; grub=grubx64.efi; suffix=x64 ;;
esac
if [ -n "${{FINN_SECURE_ROOT_UUID:-}}" ]; then
    :
elif [ "${{FINN_ESP_MOUNT:-}}" = "/boot" ]; then
    mkdir -p "$root/boot/EFI/BOOT" "$root/boot/EFI/systemd"
    echo loader > "$root/boot/EFI/BOOT/$fallback"
    echo loader > "$root/boot/EFI/systemd/systemd-boot$suffix.efi"
    printf 'title FinnOS\\noptions root=UUID=%s rw\\n' "${{ROOTUUID}}" > "$root/boot/loader/entries/finnos.conf"
elif [ "${{FINN_ESP_MOUNT:-}}" = "/boot/efi" ]; then
    mkdir -p "$root/boot/efi/EFI/FinnOS"
    echo loader > "$root/boot/efi/EFI/FinnOS/$grub"
fi
echo "FINN_CHROOT_COMPLETE"
""")

        for simple in ("wipefs", "sgdisk", "partprobe", "udevadm", "swapon", "sync",
                       "swapoff", "ntfsfix", "ntfsresize", "e2fsck", "resize2fs",
                       "btrfs", "mountpoint", "unsquashfs"):
            if simple == "unsquashfs":
                self._write_tool(simple, f"""
echo "unsquashfs $*" >> "{st}/calls.log"
if [ "$1" = -lln ]; then
    for path in usr/bin/bash usr/lib/systemd/systemd etc/os-release var/lib/pacman/local/base/desc usr/lib/modules/test/modules.dep; do
        echo "-rwxr-xr-x 0/0 20 2026-01-01 00:00 squashfs-root/$path"
    done
    exit 0
fi
if [ "$1" = -cat ]; then
    if [ -f "{st}/sfs/$3" ]; then exec cat "{st}/sfs/$3"; fi
    test "$3" = usr/share/finn/t2/linux-t2.preset && test -f "{st}/t2" || exit 2
    exit 0
fi
dst=""
prev=""
for a in "$@"; do
    if [ "$prev" = "-d" ]; then dst="$a"; fi
    prev="$a"
done
mkdir -p "$dst/usr/bin" "$dst/usr/local/bin" "$dst/var/lib/pacman/local" "$dst/boot"
for b in finn-comp finn-session finn-shell finn-wallpaper; do
    printf '#!/bin/sh\\nexit 0\\n' > "$dst/usr/local/bin/$b"
    chmod 755 "$dst/usr/local/bin/$b"
done
printf 'FAKE_KERNEL' > "$dst/boot/vmlinuz-linux"
""")
            else:
                self._write_tool(simple, f'echo "{simple} $*" >> "{st}/calls.log"\nexit 0')

    def with_boot_options(self, options):
        cmdline = Path(self.tmp) / "cmdline"
        cmdline.write_text(options + "\n")
        installer = Path(self.tmp) / "vm" / "installer"
        installer.parent.mkdir(exist_ok=True)
        installer.write_text(Path(INSTALLER).read_text().replace("/proc/cmdline", str(cmdline)))
        installer.chmod(0o755)
        return str(installer)

    def run(self, extra_args, *, uefi=True, installer=INSTALLER, stdin=""):
        verifier = Path(installer).with_name("finn-verify-image.py")
        if Path(installer) != Path(INSTALLER) and not verifier.exists():
            verifier.symlink_to(Path(INSTALLER).with_name(verifier.name))
        # Preserve the relative tools path when the test relocates the
        # installer. Apple VMs also report "Apple Inc." in DMI.
        if Path(installer).parent.parent == Path(self.tmp):
            helper = Path(self.tmp) / "tools" / "finn-macbook-setup"
            helper.parent.mkdir(exist_ok=True)
            if not helper.exists():
                helper.symlink_to(Path(ROOT) / "tools" / helper.name)
        env = os.environ.copy()
        env["PATH"] = self.bin_dir + os.pathsep + env.get("PATH", "")
        env["FINN_TARGET_MNT"] = self.mnt_dir
        env["FINN_LIVE_AIROOTFS"] = self.airootfs
        env["FINN_LIVE_BOOTMNT"] = self.bootmnt
        env["FINN_RECOVERY_MNT"] = self.recovery_mnt
        env["FINN_SYS_EFI"] = self.sys_efi if uefi else os.path.join(self.tmp, "no_efi")
        env["FINN_SRC_DIR"] = str(self.source)
        env["FINN_INSTALL_LOG"] = self.log_file
        env["FINN_ALLOW_FILE_DISK"] = "1"
        env["FINN_SKIP_PKG_VERIFY"] = "1"
        return subprocess.run(
            [installer] + extra_args,
            env=env,
            input=stdin,
            text=True,
            capture_output=True,
            check=False,
            timeout=60,
        )

    def calls(self):
        with open(self.calls_log, "r", encoding="utf-8") as f:
            return f.read()

    def sfdisk_spec(self):
        if not os.path.isfile(self.sfdisk_log):
            return ""
        with open(self.sfdisk_log, "r", encoding="utf-8") as f:
            return f.read()


class RecoveryInstallerEndToEndTest(unittest.TestCase):

    def assert_no_disk_writes(self, h, result, message):
        self.assertNotEqual(result.returncode, 0, result.stdout[-1000:])
        self.assertIn(message, result.stderr + result.stdout)
        self.assertFalse(h.sfdisk_spec())
        self.assertNotRegex(h.calls(), r"wipefs -a|mkfs\.| mkpart | resizepart | rm [0-9]|ntfsfix|"
                           r"ntfsresize|resize2fs|btrfs filesystem resize|swapoff|arch-chroot|sgdisk -e")

    def test_boot_confirmation_does_not_follow_a_manual_disk_choice(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp)
            script = h.with_boot_options("finn.install finn.disk=/dev/previous finn.ab finn.yes")
            result = h.run(["--disk", h.disk, "--offline-only"], installer=script)
            self.assert_no_disk_writes(h, result, "not confirmed")
            result = h.run(["--disk", h.disk, "--yes", "--offline-only"], installer=script)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertNotIn("FINNOS_A", h.sfdisk_spec())

    def test_unattended_install_requires_one_named_disk(self):
        for flags, args in (("finn.yes", []), ("finn.disk=TARGET finn.disk=/dev/other finn.yes", []),
                            ("finn.disk= finn.yes", []), ("", ["--yes"])):
            with self.subTest(flags=flags, args=args), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp)
                script = h.with_boot_options("finn.install " + flags.replace("TARGET", h.disk))
                result = h.run(args, installer=script, stdin=h.disk + "\n")
                self.assert_no_disk_writes(h, result, "disk")
                self.assertNotIn("Disk to install onto", result.stdout)

    def test_automatic_boot_can_still_install_ab_to_the_named_disk(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp)
            script = h.with_boot_options(f"finn.install finn.disk={h.disk} finn.ab finn.yes")
            result = h.run([], installer=script)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("FINNOS_B", h.sfdisk_spec())

    def test_prompt_omits_read_only_boot_media_mounted_disks_and_memory_devices(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp)
            h._write_tool("lsblk", """
case "$*" in
    *PATH,TYPE,RO,SIZE,MODEL*)
        echo "/dev/sda disk 0 128G Editor Disk"
        echo "/dev/sdb disk 1 32G Read only"
        echo "/dev/sdc disk 0 16G Live USB"
        echo "/dev/sdd disk 0 16G Mounted"
        echo "/dev/sr0 rom 1 2G Boot CD"
        echo "/dev/loop0 loop 0 2G"
        echo "/dev/zram0 disk 0 2G" ;;
    *TYPE,RO,MOUNTPOINTS*)
        echo 'disk 0'
        if [ "${@: -1}" = /dev/sdd ]; then echo 'part 0 /media'; fi ;;
    *FSTYPE*)
        if [ "${@: -1}" = /dev/sdc ]; then echo 'iso9660'; fi ;;
    *) exit 91 ;;
esac""")
            result = h.run([], installer=h.with_boot_options("finn.install"))
            self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
            self.assertIn("/dev/sda  128G  Editor Disk", result.stdout)
            for name in ("sdb", "sdc", "sdd", "sr0", "loop0", "zram0"):
                self.assertNotIn("/dev/" + name, result.stdout)
            self.assertIn("no disk named", result.stderr + result.stdout)

    def test_invalid_storage_request_never_becomes_clean_install(self):
        for args, message in (
            (["--disk-seq", "1+2"], "disk sequence"),
            (["--esp-disk-seq", "13"], "--esp-part"),
            (["--mode", "dual-boot-free"], "--mode"),
            (["--mode="], "--mode"),
            (["--mode", "repair-boot", "--mode=clean"], "--mode"),
            (["--table", "unknown"], "--table"),
            (["--ab-slots", "--table=mbr"], "--ab-slots"),
            (["--esp-action", "erase-esp"], "--esp-action"),
            (["--esp-action", "format-esp"], "--esp"),
            (["--root-part", "named-partition"], "--root-part"),
            (["--mode", "partition", "--root-part", "named-partition", "--ab-slots"], "--ab-slots"),
            (["--mode", "dualboot-free", "--free-start-mb=100"], "--free"),
            (["--mode", "dualboot-free", "--free-start-mb", "100+5", "--free-end-mb=30000"], "MiB"),
            (["--mode", "dualboot-free", "--free-start-mb", "100", "--free-end-mb=99"], "--free"),
            (["--mode", "dualboot-resize", "--resize-part", "disk", "--resize-mb=-1"], "MiB"),
            (["--image="], "--image"),
        ):
            with self.subTest(args=args), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp)
                result = h.run(["--disk", h.disk, "--yes", "--offline-only", *args])
                self.assert_no_disk_writes(h, result, message)

    def test_clean_requires_known_capacity_before_erasure(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, disk_bytes=0)
            self.assert_no_disk_writes(h, h.run(["--disk", h.disk, "--yes", "--offline-only"]),
                                       "capacity")

    def test_ab_sizes_the_payload_and_update_before_erasing(self):
        # Sparse fixtures let the installer see the expanded size without
        # allocating a multi-gigabyte test image on the host.
        for gib, recovery, fits in ((14, False, False), (24, True, False),
                                    (24, False, True), (26, True, True)):
            with self.subTest(gib=gib, recovery=recovery), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp, disk_bytes=gib * 1024**3)
                with (Path(h.airootfs) / "usr/lib/payload").open("wb") as payload:
                    payload.truncate(5 * 1024**3)
                args = ["--disk", h.disk, "--ab-slots", "--offline-only"]
                if recovery:
                    args.append("--create-recovery-part")
                if fits:
                    result = h.run(args, stdin="no\n")
                    self.assert_no_disk_writes(h, result, "not confirmed")
                    match = re.search(r"(\d+) MiB per slot, at least (\d+) MiB for data", result.stdout)
                    self.assertIsNotNone(match, result.stdout)
                    slot, data = map(int, match.groups())
                    self.assertEqual(slot * 2 + data, gib * 1024 - 1041 - (2048 if recovery else 0))
                    self.assertGreaterEqual(slot, 7700)
                    self.assertGreaterEqual(data, 7360)
                else:
                    self.assert_no_disk_writes(h, h.run(args + ["--yes"]), "update staging")

    def test_single_system_image_must_fit_before_wipe_or_resize(self):
        for mode in ("clean", "partition", "dualboot-free"):
            with self.subTest(mode=mode), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp, disk_bytes=32 * 1024**3 if mode != "clean" else 12 * 1024**3,
                                      existing_parts=[{"name": "nvme0n1p1", "size": 12 * 1024**3}],
                                      parted_free=_free_range(13 * 1024**3, 26 * 1024**3))
                with (Path(h.airootfs) / "usr/lib/payload").open("wb") as payload:
                    payload.truncate(11 * 1024**3)
                args = ["--disk", h.disk, "--mode", mode, "--offline-only", "--yes"]
                if mode == "partition":
                    args += ["--root-part", h.disk + "p1"]
                self.assert_no_disk_writes(h, h.run(args), "MiB")

    def test_small_existing_root_partition_never_reaches_format(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, existing_parts=[
                {"name": "nvme0n1p1", "size": 512 * MIB, "fstype": "vfat"},
                {"name": "nvme0n1p2", "size": 2 * 1024**3, "partn": 2}])
            result = h.run(["--disk", h.disk, "--mode", "partition", "--offline-only", "--yes",
                            "--root-part", h.disk + "p2", "--esp-part", h.disk + "p1"])
            self.assert_no_disk_writes(h, result, "selected system partition")

    def test_hostname_and_time_zone_are_checked_before_erasure(self):
        for options in (
            ["--hostname=desk-01\nother"], ["--hostname="], ["--hostname", "desk-01", "--hostname", "desk-02"],
            ["--timezone=zone.tab"], ["--timezone", "Europe/Unknown"], ["--timezone="],
            ["--timezone=Europe/Istanbul", "--timezone", "UTC"],
        ):
            with self.subTest(options=options), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp)
                result = h.run(["--disk", h.disk, "--yes", "--offline-only", *options])
                self.assert_no_disk_writes(h, result, options[0].split("=")[0])

        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp)
            args = ["--disk", h.disk, "--yes", "--offline-only", "--hostname=desk-01", "--timezone", "Europe/Istanbul"]
            zone = Path(h.airootfs) / "usr/share/zoneinfo/Europe/Istanbul"
            zone.parent.mkdir(parents=True)
            zone.write_text("invalid")
            self.assert_no_disk_writes(h, h.run(args), "--timezone")
            zone.write_bytes(Path("/usr/share/zoneinfo/Europe/Istanbul").read_bytes())
            result = h.run(args)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_storage_preflight_never_evicts_active_devices(self):
        for state, message in (
            ("nested-live", "active live/recovery medium"),
            ("occupied-mnt", "already mounted"),
            ("mounted-disk", "mounted at"),
            ("mounted-part", "mounted at"),
            ("swap", "active swap"),
            ("read-only", "read-only"),
            ("mapping", "active mapping"),
            ("missing-tree", "inspect"),
        ):
            with self.subTest(state=state), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp, existing_parts=[{"name": "nvme0n1p1"}])
                part = h.disk + "p1"
                tree = Path(h.state_dir) / "block-tree"
                if state == "nested-live":
                    Path(h.mounts_file).write_text("/|/dev/mapper/live[/@]\n")
                elif state == "occupied-mnt":
                    Path(h.mounts_file).write_text(f"{h.mnt_dir}/backup|/dev/sdc1\n")
                elif state == "mounted-disk":
                    tree.write_text(f"{h.disk} disk 0 /srv\n")
                elif state == "mounted-part":
                    tree.write_text(f"{h.disk} disk 0\n{part} part 0 /home\n")
                elif state == "swap":
                    h._write_tool("swapon", f"printf '%s\\n' /dev/zram0 {part} /dev/zram1")
                elif state == "read-only":
                    tree.write_text(f"{h.disk} disk 1\n")
                elif state == "mapping":
                    tree.write_text(f"{h.disk} disk 0\n{part} part 0\n/dev/dm-2 crypt 0\n")
                elif state == "missing-tree":
                    tree.touch()
                result = h.run(["--disk", h.disk, "--yes", "--offline-only"])
                self.assert_no_disk_writes(h, result, message)
                self.assertNotIn("umount ", h.calls())

    def test_recheck_reviewed_drive_sequences_before_storage_changes(self):
        for target, esp, message in (("41", "42", "changed since review"),
                                     ("42", "43", "changed since review"),
                                     ("42", "42", ""), ("42", "42", "cannot verify disk sequence")):
            with self.subTest(target=target, esp=esp, message=message), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp, existing_parts=[
                    {"name": "nvme0n1p1", "partn": 1, "fstype": "vfat", "size": 512 * 1024**2},
                    {"name": "nvme0n1p2", "partn": 2, "fstype": "ext4", "size": 50 * 1024**3},
                ])
                h._write_tool("blockdev", "exit 1" if message.startswith("cannot") else
                              '[ "$1" = --getdiskseq ] && echo 42')
                result = h.run(["--disk", h.disk, "--disk-seq", target, "--esp-disk-seq", esp,
                                "--mode", "partition", "--root-part", h.disk + "p2",
                                "--esp-part", h.disk + "p1", "--esp-action", "share-boot",
                                "--firmware", "uefi", "--offline-only", "--yes"])
                if message:
                    self.assert_no_disk_writes(h, result, message)
                else:
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_selected_root_and_resize_targets_must_belong_to_disk(self):
        for mode in ("partition", "reinstall", "repair-boot", "dualboot-resize"):
            with self.subTest(mode=mode), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp, existing_parts=[{"name": "nvme0n1p1"}])
                other = Path(h.dev_dir) / "sdc1"
                other.touch()
                options = (["--resize-part", str(other), "--resize-mb", "16000"]
                           if mode == "dualboot-resize" else ["--root-part", str(other)])
                result = h.run(["--disk", h.disk, "--mode", mode, "--firmware", "bios",
                                "--yes", "--offline-only", *options])
                self.assert_no_disk_writes(h, result, "partition on")
                self.assertNotIn("umount ", h.calls())

    def test_missing_or_ambiguous_new_partition_is_never_formatted(self):
        for new, removed in ((0, False), (2, False), (1, True)):
            with self.subTest(new=new, removed=removed), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp, existing_parts=[
                    {"name": "nvme0n1p1", "partn": 1, "fstype": "ntfs", "size": 10 * 1024**3},
                ], parted_free="BYT;\n" + _free_range(12000 * MIB, 40000 * MIB))
                changes = [f': > "{h.parts_file}"'] if removed else []
                for n in range(2, 2 + new):
                    changes += [f'touch "{h.disk}p{n}"',
                                f'echo "{h.disk}p{n}|nvme0n1p{n}|raw|16777216|{n}" >> "{h.parts_file}"']
                h._write_tool("parted", f"""
echo "parted $*" >> "{h.calls_log}"
case "$*" in
    *"print free"*) cat "{h.parted_free_file}" ;;
    *mkpart*) {chr(10).join(changes) or ':'} ;;
esac
""")
                result = h.run(["--disk", h.disk, "--mode", "dualboot-free", "--firmware", "uefi",
                                "--free-start-mb", "12000", "--free-end-mb", "40000",
                                "--esp-action", "create-esp", "--offline-only", "--yes"])
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("new partition", result.stdout + result.stderr)
                self.assertIn("mkpart", h.calls())
                self.assertNotRegex(h.calls(), r"mkfs\.| set [0-9]|arch-chroot")

    def test_failed_esp_flag_stops_before_formatting(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, parted_free="BYT;\n" + _free_range(MIB, 40000 * MIB))
            (Path(h.state_dir) / "reject-flags").touch()
            result = h.run(["--disk", h.disk, "--mode", "dualboot-free", "--firmware", "uefi",
                            "--free-start-mb", "1", "--free-end-mb", "40000",
                            "--esp-action", "create-esp", "--offline-only", "--yes"])
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("cannot mark", result.stderr + result.stdout)
            self.assertIn("set 1 esp on", h.calls())
            self.assertNotRegex(h.calls(), r"mkfs\.|arch-chroot")

    def test_recovery_receives_completion_without_log_fifo(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp)
            h._write_tool("mkfifo", "exit 1")
            result = h.run(["--disk", h.disk, "--mode", "clean", "--yes", "--offline-only"])
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("cannot be mirrored", result.stdout)
            self.assertEqual(result.stdout.splitlines().count("FINN_INSTALL_COMPLETE"), 1)
            self.assertIn("FINN_INSTALL_COMPLETE", Path(h.log_file).read_text())

    def test_serial_console_receives_each_line_once(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp)
            cmdline = Path(tmp) / "cmdline"
            serial = Path(tmp) / "serial"
            serial.touch()
            script = Path(tmp) / "installer"
            source = Path(INSTALLER).read_text().replace("/proc/cmdline", str(cmdline))
            if not Path("/proc/self/fd/1").exists():
                source = source.replace("/proc/self/fd/1", "/dev/fd/1")
            # Direct serial login shares the output pipe. Graphical login has a separate port.
            for console in ("ttyS0", "ttyAMA0"):
                for port in ("/dev/fd/1", str(serial)):
                    with self.subTest(console=console, port=port):
                        cmdline.write_text(f"finn.install console={console},115200 console=tty0\n")
                        serial.write_text("")
                        script.write_text(source.replace("/dev/" + console, port))
                        script.chmod(0o755)
                        result = h.run(["--help"], installer=str(script))
                        self.assertEqual(result.returncode, 0, result.stderr)
                        self.assertEqual(result.stdout.count("usage: finn-install"), 1)
                        self.assertEqual(result.stdout, Path(h.log_file).read_text())
                        self.assertEqual(serial.read_text(), "" if port == "/dev/fd/1" else result.stdout)
            cmdline.write_text("console=ttyAMA01 console=tty0\n")
            serial.write_text("")
            result = h.run(["--help"], installer=str(script))
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(serial.read_text(), "")

    def test_owner_signed_clean_install_uses_verified_uki_and_private_esp(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp)
            # Relocate the signed runtime data in a test copy only. Production
            # must never accept an alternate manifest through the environment.
            metadata = Path(h.state_dir)
            installer = metadata / "finn-install.sh"
            installer.write_text(Path(INSTALLER).read_text().replace("/run/finn-secure", str(metadata)))
            installer.chmod(0o755)
            (metadata / "finn-secure-boot.sh").symlink_to(Path(ROOT) / "vm/finn-secure-boot.sh")
            uuid = "11111111-2222-3333-4444-555555555555"
            (metadata / "root.uuid").write_text(uuid + "\n")
            variables = Path(h.sys_efi) / "efivars"
            variables.mkdir()
            (variables / "SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c").write_bytes(
                b"\x07\0\0\0\x01")
            h._write_tool("uname", "echo x86_64")
            h._system_binaries(h.airootfs, "x86_64")
            h._write_tool("efibootmgr", f'echo "efibootmgr $*" >> "{h.calls_log}"')
            if os.uname().sysname == "Darwin":
                h._write_tool("sha256sum", 'exec shasum -a 256 "$@"')
                h._write_tool("install", """
if [ "$1" = -Dm644 ]; then mkdir -p "$(dirname "$3")"; shift; fi
exec /usr/bin/install "$@"
""")
            manifest = []
            for name in ("EFI/BOOT/BOOTX64.EFI", "EFI/BOOT/mmx64.efi", "finn/installed.efi",
                         "finn/boot/x86_64/vmlinuz-linux"):
                path = Path(h.bootmnt) / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(name.encode())
                manifest.append(f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {name}\n")
            (metadata / "manifest").write_text("".join(manifest))
            args = ["--disk", h.disk, "--mode", "clean", "--table", "gpt",
                    "--offline-only", "--image", h.airootfs, "--firmware", "uefi", "--yes"]
            # Older Recovery builds default to A/B on hard disks. Reject
            # that selection and changed media before even wiping signatures.
            blocked = h.run(args + ["--ab-slots"], installer=installer)
            self.assertNotEqual(blocked.returncode, 0)
            self.assertIn("single-system", blocked.stdout + blocked.stderr)
            for extra in (["--create-recovery-part"], ["--firmware", "bios"],
                          ["--table", "mbr"], ["--mode", "repair-boot"]):
                blocked = h.run(args + extra, installer=installer)
                self.assertNotEqual(blocked.returncode, 0, extra)
                self.assertNotIn("wipefs", h.calls())
                self.assertFalse(h.sfdisk_spec())
            sb = variables / "SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"
            enabled = sb.read_bytes()
            sb.write_bytes(enabled[:4] + bytes(1))
            blocked = h.run(args, installer=installer)
            self.assertNotEqual(blocked.returncode, 0)
            self.assertIn("Secure Boot must be active", blocked.stdout + blocked.stderr)
            self.assertNotIn("wipefs", h.calls())
            self.assertFalse(h.sfdisk_spec())
            sb.write_bytes(enabled)
            payload = Path(h.bootmnt) / "finn/installed.efi"
            original = payload.read_bytes()
            payload.write_bytes(b"changed")
            blocked = h.run(args, installer=installer)
            self.assertNotEqual(blocked.returncode, 0)
            self.assertIn("USB verification failed", blocked.stdout + blocked.stderr)
            self.assertNotIn("wipefs", h.calls())
            self.assertFalse(h.sfdisk_spec())
            payload.write_bytes(original)
            res = h.run(args + ["--compact", "--keyboard", "tr"], installer=installer)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn("shim-uki", res.stdout)
            self.assertIn("kb_layout=tr", (Path(h.mnt_dir) / "var/lib/finn/settings").read_text().splitlines())
            self.assertEqual((Path(h.mnt_dir) / "etc/vconsole.conf").read_text(), "KEYMAP=trq\n")
            self.assertIn(",1024M,U", h.sfdisk_spec())
            self.assertIn(f"mkfs.ext4 -F -U {uuid}", h.calls())
            self.assertIn(f"mount -t vfat -o umask=0077 {h.disk}p1", h.calls())
            self.assertIn(f"efibootmgr --create --disk {h.disk} --part 1", h.calls())
            self.assertNotIn("NETWORK_CALL_FORBIDDEN", h.calls())
            self.assertEqual((Path(h.mnt_dir) / "boot/EFI/BOOT/grubx64.efi").read_bytes(),
                             b"finn/installed.efi")

    def test_t2_media_refuses_generic_slots_and_bios_before_partitioning(self):
        for options, message in ((["--ab-slots"], "single system slot"),
                                 (["--firmware", "bios"], "UEFI mode")):
            with self.subTest(options=options), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp)
                marker = os.path.join(h.airootfs, "usr/share/finn/t2/linux-t2.preset")
                os.makedirs(os.path.dirname(marker))
                with open(marker, "w", encoding="utf-8") as preset:
                    preset.write("PRESETS=('default')\n")
                res = h.run(["--disk", h.disk, "--mode", "clean", "--offline-only", "--yes", *options])
                self.assertNotEqual(res.returncode, 0)
                self.assertIn(message, res.stdout + res.stderr)
                self.assertFalse(h.sfdisk_spec())
                self.assertNotIn("wipefs", h.calls())

    def test_recovery_checks_t2_archives_before_erasing(self):
        for kind in ("sfs", "tar"):
            with self.subTest(kind=kind), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp, use_sfs_only=True)
                image = os.path.join(tmp, "test." + kind)
                if kind == "tar":
                    with tarfile.open(image, "w") as archive:
                        archive.addfile(tarfile.TarInfo("./usr/share/finn/t2/linux-t2.preset"))
                else:
                    open(image, "wb").close()
                    open(os.path.join(h.state_dir, "t2"), "wb").close()
                res = h.run(["--disk", h.disk, "--image", image, "--mode", "clean",
                             "--offline-only", "--ab-slots", "--yes"])
                self.assertNotEqual(res.returncode, 0)
                self.assertIn("single system slot", res.stdout + res.stderr)
                self.assertFalse(h.sfdisk_spec())
                self.assertNotIn("wipefs", h.calls())

    def test_clean_erase_gpt_uefi_offline_with_recovery_partition(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, pttype="gpt", disk_bytes=64 * 1024**3)
            nm = Path(h.airootfs) / "usr/lib/systemd/system/NetworkManager.service"
            nm.parent.mkdir(parents=True)
            nm.touch()
            res = h.run([
                "--disk", h.disk, "--mode", "clean", "--table", "gpt",
                "--create-recovery-part", "--offline-only", "--firmware", "uefi", "--yes",
            ])
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn("FINN_INSTALL_COMPLETE", res.stdout)
            self.assertIn("image integrity verified (SHA-512)", res.stdout)
            self.assertNotIn("NETWORK_CALL_FORBIDDEN", h.calls())
            spec = h.sfdisk_spec()
            self.assertIn("label: gpt", spec)
            self.assertIn("FINNOS_EFI", spec)
            self.assertIn("BIOS_BOOT", spec)
            self.assertIn("FINNOS_RECOVERY", spec)
            # First-boot OOBE marker MUST be absent on fresh install.
            self.assertFalse(os.path.exists(os.path.join(h.mnt_dir, "var/lib/finn/oobe_complete")))
            preset = Path("usr/lib/systemd/system-preset/50-finnos-network.preset")
            self.assertFalse((Path(h.airootfs) / preset).exists())
            self.assertEqual((Path(h.mnt_dir) / preset).read_text().splitlines(), [
                "enable NetworkManager.service",
                "disable systemd-networkd.service",
                "disable systemd-networkd-wait-online.service",
            ])
            # Live hooks MUST be stripped.
            for name in ("root/.zprofile", "root/.bash_profile", "root/.hushlogin", "etc/machine-id",
                         "etc/systemd/system/getty@tty1.service.d/autologin.conf"):
                self.assertFalse((Path(h.mnt_dir) / name).exists(), name)
            for port in ("ttyS0", "ttyAMA0"):
                unit = Path(h.mnt_dir) / "etc/systemd/system" / f"serial-getty@{port}.service.d"
                self.assertFalse((unit / "autologin.conf").exists())

    def test_keyboard_variant_and_rejection_before_writes(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp)
            args = ["--disk", h.disk, "--mode", "clean", "--table", "gpt",
                    "--offline-only", "--firmware", "uefi", "--yes", "--keyboard"]
            for bad in ["", "../tr", "us:bad:more", "tr\ndark=1", "tr:"]:
                res = h.run(args + [bad])
                self.assertNotEqual(res.returncode, 0)
                self.assertIn("invalid --keyboard", res.stdout + res.stderr)
                self.assertFalse(h.sfdisk_spec())
            res = h.run(args + ["us:dvorak"])
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            settings = (Path(h.mnt_dir) / "var/lib/finn/settings").read_text().splitlines()
            self.assertIn("kb_layout=us", settings)
            self.assertIn("kb_variant=dvorak", settings)

    def test_compact_8gb_emmc_uses_256m_esp(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, pttype="gpt", disk_bytes=8000000000)
            res = h.run([
                "--disk", h.disk, "--mode", "clean", "--table", "gpt",
                "--compact", "--offline-only", "--firmware", "uefi", "--yes",
            ])
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn("FINN_INSTALL_COMPLETE", res.stdout)
            self.assertIn(",256M,U", h.sfdisk_spec())

    def test_compact_below_8gb_is_refused_before_partitioning(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, pttype="gpt", disk_bytes=7000000000)
            res = h.run([
                "--disk", h.disk, "--mode", "clean", "--compact",
                "--offline-only", "--firmware", "uefi", "--yes",
            ])
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("8 GB minimum", res.stdout + res.stderr)
            self.assertNotIn("sfdisk", h.calls())

    def test_desktop_disk_below_12gib_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, pttype="gpt", disk_bytes=10 * 1024**3)
            res = h.run([
                "--disk", h.disk, "--mode", "clean",
                "--offline-only", "--firmware", "uefi", "--yes",
            ])
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("12 GiB minimum", res.stdout + res.stderr)
            self.assertNotIn("sfdisk", h.calls())

    def test_clean_erase_mbr_bios_offline(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, pttype="dos", disk_bytes=64 * 1024**3)
            res = h.run([
                "--disk", h.disk, "--mode", "clean", "--table", "mbr",
                "--offline-only", "--firmware", "bios", "--yes",
            ], uefi=False)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn("FINN_INSTALL_COMPLETE", res.stdout)
            self.assertIn("label: dos", h.sfdisk_spec())
            self.assertFalse((Path(h.mnt_dir) / "usr/lib/systemd/system-preset/50-finnos-network.preset").exists())
            self.assertNotIn("NETWORK_CALL_FORBIDDEN", h.calls())

    def test_40_gib_ab_slot_scales_with_disk(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, pttype="gpt", disk_bytes=40 * 1024**3)
            res = h.run(["--disk", h.disk, "--mode", "clean", "--ab-slots",
                         "--offline-only", "--firmware", "uefi", "--yes"])
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            slots = re.findall(r'size=(\d+)M, type=L, name="FINNOS_[AB]"', h.sfdisk_spec())
            self.assertEqual(len(slots), 2)
            self.assertEqual(slots[0], slots[1])
            self.assertGreater(int(slots[0]), 13 * 1024)

    def test_clean_erase_ab_slots_gpt(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, pttype="gpt", disk_bytes=64 * 1024**3)
            res = h.run([
                "--disk", h.disk, "--mode", "clean", "--ab-slots",
                "--offline-only", "--firmware", "uefi", "--yes",
            ])
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn("FINN_INSTALL_COMPLETE", res.stdout)
            spec = h.sfdisk_spec()
            self.assertIn("FINNOS_A", spec)
            self.assertIn("FINNOS_B", spec)
            self.assertIn("FINNOS_DATA", spec)
            target = Path(h.mnt_dir)
            table = (target / "etc/fstab").read_text()
            self.assertEqual(table.count("/data/home /home none bind,x-systemd.requires-mounts-for=/data 0 0"), 1)
            self.assertTrue((target / "data/home").is_dir())
            log = h.calls()
            bind = f"mount --bind {target}/data/home {target}/home"
            self.assertLess(log.index("genfstab"), log.index(bind))
            self.assertLess(log.index(bind), log.index("arch-chroot"))
            self.assertLess(log.index(f"umount {target}/home"), log.index(f"umount {target}/data"))

    def test_ab_install_stops_before_creating_accounts_without_persistent_home(self):
        for fault in ("unmounted", "bind"):
            with self.subTest(fault=fault), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp, pttype="gpt", disk_bytes=64 * 1024**3)
                if fault == "unmounted":
                    h._write_tool("genfstab", "echo 'UUID=11111111-2222-3333-4444-555555555555 / ext4 rw 0 1'")
                else:
                    mount = Path(h.bin_dir) / "mount"
                    mount.write_text(mount.read_text().replace('src="', 'if [[ $1 == --bind ]]; then exit 1; fi\nsrc="'))
                result = h.run(["--disk", h.disk, "--mode", "clean", "--ab-slots", "--offline-only",
                                "--firmware", "uefi", "--yes"])
                self.assertNotEqual(result.returncode, 0)
                message = "The /data partition is missing" if fault == "unmounted" else "Could not mount /data/home"
                self.assertIn(message, result.stdout + result.stderr)
                self.assertNotIn("arch-chroot", h.calls())

    def test_resize_checks_layout_and_capacity_before_touching_a_filesystem(self):
        for fault, message in (
            ("unaligned", "too little space"),
            ("mismatch", "disagree"),
            ("min-ntfs", "20 GiB"),
            ("metadata", "boundaries"),
            ("mbr-full", "primary MBR slots"),
        ):
            with self.subTest(fault=fault), tempfile.TemporaryDirectory() as tmp:
                start = MIB + (512 if fault == "unaligned" else 0)
                size = (24000 + 12288 + 4) * MIB if fault == "unaligned" else 50000 * MIB
                layout = "BYT;\n" + _partition(1, start, start + size, "ntfs:Windows:")
                parts = [{"name": "nvme0n1p1", "partn": 1, "fstype": "ntfs", "size": size}]
                if fault == "mismatch":
                    parts[0]["size"] += 512
                if fault == "metadata":
                    layout = "BYT;\n1:1MiB:50001MiB:50000MiB:ntfs::;\n"
                if fault == "mbr-full":
                    parts.extend({"name": f"nvme0n1p{n}", "partn": n, "fstype": "ntfs"} for n in range(2, 5))
                h = _InstallerHarness(tmp, existing_parts=parts, parted_print=layout, pttype="dos")
                result = h.run(["--disk", h.disk, "--mode", "dualboot-resize", "--resize-part", h.disk + "p1",
                                "--resize-mb", "16000" if fault == "min-ntfs" else "24000",
                                "--firmware", "bios", "--offline-only", "--yes"])
                self.assert_no_disk_writes(h, result, message)

    def test_resize_stops_on_dirty_ntfs_rehearsal_failure_or_required_reboot(self):
        for fault, message in (
            ("dirty", "NTFS is not ready"),
            ("dry-run", "cannot shrink"),
            ("reboot", "e2fsck exit 2"),
            ("unchanged", "unexpected boundaries"),
            ("multi-device", "single-device"),
        ):
            with self.subTest(fault=fault), tempfile.TemporaryDirectory() as tmp:
                fs = {"reboot": "ext4", "multi-device": "btrfs"}.get(fault, "ntfs")
                h = _InstallerHarness(tmp, existing_parts=[
                    {"name": "nvme0n1p1", "partn": 1, "size": 50000 * MIB, "fstype": fs},
                ], parted_print="BYT;\n" + _partition(1, MIB, 50001 * MIB, fs + "::"))
                if fault in ("dirty", "dry-run"):
                    flag = "--info" if fault == "dirty" else "--no-action"
                    h._write_tool("ntfsresize", f'echo "ntfsresize $*" >> "{h.calls_log}"\n[ "$1" != {flag} ]')
                elif fault == "reboot":
                    h._write_tool("e2fsck", "exit 2")
                elif fault == "multi-device":
                    h._write_tool("btrfs", "echo 'Total devices 2 FS bytes used 0'")
                else:
                    (Path(h.state_dir) / "skip-resize").touch()
                result = h.run(["--disk", h.disk, "--mode", "dualboot-resize", "--resize-part", h.disk + "p1",
                                "--resize-mb", "24000", "--firmware", "uefi", "--offline-only", "--yes"])
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(message, result.stderr + result.stdout)
                self.assertNotRegex(h.calls(), r"ntfsfix|--force|resize2fs| mkpart |mkfs\.|arch-chroot")
                if fault != "unchanged":
                    self.assertNotRegex(h.calls(), r" resizepart |ntfsresize --size")

    def test_dualboot_windows11_gpt_100m_esp_and_trailing_winre(self):
        with tempfile.TemporaryDirectory() as tmp:
            parts = [
                {"name": "nvme0n1p1", "fstype": "vfat", "size": 100 * 1024**2, "partn": 1},
                {"name": "nvme0n1p2", "fstype": "ntfs", "size": 220 * 1024**3, "partn": 2},
                {"name": "nvme0n1p3", "fstype": "ntfs", "size": 650 * 1024**2, "partn": 3},
            ]
            parted_print = (
                "BYT;\n"
                "/dev/nvme0n1:240000MiB:nvme:512:512:gpt:Win11:;\n"
                + _partition(1, 1 * MIB, 101 * MIB, "fat32:EFI:boot, esp")
                + _partition(2, 101 * MIB, 225381 * MIB, "ntfs:Windows:")
                + _partition(3, 225381 * MIB, 226031 * MIB, "ntfs:WinRE:hidden, diag")
            )
            h = _InstallerHarness(tmp, pttype="gpt", existing_parts=parts,
                                  parted_print=parted_print, esp_size_bytes=100 * 1024**2)
            res = h.run([
                "--disk", h.disk, "--mode", "dualboot-resize",
                "--resize-part", os.path.join(h.dev_dir, "nvme0n1p2"),
                "--resize-mb", "150000",
                "--esp-part", os.path.join(h.dev_dir, "nvme0n1p1"),
                "--esp-action", "share-boot-efi",
                "--offline-only", "--firmware", "uefi", "--yes",
            ])
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            calls = h.calls()
            self.assertIn("ntfsresize --info", calls)
            self.assertNotIn("ntfsfix", calls)
            self.assertNotIn("--force", calls)
            self.assertIn(f"ntfsresize --no-action --size {150000 * MIB} ", calls)
            self.assertIn(f"ntfsresize --size {150000 * MIB} ", calls)
            self.assertIn("resizepart 2 150105MiB", calls)
            # CRITICAL: New FinnOS partition MUST end at 225381MiB (NOT 100%), preserving WinRE!
            self.assertIn("mkpart FinnOS ext4 150105MiB 225381MiB", calls)
            self.assertNotIn("100%", calls)
            # Small 100 MiB Windows ESP MUST be mounted at /boot/efi, NEVER /boot!
            self.assertIn(f"mount -t vfat -o umask=0077 {h.disk}p1 {h.mnt_dir}/boot/efi", calls)
            self.assertNotIn("NETWORK_CALL_FORBIDDEN", calls)

    def test_dualboot_windows10_mbr_3_primaries_bios(self):
        with tempfile.TemporaryDirectory() as tmp:
            parts = [
                {"name": "nvme0n1p1", "fstype": "ntfs", "size": 100 * 1024**2, "partn": 1},
                {"name": "nvme0n1p2", "fstype": "ntfs", "size": 220 * 1024**3, "partn": 2},
                {"name": "nvme0n1p3", "fstype": "ntfs", "size": 500 * 1024**2, "partn": 3},
            ]
            parted_print = (
                "BYT;\n"
                "/dev/nvme0n1:240000MiB:sata:512:512:msdos:Win10:;\n"
                + _partition(1, 1 * MIB, 101 * MIB, "ntfs::boot")
                + _partition(2, 101 * MIB, 225381 * MIB, "ntfs::")
                + _partition(3, 225381 * MIB, 225881 * MIB, "ntfs::diag")
            )
            h = _InstallerHarness(tmp, pttype="dos", existing_parts=parts, parted_print=parted_print)
            res = h.run([
                "--disk", h.disk, "--mode", "dualboot-resize",
                "--resize-part", os.path.join(h.dev_dir, "nvme0n1p2"),
                "--resize-mb", "150000",
                "--esp-action", "none",
                "--offline-only", "--firmware", "bios", "--yes",
            ], uefi=False)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            calls = h.calls()
            # With 3 primary partitions on MBR, installer creates extended + logical cleanly!
            self.assertIn("mkpart extended 150105MiB 225381MiB", calls)
            self.assertIn("mkpart logical ext4 150106MiB 225381MiB", calls)
            self.assertIn("FINN_INSTALL_COMPLETE", res.stdout)

    def test_unallocated_range_must_fit_one_whole_gap_before_writes(self):
        for layout, message in (
            ("", "No matching"),
            (_free_range(MIB + 512, 20002 * MIB), "No matching"),
            (_free_range(MIB, 20001 * MIB - 512), "No matching"),
            (_free_range(MIB, 13000 * MIB) + _free_range(14000 * MIB, 21000 * MIB), "No matching"),
            ("1:1048576B:20972568575B:500B:free;\n", "Invalid free-space"),
            ("1:1MiB:20001MiB:20000MiB:free;\n", "Invalid free-space"),
        ):
            with self.subTest(layout=layout), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp, parted_free="BYT;\n" + layout)
                result = h.run(["--disk", h.disk, "--mode", "dualboot-free", "--firmware", "uefi",
                                "--free-start-mb", "1", "--free-end-mb", "20001",
                                "--esp-action", "create-esp", "--offline-only", "--yes"])
                self.assert_no_disk_writes(h, result, message)

    def test_gap_rounds_inward_and_reserves_the_esp_before_partitioning(self):
        for count in (12800, 12801):
            with self.subTest(count=count), tempfile.TemporaryDirectory() as tmp:
                gap = _free_range(MIB + 512, (1 + count) * MIB + 512)
                h = _InstallerHarness(tmp, parted_free="BYT;\n" + gap)
                result = h.run(["--disk", h.disk, "--mode", "dualboot-free", "--firmware", "uefi",
                                "--esp-action", "create-esp", "--offline-only", "--yes"])
                self.assertIn("unit B print free", h.calls())
                if count == 12800:
                    self.assert_no_disk_writes(h, result, "at least 12800 MiB")
                else:
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    self.assertIn("mkpart FINNOS_EFI fat32 2MiB 514MiB", h.calls())
                    self.assertIn("mkpart FinnOS ext4 514MiB 12802MiB", h.calls())

    def test_dualboot_free_space_macos_apfs_auto_creates_esp(self):
        with tempfile.TemporaryDirectory() as tmp:
            parts = [
                {"name": "nvme0n1p1", "fstype": "apfs", "size": 200 * 1024**3, "partn": 1},
            ]
            h = _InstallerHarness(tmp, pttype="gpt", existing_parts=parts, disk_bytes=260000 * MIB,
                                  parted_free="BYT;\n" + _free_range(204801 * MIB, 259999 * MIB))
            res = h.run([
                "--disk", h.disk, "--mode", "dualboot-free",
                "--free-start-mb", "205000", "--free-end-mb", "256000",
                "--esp-action", "create-esp",
                "--offline-only", "--firmware", "uefi", "--yes",
            ])
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            calls = h.calls()
            self.assertIn("mkpart FINNOS_EFI fat32 205000MiB 205512MiB", calls)
            self.assertIn("mkfs.vfat -F32 -n FINNOS_EFI", calls)
            self.assertIn("mkpart FinnOS ext4 205512MiB 256000MiB", calls)
            self.assertIn("FINN_INSTALL_COMPLETE", res.stdout)

    def test_target_partition_uefi_no_esp_auto_splits_target(self):
        with tempfile.TemporaryDirectory() as tmp:
            parts = [
                {"name": "nvme0n1p1", "fstype": "ext4", "size": 61438 * MIB, "partn": 1},
            ]
            parted_print = (
                "BYT;\n"
                "/dev/nvme0n1:61440MiB:nvme:512:512:gpt:Disk:;\n"
                + _partition(1, 1 * MIB, 61439 * MIB, "ext4:Data:")
            )
            h = _InstallerHarness(tmp, pttype="gpt", existing_parts=parts, parted_print=parted_print)
            res = h.run([
                "--disk", h.disk, "--mode", "partition",
                "--root-part", os.path.join(h.dev_dir, "nvme0n1p1"),
                "--esp-action", "split-esp",
                "--offline-only", "--firmware", "uefi", "--yes",
            ])
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            calls = h.calls()
            self.assertIn("parted -s", calls)
            self.assertIn("mkpart FINNOS_EFI fat32 1MiB 513MiB", calls)
            self.assertIn("mkpart FinnOS ext4 513MiB 61439MiB", calls)
            self.assertIn("mkfs.vfat -F32 -n FINNOS_EFI", calls)
            self.assertIn("FINN_INSTALL_COMPLETE", res.stdout)

    def test_target_partition_bios_gpt_no_bios_boot_auto_carves(self):
        with tempfile.TemporaryDirectory() as tmp:
            parts = [
                {"name": "nvme0n1p1", "fstype": "ext4", "size": 61438 * MIB, "partn": 1},
            ]
            parted_print = (
                "BYT;\n"
                "/dev/nvme0n1:61440MiB:nvme:512:512:gpt:Disk:;\n"
                + _partition(1, 1 * MIB, 61439 * MIB, "ext4:Data:")
            )
            h = _InstallerHarness(tmp, pttype="gpt", existing_parts=parts, parted_print=parted_print)
            res = h.run([
                "--disk", h.disk, "--mode", "partition",
                "--root-part", os.path.join(h.dev_dir, "nvme0n1p1"),
                "--esp-action", "none", "--need-bios-boot",
                "--offline-only", "--firmware", "bios", "--yes",
            ], uefi=False)
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            calls = h.calls()
            self.assertIn("mkpart BIOS_BOOT ext2 1MiB 3MiB", calls)
            self.assertIn("bios_grub on", calls)
            self.assertIn("FINN_INSTALL_COMPLETE", res.stdout)

    def test_installed_root_identity_precedes_boot_writes(self):
        for mode in ("repair-boot", "reinstall"):
            for fault, message in (("other", "FinnOS"), ("escape", "FinnOS"), ("boot-link", "symlink"),
                                   ("filesystem", "ext4"), ("no-esp", "UEFI requires")):
                with self.subTest(mode=mode, fault=fault), tempfile.TemporaryDirectory() as tmp:
                    h = _InstallerHarness(tmp, existing_parts=[
                        {"name": "nvme0n1p1", "partn": 1, "fstype": "", "size": 1024**2,
                         "parttype": "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"},
                        {"name": "nvme0n1p2", "partn": 2, "fstype": "ntfs" if fault == "filesystem" else "ext4"},
                    ])
                    with open(h.disk + "p1", "wb") as blank:
                        blank.truncate(1024**2)
                    release = Path(h.mnt_dir) / "etc/os-release"
                    release.parent.mkdir()
                    if fault == "escape":
                        outside = Path(h.tmp) / "outside"
                        outside.write_text("ID=finnos\n")
                        release.symlink_to(outside)
                    else:
                        release.write_text("ID=other\n" if fault == "other" else "ID=finnos\n")
                    if fault == "boot-link":
                        (Path(h.mnt_dir) / "boot").symlink_to(h.tmp)
                    esp = (["--esp-action", "create-esp"] if fault == "no-esp" else
                           ["--esp-part", h.disk + "p1", "--esp-action", "format-esp"])
                    result = h.run(["--disk", h.disk, "--mode", mode, "--root-part", h.disk + "p2",
                                    *esp, "--firmware", "uefi", "--offline-only", "--yes"])
                    self.assert_no_disk_writes(h, result, message)
                    self.assertNotIn(f"mount -t ext4 {h.disk}p2 ", h.calls())
                    self.assertFalse(Path(h.mounts_file).read_text())

    def test_repair_checks_btrfs_without_replaying_pending_changes(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, existing_parts=[
                {"name": "nvme0n1p1", "partn": 1, "fstype": "btrfs", "size": 64 * 1024**3},
            ], pttype="dos")
            release = Path(h.mnt_dir) / "etc/os-release"
            release.parent.mkdir()
            release.write_text("ID='finnos'\n")
            kernel = Path(h.mnt_dir) / "boot/vmlinuz-linux"
            kernel.parent.mkdir()
            kernel.write_bytes(b"existing")
            result = h.run(["--disk", h.disk, "--mode", "repair-boot", "--root-part", h.disk + "p1",
                            "--firmware", "bios", "--offline-only", "--yes"])
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertIn("mount -t btrfs -o ro,rescue=nologreplay,nosuid,nodev,noexec", h.calls())
            self.assertIn(f"mount -t btrfs {h.disk}p1 {h.mnt_dir}", h.calls())
            self.assertNotIn("mkfs.", h.calls())
            self.assertEqual(kernel.read_bytes(), b"existing")
            fstab = (Path(h.mnt_dir) / "etc/fstab").read_text()
            self.assertIn(" / btrfs ", fstab)
            self.assertNotIn("/boot", fstab)

    def test_unsupported_installed_mounts_fail_before_disk_changes(self):
        for table in ("UUID=extra /boot ext4 defaults 0 1\n", "symlink", "UUID=esp /boot vfat defaults 0 2\n" * 2,
                      "UUID=other / btrfs defaults 0 1\n"):
            with self.subTest(table=table), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp, existing_parts=[
                    {"name": "nvme0n1p1", "partn": 1, "fstype": "ext4", "size": 60 * 1024**3},
                ], parted_free=_free_range(61 * 1024**3, 62 * 1024**3))
                etc = Path(h.mnt_dir) / "etc"
                etc.mkdir()
                (etc / "os-release").write_text("ID=finnos\n")
                if table == "symlink":
                    (etc / "fstab").symlink_to(h.disk)
                else:
                    (etc / "fstab").write_text(table)
                result = h.run(["--disk", h.disk, "--mode", "reinstall", "--root-part", h.disk + "p1",
                                "--esp-action", "create-esp", "--firmware", "uefi", "--offline-only", "--yes"])
                self.assert_no_disk_writes(h, result, "/etc/fstab")
                self.assertEqual(Path(h.mounts_file).read_text(), "")

    def test_installed_bios_boot_uses_only_an_authorized_gap(self):
        for case in ("gap", "existing", "small", "filesystem", "no-room", "unrequested", "reinstall"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as tmp:
                parts = [{"name": "nvme0n1p1", "partn": 1, "fstype": "ext4", "size": 60 * 1024**3}]
                if case in ("existing", "small", "filesystem"):
                    parts.append({"name": "nvme0n1p2", "partn": 2, "fstype": "ext4" if case == "filesystem" else "",
                                  "size": MIB // 2 if case == "small" else MIB,
                                  "parttype": "21686148-6449-6E6F-744E-656564454649"})
                h = _InstallerHarness(tmp, existing_parts=parts,
                                      parted_free=_free_range(MIB + 512, (3 if case == "no-room" else 4) * MIB))
                root = Path(h.mnt_dir)
                (root / "etc").mkdir()
                (root / "etc/os-release").write_text("ID=finnos\n")
                (root / "boot").mkdir()
                (root / "boot/vmlinuz-linux").write_bytes(b"existing")
                args = [] if case == "unrequested" else ["--need-bios-boot"]
                mode = "reinstall" if case == "reinstall" else "repair-boot"
                result = h.run(["--disk", h.disk, "--mode", mode, "--root-part", h.disk + "p1",
                                *args, "--firmware", "bios", "--offline-only", "--yes"])
                if case in ("small", "filesystem", "unrequested", "no-room"):
                    self.assert_no_disk_writes(h, result, "BIOS Boot")
                    continue
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                if case == "existing":
                    self.assertNotIn("mkpart", h.calls())
                else:
                    self.assertIn("mkpart BIOS_BOOT ext2 2MiB 4MiB", h.calls())
                    self.assertIn("set 2 bios_grub on", h.calls())
                self.assertNotRegex(h.calls(), r"mkfs\.| resizepart | rm [0-9]|sgdisk -e")

    def test_repair_requires_matching_kernel_before_creating_an_esp(self):
        for case in ("arm", "different-digest", "different-release", "ambiguous", "symlink", "missing"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp, existing_parts=[
                    {"name": "nvme0n1p1", "partn": 1, "fstype": "ext4", "size": 60 * 1024**3},
                ], parted_free=_free_range(61 * 1024**3, 62 * 1024**3))
                root = Path(h.mnt_dir)
                (root / "etc").mkdir()
                (root / "etc/os-release").write_text("ID=finnos\n")
                modules = root / "usr/lib/modules/7.3"
                modules.mkdir(parents=True)
                (modules / "modules.dep").write_text("module\n")
                if case in ("arm", "different-digest", "different-release"):
                    h._write_tool("uname", 'if [ "$1" = -r ]; then echo 7.3; else echo aarch64; fi')
                    live = Path(h.airootfs)
                    (live / "boot").mkdir()
                    (live / "boot/Image").write_bytes(b"package kernel")
                    version = "7.4" if case == "different-release" else "7.3"
                    deps = live / "usr/lib/modules" / version / "modules.dep"
                    deps.parent.mkdir(parents=True)
                    deps.write_text("module\n")
                    manifest = root / "var/lib/pacman/local/linux-aarch64-7.3-1/mtree"
                    manifest.parent.mkdir(parents=True)
                    digest = hashlib.sha256(b"wrong" if case == "different-digest" else b"package kernel")
                    manifest.write_bytes(gzip.compress(f"./boot/Image sha256digest={digest.hexdigest()}\n".encode()))
                elif case == "ambiguous":
                    (modules / "vmlinuz").write_bytes(b"first")
                    other = modules.parent / "7.4"
                    other.mkdir()
                    (other / "vmlinuz").write_bytes(b"second")
                    (other / "modules.dep").write_text("module\n")
                elif case == "symlink":
                    (modules / "vmlinuz").symlink_to(h.disk)
                result = h.run(["--disk", h.disk, "--mode", "repair-boot", "--root-part", h.disk + "p1",
                                "--esp-action", "create-esp", "--firmware", "uefi", "--offline-only", "--yes"])
                if case == "arm":
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    self.assertEqual((root / "boot/vmlinuz-linux").read_bytes(), b"package kernel")
                else:
                    self.assert_no_disk_writes(h, result, "No matching kernel")
                    self.assertFalse((root / "boot/vmlinuz-linux").exists())
                self.assertEqual(Path(h.mounts_file).read_text(), "")

    def test_reinstall_preserves_home_accounts_hostname_and_oobe(self):
        with tempfile.TemporaryDirectory() as tmp:
            parts = [
                {"name": "nvme0n1p1", "fstype": "vfat", "size": 512 * 1024**2, "partn": 1},
                {"name": "nvme0n1p2", "fstype": "ext4", "size": 60 * 1024**3, "partn": 2},
            ]
            h = _InstallerHarness(tmp, pttype="gpt", existing_parts=parts)
            nm = Path(h.airootfs) / "usr/lib/systemd/system/NetworkManager.service"
            nm.parent.mkdir(parents=True)
            nm.touch()
            # Pre-populate existing user data on target /mnt.
            os.makedirs(os.path.join(h.mnt_dir, "home", "ada"), exist_ok=True)
            os.makedirs(os.path.join(h.mnt_dir, "etc"), exist_ok=True)
            os.makedirs(os.path.join(h.mnt_dir, "var", "lib", "finn"), exist_ok=True)
            preserved = {
                "etc/machine-id": "56704e8832ce477eb263b4841adb4506\n",
                "root/.bash_profile": "export LANG=de_DE.UTF-8\n",
                "root/.zprofile": "umask 027\n",
                "root/.hushlogin": "",
                "etc/systemd/system/getty@tty1.service.d/term.conf": "[Service]\nEnvironment=TERM=linux\n",
            }
            for name, content in preserved.items():
                path = Path(h.mnt_dir) / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(content)
            (Path(h.mnt_dir) / "etc/os-release").write_text("ID=finnos\n")
            fstab = Path(h.mnt_dir) / "etc/fstab"
            unrelated = ("# user mounts\nLABEL=data  /home ext4 defaults 0 2\n"
                         "UUID=swap none swap sw 0 0\n//host/share /mnt/docs cifs noauto,credentials=/etc/key 0 0\n")
            fstab.write_text("UUID=old / ext4 rw,noatime 0 1\nUUID=0000-1111 /boot/efi vfat defaults 0 2\n" + unrelated)
            fstab.chmod(0o600)
            with open(os.path.join(h.mnt_dir, "home", "ada", "notes.txt"), "w", encoding="utf-8") as f:
                f.write("keep-my-data\n")
            with open(os.path.join(h.mnt_dir, "etc", "hostname"), "w", encoding="utf-8") as f:
                f.write("ada-workstation\n")
            with open(os.path.join(h.mnt_dir, "var", "lib", "finn", "oobe_complete"), "w", encoding="utf-8") as f:
                f.write("done\n")

            res = h.run([
                "--disk", h.disk, "--mode", "reinstall",
                "--root-part", os.path.join(h.dev_dir, "nvme0n1p2"),
                "--esp-part", os.path.join(h.dev_dir, "nvme0n1p1"),
                "--esp-action", "share-boot",
                "--offline-only", "--firmware", "uefi", "--yes",
            ])
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertNotIn("mkfs.ext4", h.calls())
            self.assertNotIn("genfstab", h.calls())
            self.assertIn(unrelated, fstab.read_text())
            self.assertIn("UUID=11111111-2222-3333-4444-555555555555 / ext4 rw,noatime 0 1", fstab.read_text())
            self.assertIn("UUID=A123-BC45 /boot vfat defaults,umask=0077 0 2", fstab.read_text())
            self.assertNotIn("0000-1111", fstab.read_text())
            self.assertNotIn("credentials=", res.stdout)
            self.assertEqual(stat.S_IMODE(fstab.stat().st_mode), 0o600)
            with open(os.path.join(h.mnt_dir, "home", "ada", "notes.txt"), "r", encoding="utf-8") as f:
                self.assertEqual(f.read().strip(), "keep-my-data")
            with open(os.path.join(h.mnt_dir, "etc", "hostname"), "r", encoding="utf-8") as f:
                self.assertEqual(f.read().strip(), "ada-workstation")
            self.assertTrue(os.path.isfile(os.path.join(h.mnt_dir, "var", "lib", "finn", "oobe_complete")))
            self.assertFalse((Path(h.mnt_dir) / "usr/lib/systemd/system-preset/50-finnos-network.preset").exists())
            for name, content in preserved.items():
                with self.subTest(name=name):
                    self.assertEqual((Path(h.mnt_dir) / name).read_text(), content)

    def test_root_and_resize_reject_reserved_partitions(self):
        for kind in ("0x05", "0xef", "21686148-6449-6e6f-744e-656564454649", "0x83|FINNOS_RECOVERY",
                     "0x83|FINNOS_A", "0x83|FINNOS_B", "0x83|FINNOS_DATA"):
            for mode in ("partition", "dualboot-resize"):
                with self.subTest(kind=kind, mode=mode), tempfile.TemporaryDirectory() as tmp:
                    h = _InstallerHarness(tmp, existing_parts=[
                        {"name": "nvme0n1p1", "partn": 1, "parttype": kind, "fstype": "ext4"},
                    ])
                    target = (["--resize-part", h.disk + "p1", "--resize-mb", "20000"] if mode == "dualboot-resize"
                              else ["--root-part", h.disk + "p1"])
                    result = h.run(["--disk", h.disk, "--mode", mode, *target, "--firmware", "bios",
                                    "--offline-only", "--yes"])
                    self.assert_no_disk_writes(h, result, "root or resize target")

    def test_shared_efi_boot_tree_is_inspected_before_install(self):
        for case in ("foreign", "kernel", "ab", "full", "unrelated", "self", "different-loader", "empty", "stale"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp, existing_parts=[
                    {"name": "nvme0n1p1", "partn": 1, "fstype": "vfat", "size": 512 * MIB},
                    {"name": "nvme0n1p2", "partn": 2, "fstype": "ext4", "size": 60 * 1024**3},
                ])
                mnt = Path(h.mnt_dir)
                (mnt / "etc").mkdir()
                (mnt / "etc/os-release").write_text("ID=finnos\n")
                (mnt / "boot").mkdir()
                (mnt / "boot/vmlinuz-linux").write_bytes(b"boot")
                if case in ("self", "unrelated", "different-loader", "ab"):
                    entries = mnt / "loader/entries"
                    entries.mkdir(parents=True)
                    uuid = "other" if case == "unrelated" else "11111111-2222-3333-4444-555555555555"
                    name = "finnos-a.conf" if case == "ab" else "finnos.conf"
                    (entries / name).write_text(f"options root=UUID={uuid} rw\n")
                if case in ("foreign", "self", "different-loader", "stale"):
                    (mnt / "EFI/BOOT").mkdir(parents=True)
                    (mnt / "EFI/systemd").mkdir()
                    for arch in ("aa64", "x64"):
                        (mnt / f"EFI/BOOT/BOOT{arch.upper()}.EFI").write_bytes(b"fallback")
                        (mnt / f"EFI/systemd/systemd-boot{arch}.efi").write_bytes(
                            b"other" if case == "different-loader" else b"fallback")
                if case == "kernel":
                    (mnt / "vmlinuz-linux").write_bytes(b"foreign OS")
                if case == "full":
                    h._write_tool("df", "echo Filesystem; echo 'esp 524288 524288 0 100% /boot'")
                if case == "stale":
                    h._write_tool("arch-chroot", 'mkdir -p "$1/boot/efi"; cp -R "$1/EFI" "$1/boot/efi/"')
                result = h.run(["--disk", h.disk, "--mode", "repair-boot", "--root-part", h.disk + "p2",
                                "--esp-part", h.disk + "p1", "--esp-action", "share-boot", "--firmware", "uefi",
                                "--offline-only", "--yes"])
                errors = {"full": "8 MiB", "unrelated": "another", "ab": "A/B", "different-loader": "fallback"}
                self.assertIn("mount -t vfat -o ro,nosuid,nodev,noexec", h.calls())
                self.assertFalse(Path(h.mounts_file).read_text())
                if case in errors:
                    self.assert_no_disk_writes(h, result, errors[case])
                    continue
                if case == "stale":
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn("no EFI loader", result.stdout + result.stderr)
                    continue
                self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                dest = "boot/efi" if case in ("foreign", "kernel") else "boot"
                self.assertIn(f"mount -t vfat -o umask=0077 {h.disk}p1 {mnt}/{dest}\n", h.calls())

    def test_esp_type_content_and_aliases_checked_before_writes(self):
        for mode, part, action, message in (
            ("partition", "p1", "share-boot", "not an EFI System Partition"),
            ("partition", "p2", "share-boot", "distinct"),
            ("partition", "p3", "auto", "readable FAT"),
            ("partition", "p3", "format-esp", "nonblank"),
            ("partition", "p4", "format-esp", "nonblank"),
            ("partition", "p4", "share-boot", "smaller than 300 MiB"),
            ("partition", "p4", "none", "conflicts"),
            ("dualboot-resize", "p2", "format-esp", "distinct"),
            ("dualboot-resize", "p4", "format-esp", "nonblank"),
        ):
            with self.subTest(mode=mode, part=part, action=action), tempfile.TemporaryDirectory() as tmp:
                guid = "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"
                h = _InstallerHarness(tmp, existing_parts=[
                    {"name": "nvme0n1p1", "partn": 1, "fstype": "vfat", "parttype": "0xc"},
                    {"name": "nvme0n1p2", "partn": 2, "fstype": "ext4", "size": 60 * 1024**3},
                    {"name": "nvme0n1p3", "partn": 3, "fstype": "ntfs", "parttype": guid, "size": 512 * 1024**2},
                    {"name": "nvme0n1p4", "partn": 4, "fstype": "vfat", "size": 100 * 1024**2},
                ])
                alias = Path(h.dev_dir) / "by-label-efi"
                alias.symlink_to(h.disk + part)
                target = (["--resize-part", h.disk + "p2", "--resize-mb", "22000"] if mode == "dualboot-resize"
                          else ["--root-part", h.disk + "p2"])
                result = h.run(["--disk", h.disk, "--mode", mode, *target, "--firmware", "uefi",
                                "--esp-part", str(alias), "--esp-action", action, "--offline-only", "--yes"])
                self.assert_no_disk_writes(h, result, message)

    def test_bootloader_repair_formats_only_verified_blank_esp(self):
        with tempfile.TemporaryDirectory() as tmp:
            parts = [
                {"name": "nvme0n1p1", "fstype": "", "size": 64 * 1024**2, "partn": 1,
                 "parttype": "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"},
                {"name": "nvme0n1p2", "fstype": "ext4", "size": 60 * 1024**3, "partn": 2},
            ]
            h = _InstallerHarness(tmp, pttype="gpt", existing_parts=parts)
            os.makedirs(os.path.join(h.mnt_dir, "root"), exist_ok=True)
            release = Path(h.mnt_dir) / "usr/lib/os-release"
            release.parent.mkdir(parents=True)
            release.write_text('ID="finnos"\n')
            modules = release.parent / "modules/7.3"
            modules.mkdir(parents=True)
            (modules / "vmlinuz").write_bytes(b"installed kernel")
            (modules / "modules.dep").write_text("module\n")
            (modules / "pkgbase").write_text("linux\n")
            (Path(h.mnt_dir) / "etc").mkdir()
            (Path(h.mnt_dir) / "etc/os-release").symlink_to("../usr/lib/os-release")
            fstab = Path(h.mnt_dir) / "etc/fstab"
            fstab.write_text("# /boot vfat\nUUID=old /boot vfat rw,fmask=0022,dmask=0022,nodev 0 2\n"
                             "LABEL=data /mnt/archive ext4 noauto 0 0\n")
            with open(h.disk + "p1", "wb") as blank:
                blank.truncate(parts[0]["size"])
            res = h.run([
                "--disk", h.disk, "--mode", "repair-boot",
                "--root-part", os.path.join(h.dev_dir, "nvme0n1p2"),
                "--esp-part", os.path.join(h.dev_dir, "nvme0n1p1"),
                "--esp-action", "format-esp",
                "--firmware", "uefi", "--yes",
            ])
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn("mkfs.vfat -F32 -n FINNOS_EFI", h.calls())
            self.assertIn("mount -t ext4 -o ro,noload,nosuid,nodev,noexec", h.calls())
            self.assertLess(h.calls().index("umount " + h.mnt_dir), h.calls().index("mkfs.vfat"))
            self.assertIn("FINN_BOOT_REPAIR_COMPLETE", res.stdout)
            self.assertEqual((Path(h.mnt_dir) / "boot/vmlinuz-linux").read_bytes(), b"installed kernel")
            self.assertIn("UUID=A123-BC45 /boot/efi vfat rw,nodev,umask=0077 0 2", fstab.read_text())
            self.assertIn("LABEL=data /mnt/archive ext4 noauto 0 0", fstab.read_text())
            self.assertNotIn("UUID=old", fstab.read_text())

    def test_tampered_offline_image_sha512_rejected_before_touching_disk(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, pttype="gpt", tamper_sfs=True)
            res = h.run([
                "--disk", h.disk, "--mode", "clean",
                "--offline-only", "--firmware", "uefi", "--yes",
            ])
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("SHA-512 integrity check FAILED", res.stdout + res.stderr)
            self.assertNotIn("sfdisk", h.calls())
            self.assertNotIn("wipefs", h.calls())

    def test_offline_sfs_direct_extraction_works_without_unpacked_airootfs(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, pttype="gpt", use_sfs_only=True)
            res = h.run([
                "--disk", h.disk, "--mode", "clean",
                "--offline-only", "--firmware", "uefi", "--yes",
            ])
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            self.assertIn("unsquashfs", h.calls())
            self.assertIn("FINN_INSTALL_COMPLETE", res.stdout)

    def test_offline_only_refuses_when_no_local_image_without_touching_network(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, pttype="gpt", create_live_image=False)
            res = h.run([
                "--disk", h.disk, "--mode", "clean",
                "--offline-only", "--firmware", "uefi", "--yes",
            ])
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("refusing internet download", res.stdout + res.stderr)
            self.assertNotIn("NETWORK_CALL_FORBIDDEN", h.calls())

    def test_live_image_stays_protected_after_copy_to_ram(self):
        for filesystems, protected in (("iso9660 FINNOS\nvfat FINNOS_EFI", True),
                                      ("ext4 FINNOS\niso9660 ANOTHER", False)):
            with self.subTest(filesystems=filesystems), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp)
                script = h.with_boot_options("finn.recovery archisolabel=FINNOS copytoram=y")
                (Path(h.state_dir) / "filesystems").write_text(filesystems + "\n")
                result = h.run(["--disk", h.disk, "--mode", "clean", "--offline-only", "--yes"],
                               installer=str(script))
                if protected:
                    self.assert_no_disk_writes(h, result, "contains the boot image")
                else:
                    self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
                    self.assertIn("FINN_INSTALL_COMPLETE", result.stdout)

    def test_live_usb_backing_disk_is_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            h = _InstallerHarness(tmp, pttype="gpt")
            # Override live_disk to match h.disk by pointing /run/archiso/bootmnt at h.disk!
            h2 = _InstallerHarness(tmp, pttype="gpt", live_disk=h.disk)
            res = h2.run([
                "--disk", h2.disk, "--mode", "clean",
                "--offline-only", "--firmware", "uefi", "--yes",
            ])
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("refusing to modify the active live/recovery medium", res.stdout + res.stderr)
            self.assertNotIn("sfdisk", h2.calls())

    def test_recovery_service_and_compositor_cmdline_guard(self):
        with open(os.path.join(ROOT, "base", "finn-comp.service"), encoding="utf-8") as f:
            comp_a = f.read()
        with open(os.path.join(ROOT, "base", "airootfs", "etc", "systemd", "system", "finn-comp.service"), encoding="utf-8") as f:
            comp_b = f.read()
        with open(os.path.join(ROOT, "base", "finn-recovery.service"), encoding="utf-8") as f:
            rec_a = f.read()
        with open(os.path.join(ROOT, "base", "airootfs", "etc", "systemd", "system", "finn-recovery.service"), encoding="utf-8") as f:
            rec_b = f.read()
        self.assertEqual(comp_a, comp_b)
        self.assertEqual(rec_a, rec_b)
        self.assertIn("ConditionKernelCommandLine=!finn.recovery", comp_a)
        self.assertIn("ConditionKernelCommandLine=finn.recovery", rec_a)
        self.assertIn("/usr/local/bin/recovery-mode", rec_a)

    def test_recovery_keeps_pointers_on_the_qt_seat(self):
        path = os.path.join(ROOT, "base", "airootfs", "etc", "udev", "rules.d",
                            "99-finn-pointer.rules")
        with open(path, encoding="utf-8") as f:
            rules = f.read()
        first = rules.index('ENV{ID_SEAT}="seat99"')
        end = rules.index('LABEL="finn_pointer_end"')
        for flag in ("finn.recovery", "finn.install"):
            with self.subTest(flag=flag):
                guard = f'SUBSYSTEM=="input", IMPORT{{cmdline}}="{flag}", GOTO="finn_pointer_end"'
                self.assertIn(guard, rules.splitlines())
                self.assertLess(rules.index(guard), first)
        self.assertGreater(end, rules.rindex('ENV{ID_SEAT}="seat99"'))
        for kind in ("TOUCHPAD", "MOUSE", "POINTINGSTICK"):
            self.assertRegex(rules, rf'ENV{{ID_INPUT_{kind}}}=="1".*ENV{{ID_SEAT}}="seat99"')

    def test_graphical_install_entries_use_the_pointer_guard(self):
        base = Path(ROOT, "base")
        for entry in ("boot/loader/entries/01-finnos-install.conf",
                      "boot/grub/grub.cfg", "boot/syslinux/syslinux.cfg"):
            with self.subTest(entry=entry):
                self.assertIn("finn.install", (base / entry).read_text().split())
        self.assertIn("finn.secure=live finn.install", (base / "mkfinnsecure").read_text())

    def test_failure_releases_only_the_original_target_mounts(self):
        for replaced in (False, True):
            with self.subTest(replaced=replaced), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp)
                replace = f'echo "{h.mnt_dir}/boot|/dev/other" >> "{h.mounts_file}"' if replaced else ""
                h._write_tool("arch-chroot", replace + "\nexit 1")
                result = h.run(["--disk", h.disk, "--firmware", "uefi", "--offline-only", "--yes"])
                self.assertNotEqual(result.returncode, 0)
                self.assertNotIn("FINN_INSTALL_COMPLETE", result.stdout)
                self.assertNotIn("umount -R", h.calls())
                if replaced:
                    self.assertIn("mount at " + h.mnt_dir + "/boot changed", result.stdout + result.stderr)
                    self.assertNotIn("umount " + h.mnt_dir, h.calls())
                else:
                    self.assertFalse(Path(h.mounts_file).read_text())
                    self.assertLess(h.calls().index(f"umount {h.mnt_dir}/boot\n"), h.calls().index(f"umount {h.mnt_dir}\n"))

    def test_uefi_install_requires_a_nonempty_loader_for_the_host(self):
        for failure in ("absent", "empty", "other"):
            with self.subTest(failure=failure), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp)
                script = Path(h.bin_dir) / "arch-chroot"
                replace = {
                    "absent": 'rm -r "$root/boot/EFI"',
                    "empty": 'touch "$root/boot/EFI/BOOT/$fallback"',
                    "other": 'echo other > "$root/boot/EFI/BOOT/BOOTIA32.EFI"',
                }
                script.write_text(script.read_text().replace(
                    'echo loader > "$root/boot/EFI/BOOT/$fallback"\n'
                    '    echo loader > "$root/boot/EFI/systemd/systemd-boot$suffix.efi"', replace[failure]))
                result = h.run(["--disk", h.disk, "--firmware", "uefi", "--offline-only", "--yes"])
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("no EFI loader", result.stderr + result.stdout)
                self.assertNotIn("FINN_INSTALL_COMPLETE", result.stdout)

    def test_chroot_installs_the_requested_firmware_and_checks_its_menu(self):
        script = (Path(ROOT) / "vm/finn-chroot.sh").read_text()
        script = script[script.index("\nrecovery_uuid="):script.rindex("\nfinish_install")]
        script = re.sub(r"(?<![a-zA-Z0-9_/])/(boot|usr|etc)\b", r"./\1", script)
        for firmware, mode, esp, failure, success in (
            ("uefi", "repair-boot", "./boot", "", True),
            ("uefi", "partition", "./boot/efi", "", True),
            ("uefi", "clean", "./boot", "efi", False),
            ("uefi", "dualboot-free", "./boot/efi", "efi", False),
            ("uefi", "reinstall", "./boot/efi", "menu", False),
            ("uefi", "partition", "./boot/efi", "nvram", True),
            ("uefi", "partition", "./boot/efi", "occupied", False),
            ("bios", "clean", "./boot", "bios", False),
            ("bios", "repair-boot", "", "menu", False),
            ("bios", "repair-boot", "", "", True),
            ("bios", "ab", "./boot", "menu", False),
            ("bios", "ab", "./boot", "", True),
            ("uefi", "ab", "./boot", "", True),
            ("bios", "clean", "./boot", "missing-uuid", False),
        ):
            with self.subTest(firmware=firmware, mode=mode, failure=failure), tempfile.TemporaryDirectory() as tmp:
                h = _InstallerHarness(tmp)
                boot = Path(h.tmp) / "boot"
                drop_ins = Path(h.tmp) / "etc/grub.d"
                drop_ins.mkdir(parents=True)
                (boot / "loader/entries").mkdir(parents=True)
                (boot / "loader/entries/stale.conf").write_text("root=UUID=test-root\n")
                if failure == "occupied":
                    (boot / "efi/EFI/BOOT").mkdir(parents=True)
                    (boot / "efi/EFI/BOOT/BOOTX64.EFI").write_text("existing")
                h._write_tool("uname", "echo x86_64")
                h._write_tool("findmnt", '[[ "$*" == "-nro SOURCE -M ./boot" ]] && echo /dev/test-esp')
                h._write_tool("blkid", '''
if [ "$1" = -p ]; then echo gpt
elif [[ "$*" == "-s UUID -o value /dev/test-esp" && "$FAILURE" != missing-uuid ]]; then echo test-esp
fi''')
                h._write_tool("bootctl", '[ "$FAILURE" != efi ]')
                h._write_tool("grub-install", f'''
echo "grub-install $*" >> "{h.calls_log}"
case "$1" in
    --target=i386-pc) [ "$FAILURE" != bios ] ;;
    --target=x86_64-efi)
        [ "$FAILURE" != efi ] || exit 1
        if [ "$FAILURE" = nvram ] || [ "$FAILURE" = occupied ]; then
            [[ "$*" = *"--removable"* ]]
        fi ;;
    *) exit 99 ;;
esac''')
                h._write_tool("grub-mkconfig", '''
if [ "$FAILURE" = menu ]; then echo "root=UUID=wrong" > "$2"
elif [ "$FINN_AB_SLOTS" = "1" ]; then
    echo 'root=PARTLABEL=$finnos_root_slot root=PARTLABEL=FINNOS_A root=PARTLABEL=FINNOS_B' > "$2"
else echo "root=UUID=$ROOTUUID" > "$2"; fi''')
                env = dict(os.environ, PATH=h.bin_dir + os.pathsep + os.environ["PATH"], ROOTUUID="test-root",
                           FINN_DISK=h.disk, FINN_FIRMWARE=firmware, FINN_INSTALL_MODE="clean" if mode == "ab" else mode,
                           FINN_AB_SLOTS=str(int(mode == "ab")), ESP_MOUNT=esp, serial_args="", t2_args="", FAILURE=failure)
                result = subprocess.run(["bash", "-euo", "pipefail", "-c", script], cwd=h.tmp,
                                        capture_output=True, text=True, env=env)
                self.assertEqual(result.returncode == 0, success, result.stdout + result.stderr)
                if success:
                    grub = (drop_ins / "40_finnos_dualboot").read_text()
                    uuid = "test-esp" if esp == "./boot" else "test-root"
                    self.assertIn(f"--set=root {uuid}\n", grub)
                    prefix = "" if esp == "./boot" else "./boot"
                    kernel = "/finnos/a/vmlinuz" if mode == "ab" else f"{prefix}/vmlinuz-linux"
                    initrd = "/finnos/a/initramfs.img" if mode == "ab" else f"{prefix}/initramfs-linux.img"
                    self.assertIn(f"linux {kernel} root=UUID=test-root rw finn.recovery", grub)
                    self.assertIn(f"initrd {initrd}\n", grub)
                    if esp == "./boot":
                        recovery = (boot / "loader/entries/finnos-recovery.conf").read_text()
                        self.assertIn(f"linux {kernel}\ninitrd {initrd}\noptions root=UUID=test-root", recovery)
                if firmware == "uefi" and mode not in ("clean", "ab"):
                    self.assertNotIn("--target=i386-pc", h.calls())
                if failure == "occupied":
                    self.assertNotIn("--removable", h.calls())
                if failure == "nvram":
                    self.assertIn("--removable", h.calls())

    def test_chroot_offline_dualboot_and_reinstall_contracts(self):
        chroot = os.path.join(ROOT, "vm", "finn-chroot.sh")
        chk = subprocess.run(["bash", "-n", chroot], capture_output=True, text=True, check=False)
        self.assertEqual(chk.returncode, 0, chk.stderr)
        with open(chroot, encoding="utf-8") as f:
            text = f.read()
        self.assertIn("FINN_OFFLINE", text)
        self.assertIn("FINN_REINSTALL", text)
        self.assertIn("FINN_REPAIR_ONLY", text)
        self.assertIn("FINN_ESP_MOUNT", text)
        self.assertIn("GRUB_DISABLE_OS_PROBER=false", text)
        self.assertIn("40_finnos_dualboot", text)
        self.assertIn("Windows Boot Manager", text)
        # GRUB is a hidden chainloader: the visible recovery session is
        # FinnOS Recovery Mode, reached from the "Recovery" entry.
        self.assertIn('GRUB_TIMEOUT_STYLE=hidden', text)
        self.assertIn('menuentry "Recovery"', text)
        self.assertIn("finn.recovery", text)
        self.assertIn("finn-recovery.service", text)
        self.assertIn("reinstall: preserving existing user accounts", text)
        self.assertIn("SHELL=prebuilt-installed", text)
        self.assertIn("--no-variables install", text)
        self.assertIn("FINN_STRICT_WARNINGS=OFF", text)
        self.assertIn("useradd -m -g finn", text)

    def test_chroot_accounts_reuses_preexisting_finn_group_from_live_iso(self):
        """Regression test for live ISO sysusers.d/finn.conf pre-creating group finn.

        Real shadow `useradd` exits 9 if group `finn` already exists unless `-g finn`
        is passed. Extract and execute the real accounts block from vm/finn-chroot.sh
        against a strict mock `useradd` that enforces this exact rule.
        """
        chroot_path = os.path.join(ROOT, "vm", "finn-chroot.sh")
        with open(chroot_path, encoding="utf-8") as f:
            src = f.read()
        start = src.index('    step "accounts"')
        end = src.index('    step "services"', start)
        accounts_block = src[start:end]

        with tempfile.TemporaryDirectory() as tmp:
            bin_dir = os.path.join(tmp, "bin")
            os.makedirs(bin_dir)
            calls_log = os.path.join(tmp, "calls.log")
            open(calls_log, "w", encoding="utf-8").close()

            def write_mock(name, body):
                p = os.path.join(bin_dir, name)
                with open(p, "w", encoding="utf-8") as fh:
                    fh.write("#!/bin/bash\nset -euo pipefail\n" + body + "\n")
                os.chmod(p, 0o755)

            # Simulate live ISO: group `finn` + standard groups exist, user `finn` does NOT.
            write_mock("getent", """
if [ "$1" = "group" ]; then
    case "$2" in
        finn|wheel|input|video|render|seat) echo "$2:x:1000:"; exit 0 ;;
        *) exit 2 ;;
    esac
fi
exit 2
""")
            write_mock("id", "exit 1")
            write_mock("groupadd", f'echo "groupadd $*" >> "{calls_log}"')
            write_mock("usermod", f'echo "usermod $*" >> "{calls_log}"')
            write_mock("useradd", f"""
echo "useradd $*" >> "{calls_log}"
has_g=0
prev=""
for a in "$@"; do
    if [ "$prev" = "-g" ] && [ "$a" = "finn" ]; then has_g=1; fi
    prev="$a"
done
if [ "$has_g" != 1 ]; then
    echo "useradd: group finn exists - if you want to add this user to that group, use -g." >&2
    exit 9
fi
""")
            write_mock("chpasswd", f'cat >/dev/null; echo "chpasswd" >> "{calls_log}"')
            write_mock("passwd", f'echo "passwd $*" >> "{calls_log}"')

            etc_sudoers = os.path.join(tmp, "etc", "sudoers.d")
            var_finn = os.path.join(tmp, "var", "lib", "finn")
            os.makedirs(etc_sudoers)
            os.makedirs(var_finn)
            rewritten = (
                accounts_block
                .replace("/etc/sudoers.d", etc_sudoers)
                .replace("/var/lib/finn", var_finn)
                .replace("/home/finn", os.path.join(tmp, "home", "finn"))
            )
            harness_script = (
                "set -euo pipefail\n"
                "REINSTALL=0\n"
                "FINN_PASSWORD='test-pass-123'\n"
                "step() { :; }\n"
                + rewritten
            )
            env = os.environ.copy()
            env["PATH"] = bin_dir + os.pathsep + env.get("PATH", "")
            res = subprocess.run(
                ["bash", "-c", harness_script],
                env=env, capture_output=True, text=True, check=False,
            )
            self.assertEqual(res.returncode, 0, res.stdout + res.stderr)
            with open(calls_log, encoding="utf-8") as fh:
                calls = fh.read()
            self.assertIn("useradd -m -g finn -G wheel,input,video,render,seat -s /bin/bash finn", calls)
            self.assertIn("chpasswd", calls)
            self.assertIn("passwd -l root", calls)

        # Verify base/setup.sh also uses -g finn.
        with open(os.path.join(ROOT, "base", "setup.sh"), encoding="utf-8") as f:
            setup_src = f.read()
        self.assertIn("useradd -m -g finn", setup_src)


if __name__ == "__main__":
    unittest.main()
