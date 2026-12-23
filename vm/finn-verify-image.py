#!/usr/bin/env python3
"""Inspect an offline install source without executing or unpacking it."""

import argparse
import os
import re
import stat
import struct
import subprocess
import tarfile
from contextlib import contextmanager
from pathlib import Path

MIB = 1024 * 1024
ELF_MACHINE = {"aarch64": 183, "arm64": 183, "x86_64": 62}
BINARIES = ("usr/bin/bash", "usr/lib/systemd/systemd")
RELEASE = "etc/os-release"
VENDOR_RELEASE = "usr/lib/os-release"


class Image:
    def __init__(self, arch):
        self.arch = arch
        self.size = 0
        self.checked = set()
        self.release = VENDOR_RELEASE
        self.identities = {}
        self.modules = False
        self.packages = False

    def directory(self):
        self.size += 4096

    def link(self, name, target):
        if name == RELEASE and target not in ("../usr/lib/os-release", "/usr/lib/os-release"):
            raise ValueError("unexpected /etc/os-release link in the image")
        if name in BINARIES:
            raise ValueError(f"expected a regular file at /{name}")

    def file(self, name, size, executable, read):
        # SquashFS allocation and the compressed archive length can be far
        # smaller than the blocks ext4 will need after extraction.
        self.size += ((size + 4095) // 4096) * 4096
        if name in BINARIES:
            header = read(20)
            if (not executable or header[:6] != b"\x7fELF\x02\x01"
                    or header[18:20] != struct.pack("<H", ELF_MACHINE[self.arch])):
                raise ValueError(f"expected {self.arch} executable at /{name}")
        elif name in (RELEASE, VENDOR_RELEASE):
            if name == RELEASE:
                self.release = RELEASE
            self.identities[name] = any(line in (b"ID=finnos", b'ID="finnos"', b"ID='finnos'")
                                        for line in read(65536).splitlines())
        else:
            if size and re.fullmatch(r"usr/lib/modules/[^/]+/modules\.dep", name):
                self.modules = True
            if size and re.fullmatch(r"var/lib/pacman/local/[^/]+/desc", name):
                self.packages = True
            return
        if name in self.checked:
            raise ValueError(f"duplicate /{name} in the image")
        self.checked.add(name)

    def required_mib(self):
        for name in BINARIES:
            if name not in self.checked:
                raise ValueError(f"missing regular file /{name} in the image")
        if not self.identities.get(self.release):
            raise ValueError("expected ID=finnos in the image's os-release")
        if not self.modules or not self.packages:
            raise ValueError("missing kernel modules or package database in the image")
        # Match the space allowance in ota/build-slot-image.
        mib = (self.size + MIB - 1) // MIB
        return mib + mib // 4 + 32


def directory(image, root):
    stack = [root]
    seen = set()
    while stack:
        parent = stack.pop()
        image.directory()
        with os.scandir(parent) as entries:
            for entry in entries:
                if parent == root and entry.name in ("dev", "proc", "run", "sys", "tmp"):
                    continue
                if entry.is_dir(follow_symlinks=False):
                    stack.append(Path(entry.path))
                elif entry.is_symlink():
                    image.link(Path(entry.path).relative_to(root).as_posix(), os.readlink(entry.path))
                elif entry.is_file(follow_symlinks=False):
                    info = entry.stat(follow_symlinks=False)
                    path = Path(entry.path)
                    name = path.relative_to(root).as_posix()
                    size = info.st_size
                    if info.st_nlink > 1:
                        key = (info.st_dev, info.st_ino)
                        if key in seen:
                            size = 0
                        seen.add(key)
                    image.file(name, size, info.st_mode & stat.S_IXUSR,
                               lambda n, p=path: read_prefix(p, n))


def read_prefix(path, length):
    with path.open("rb") as stream:
        return stream.read(length)


@contextmanager
def output(*command):
    with subprocess.Popen(command, stdout=subprocess.PIPE) as proc:
        with proc.stdout:
            yield proc.stdout
            # Consume through the compression trailer to catch a truncated
            # stream even when the last tar member was readable.
            while proc.stdout.read(MIB):
                pass
        if proc.wait():
            raise ValueError(f"{command[0]} could not read the image")


def squashfs(image, path):
    with output("unsquashfs", "-lln", "-no-progress", path) as listing:
        for line in listing:
            if line.startswith(b"d"):
                image.directory()
            elif line.startswith((b"-", b"l")):
                mode, _, size, _, _, raw = line.rstrip(b"\n").split(None, 5)
                if not raw.startswith(b"squashfs-root/"):
                    raise ValueError("unexpected SquashFS listing")
                name = os.fsdecode(raw[len(b"squashfs-root/"):])
                if mode.startswith(b"l"):
                    member, _, target = name.partition(" -> ")
                    image.link(member, target)
                    continue

                def read(n, member=name):
                    with output("unsquashfs", "-cat", path, member) as stream:
                        return stream.read(n)

                image.file(name, int(size), mode[3:4] in (b"x", b"s"), read)


def archive(image, path):
    if path.suffix in (".gz", ".zst"):
        program = "gzip" if path.suffix == ".gz" else "zstd"
        source = output(program, "-dc", "--", path)
    else:
        source = path.open("rb")
    with source as stream, tarfile.open(fileobj=stream, mode="r|") as tar:
        for member in tar:
            if member.name.startswith("/") or ".." in member.name.split("/"):
                raise ValueError("expected relative paths inside the root image")
            if member.isdir():
                image.directory()
            elif member.issym():
                image.link(member.name.removeprefix("./"), member.linkname)
            elif member.isfile():
                name = member.name.removeprefix("./")
                image.file(name, member.size, member.mode & stat.S_IXUSR,
                           lambda n, item=member: tar.extractfile(item).read(n))


if __name__ == "__main__":
    readers = {"dir": directory, "sfs": squashfs, "tar": archive}
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arch", choices=ELF_MACHINE)
    parser.add_argument("kind", choices=readers)
    parser.add_argument("image", type=Path)
    args = parser.parse_args()
    try:
        info = Image(args.arch)
        readers[args.kind](info, args.image.resolve(strict=True))
        print(info.required_mib())
    except (OSError, ValueError, RuntimeError, tarfile.TarError) as error:
        parser.error(str(error))
