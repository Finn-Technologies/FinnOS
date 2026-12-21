"""Exercise the setup entry point without installing packages or using the network."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


SETUP = Path(__file__).resolve().parents[1] / "scripts/finn-apklayer-setup"


class Setup(unittest.TestCase):
    def run_setup(self, arch, pages, *args):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name, body in {
                "uname": f"echo {arch}",
                "getconf": f"echo {pages}",
                "pacman": "touch \"$CALLED\"; exit 1",
                "curl": "touch \"$CALLED\"; exit 1",
            }.items():
                tool = root / name
                tool.write_text("#!/bin/sh\n" + body + "\n")
                tool.chmod(0o755)
            marker = root / "called"
            (root / "apklayer-0.5.22-1-x86_64.pkg.tar.zst").write_bytes(b"corrupt")

            result = subprocess.run(
                ["bash", str(SETUP), *args], text=True, capture_output=True, timeout=5,
                env={"PATH": tmp + os.pathsep + os.defpath, "CALLED": str(marker),
                     "FINN_APKLAYER_CACHE": tmp, "LC_ALL": "C"},
            )
            self.assertFalse(marker.exists(), result.stderr)
            return result

    def test_incompatible_page_size(self):
        for arch in ("aarch64", "arm64"):
            for pages in (16384, 65536):
                for args in ([], ["--host"]):
                    with self.subTest(arch=arch, pages=pages, args=args):
                        result = self.run_setup(arch, pages, *args)
                        self.assertEqual(result.returncode, 1)
                        self.assertIn(str(pages), result.stderr)
                        self.assertIn("4 KiB", result.stderr)

    def test_no_published_arm_host(self):
        result = self.run_setup("aarch64", 4096, "--host")
        self.assertEqual(result.returncode, 1)
        self.assertIn("No published ARM64", result.stderr)
        self.assertIn("0.5.22-1", result.stderr)

    @unittest.skipUnless(sys.platform == "linux", "requires sha256sum")
    def test_corrupt_cached_host_never_reaches_pacman(self):
        result = self.run_setup("x86_64", 4096, "--host")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("FAILED", result.stdout)

    def test_invalid_arguments_never_install(self):
        for args in (["--host", "extra"], ["--unknown"]):
            result = self.run_setup("x86_64", 4096, *args)
            self.assertEqual(result.returncode, 2)
            self.assertIn("Usage", result.stderr)
