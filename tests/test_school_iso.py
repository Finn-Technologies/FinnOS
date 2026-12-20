"""Check the school media profile without downloading or installing packages."""

from fnmatch import fnmatchcase
from pathlib import Path
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[1]


def extracted(path):
    included = True
    for line in (ROOT / "base/pacman.conf").read_text().splitlines():
        if line.startswith("NoExtract"):
            for pattern in line.split("=", 1)[1].split():
                if fnmatchcase(path, pattern.lstrip("!")):
                    included = pattern.startswith("!")
    return included


class SchoolMediaTest(unittest.TestCase):
    def test_translations_survive_package_filtering(self):
        for locale in ("de", "tr"):
            self.assertTrue(extracted(f"usr/share/locale/{locale}/LC_MESSAGES/coreutils.mo"))
            self.assertTrue(extracted(f"usr/share/qt6/translations/qtbase_{locale}.qm"))
        for location in ("resources", "translations"):
            for locale in ("de", "tr", "en-US", "it"):
                path = f"usr/share/qt6/{location}/qtwebengine_locales/{locale}.pak"
                self.assertTrue(extracted(path), path)

    def test_bytecode_filter_preserves_source_and_sourceless_modules(self):
        for prefix in ("usr/lib/python3.14", "usr/lib/python3.14/site-packages/example"):
            self.assertTrue(extracted(prefix + "/module.py"))
            self.assertTrue(extracted(prefix + "/module.pyc"))
            for suffix in ("", ".opt-1", ".opt-2"):
                self.assertFalse(extracted(prefix + f"/__pycache__/module.cpython-314{suffix}.pyc"))

    def test_required_live_recovery_cannot_be_skipped(self):
        script = (ROOT / "base/mkfinniso").read_text()
        start = script.index("stage_live_recovery() {")
        function = script[start:script.index("\n}", start) + 2]
        result = subprocess.run([
            "bash", "-euc", 'die() { echo "$*"; exit 9; }\n' + function +
            '\nFINN_REQUIRE_LIVE_RECOVERY=1 FINN_SKIP_LIVE_SUITE=1 stage_live_recovery unused'
        ], capture_output=True, text=True)
        self.assertEqual(result.returncode, 9)
        self.assertIn("conflicts", result.stdout)

    def test_source_payload_preserves_artwork_and_drops_local_captures(self):
        script = (ROOT / "base/mkfinniso").read_text()
        start = script.index("stage_sources() {")
        function = script[start:script.index("\n}", start) + 2]
        keep = ["assets/wallpaper/field.png", "src/ui/i18n/de.json", "vm/finn-install.sh",
                "docs/networking.md", "base/airootfs/usr/share/plymouth/themes/finnos/mark.png"]
        omit = [".captures/student/desktop.png", "docs/network-settings/dialog.png",
                "docs/system-map.html", "tests/__pycache__/test.cpython-314.pyc",
                "tests/unit/test.dSYM/Contents/Resources/data"]
        with tempfile.TemporaryDirectory() as temp:
            source, dest = Path(temp) / "source", Path(temp) / "dest"
            for path in keep + omit:
                (source / path).parent.mkdir(parents=True, exist_ok=True)
                (source / path).write_text("sample")
            subprocess.run(["bash", "-euc", 'ROOT=$1\nsay() { :; }\n' + function +
                            '\nstage_sources "$2"', "stage", source, dest], check=True)
            for path in keep:
                self.assertEqual((dest / path).read_text(), "sample")
            for path in omit:
                self.assertFalse((dest / path).exists(), path)


if __name__ == "__main__":
    unittest.main()
