"""Run the Disk Utility write scripts with private file devices and no disk tools."""

import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SOURCE = (Path(__file__).resolve().parents[1] / "src/recovery/recovery_engine.cpp").read_text()


def script_after(marker):
    script = re.search(r'R"disk\((.*?)\)disk"', SOURCE.split(marker, 1)[1], re.DOTALL)[1]
    # The harness cannot create block devices. Keep this substitution local
    # to tests and run with a PATH that contains no real storage utilities.
    return script.replace("[ -b ", "[ -f ")


class DiskUtilityTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.disk = self.root / "disk"
        for name in ("disk", "disk1", "disk2", "disk3", "calls"):
            (self.root / name).touch()
        for name in ("awk", "sort", "comm"):
            (self.root / name).symlink_to(shutil.which(name))
        for name in ("udevadm", "sfdisk", "partprobe", "mkfs.vfat", "mkfs.ext4", "mkfs.btrfs"):
            self.tool(name, ":")
        self.tool("blkid", r"""
case "$*" in
    *" PTTYPE "*) echo gpt ;;
    *" PTUUID "*) echo original ;;
    *" UUID "*) echo original-volume ;;
    *" TYPE "*) echo vfat ;;
    *) exit 2 ;;
esac""")
        self.tool("parted", r"""
case "$*" in
    *"print free"*)
        if [ "$FAULT" != occupied ]; then echo "1:1048576B:537919487B:536870912B:free;"; fi ;;
    *" mkpart "*) : > created ;;
    *" set "*) [ "$FAULT" != flag ] ;;
    *" rm 1") : > deleted ;;
    *) exit 2 ;;
esac""")
        self.tool("lsblk", r"""
case "$*" in
    *" SIZE "*) echo 1073741824 ;;
    *" PATH,TYPE,RO,MOUNTPOINTS "*)
        echo "$DISK disk 0"
        case "$FAULT" in
            busy) echo "${DISK}1 part 0 /mnt/user" ;;
            mapped) echo "${DISK}1 crypt 0" ;;
            readonly) echo "${DISK}1 part 1" ;;
            *) echo "${DISK}1 part 0" ;;
        esac ;;
    *" PATH,TYPE,PARTN,START,SIZE,PARTUUID "*)
        if [ ! -e created ] || [ "$FAULT" != disappeared ]; then
            echo "${DISK}1 part 1 1050624 536870912 old"
        fi
        if [ -e created ] && [ "$FAULT" != unchanged ]; then
            first=2048
            size=536870912
            if [ "$FAULT" = shifted ]; then first=4096; fi
            if [ "$FAULT" = short ]; then size=524288; fi
            echo "${DISK}2 part 2 $first $size new"
            if [ "$FAULT" = multiple ]; then echo "${DISK}3 part 3 5000 512 extra"; fi
        fi ;;
    *" PKNAME "*) if [ "$FAULT" = parent ]; then echo other; else echo "$DISK"; fi ;;
    *" PKNAME,PARTN,START,SIZE,PARTUUID "*)
        id=old
        if [ "$FAULT" = reused ]; then id=replacement; fi
        echo "$DISK 1 2048 536870912 $id" ;;
    *" TYPE,START,SIZE "*)
        if [ "$FAULT" = visible ] || [ ! -e deleted ]; then echo 'part 2048 536870912'; fi ;;
    *" PARTTYPE "*) if [ "$FAULT" = wrong-type ]; then echo 0x83; else echo 0xef; fi ;;
    *) exit 2 ;;
esac""")

    def tool(self, name, command):
        path = self.root / name
        path.write_text('#!/bin/bash\nset -eu\necho "${0##*/} $*" >> calls\n' + command + '\n')
        path.chmod(0o700)

    def execute(self, fault, body, *args):
        script = script_after("constexpr auto kCheckDisk") + body
        result = subprocess.run(
            ["/bin/bash", "-c", script, "_", str(self.disk), "1073741824", "gpt",
             "changed" if fault == "changed" else "original", "", *args],
            cwd=self.root, env={"DISK": str(self.disk), "PATH": str(self.root), "FAULT": fault},
            capture_output=True, text=True, timeout=10, check=False,
        )
        return result, (self.root / "calls").read_text()

    def create(self, fault="", fs="efi"):
        return self.execute(fault, script_after("DiskOpPlan plan_disk_create_partition("),
                            "1048576", "536870912", fs)

    def delete(self, fault):
        command = script_after("bool prepare_partition_operation(") + script_after("DiskOpPlan plan_disk_delete_partition(")
        return self.execute(fault, command, f"{self.disk}1", "1", "2048", "536870912", "old")

    def test_partition_number_reuse_does_not_delete_the_replacement(self):
        result, calls = self.delete("reused")
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn(" rm ", calls)
        self.assertFalse((self.root / "deleted").exists())

    def test_deletion_is_verified(self):
        result, calls = self.delete("")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(f"parted -s {self.disk} rm 1", calls)
        result, _ = self.delete("visible")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("still visible", result.stderr)

    def test_offline_operation_rechecks_filesystem_identity(self):
        command = script_after("bool prepare_partition_operation(") + script_after("DiskOpPlan plan_offline_disk_op(")
        for uuid in ("replaced-volume", "original-volume"):
            result, calls = self.execute("", command, f"{self.disk}1", "1", "2048", "536870912", "old",
                                         uuid, "mkfs.ext4", "-F", f"{self.disk}1")
            if uuid == "replaced-volume":
                self.assertNotEqual(result.returncode, 0)
                self.assertNotIn("mkfs.", calls)
            else:
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertIn(f"mkfs.ext4 -F {self.disk}1", calls)

    def test_no_format_on_uncertain_discovery(self):
        for fault in ("unchanged", "multiple", "disappeared", "shifted", "short", "parent", "flag", "wrong-type"):
            with self.subTest(fault=fault):
                result, calls = self.create(fault)
                self.assertNotEqual(result.returncode, 0, result.stderr)
                self.assertIn(" mkpart ", calls)
                self.assertNotIn("mkfs.", calls)
                (self.root / "created").unlink()
                (self.root / "calls").write_text("")

    def test_no_partition_on_stale_or_busy_disk(self):
        for fault in ("changed", "busy", "mapped", "readonly", "occupied"):
            with self.subTest(fault=fault):
                result, calls = self.create(fault)
                self.assertNotEqual(result.returncode, 0)
                self.assertNotIn(" mkpart ", calls)
                self.assertNotIn("mkfs.", calls)

    def test_only_new_efi_partition_is_formatted(self):
        result, calls = self.create()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(" set 2 esp on", calls)
        self.assertEqual([line for line in calls.splitlines() if line.startswith("mkfs.")],
                         [f"mkfs.vfat -F32 -n FINNOS_EFI {self.disk}2"])

    def test_regular_fat_is_a_data_partition(self):
        result, calls = self.create(fs="fat32")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn(" esp on", calls)
        self.assertIn(f"mkfs.vfat -F32 {self.disk}2", calls)
