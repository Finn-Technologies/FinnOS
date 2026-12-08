"""Check the native ARM64 optical entry against the firmware-visible FAT size."""
import os
from pathlib import Path
import struct
import unittest

ROOT = Path(__file__).resolve().parents[1]


class ArmOpticalTest(unittest.TestCase):
    def test_optical_and_disk_boot_images_are_independent(self):
        builder = (ROOT / "base/mkfinniso").read_text()
        self.assertIn("-e boot/arm64-eltorito.img", builder)
        self.assertIn('-append_partition 2 0xef "$efiboot"', builder)

    @unittest.skipUnless(os.environ.get("FINNOS_ARM_ISO"), "set FINNOS_ARM_ISO to an ARM64 build")
    def test_entire_boot_filesystem_fits_the_catalog_entry(self):
        with open(os.environ["FINNOS_ARM_ISO"], "rb") as disc:
            disc.seek(17 * 2048)
            record = disc.read(2048)
            self.assertEqual(record[7:30], b"EL TORITO SPECIFICATION")
            catalog_lba, = struct.unpack_from("<I", record, 71)
            disc.seek(catalog_lba * 2048)
            catalog = disc.read(64)
            self.assertEqual(catalog[:2], bytes([1, 0xef]))
            self.assertEqual(catalog[32:34], bytes([0x88, 0]))
            sectors, lba = struct.unpack_from("<HI", catalog, 38)
            self.assertGreater(sectors, 1, "Fusion requires an explicit optical image size")
            disc.seek(lba * 2048)
            bpb = disc.read(512)
            sector_bytes, = struct.unpack_from("<H", bpb, 11)
            total = int.from_bytes(bpb[19:21], "little") or int.from_bytes(bpb[32:36], "little")
            self.assertGreater(total, 0)
            self.assertEqual(total * sector_bytes, sectors * 512)
