"""Check the ARM64 optical catalog and the independent disk boot payload."""
import filecmp
import os
import shutil
import struct
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class ArmOpticalTest(unittest.TestCase):
    def test_optical_and_disk_boot_images_are_independent(self):
        builder = (ROOT / "base/mkfinniso").read_text()
        self.assertIn("optical=boot/arm64-eltorito.img", builder)
        self.assertIn('-e "$optical"', builder)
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

    @unittest.skipUnless(os.environ.get("FINNOS_ARM_ISO") and shutil.which("mcopy") and shutil.which("bsdtar"),
                         "set FINNOS_ARM_ISO and install mtools and bsdtar")
    def test_appended_partition_contains_the_same_live_boot_files(self):
        # Optical firmware can find the loader on ISO9660 while the FAT disk
        # boot still lacks its kernel. Check both copies byte for byte.
        iso = Path(os.environ["FINNOS_ARM_ISO"]).resolve(strict=True)
        with iso.open("rb") as disc:
            mbr = disc.read(512)
        starts = [struct.unpack_from("<I", mbr, offset + 8)[0]
                  for offset in range(446, 510, 16) if mbr[offset + 4] == 0xef]
        self.assertEqual(len(starts), 1)
        esp = f"{iso}@@{starts[0] * 512}"
        with tempfile.TemporaryDirectory() as temp:
            for src in ("EFI/BOOT/BOOTAA64.EFI", "loader/loader.conf",
                        "loader/entries/01-finnos-install.conf", "loader/entries/02-finnos-live.conf",
                        "finn/boot/aarch64/vmlinuz-linux", "finn/boot/aarch64/initramfs-linux.img"):
                with self.subTest(path=src):
                    optical = Path(temp) / Path(src).name
                    disk = optical.with_suffix(".fat")
                    with optical.open("xb") as out:
                        subprocess.run(["bsdtar", "-xOf", iso, src], check=True, stdout=out)
                    subprocess.run(["mcopy", "-i", esp, "::/" + src, disk], check=True,
                                   env={**os.environ, "MTOOLS_SKIP_CHECK": "1"})
                    self.assertGreater(optical.stat().st_size, 0)
                    self.assertTrue(filecmp.cmp(optical, disk, shallow=False))
