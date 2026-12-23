#!/usr/bin/env python3
"""Check offline build inputs without executing any code from the live tree."""

import argparse
import filecmp
import os
import stat
import struct
from pathlib import Path


def check_packable_tree(live, device):
    # mksquashfs -one-file-system can succeed with empty mount points and
    # missing files, even with -exit-on-error. OverlayFS can expose different
    # device IDs for individual files, so checking directories alone misses it.
    pending = [live]
    while pending:
        with os.scandir(pending.pop()) as entries:
            for entry in entries:
                info = entry.stat(follow_symlinks=False)
                if info.st_dev != device:
                    raise ValueError(
                        f"SquashFS would skip {entry.path}. Stage the entire live root on one filesystem."
                    )
                if stat.S_ISDIR(info.st_mode):
                    pending.append(entry.path)


def check_efi(path, machine):
    # A loader with the fallback filename for a different CPU can still be
    # copied to FAT successfully. Check the PE header before packing the OS.
    with path.open("rb") as image:
        header = image.read(64)
        if header[:2] != b"MZ" or len(header) < 64:
            raise ValueError(f"missing EFI header in {path}")
        image.seek(struct.unpack_from("<I", header, 60)[0])
        pe = image.read(94)
    if (len(pe) < 94 or pe[:4] != b"PE\0\0" or struct.unpack_from("<H", pe, 4)[0] != machine
            or pe[24:26] != b"\x0b\x02" or pe[92:94] != b"\x0a\x00"):
        raise ValueError(f"expected a target-architecture EFI application in {path}")


def verify(args):
    live = args.live.resolve(strict=True)
    source = Path(__file__).resolve().parent.parent
    if not live.is_dir() or live in (Path("/"), source):
        raise ValueError("choose a separate prepared FinnOS directory for --live-root")
    for path in (args.work, args.output):
        if path.resolve().is_relative_to(live):
            raise ValueError("place the output and TMPDIR outside --live-root")
    for path in (args.kernel, args.initramfs):
        if not path.is_file() or not path.stat().st_size:
            raise ValueError(f"missing or empty boot file {path}")
        if path.resolve() == args.output.resolve():
            raise ValueError("the ISO output would replace a boot file")

    def required(relative, executable=False):
        path = (live / relative).resolve()
        if not path.is_relative_to(live) or not path.is_file() or not path.stat().st_size:
            raise ValueError(f"missing live file or external link at /{relative}")
        if executable and not os.access(path, os.X_OK):
            raise ValueError(f"live file /{relative} must be executable")
        return path

    def match(relative, original):
        if not filecmp.cmp(required(relative), source / original, shallow=False):
            raise ValueError(f"live /{relative} differs from {original}")

    if "ID=finnos" not in required("etc/os-release").read_text().splitlines():
        raise ValueError("expected ID=finnos in the live /etc/os-release")
    suffix, pe, elf = {"aarch64": ("aa64", 0xaa64, 183), "x86_64": ("x64", 0x8664, 62)}[args.arch]
    for binary in ("usr/lib/systemd/systemd", "usr/bin/bash"):
        with required(binary, executable=True).open("rb") as image:
            header = image.read(20)
        if header[:6] != b"\x7fELF\x02\x01" or header[18:20] != struct.pack("<H", elf):
            raise ValueError(f"expected {args.arch} executable at /{binary}")
    required("usr/bin/arch-chroot", executable=True)
    required("usr/local/bin/finn-install", executable=True)
    match("usr/local/bin/finn-install", "base/airootfs/usr/local/bin/finn-install")
    for name in ("finn-install.sh", "finn-chroot.sh", "finn-provision.py", "finn-verify-image.py"):
        match(f"opt/finnos/vm/{name}", f"vm/{name}")
    required("opt/finnos/vm/finn-install.sh", executable=True)
    for file in [source / "src/ota/finn-update", *sorted((source / "src/ota/finn_ota").glob("*.py"))]:
        installed = file.relative_to(source / "src/ota")
        match(f"usr/local/bin/{installed}", file.relative_to(source))
        match(f"opt/finnos/src/ota/{installed}", file.relative_to(source))
    required("usr/local/bin/finn-update", executable=True)
    match("etc/systemd/system/finn-boot-health.service", "base/finn-boot-health.service")
    match("usr/share/finn/ota/grub-ab.cfg", "ota/grub-ab.cfg")
    if (source / "ota/finnos-ota-pubkey.pem").is_file():
        match("etc/finn/ota/pubkey.pem", "ota/finnos-ota-pubkey.pem")
    if os.getenv("FINN_REQUIRE_LIVE_RECOVERY") == "1":
        required("usr/local/bin/recovery-mode", executable=True)
    if os.getenv("FINN_REQUIRE_HOMEBREW") == "1":
        required("home/linuxbrew/.linuxbrew/bin/brew", executable=True)
    if not any((live / "var/lib/pacman/local").glob("*/desc")):
        raise ValueError("live package database is missing")
    if not any((live / "usr/lib/modules").glob("*/modules.dep")):
        raise ValueError("live kernel modules are missing")
    check_efi(required(f"usr/lib/systemd/boot/efi/systemd-boot{suffix}.efi"), pe)
    check_efi(args.kernel, pe)
    check_packable_tree(live, live.stat().st_dev)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=("aarch64", "x86_64"))
    for argument in ("live", "kernel", "initramfs", "work", "output"):
        parser.add_argument(argument, type=Path)
    try:
        verify(parser.parse_args())
    except (OSError, RuntimeError, ValueError) as error:
        parser.error(str(error))
