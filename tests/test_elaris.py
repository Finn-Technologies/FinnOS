import os
from pathlib import Path
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class ElarisTest(unittest.TestCase):
    def test_browser_registration(self):
        assets = ROOT / "assets"
        row, = [line for line in (assets / "apps.registry").read_text().splitlines()
                if line.startswith("elaris |")]
        _, name, icon, command, _ = map(str.strip, row.split("|"))
        self.assertEqual(name, "Elaris")
        self.assertTrue((assets / "icons/apps" / icon).is_file())
        desktop = (assets / "elaris.desktop").read_text().splitlines()
        self.assertIn(f"Exec={command} %U", desktop)
        types, = [line for line in desktop if line.startswith("MimeType=")]
        defaults = (assets / "mimeapps.list").read_text().splitlines()
        for kind in ("x-scheme-handler/http", "x-scheme-handler/https",
                     "text/html", "application/xhtml+xml"):
            self.assertIn(kind, types.split("=")[1].split(";"))
            self.assertIn(kind + "=elaris.desktop;", defaults)

    def test_corrupt_archive_never_installed(self):
        with tempfile.TemporaryDirectory() as tmp:
            prefix = Path(tmp) / "prefix"
            result = subprocess.run([ROOT / "scripts/install-elaris.sh", prefix],
                                    env=dict(os.environ, ELARIS_ARCHIVE=str(ROOT / "VERSION")),
                                    capture_output=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertFalse(prefix.exists())

    def test_broker_cannot_reenter_desktop_wrapper(self):
        broker = (ROOT / "src/session/main.cpp").read_text()
        self.assertNotIn('spawn_argv({"xdg-open",', broker)
        self.assertIn('spawn_argv({"gio", "open", "--", t}', broker)
