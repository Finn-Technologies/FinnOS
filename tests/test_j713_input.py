import gzip
import hashlib
import json
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch


helper = runpy.run_path(str(Path(__file__).resolve().parents[1] / "tools/finn-j713-input"))


class J713InputTest(unittest.TestCase):
    def test_efi_loader_survives_trial_and_rollback(self):
        with tempfile.TemporaryDirectory() as directory:
            bundle = Path(directory)
            esp = bundle / "esp"
            efi = esp / "EFI/BOOT/BOOTAA64.EFI"
            efi.parent.mkdir(parents=True)
            efi.write_bytes(b"loader")
            uuid = "00000000-0000-0000-0000-000000000001"
            root = "00000000-0000-0000-0000-abcdef000002"
            direct = (f"aura0000boot={uuid};vmlinuz-linux-aurora;m1n1/t8132-j713.dtb;"
                      f"initramfs-linux-aurora.img\nchosen.bootargs=root=PARTUUID={root} rw rootwait\n").encode()
            (bundle / "stage2.bin").write_bytes(direct)
            packed = gzip.compress(bytes(56) + b"ARMdmtp-live-v1 J713: input startup "
                                   b"aurora,fallback-image aurora,fallback-initrd "
                                   b"bootcmd=bootflow scan -b\0")
            files = []
            for name, data in [("m1n1.bin", b"aura0000"), ("t8132-j713.dtb", b"dtb"),
                               ("u-boot-nodtb.bin.gz", packed)]:
                (bundle / name).write_bytes(data)
                files.append(dict(name=name, sha256=hashlib.sha256(data).hexdigest()))
            (bundle / "manifest.json").write_text(json.dumps(dict(board="j713", files=files)))
            _, partition, original, live = helper["build"](bundle)
            self.assertEqual(live, b"aura0000dtb" + packed +
                             f"chosen.asahi,efi-system-partition={uuid}\n".encode())
            stage = esp / "m1n1/stage2.bin"
            stage.parent.mkdir()
            stage.write_bytes(original)
            (esp / "vmlinuz-linux-aurora").write_bytes(
                b"MZ" + bytes(54) + b"ARMd" + (64).to_bytes(4, "little") + b"PE\0\0d\xaa")
            (esp / "initramfs-linux-aurora.img").write_bytes(b"initrd")
            digest = hashlib.sha256(efi.read_bytes()).hexdigest()
            with patch("subprocess.run"):
                helper["switch"](esp, original, live, False, digest, partition)
                self.assertEqual(efi.read_bytes(), b"loader")
                self.assertEqual(stage.read_bytes(), live)
                entry = esp / "loader/entries/finnos.conf"
                entry.write_text(entry.read_text().replace(root, root.upper()))
                supplement = "finn-j713-input.img"
                (bundle / supplement).write_bytes(b"input")
                names = ["vmlinuz-linux-aurora", "initramfs-linux-aurora.img", supplement]
                hashes = {name: hashlib.sha256(((bundle if name == supplement else esp) /
                                                name).read_bytes()).hexdigest() for name in names}
                (bundle / "finn-j713-input.json").write_text(json.dumps(hashes))
                picker = (esp / names[0]).read_bytes() + bytes(86) + bytes([10, 0])
                for picker in (picker, picker + b"revision", picker + b"revision"):
                    helper["update_picker"](esp, live, original, partition, digest, picker, bundle)
                    self.assertIn(f"root=PARTUUID={root} ", entry.read_text())
                    self.assertEqual(entry.read_text().count(supplement), 1)
                    self.assertEqual(efi.read_bytes(), picker)
                helper["switch"](esp, live, original, True, digest, partition)
                self.assertEqual(efi.read_bytes(), b"loader")
                self.assertIn(root.upper(), entry.read_text())
                self.assertEqual(stage.read_bytes(), direct)
                entry = esp / "loader/entries/finnos.conf"
                entry.write_text(entry.read_text().replace(root.upper(), uuid))
                with self.assertRaises(SystemExit):
                    helper["switch"](esp, original, live, False, digest, partition)
                self.assertEqual(stage.read_bytes(), direct)
