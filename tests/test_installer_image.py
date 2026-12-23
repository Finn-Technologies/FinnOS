"""Offline installation must stop before changing a disk with an unusable image."""

import os
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path

from test_recovery_installer import INSTALLER, _InstallerHarness

VERIFY = Path(INSTALLER).with_name("finn-verify-image.py")
ARCH = os.uname().machine
OTHER = "aarch64" if ARCH == "x86_64" else "x86_64"


class InstalledUpdateClient(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.source = Path(tmp.name) / "source"
        shutil.copytree(Path(INSTALLER).parents[1] / "src/ota", self.source,
                        ignore=shutil.ignore_patterns("__pycache__"))
        self.bin = Path(tmp.name) / "bin"
        self.package = self.bin / "finn_ota"
        self.package.mkdir(parents=True)
        self.old = self.package / "backend.py"
        self.old.write_text("prior client\n")

    def install(self):
        body = Path(INSTALLER).with_name("finn-chroot.sh").read_text()
        install = body[body.index("install_update_client() ("):body.index("initialize_package_keys() (")]
        return subprocess.run(["bash", "-c", "set -euo pipefail\n" + install
                               + '\nFINN_AB_SLOTS=1 install_update_client "$1" "$2"', "installer",
                               self.source, self.bin], text=True, capture_output=True, check=False)

    def test_refreshes_modules_and_launcher_together(self):
        for _ in range(2):
            result = self.install()
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertTrue(os.access(self.bin / "finn-update", os.X_OK))
            for module in (self.source / "finn_ota").glob("*.py"):
                self.assertEqual((self.package / module.name).read_bytes(), module.read_bytes())
            self.assertEqual(list(self.bin.glob(".finn-update.*")), [])

    def test_incomplete_source_cannot_replace_installed_client(self):
        (self.source / "finn_ota/cli.py").unlink()
        self.assertNotEqual(self.install().returncode, 0)
        self.assertEqual(self.old.read_text(), "prior client\n")
        self.assertEqual(list(self.bin.glob(".finn-update.*")), [])
        shutil.rmtree(self.source)
        self.assertNotEqual(self.install().returncode, 0)

    def test_existing_link_is_not_a_destination(self):
        self.package.rename(self.bin / "other")
        self.package.symlink_to("other")
        self.assertNotEqual(self.install().returncode, 0)
        self.assertEqual(self.old.read_text(), "prior client\n")


class ImagePreflight(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        self.h = _InstallerHarness(work.name)
        self.image = Path(self.h.airootfs)

    def verify(self, kind, image, arch=ARCH, error=""):
        result = subprocess.run([sys.executable, "-I", VERIFY, arch, kind, image],
                                text=True, capture_output=True, check=False)
        self.assertEqual(result.returncode == 0, not error, result.stderr)
        self.assertIn(error, result.stderr)
        return None if error else int(result.stdout)

    def refused(self, image, reason):
        result = self.h.run(["--mode", "clean", "--disk", self.h.disk, "--offline-only",
                             "--image", str(image), "--yes"])
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertIn(reason, result.stderr + result.stdout)
        self.assertFalse(self.h.sfdisk_spec())
        self.assertNotRegex(self.h.calls(), r"wipefs -a|mkfs\.|arch-chroot|NETWORK_CALL")

    def test_live_root_and_foreign_architecture(self):
        self.assertEqual(self.verify("dir", self.image), 33)
        self.h._system_binaries(self.image, OTHER)
        self.refused(self.image, f"expected {ARCH} executable")
        self.h._system_binaries(self.image, ARCH)
        (self.image / "usr/lib/systemd/systemd").chmod(0o644)
        self.refused(self.image, "/usr/lib/systemd/systemd")

    def test_package_and_kernel_records(self):
        for name in ("usr/lib/modules/test/modules.dep", "var/lib/pacman/local/base/desc"):
            with self.subTest(name=name):
                path = self.image / name
                path.write_bytes(b"")
                self.refused(self.image, "missing kernel modules or package database")
                path.write_text("restored\n")

    def test_identity_and_links_stay_in_image(self):
        release = self.image / "etc/os-release"
        release.write_text("ID=other\n")
        vendor = self.image / "usr/lib/os-release"
        vendor.write_text('ID="finnos"\n')
        self.refused(self.image, "expected ID=finnos")
        release.unlink()
        release.symlink_to("../usr/lib/os-release")
        self.verify("dir", self.image)
        release.unlink()
        release.symlink_to(vendor)
        self.refused(self.image, "unexpected /etc/os-release link")

    def test_tar_stream_and_truncation(self):
        for mode, suffix in (("w", ".tar"), ("w:gz", ".tar.gz")):
            path = self.root / ("test image" + suffix)
            with tarfile.open(path, mode) as out:
                out.add(self.image, arcname=".")
            self.assertEqual(self.verify("tar", path), 33)
            self.verify("tar", path, OTHER, "executable")
            path.write_bytes(path.read_bytes()[:100])
            self.refused(path, "Offline image verification failed")

    @unittest.skipUnless(shutil.which("zstd"), "needs zstd")
    def test_zstd_trailer(self):
        raw = self.root / "root.tar"
        path = self.root / "root.tar.zst"
        with tarfile.open(raw, "w") as out:
            out.add(self.image, arcname=".")
        subprocess.run(["zstd", "-q", raw, "-o", path], check=True)
        self.assertEqual(self.verify("tar", path), 33)
        path.write_bytes(path.read_bytes()[:-1])
        self.refused(path, "Offline image verification failed")

    @unittest.skipUnless(shutil.which("mksquashfs") and shutil.which("unsquashfs"), "needs squashfs-tools")
    def test_squashfs_uses_expanded_size(self):
        with (self.image / "file with spaces").open("wb") as payload:
            payload.truncate(8 * 1024**2)
        path = self.root / "small file.sfs"
        subprocess.run(["mksquashfs", self.image, path, "-quiet", "-no-progress", "-processors", "1"],
                       check=True)
        self.assertLess(path.stat().st_size, 1024**2)
        self.assertEqual(self.verify("sfs", path), 43)
        self.verify("sfs", path, OTHER, "executable")
        path.write_bytes(b"broken")
        self.verify("sfs", path, error="could not read the image")
