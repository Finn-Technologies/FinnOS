from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]


class SignedRepositoryTests(unittest.TestCase):
    def test_package_name_and_architecture(self):
        with tempfile.TemporaryDirectory() as tmp:
            for suffix, ok in (("any", True), ("aarch64", True), ("x86_64", False),
                               ("any.pkg.tar.zst.sig", False), ("foo", False)):
                pkg = Path(tmp) / f"demo-1-1-{suffix}.pkg.tar.zst"
                pkg.touch()
                result = subprocess.run([ROOT / "repo/publish.sh", "--arch", "aarch64",
                                         "--gpg-key", "0123456789ABCDEF", "--dry-run",
                                         "--repo-dir", tmp, pkg], capture_output=True)
                self.assertEqual(result.returncode == 0, ok, suffix)
            self.assertFalse((Path(tmp) / "finnos").exists())

    def test_key_location_and_identity(self):
        with tempfile.TemporaryDirectory() as tmp:
            keydir = Path(tmp) / "keys"
            keydir.mkdir()
            script = [ROOT / "repo/gen-signing-key.sh", "--dry-run", "--key-dir", keydir]
            for args in (["--email", "one\nsecond"], ["--name", "one\rsecond"],
                         ["--export-dir", keydir / "gnupg"]):
                self.assertNotEqual(subprocess.run(script + args, capture_output=True).returncode, 0)
            (keydir / "gnupg").symlink_to(ROOT, target_is_directory=True)
            self.assertNotEqual(subprocess.run(script, capture_output=True).returncode, 0)
            (keydir / "gnupg").unlink()
            (keydir / "public").mkdir()
            (keydir / "public/finnos.gpg").write_bytes(b"old")
            self.assertNotEqual(subprocess.run(script, capture_output=True).returncode, 0)
            self.assertEqual((keydir / "public/finnos.gpg").read_bytes(), b"old")

    def test_real_package_publication(self):
        if not all(shutil.which(t) for t in ("repo-add", "gpg", "bsdtar", "zstd", "flock")):
            self.skipTest("requires Linux pacman repository tools and GnuPG")
        run = subprocess.run(["bash", "tests/repo/publish.sh"], cwd=ROOT, capture_output=True,
                             text=True, timeout=90)
        self.assertEqual(run.returncode, 0, run.stdout[-500:] + run.stderr[-1400:])


if __name__ == "__main__":
    unittest.main()
