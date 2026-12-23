"""Exercise the COFF fallback even on machines which have lld-link."""
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import unittest


ROOT = Path(__file__).resolve().parents[1]
QEMU = shutil.which("qemu-system-aarch64")
EDK = next((p for p in ("/opt/homebrew/share/qemu/edk2-aarch64-code.fd",
                        "/usr/share/qemu/edk2-aarch64-code.fd",
                        "/usr/share/AAVMF/AAVMF_CODE.fd") if Path(p).is_file()), None)


@unittest.skipUnless(QEMU and EDK and shutil.which("clang"), "requires ARM64 QEMU, EDK2 and Clang")
class ArmPicker(unittest.TestCase):
    def test_fallback_linker_reaches_picker(self):
        subprocess.run(["make", "-C", str(ROOT / "src/boot"), "finn-bootaa64.obj",
                        "test-stubaa64.obj"], check=True)
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            esp = work / "esp"
            boot = esp / "EFI/BOOT/BOOTAA64.EFI"
            boot.parent.mkdir(parents=True)
            subprocess.run([sys.executable, str(ROOT / "tools/coff2efi.py"),
                            str(ROOT / "src/boot/finn-bootaa64.obj"), str(boot), "efi_main"], check=True)
            subprocess.run([sys.executable, str(ROOT / "tools/coff2efi.py"),
                            str(ROOT / "src/boot/test-stubaa64.obj"),
                            str(esp / "vmlinuz-linux-aurora"), "efi_main"], check=True)
            entries = esp / "loader/entries"
            entries.mkdir(parents=True)
            (entries / "finnos.conf").write_text("title FinnOS\nlinux /vmlinuz-linux-aurora\n")
            (esp / "loader/loader.conf").write_text("timeout 3\nauto-firmware no\n")
            cmd = [QEMU, "-machine", "virt", "-cpu", "cortex-a72", "-m", "1024", "-bios", EDK,
                   "-drive", f"if=virtio,format=raw,file=fat:rw:{esp}", "-device", "virtio-gpu-pci",
                   "-display", "none", "-serial", "file:boot.log", "-monitor", "stdio",
                   "-no-reboot", "-net", "none"]
            with subprocess.Popen(cmd, cwd=work, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL) as vm:
                try:
                    rendered = False
                    for i in range(60):
                        if vm.poll() is not None:
                            break
                        shot = work / f"{i}.ppm"
                        vm.stdin.write(f"screendump {shot.name}\n".encode())
                        vm.stdin.flush()
                        time.sleep(.5)
                        if shot.exists():
                            pixels = shot.read_bytes()
                            if b"\x7a\xb8\xff" in pixels and pixels.count(b"\0") > len(pixels)*.8:
                                rendered = True
                                break
                    self.assertTrue(rendered, (work / "boot.log").read_text(errors="replace")[-1200:])
                    self.assertEqual(vm.wait(timeout=20), 0)
                    serial = (work / "boot.log").read_text(errors="replace")
                    self.assertIn("FINN_UEFI_HANDOFF_OK", serial, serial[-1200:])
                    self.assertIn("LoaderInfo=finn-boot 1.0", serial, serial[-1200:])
                    self.assertIn(r"loaderimageidentifier=\efi\boot\bootaa64.efi", serial.lower())
                    self.assertIn("LoaderEntrySelected=finnos.conf", serial)
                    self.assertIn(r"ChildFileOnESP=\vmlinuz-linux-aurora", serial)
                finally:
                    if vm.poll() is None:
                        vm.kill()
