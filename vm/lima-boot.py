#!/usr/bin/env python3
"""Add the repository's ARM EFI loader to a fresh, stopped Lima builder."""

import os
import re
import struct
import subprocess
import sys
import tempfile
import uuid
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def boot_entry(startup):
    match = re.fullmatch(
        r"Image root=UUID=([0-9a-fA-F-]{36}) rw initrd=\\initramfs-linux\.img",
        startup.strip(),
    )
    if not match:
        raise ValueError("unexpected builder kernel command line")
    root = uuid.UUID(match[1])
    return ("title Review builder\nlinux /Image\ninitrd /initramfs-linux.img\n"
            f"options root=UUID={root} rw net.ifnames=0 console=tty0 console=ttyAMA0\n")


def prepare(disk):
    if disk.is_symlink() or not disk.is_file():
        raise ValueError("expected a regular qcow2 disk")
    original = disk.with_name("disk.before-finn-boot")
    if original.exists() or (disk.parent / "qemu.pid").exists():
        raise ValueError("expected a fresh stopped instance")
    subprocess.run(["make", "-C", ROOT / "src/boot", "finn-bootaa64.efi"], check=True)
    with tempfile.TemporaryDirectory(dir=disk.parent) as tmp:
        tmp = Path(tmp)
        raw, result = tmp / "image.raw", tmp / "image.qcow2"
        subprocess.run(["qemu-img", "convert", "-f", "qcow2", "-O", "raw", disk, raw],
                       check=True)
        # Only the pinned VM template's 200 MiB EFI partition is supported.
        with raw.open("rb") as stream:
            stream.seek(512)
            if stream.read(8) != b"EFI PART":
                raise ValueError("expected GPT")
            stream.seek(1024)
            entry = stream.read(128)
            if struct.unpack_from("<QQ", entry, 32) != (2048, 411647):
                raise ValueError("unexpected builder partition geometry")
        image = f"{raw}@@1048576"

        def mtool(tool, *args):
            # Fix FAT timestamps to the pinned builder image date unless overridden.
            env = dict(os.environ, TZ="UTC", SOURCE_DATE_EPOCH=os.environ.get(
                "SOURCE_DATE_EPOCH", "1647993600"))
            return subprocess.check_output([tool, "-i", image, *args], env=env)

        startup = mtool("mtype", "::startup.nsh").decode("ascii")
        (tmp / "review.conf").write_text(boot_entry(startup))
        (tmp / "loader.conf").write_text("default review.conf\ntimeout 1\n")
        loader = ROOT / "src/boot/finn-bootaa64.efi"
        mtool("mmd", "::EFI", "::EFI/BOOT", "::loader", "::loader/entries")
        mtool("mcopy", loader, "::EFI/BOOT/BOOTAA64.EFI")
        mtool("mcopy", tmp / "loader.conf", "::loader/")
        mtool("mcopy", tmp / "review.conf", "::loader/entries/")
        if mtool("mtype", "::EFI/BOOT/BOOTAA64.EFI") != loader.read_bytes():
            raise ValueError("EFI readback mismatch")
        subprocess.run(["qemu-img", "convert", "-m", "1", "-f", "raw", "-O", "qcow2", raw, result],
                       check=True)
        subprocess.run(["qemu-img", "check", result], check=True)
        os.chmod(result, 0o600)
        os.link(disk, original)
        result.replace(disk)


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: lima-boot.py NEW_LIMA_DISK")
    prepare(Path(sys.argv[1]))
