"""Check the language pack embedded in the offline Recovery executable."""

from collections import Counter
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest
import xml.etree.ElementTree as ET


RECOVERY = Path(__file__).resolve().parents[1] / "apps" / "recovery-mode"
GERMAN = RECOVERY / "recovery_de.ts"
KEYBOARDS = RECOVERY / "recovery_keyboards_de.ts"
LUPDATE = shutil.which("lupdate6") or shutil.which("lupdate")


def messages(catalog):
    for context in ET.parse(catalog).iter("context"):
        for message in context.findall("message"):
            yield (context.findtext("name"), message.findtext("source")), message.find("translation")


class RecoveryLanguageTest(unittest.TestCase):
    def test_german_catalog(self):
        self.assertEqual(ET.parse(GERMAN).getroot().get("language"), "de")
        seen = set()
        for key, translation in messages(GERMAN):
            context, source = key
            with self.subTest(context=context, source=source):
                self.assertNotIn(key, seen)
                seen.add(key)
                self.assertIsNotNone(translation)
                self.assertIsNone(translation.get("type"))
                text = translation.text
                self.assertTrue(text and text.strip())
                self.assertEqual(Counter(re.findall(r"%\d+", source)), Counter(re.findall(r"%\d+", text)))
                # Several diagnostics are composed of consecutive lines.
                self.assertEqual(source.count("\n"), text.count("\n"))
                self.assertEqual(re.findall(r"^\s+|\s+\Z", source), re.findall(r"^\s+|\s+\Z", text))
        self.assertIn(("RecoveryWindow", "Install FinnOS"), seen)
        self.assertIn(("RecoveryWindow", "Delete %1? The data on this partition will be lost."), seen)
        self.assertIn(("OobeCircleNavButton", "Back"), seen)
        self.assertIn(("RecoveryPlan", "All existing partitions and data on %1 will be permanently erased."), seen)

    def test_installer_progress_labels(self):
        script = (RECOVERY.parents[1] / "vm/finn-install.sh").read_text()
        steps = re.findall(r'^\s*step "(?:\[\d+/\d+\] )?([^"]+)"', script, re.MULTILINE)
        expected = {label.replace("$ROOT", "%1") for label in steps}
        actual = {label for (context, label), _ in messages(GERMAN) if context == "RecoveryStep"}
        self.assertEqual(expected, actual)

    def test_keyboard_catalog_covers_fallback_layouts(self):
        labels = {}
        for (context, key), translation in messages(KEYBOARDS):
            self.assertEqual(context, "RecoveryKeyboard")
            self.assertNotIn(key, labels)
            self.assertIsNone(translation.get("type"))
            self.assertTrue(translation.text.strip())
            labels[key] = translation.text
        header = (RECOVERY / "world_keyboards.hpp").read_text()
        fallback = re.findall(r'\{"([a-z0-9]+)", "([a-z0-9]*)", "', header)
        self.assertTrue(fallback)
        for code, variant in fallback:
            self.assertIn(f"{code}:{variant}" if variant else code, labels)
        self.assertEqual(labels["de"], "Deutsch")
        self.assertIn("Türkçe", labels["tr"])

    @unittest.skipUnless(LUPDATE, "Qt Linguist tools unavailable")
    def test_catalog_matches_source(self):
        with tempfile.TemporaryDirectory() as tmp:
            extracted = Path(tmp) / "extracted.ts"
            subprocess.run(
                [LUPDATE, "main.cpp", "../../src/recovery/recovery_engine.cpp",
                 "-no-obsolete", "-locations", "none", "-ts", str(extracted)],
                cwd=RECOVERY, check=True, capture_output=True,
            )
            self.assertEqual({key for key, _ in messages(extracted)}, {key for key, _ in messages(GERMAN)})


if __name__ == "__main__":
    unittest.main()
