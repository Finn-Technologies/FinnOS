"""Real QEMU + EDK2 OVMF graphical UEFI bootloader verification harness.

Builds src/boot/finn-bootx64.efi and src/boot/test-stubx64.efi, mounts a
virtual FAT32 EFI System Partition populated with:
  - /EFI/BOOT/BOOTX64.EFI (finn-bootx64.efi)
  - /loader/loader.conf (hidden menu)
  - /loader/entries/01-finnos.conf (missing default kernel)
  - /loader/entries/02-finnos-recovery.conf (Recovery)
  - /loader/entries/03-ubuntu.conf (Linux)
  - /EFI/Microsoft/Boot/bootmgfw.efi (Windows auto-detection -> test-stubx64.efi)
  - /System/Library/CoreServices/boot.efi (macOS auto-detection -> test-stubx64.efi)

Boots inside real qemu-system-x86_64 with EDK2 OVMF firmware, captures a real
QMP screendump of the GOP macOS Startup Manager UI, sends QMP keyboard events
(right arrow -> Windows, enter -> boot), and verifies that the chainloaded UEFI
payload receives the real systemd Boot Loader Interface EFI variables
(LoaderInfo, LoaderEntries, LoaderEntrySelected) over serial.
"""

import json
import os
import shutil
import socket
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
QEMU = shutil.which("qemu-system-x86_64")


def find_edk2_x64():
    for path in (
        "/opt/homebrew/share/qemu/edk2-x86_64-code.fd",
        "/usr/share/OVMF/OVMF_CODE_4M.fd",
        "/usr/share/OVMF/OVMF_CODE.fd",
        "/usr/share/edk2/ovmf/OVMF_CODE.fd",
        "/usr/share/edk2/x64/OVMF_CODE.fd",
    ):
        if os.path.isfile(path):
            return path
    return None


def qmp_cmd(sock, reader, cmd, args=None):
    payload = {"execute": cmd, "id": cmd}
    if args is not None:
        payload["arguments"] = args
    sock.sendall((json.dumps(payload) + "\n").encode("utf-8"))
    # Firmware mode changes can emit events while a screendump is in flight.
    # Only the command reply guarantees that QEMU finished writing the file.
    while True:
        reply = json.loads(reader.readline())
        if "event" in reply:
            continue
        if reply.get("id") != cmd or "return" not in reply:
            raise AssertionError(f"Unexpected QMP reply to {cmd}: {reply}")
        return reply["return"]


@unittest.skipUnless(QEMU and find_edk2_x64(), "requires qemu-system-x86_64 and EDK2 OVMF")
class UefiBootloaderQemuHarnessTest(unittest.TestCase):
    @unittest.skipUnless(shutil.which("qemu-img"), "requires qemu-img for a writable ESP")
    def test_trial_rename_and_fallback_survive_a_second_boot(self):
        self._check_trial("finnos-*.conf", "finnos-a+1.conf", "finnos-b.conf", ["finnos-a+1.conf"],
                          "finnos-a+0-1.conf")

    @unittest.skipUnless(shutil.which("qemu-img"), "requires qemu-img for a writable ESP")
    def test_named_trial_remains_selected_until_exhaustion(self):
        self._check_trial("finnos-b.conf", "finnos-b+2.conf", "finnos-a.conf",
                          ["finnos-b+2.conf", "finnos-b+1-1.conf"], "finnos-b+0-2.conf")

    def _check_trial(self, default, trial, stable, attempts, exhausted):
        boot = Path(ROOT) / "src/boot"
        subprocess.run(["make", "-C", str(boot), "finn-bootx64.efi", "test-stubx64.efi"],
                       check=True, stdout=subprocess.DEVNULL)
        with tempfile.TemporaryDirectory(prefix="finn-trial-") as tmp:
            work = Path(tmp)
            esp = work / "esp"
            (esp / "EFI/BOOT").mkdir(parents=True)
            (esp / "loader/entries").mkdir(parents=True)
            shutil.copyfile(boot / "finn-bootx64.efi", esp / "EFI/BOOT/BOOTX64.EFI")
            shutil.copyfile(boot / "test-stubx64.efi", esp / "payload.efi")
            (esp / "loader/loader.conf").write_text(
                f"default {default}\ntimeout 0\nauto-firmware no\n")
            for name in (trial, stable):
                (esp / "loader/entries" / name).write_text(
                    f"title FinnOS\nlinux /payload.efi\noptions slot={name}\n")
            # A real FAT image preserves firmware renames across reboots.
            disk = work / "esp.raw"
            subprocess.run(["qemu-img", "convert", "-O", "raw", f"fat:{esp}", str(disk)], check=True)
            for expected in [*attempts, stable]:
                proc = subprocess.run([
                    QEMU, "-machine", "q35", "-m", "512",
                    "-drive", f"if=pflash,format=raw,readonly=on,file={find_edk2_x64()}",
                    "-drive", f"format=raw,file={disk}", "-display", "none", "-serial", "stdio",
                    "-monitor", "none", "-net", "none", "-no-reboot",
                ], timeout=30, check=True, capture_output=True)
                serial = proc.stdout.decode(errors="replace")
                self.assertIn(f"LoaderEntrySelected={expected}", serial, serial[-1200:])
                original = stable if expected == stable else trial
                self.assertIn(f"LoadOptions=slot={original}", serial, serial[-1200:])
                self.assertIn(r"ChildFileOnESP=\payload.efi", serial)
            self.assertIn(exhausted, serial)

    def test_gop_graphical_boot_picker_and_systemd_efi_vars_in_ovmf(self):
        # 1. Build finn-bootx64.efi and test-stubx64.efi from source
        build = subprocess.run(
            ["make", "-C", os.path.join(ROOT, "src", "boot"), "all"],
            capture_output=True, text=True, check=False,
        )
        self.assertEqual(build.returncode, 0, build.stdout + build.stderr)

        boot_efi = os.path.join(ROOT, "src", "boot", "finn-bootx64.efi")
        stub_efi = os.path.join(ROOT, "src", "boot", "test-stubx64.efi")
        self.assertTrue(os.path.isfile(boot_efi))
        self.assertTrue(os.path.isfile(stub_efi))

        with tempfile.TemporaryDirectory(prefix="finn-uefi-ovmf-") as work:
            esp = os.path.join(work, "esp")
            for rel in (
                "EFI/BOOT",
                "EFI/Microsoft/Boot",
                "System/Library/CoreServices",
                "loader/entries",
            ):
                os.makedirs(os.path.join(esp, rel), exist_ok=True)

            shutil.copyfile(boot_efi, os.path.join(esp, "EFI", "BOOT", "BOOTX64.EFI"))
            shutil.copyfile(stub_efi, os.path.join(esp, "EFI", "Microsoft", "Boot", "bootmgfw.efi"))
            shutil.copyfile(stub_efi, os.path.join(esp, "System", "Library", "CoreServices", "boot.efi"))
            shutil.copyfile(stub_efi, os.path.join(esp, "vmlinuz-stub.efi"))

            with open(os.path.join(esp, "loader", "loader.conf"), "w", encoding="utf-8") as f:
                f.write("default 01-finnos.conf\ntimeout 0\neditor yes\nauto-entries yes\n")
            with open(os.path.join(esp, "loader", "entries", "01-finnos.conf"), "w", encoding="utf-8") as f:
                f.write("title FinnOS\nversion 1.0\nsort-key finnos\nlinux /missing-kernel\n")
            with open(os.path.join(esp, "loader", "entries", "02-finnos-recovery.conf"), "w", encoding="utf-8") as f:
                f.write("title FinnOS Recovery\nversion 1.0\nefi /vmlinuz-stub.efi\noptions finn.recovery\n")
            with open(os.path.join(esp, "loader", "entries", "03-ubuntu.conf"), "w", encoding="utf-8") as f:
                f.write("title Ubuntu\nversion 24.04\nefi /vmlinuz-stub.efi\noptions quiet\n")

            serial_log = os.path.join(work, "serial.log")
            qmp_sock_path = os.path.join(work, "qmp.sock")
            screendump_ppm = os.environ.get("FINN_BOOT_SCREENDUMP", os.path.join(work, "boot_gop.ppm"))

            cmd = [
                QEMU,
                "-machine", "q35",
                "-m", "512",
                "-drive", f"if=pflash,format=raw,readonly=on,file={find_edk2_x64()}",
                "-drive", f"format=raw,file=fat:rw:{esp}",
                "-vga", "std",
                "-display", "none",
                "-serial", f"file:{serial_log}",
                "-qmp", f"unix:{qmp_sock_path},server,nowait",
                "-no-reboot",
            ]
            proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                # Wait for QMP socket
                for _ in range(50):
                    if os.path.exists(qmp_sock_path):
                        break
                    time.sleep(0.1)
                self.assertTrue(os.path.exists(qmp_sock_path), "QMP socket did not appear")

                sock = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
                self.addCleanup(sock.close)
                sock.settimeout(5.0)
                sock.connect(qmp_sock_path)
                # Read QMP greeting & enter command mode
                reader = sock.makefile("rb")
                self.addCleanup(reader.close)
                self.assertIn("QMP", json.loads(reader.readline()))
                qmp_cmd(sock, reader, "qmp_capabilities")

                # TCG firmware startup varies with host load. Wait for the picker
                # itself so a black firmware frame cannot race the screenshot.
                deadline = time.monotonic() + 20
                accent = b"\x7a\xb8\xff"
                while True:
                    qmp_cmd(sock, reader, "screendump", {"filename": screendump_ppm})
                    self.assertTrue(os.path.isfile(screendump_ppm), "QMP screendump failed")
                    with open(screendump_ppm, "rb") as pf:
                        ppm_data = pf.read()
                    self.assertTrue(ppm_data.startswith(b"P6"), "screendump is not a valid P6 PPM")
                    if accent in ppm_data or time.monotonic() >= deadline:
                        break
                    time.sleep(0.25)
                self.assertTrue(accent in ppm_data, "GOP Startup Manager did not render FinnOS accent mark/cards")

                # The missing default must leave the picker usable, including an empty options view.
                qmp_cmd(sock, reader, "send-key", {"keys": [{"type": "qcode", "data": "e"}]})
                options_ppm = os.path.join(work, "options.ppm")
                for _ in range(20):
                    time.sleep(0.1)
                    qmp_cmd(sock, reader, "screendump", {"filename": options_ppm})
                    if Path(options_ppm).read_bytes() != ppm_data:
                        break
                else:
                    self.fail("Picker did not respond to the options key")
                qmp_cmd(sock, reader, "send-key", {"keys": [{"type": "qcode", "data": "right"}]})
                time.sleep(0.3)
                qmp_cmd(sock, reader, "send-key", {"keys": [{"type": "qcode", "data": "ret"}]})
                reader.close()
                sock.close()

                # Wait for QEMU to exit after test-stubx64.efi prints EFI vars and shuts down
                proc.wait(timeout=20)
            finally:
                if proc.poll() is None:
                    proc.kill()
                    proc.wait(timeout=5)

            with open(serial_log, "r", encoding="utf-8", errors="replace") as sf:
                serial_out = sf.read()

            self.assertIn("Boot file not found", serial_out, serial_out)
            self.assertIn("FINN_UEFI_HANDOFF_OK", serial_out, serial_out)
            self.assertIn("LoaderInfo=finn-boot 1.0", serial_out, serial_out)
            self.assertRegex(serial_out, r"LoaderFirmwareType=UEFI [0-9]+\.[0-9]+")
            self.assertIn(r"loaderimageidentifier=\efi\boot\bootx64.efi", serial_out.lower())
            self.assertIn("LoaderEntrySelected=auto-windows", serial_out, serial_out)
            self.assertIn(r"ChildFileOnESP=\EFI\Microsoft\Boot\bootmgfw.efi", serial_out)
            self.assertIn("01-finnos.conf", serial_out, serial_out)
            self.assertIn("auto-windows", serial_out, serial_out)
            self.assertIn("auto-macos", serial_out, serial_out)
            self.assertIn("03-ubuntu.conf", serial_out, serial_out)
            self.assertIn("02-finnos-recovery.conf", serial_out, serial_out)


if __name__ == "__main__":
    unittest.main()
