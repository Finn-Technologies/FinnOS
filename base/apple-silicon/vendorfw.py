"""Validate a local Aurora firmware package before the initramfs sees it.

The asahi hook unpacks newc at /. Only admit the vendorfw subtree, ordinary
files, and previously declared, same-mode hard links. The embedded manifest
and the separate file must describe exactly the same data. This checks format
and integrity, not the origin of the package or its device calibration.
"""

import hashlib
import re
import struct
from pathlib import Path


def _read(path, limit):
    if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= limit:
        raise ValueError(f"Missing or invalid local firmware file {path.name}")
    with path.open("rb") as src:
        data = src.read(limit + 1)
    if len(data) > limit:
        raise ValueError("Oversized firmware file")
    return data


def _entries(archive):
    pos = 0
    seen = set()
    dirs = set()
    inodes = {}
    links = {}
    files = {}
    for _ in range(16384):
        header = archive[pos:pos + 110]
        if not re.fullmatch(b"070701[0-9a-fA-F]{104}", header):
            raise ValueError("Expected newc firmware archive")
        fields = [int(header[i:i + 8], 16) for i in range(6, 110, 8)]
        ino, mode, uid, gid, nlink, _, size, major, minor, rmaj, rmin, length, crc = fields
        pos += 110
        name = archive[pos:pos + length]
        if not 2 <= length <= 266 or not re.fullmatch(rb"[!-~]+\x00", name):
            raise ValueError("Invalid firmware path")
        name = name[:-1].decode("ascii")
        start = (pos + length + 3) & ~3
        end = start + size
        pos = (end + 3) & ~3
        if end > len(archive) or (uid or gid or major or minor or rmaj or rmin or crc):
            raise ValueError("Truncated or invalid firmware record")
        if name == "TRAILER!!!":
            if size or any(archive[end:]) or not files or any(links.values()):
                raise ValueError("Incomplete firmware archive or trailing data")
            return files
        parent, _, leaf = name.rpartition("/")
        if (name in seen or leaf in ("", ".", "..") or "\\" in name or not nlink
                or (parent not in dirs if parent else name != "vendorfw")):
            raise ValueError("Unsafe or duplicate firmware path")
        seen.add(name)
        if mode == 0o040755 and not size and ino not in inodes:
            dirs.add(name)
            inodes[ino] = None
            continue
        private = re.fullmatch(r"vendorfw/apple/msrk-[^/]+\.bin", name)
        if not parent or mode != (0o100600 if private else 0o100644):
            raise ValueError("Unsupported firmware file type or permissions")
        rel = name[len("vendorfw/"):]
        if ino in inodes:
            target = inodes[ino]
            if not target or size or target[1:] != (mode, nlink) or links[ino] <= 0:
                raise ValueError("Invalid firmware hard link")
            links[ino] -= 1
            files[rel] = (target[0], files[target[0]][1])
        else:
            inodes[ino] = (rel, mode, nlink)
            links[ino] = nlink - 1
            files[rel] = (None, memoryview(archive)[start:end])
    raise ValueError("Too many firmware archive records")


def load(directory, dtb):
    """Return the checked bytes for staging and a report without device data."""
    directory = Path(directory)
    archive = _read(directory / "firmware.cpio", 264 << 20)
    manifest = _read(directory / "manifest.txt", 2 << 20)
    return validate(archive, manifest, dtb)


def validate(archive, manifest, dtb):
    """Check in-memory output using the same rules as a previously saved package."""
    if not (0 < len(archive) <= 264 << 20 and 0 < len(manifest) <= 2 << 20):
        raise ValueError("Invalid firmware package size")
    files = _entries(archive)
    if files.pop(".vendorfw.manifest", None) != (None, manifest) or not 1 <= len(files) <= 4096:
        raise ValueError("Missing or mismatched embedded firmware manifest")
    remaining = set(files)
    for line in manifest.decode("ascii").splitlines():
        parts = line.split()
        if len(parts) >= 5 and parts[-2] == "SOURCE":
            parts = parts[:-2]
        if len(parts) < 3 or parts[1] not in remaining:
            raise ValueError("Unknown or duplicate firmware manifest entry")
        name = parts[1]
        remaining.remove(name)
        target, data = files[name]
        expected = (["LINK", name, target] if target else
                    ["FILE", name, "SHA256", hashlib.sha256(data).hexdigest()])
        if parts != expected:
            raise ValueError("Firmware digest or link mismatch")
    if remaining:
        raise ValueError("Unlisted files in firmware archive")

    # The kernel's DT selects firmware names. Do not substitute files from
    # a similar Mac when its built-in keyboard or trackpad differs.
    requirements = set(re.findall(rb"apple/(?:tpmtfw-|mesacal-|msrk-|centauri/)[a-z0-9-]+\.bin\x00", dtb))
    missing = []
    for raw in sorted(requirements):
        path = raw[:-1].decode("ascii")
        if path in files and files[path][1]:
            if path.startswith("apple/tpmtfw-"):
                data = files[path][1]
                if len(data) < 33:
                    raise ValueError(f"Truncated trackpad firmware {path}")
                magic, version, offset, size, interface = struct.unpack_from("<4sIIII", data)
                if (magic != b"HIDF" or version != 1 or offset != 32 or offset + size != len(data)
                        or interface >= size):
                    raise ValueError(f"Invalid converted trackpad firmware {path}")
            elif path.startswith("apple/centauri/"):
                data = files[path][1]
                if len(data) < 0x30 or len(data) > (64 << 20) or data[0x20:0x28] != b"rkosftab":
                    raise ValueError(f"Invalid N1 firmware {path}")
                offset, size = struct.unpack_from("<II", data, 0x10)
                if (offset < 0x30 or not 0 < size <= (1 << 20) or offset + size != len(data)
                        or data[offset] != 0x30 or b"IM4M" not in bytes(data[offset:offset + 16])):
                    raise ValueError(f"Invalid N1 firmware ticket {path}")
            continue
        if path.startswith("apple/tpmtfw-"):
            raise ValueError(f"Missing required trackpad firmware {path}")
        missing.append(path)
    report = {"file_count": len(files), "missing_optional": missing}
    boot_files = {"firmware.cpio": archive, "manifest.txt": manifest}
    controller = "asmedia/asm2214a-apple.bin"
    if controller in files:
        # U-Boot requests this controller firmware before Linux unpacks newc.
        boot_files["u-boot/" + controller] = files[controller][1]
    return boot_files, report
