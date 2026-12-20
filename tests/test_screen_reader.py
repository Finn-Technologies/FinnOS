from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]


class ScreenReaderTests(unittest.TestCase):
    @unittest.skipUnless(shutil.which("c++"), "requires C++20")
    def test_reader_lifetime(self):
        with tempfile.TemporaryDirectory() as temp:
            binary = Path(temp) / "reader"
            subprocess.run(["c++", "-std=c++20", "-Wall", "-Wextra", "-Werror", "-Isrc",
                            "tests/screen_reader/lifetime.cpp", "-o", binary], cwd=ROOT, check=True)
            subprocess.run([binary], check=True, timeout=12)


if __name__ == "__main__":
    unittest.main()
