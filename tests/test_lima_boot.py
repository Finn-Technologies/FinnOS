"""Exercise the pinned ARM builder contract without accessing a block device."""

import runpy
import tempfile
import unittest
from pathlib import Path

BOOT = runpy.run_path(str(Path(__file__).resolve().parents[1] / "vm/lima-boot.py"))


class LimaBoot(unittest.TestCase):
    def test_root_identity_is_preserved(self):
        root = "7a2dc097-ea12-4671-8951-7ec022c34d57"
        entry = BOOT["boot_entry"](f"Image root=UUID={root} rw initrd=\\initramfs-linux.img\r\n")
        self.assertIn(f"options root=UUID={root} rw net.ifnames=0 ", entry)
        self.assertIn("initrd /initramfs-linux.img\n", entry)

    def test_unknown_boot_layout_fails_closed(self):
        for command in ["", "Image root=/dev/vda2", "Image root=UUID=bad rw",
                        "Image root=UUID=7a2dc097-ea12-4671-8951-7ec022c34d57 rw "
                        "initrd=\\initramfs-linux.img\nextra"]:
            with self.assertRaises(ValueError):
                BOOT["boot_entry"](command)

    def test_running_and_previously_prepared_disks_are_untouched(self):
        with tempfile.TemporaryDirectory() as work:
            disk = Path(work) / "disk"
            disk.write_bytes(b"untouched")
            for name in ["qemu.pid", "disk.before-finn-boot"]:
                marker = disk.with_name(name)
                marker.touch()
                with self.assertRaises(ValueError):
                    BOOT["prepare"](disk)
                self.assertEqual(disk.read_bytes(), b"untouched")
                marker.unlink()
