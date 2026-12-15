#!/usr/bin/env python3
"""Boot an extracted, trusted FinnOS Apple Silicon image in a throwaway ARM64 VM.

Tests EFI, the 16 KiB kernel, the initramfs, systemd, Qt Wayland and the Linux LED paths.
QEMU's virt machine supplies its own device tree. No Apple firmware, SEP,
physical storage or network adapters are connected to the guest.
"""

import argparse
import base64
import hashlib
import json
from pathlib import Path
import platform
import re
import runpy
import shutil
import struct
import subprocess
import tempfile
import time
import uuid
import zlib

ROOT = Path(__file__).resolve().parents[1]


ESP_BYTES = 512 << 20
SECTOR = 4096


def gpt_guards(root_bytes, identifier, fat_esp=False):
    """Two 2 MiB guards, with an optional ESP inserted mid-way through the first."""
    sector = SECTOR
    guard = 2 << 20
    if root_bytes <= 0 or root_bytes % sector:
        raise ValueError("The virtual partition must be 4 KiB aligned")
    extra = ESP_BYTES // sector if fat_esp else 0
    last = (root_bytes + 2 * guard) // sector + extra - 1
    before = bytearray(guard)
    after = bytearray(guard)
    # Protective MBR, two GPT headers, 128 entries and two one-MiB
    # neighbors. The optional ESP uses slot 1 so the same guest service
    # can mount it on either a separate virtio drive or the root disk.
    struct.pack_into("<B3xB3xII", before, 446, 0, 0xee, 1, min(last, 0xffffffff))
    before[510:512] = b"\x55\xaa"
    table = bytearray(128 * 128)
    neighbor = guard // (2 * sector)
    first = 2 * neighbor + extra
    end = first + root_bytes // sector
    if fat_esp:
        esp = uuid.UUID("c12a7328-f81f-11d2-ba4b-00a0c93ec93b")
        struct.pack_into("<16s16sQQ", table, 0, esp.bytes_le, uuid.uuid4().bytes_le,
                         neighbor, neighbor + extra - 1)
    data = uuid.UUID("0fc63daf-8483-4772-8e79-3d69d8477de4")
    reserved = uuid.UUID("8da63339-0007-60c0-c436-083ac8230908")
    for index, start, stop, kind, part in (
            (4, first - neighbor, first, reserved, uuid.uuid4()),
            (5, first, end, data, identifier),
            (6, end, end + neighbor, reserved, uuid.uuid4())):
        struct.pack_into("<16s16sQQ", table, (index - 1) * 128, kind.bytes_le,
                         part.bytes_le, start, stop - 1)
    before[guard // 2:] = b"L" * (guard // 2)
    after[:guard // 2] = b"R" * (guard // 2)
    disk = uuid.uuid4().bytes_le
    for block, this, other, entries, offset in ((before, 1, last, 2, 0),
                                                (after, last, 1, last - 4, end)):
        hdr = bytearray(struct.pack("<8sIIIIQQQQ16sQIII", b"EFI PART", 0x10000, 92, 0, 0,
                                    this, other, 6, last - 5, disk, entries, 128, 128, zlib.crc32(table)))
        struct.pack_into("<I", hdr, 16, zlib.crc32(hdr))
        for lba, blob in ((this, hdr), (entries, table)):
            start = (lba - offset) * sector
            block[start:start + len(blob)] = blob
    return before, after


def make_fat_esp(scratch):
    # An explicitly addressed regular file, never a host volume or loop device.
    image = scratch / "esp.img"
    with image.open("xb") as dest:
        dest.truncate(ESP_BYTES)
    subprocess.run(["mformat", "-i", str(image), "-F", "-S", "5", "-M", str(SECTOR),
                    "-c", "1", "-T", str(ESP_BYTES // SECTOR), "-H", "256",
                    "-v", "FINNOS_ESP", "::"], check=True)
    sources = sorted((scratch / "esp").iterdir())
    subprocess.run(["mcopy", "-s", "-i", str(image), *sources, "::/"], check=True)
    with image.open("rb") as src:
        header = src.read(SECTOR)
    if (image.stat().st_size != ESP_BYTES or header[82:90] != b"FAT32   "
            or struct.unpack_from("<H", header, 11)[0] != SECTOR
            or struct.unpack_from("<I", header, 32)[0] != ESP_BYTES // SECTOR):
        raise ValueError("mtools did not create the expected 4 KiB-sector FAT32 ESP")


def driver_expectations(api, bundle):
    """Build a test list from typed DT properties, including disabled nodes.

    The boot stages may enable nodes after probing the actual Mac. A module
    alias match only checks whether this kernel recognizes the binding.
    """
    target = json.loads((bundle / "manifest.json").read_text())["board"]
    boards = {}
    for tag, profile in api["BOARD_BY_TARGET"].items():
        if target not in ("generic", tag.lower()):
            continue
        key = profile.device_tree
        tree = (bundle / (key + ".dtb")).read_bytes()
        ids = set()
        nvme = api["validate_tree"](tree, key, compatible_ids=ids)
        drivers = {}
        if nvme:
            drivers["nvme_apple"] = [name.decode("ascii") for name in nvme]
        elif tag != "J833CT":
            raise ValueError(f"No storage node in {key}")
        if profile.name.startswith("MacBook"):
            transports = {"apple,spi-hid-transport": "spi_hid_apple_of",
                          "apple,dockchannel-hid": "dockchannel_hid",
                          "apple,t8152-mtp-hid": "dockchannel_hid"}
            hid = [name for name in transports if name.encode() in ids]
            if not hid:
                raise ValueError(f"No supported keyboard transport in {key}")
            for name in hid:
                drivers[transports[name]] = [name]
            if tag != "J700":
                for name, module in (("pwm-leds", "leds_pwm"), ("apple,s5l-fpwm", "pwm_apple")):
                    if name.encode() not in ids:
                        raise ValueError(f"Missing {name} in {key}")
                    drivers[module] = [name]
        boards[key] = {"sha256": hashlib.sha256(tree).hexdigest(), "drivers": drivers}
    if not boards:
        raise ValueError("No recognized board profiles")
    return boards


def stage_test(esp, bundle, board, kernel_tests=False, session_tests=False, partuuid=None, fat_esp=False):
    api = runpy.run_path(str(ROOT / "tools/finn-mac-install"))
    profile = api["lookup_board"]("", board)
    if not profile.device_tree:
        raise ValueError("Unknown board")
    kernel, initrd, _ = api["boot_assets"](bundle, profile.device_tree)
    boot = esp / "EFI/BOOT"
    entries = esp / "loader/entries"
    boot.mkdir(parents=True)
    entries.mkdir(parents=True)
    shutil.copyfile(api["_find_boot_efi_in_bundle"](bundle), boot / "BOOTAA64.EFI")
    shutil.copyfile(kernel, esp / kernel.name)
    shutil.copyfile(initrd, esp / initrd.name)
    # Exercise the real multi-archive handoff and early firmware hook using
    # an inert test payload. No Apple or host firmware is read.
    blob = b"FinnOS QEMU firmware test"
    if fat_esp:
        # Exercise the allocation and copy path with a firmware-sized input.
        blob = blob.ljust(64 << 20, b"Q")
        (esp / "payload.sha").write_text(hashlib.sha256(blob).hexdigest())
    manifest = f"FILE apple/finn-qa.bin SHA256 {hashlib.sha256(blob).hexdigest()}\n".encode()
    archive = esp / "vendorfw/firmware.cpio"
    size = api["write_cpio_newc"]([("vendorfw/apple/finn-qa.bin", blob, 0),
                                   ("vendorfw/.vendorfw.manifest", manifest, 0)], archive)
    api["check_initrd_size"](initrd, size)
    shutil.copyfile(ROOT / "tests/fixtures/apple_silicon_guest.py", esp / "qa.py")
    aurora = kernel.name.endswith("-aurora")
    if kernel_tests and not aurora:
        raise ValueError("The driver tests require the Aurora development image")
    if kernel_tests:
        (esp / "drivers.json").write_text(json.dumps(driver_expectations(api, bundle)))
    if session_tests:
        if aurora:
            shutil.copyfile(ROOT / "tests/test_touch_id.py", esp / "test_touch_id.py")
        shutil.copyfile(ROOT / "tests/fixtures/apple_silicon_session.py", esp / "session.py")
    # Inject the guest-only test service through the test ESP. The real
    # image and its configured units remain byte-for-byte unchanged.
    # On a single GPT disk systemd may already have mounted the ESP at
    # /efi. In that case bind its existing mount into the fixture directory.
    unit = b"""[Service]
ExecStart=/bin/bash -c 'exec &>/dev/hvc0;cd /run;mkdir qa;mount -r /dev/vd?1 qa||mount -B /efi qa;python3 qa/qa.py'
"""
    root = f"PARTUUID={partuuid}" if partuuid else "LABEL=FINNOS_ROOT"
    options = (f"root={root} rw console=hvc0 systemd.getty_auto=no "
               "systemd.wants=qa.service "
               "systemd.set_credential_binary=systemd.extra-unit.qa.service:" +
               base64.b64encode(unit).decode("ascii"))
    if aurora:
        # PL011 is built into Aurora. Keep a serial console in case a
        # missing initramfs prevents virtio and hvc0 from coming up.
        options = options.replace("console=hvc0", "console=ttyAMA0 console=hvc0")
    if kernel_tests:
        # The development kernel leaves KUnit disabled on normal boots.
        options += " kunit.enable=1"
    if len(options) >= 384:
        raise ValueError("The test entry exceeds the boot loader's options limit")
    # Exercise the installed boot picker's default countdown in full disk tests.
    if not fat_esp:
        (esp / "loader/loader.conf").write_text("timeout 0\n")
    (entries / "finnos.conf").write_text(api["boot_entry"](kernel, initrd, options))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rootfs", required=True, type=Path, help="decompressed ext4 .img file")
    parser.add_argument("--bundle", required=True, type=Path, help="unpacked m1n1-bundle directory")
    parser.add_argument("--firmware", required=True, type=Path, help="AArch64 EDK2 code image or QEMU ARM64 U-Boot binary")
    parser.add_argument("--board", required=True, help="board tag to validate before boot")
    parser.add_argument("--kernel-tests", action="store_true",
                        help="run Apple driver KUnit suites from the pinned Aurora kernel")
    parser.add_argument("--session-tests", action="store_true",
                        help="test trackpad gestures and session locking, including a simulated Aurora reader")
    parser.add_argument("--gpt", action="store_true",
                        help="test a 4 KiB-sector GPT and PARTUUID in an extra temporary image")
    parser.add_argument("--fat-esp", action="store_true",
                        help="include a 4 KiB FAT32 ESP on the same GPT disk (requires mtools)")
    parser.add_argument("--accel", choices=("auto", "hvf", "kvm", "tcg"), default="auto",
                        help="use tcg for firmware that cannot start under hardware virtualization")
    parser.add_argument("--timeout", type=int, default=240)
    args = parser.parse_args()
    if not args.rootfs.is_file() or args.rootfs.suffix != ".img" or not args.firmware.is_file():
        parser.error("supply regular image and firmware files")
    if args.fat_esp:
        if not shutil.which("mformat") or not shutil.which("mcopy"):
            parser.error("--fat-esp requires mformat and mcopy")
        args.gpt = True
    accel = args.accel
    if accel == "auto":
        accel = "hvf" if platform.system() == "Darwin" and platform.machine() == "arm64" else "tcg"
    with tempfile.TemporaryDirectory(prefix="finn-apple-qa-") as tmp:
        scratch = Path(tmp)
        identifier = uuid.uuid4() if args.gpt else None
        stage_test(scratch / "esp", args.bundle, args.board, args.kernel_tests, args.session_tests,
                   identifier, args.fat_esp)
        (scratch / "root.img").symlink_to(args.rootfs.resolve())
        # Give the guest some additional space to exercise the same growth
        # path as a larger target partition. The backing file is read-only.
        growth = 256 << 20
        size = args.rootfs.stat().st_size + growth
        (scratch / "esp/expected-root-size").write_text(str(size))
        device = "virtio-blk-device,drive=root"
        if args.gpt:
            # Concatenate files inside the scratch directory. No loopback
            # mounts, host partition tools or block devices are involved.
            before, after = gpt_guards(size, identifier, args.fat_esp)
            (scratch / "esp/expected-gpt").write_text(hashlib.sha256(before + after).hexdigest())
            inputs = ["head"]
            if args.fat_esp:
                (scratch / "esp/esp-size").write_text(str(ESP_BYTES))
                make_fat_esp(scratch)
                inputs += ["esp.img", "neighbor"]
                (scratch / "neighbor").write_bytes(before[1 << 20:])
                before = before[:1 << 20]
                device += ",bootindex=0"
            (scratch / "head").write_bytes(before)
            (scratch / "tail").write_bytes(after)
            with (scratch / "space").open("xb") as free:
                free.truncate(growth)
            subprocess.run(["qemu-img", "convert", "-q", "-f", "raw", "-O", "raw", "-S", "16k",
                            *inputs, "root.img", "space", "tail", "gpt.img"], cwd=scratch, check=True)
            drive = "file=gpt.img,format=raw"
            device += ",logical_block_size=4096,physical_block_size=4096"
        else:
            subprocess.run(["qemu-img", "create", "-q", "-f", "qcow2", "-F", "raw",
                            "-b", "root.img", "overlay.qcow2", str(size)], cwd=scratch, check=True)
            drive = "file=overlay.qcow2,format=qcow2"
        serial = scratch / "serial.log"
        serial.touch()
        command = [
            "qemu-system-aarch64", "-M", "virt,acpi=off,highmem=off",
            "-accel", accel, "-cpu", "max" if accel == "tcg" else "host",
            "-smp", "3", "-m", "3072", "-no-reboot", "-nic", "none", "-display", "none",
            # The Asahi track omits the generic PCI host and PL011 console.
            # Both kernels support modern virtio over MMIO and hvc0.
            "-global", "virtio-mmio.force-legacy=false",
            "-device", "virtio-gpu-device", "-device", "virtio-keyboard-device",
            "-device", "virtio-serial-device", "-chardev", "file,id=console,path=serial.log",
            "-device", "virtconsole,chardev=console",
            "-serial", "file:efi.log", "-monitor", "none", "-bios", str(args.firmware.resolve()),
            "-drive", drive + ",if=none,id=root,snapshot=on",
            "-device", device,
        ]
        if not args.fat_esp:
            command += ["-drive", "if=none,format=raw,file=fat:ro:esp,id=esp,readonly=on",
                        "-device", "virtio-blk-device,drive=esp,bootindex=0"]
        with subprocess.Popen(command, cwd=scratch) as proc:
            try:
                end = time.monotonic() + args.timeout
                while time.monotonic() < end and proc.poll() is None:
                    output = serial.read_bytes().decode("utf-8", "replace")
                    if "FINN-QA PASS" in output or "FINN-QA FAIL" in output:
                        for line in output.splitlines():
                            if "FINN-QA " in line:
                                print(line[line.index("FINN-QA "):])
                        # The kernel ring may have wrapped during a large KUnit run.
                        early = (scratch / "efi.log").read_text(errors="replace")
                        warning = re.search(r"^\[\s*\d+\.\d+\] (?:WARNING: |BUG: |Oops: ).*$", early, re.M)
                        if warning:
                            print("Kernel diagnostic during boot", warning[0][:180])
                            return 1
                        return 0 if "FINN-QA PASS" in output and "FINN-QA FAIL" not in output else 1
                    time.sleep(0.5)
                for diagnostic in (scratch / "efi.log", serial):
                    if diagnostic.exists():
                        with diagnostic.open("rb") as source:
                            source.seek(max(0, diagnostic.stat().st_size - 2000))
                            print(source.read().decode("utf-8", "replace"))
                raise SystemExit("Guest exited or timed out before completing the checks")
            finally:
                if proc.poll() is None:
                    proc.terminate()
                    try:
                        proc.wait(timeout=6)
                    except subprocess.TimeoutExpired:
                        proc.kill()


if __name__ == "__main__":
    raise SystemExit(main())
