"""Check standalone snapshots without depending on live sibling repositories."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
SDK = "2160be198d3241ec7c64f97756c22450630818e1"
URL = "https://github.com/Finn-Technologies/FinnOS-SDK"


class NativeExports(unittest.TestCase):
    def test_isolated_native_workspaces(self):
        for repo, crates in [
            ("FinnOS-SDK", ["rust/native", "rust/printing"]),
            ("Settings", ["rust/native-settings"]),
            ("Calculator", ["rust/apps/calculator", "rust/native-calculator"]),
        ]:
            with self.subTest(repo=repo), tempfile.TemporaryDirectory() as parent:
                out = Path(parent) / "snapshot"
                subprocess.run([sys.executable, ROOT / "scripts/export-components.py",
                                repo, out, "--sdk-rev", SDK, "--skip-check"], check=True)
                if repo == "FinnOS-SDK":
                    for asset in ["ui/_tokens.fui", "src/common/paths.hpp",
                                  "assets/fonts/FixelDisplay/FixelDisplay-Regular.otf"]:
                        self.assertEqual((ROOT / asset).read_bytes(), (out / asset).read_bytes())
                for crate in crates:
                    files = subprocess.check_output(["git", "ls-files", "--", crate],
                                                    cwd=ROOT, text=True).splitlines()
                    self.assertTrue(files)
                    for name in files:
                        if not name.endswith("/Cargo.toml"):
                            self.assertEqual((ROOT / name).read_bytes(), (out / name).read_bytes(), name)
                    manifest = out / crate / "Cargo.toml"
                    if repo != "FinnOS-SDK":
                        for line in (ROOT / crate / "Cargo.toml").read_text().splitlines():
                            if line.startswith("finn-") and "path" in line and "finn-calculator" not in line:
                                dep = line.split()[0]
                                self.assertIn(f'{dep} = {{ git = "{URL}", rev = "{SDK}" }}',
                                              manifest.read_text())
                    if crate.startswith("rust/native-"):
                        self.assertIn("[workspace]", manifest.read_text())
                    if os.environ.get("FINN_TEST_EXPORT_BUILDS") == "1":
                        # Resolve the copied integration lock once, then forbid network and lock drift.
                        subprocess.run(["cargo", "tree", "--depth", "0"], cwd=manifest.parent, check=True)
                        subprocess.run(["cargo", "test", "--frozen"], cwd=manifest.parent, check=True)
                        subprocess.run(["cargo", "build", "--release", "--frozen"],
                                       cwd=manifest.parent, check=True)


if __name__ == "__main__":
    unittest.main()
