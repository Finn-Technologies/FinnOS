import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]


class XwaylandTests(unittest.TestCase):
    def test_session_build(self):
        build = (ROOT / "src/session/Makefile").read_text()
        self.assertIn("../compat/xwayland.cpp", build)
        self.assertIn("-lXau", build)
        for arch in ("x86_64", "aarch64", "apple-silicon"):
            self.assertIn("xorg-xwayland", (ROOT / f"base/packages.{arch}").read_text().splitlines())

    @unittest.skipUnless(sys.platform == "linux", "requires Linux abstract UNIX sockets")
    def test_activation(self):
        if not (shutil.which("c++") and Path("/usr/include/X11/Xauth.h").is_file()):
            self.skipTest("requires a compiler and libXau development files")
        if not Path("/tmp/.X11-unix").is_dir():
            self.skipTest("requires the system X11 socket directory")
        with tempfile.TemporaryDirectory() as tmp:
            bin_path = Path(tmp) / "probe"
            subprocess.run(["c++", "-std=c++20", "-Wall", "-Wextra", "-Werror", "-Isrc",
                            "tests/xwayland/activation.cpp", "src/compat/xwayland.cpp",
                            "-lXau", "-o", bin_path], cwd=ROOT, check=True)
            (Path(tmp) / "Xwayland").symlink_to(bin_path)
            subprocess.run([bin_path, tmp], env={**os.environ, "PATH": tmp},
                           timeout=60, check=True)


if __name__ == "__main__":
    unittest.main()
