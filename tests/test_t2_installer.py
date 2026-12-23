"""Exercise T2 install preflight without host storage or DMI access."""

from pathlib import Path
import tempfile
import unittest

from test_recovery_installer import INSTALLER, ROOT, _InstallerHarness


class T2StorageTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.h = _InstallerHarness(tmp.name, disk_bytes=256 * 1024**3, existing_parts=[
            {"name": "nvme0n1p1", "fstype": "vfat", "size": 200 * 1024**2, "partn": 1},
            {"name": "nvme0n1p2", "fstype": "apfs", "size": 128 * 1024**3, "partn": 2},
            {"name": "nvme0n1p3", "fstype": "exfat", "size": 32 * 1024**3, "partn": 3},
        ])
        self.esp, self.apple, self.spare = [self.h.disk + "p" + str(n) for n in range(1, 4)]
        self.args = ["--disk", self.h.disk, "--firmware", "uefi", "--offline-only", "--yes"]
        self.installer = self.root / "vm/finn-install.sh"
        self.installer.parent.mkdir()
        self.installer.write_bytes(Path(INSTALLER).read_bytes())
        self.installer.chmod(0o755)
        helper = self.root / "tools/finn-macbook-setup"
        helper.parent.mkdir()
        (self.root / "model").write_text("MacBookAir9,1\n")
        helper.write_text((Path(ROOT) / "tools/finn-macbook-setup").read_text().replace(
            "/sys/class/dmi/id/product_name", str(self.root / "model")))
        helper.chmod(0o755)
        self.preset = Path(self.h.airootfs) / "usr/share/finn/t2/linux-t2.preset"
        self.preset.parent.mkdir(parents=True)
        self.preset.write_text("PRESETS=('default')\n")
        lsblk = Path(self.h.bin_dir) / "lsblk"
        original = lsblk.read_text()
        lsblk.write_text(f"""#!/bin/bash
if [ "$1" = -rno ] && [ "$2" = FSTYPE,PARTTYPE ]; then
    case "$3" in
        "{self.h.disk}") printf 'vfat\napfs\nexfat\n' ;;
        "{self.apple}") echo ' 7C3457EF-0000-11AA-AA11-00306543ECAC' ;;
        "{self.spare}") echo 'exfat' ;;
        *) exit 1 ;;
    esac
    exit 0
fi
""" + original)

    def refused(self, args, message):
        result = self.h.run(self.args + args, installer=self.installer)
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(message, result.stderr + result.stdout)
        self.assertFalse(self.h.sfdisk_spec())
        self.assertNotRegex(self.h.calls(), r"wipefs|mkfs\.| mkpart | resizepart |arch-chroot")

    def test_generic_installer_on_t2_rejects_generic_root(self):
        self.preset.unlink()
        self.refused(["--mode", "clean"], "offline T2 image")

    def test_apple_disk_cannot_be_erased_by_the_default_mode(self):
        self.refused([], "APFS")

    def test_apple_container_is_never_a_target_partition(self):
        self.refused(["--mode", "partition", "--esp-part", self.esp,
                      "--root-part", self.apple], "APFS")

    def test_repair_cannot_reformat_an_existing_mac_esp(self):
        self.refused(["--mode", "repair-boot", "--esp-part", self.esp, "--esp-action", "format-esp",
                      "--root-part", self.spare], "format")

    def test_apfs_cannot_be_selected_as_the_shared_esp(self):
        self.refused(["--mode", "partition", "--esp-part", self.apple,
                      "--root-part", self.spare], "already be FAT")

    def test_prepared_exfat_becomes_root_and_the_existing_esp_is_mounted(self):
        result = self.h.run(self.args + ["--mode", "partition", "--esp-part", self.esp,
                                        "--root-part", self.spare], installer=self.installer)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        calls = self.h.calls()
        self.assertIn("mkfs.ext4 -F -L finnos " + self.spare, calls)
        self.assertIn(f"mount -t vfat -o umask=0077 {self.esp} {self.h.mnt_dir}/boot/efi", calls)
        self.assertNotRegex(calls, r"mkfs\.vfat|wipefs| mkpart ")
