"""Exercise the catalog generator from a standalone Settings export."""

import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

from translations import SHARED


class CatalogTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        self.tool = root / "Settings/rust/native-settings/translations.py"
        self.tool.parent.mkdir(parents=True)
        shutil.copyfile(Path(__file__).with_name("translations.py"), self.tool)
        self.target = self.tool.parent / "src/i18n/messages.rs"
        self.catalog = root / "FinnUI catalogs"
        self.catalog.mkdir()
        for language in ("de", "tr"):
            self.write(language)

    def write(self, language, **values):
        data = {key: key for key in SHARED}
        data.update(values)
        (self.catalog / f"{language}.json").write_text(json.dumps(data), encoding="utf-8")

    def invoke(self, *args, status=0):
        result = subprocess.run([sys.executable, "-B", self.tool, *args], cwd=self.tool.parent,
                                text=True, capture_output=True, timeout=15)
        self.assertEqual(result.returncode, status, result.stderr)
        return result.stderr

    def test_missing_catalog_does_not_generate_partial_output(self):
        self.assertIn("--catalog-dir", self.invoke(status=2))
        self.assertFalse(self.target.exists())

    def test_only_untranslated_turkish_labels_use_the_fallback(self):
        args = ("--catalog-dir", self.catalog)
        self.assertIn("without --check", self.invoke(*args, "--check", status=1))
        self.assertFalse(self.target.exists())
        self.invoke(*args)
        before = self.target.read_text(encoding="utf-8")
        self.assertIn('("Hardware", "Hardware", "Donanım")', before)
        self.assertIn('("Applying…", "Applying…", "Uygulanıyor…")', before)
        self.assertIn('("Proxy", "Proxy", "Proxy")', before)
        self.invoke(*args, "--check")
        self.write("tr", **{"Hardware": "Aygıtlar", "Applying…": "Değişiklikler uygulanıyor…"})
        self.assertIn("without --check", self.invoke(*args, "--check", status=1))
        self.assertEqual(self.target.read_text(encoding="utf-8"), before)
        self.invoke(*args)
        self.invoke(*args, "--check")
        after = self.target.read_text(encoding="utf-8")
        expected = before.replace('("Hardware", "Hardware", "Donanım")',
                                  '("Hardware", "Hardware", "Aygıtlar")')
        expected = expected.replace('("Applying…", "Applying…", "Uygulanıyor…")',
                                    '("Applying…", "Applying…", "Değişiklikler uygulanıyor…")')
        self.assertEqual(after, expected)
