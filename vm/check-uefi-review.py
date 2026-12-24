#!/usr/bin/env python3
"""Boot both review images in isolated QEMU processes. No installation or guest network."""
import os
from pathlib import Path
import subprocess
import sys

root = Path(__file__).resolve().parents[1]
folder = Path(sys.argv[1]) if len(sys.argv) > 1 else root / "build/rust-review"
firmware = Path(os.environ.get("QEMU_SHARE", "/opt/homebrew/share/qemu"))
for arch, target, machine in (
    ("x64", "x86_64", ["-machine", "q35"]),
    ("aa64", "aarch64", ["-machine", "virt", "-cpu", "max", "-device", "virtio-gpu-pci"]),
):
    log = folder / f"uefi-{arch}.log"
    subprocess.run([
        f"qemu-system-{target}", *machine, "-m", "512", "-nic", "none",
        "-display", "none", "-serial", f"file:{log}", "-no-reboot",
        "-drive", f"if=pflash,unit=0,format=raw,readonly=on,file={firmware}/edk2-{target}-code.fd",
        "-drive", f"if=virtio,format=raw,snapshot=on,file={folder}/uefi-{arch}.img",
    ], check=True, timeout=60)
    data = log.read_bytes()
    for expected in [b"FINN_UEFI_HANDOFF_OK", b"LoaderInfo=finn-boot", b"LoaderEntrySelected=review.conf"]:
        if expected not in data:
            raise SystemExit(f"{arch} missing {expected!r}, inspect {log}")
    print(f"{arch} handoff verified")
