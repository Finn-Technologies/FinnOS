#!/usr/bin/env python3
"""Tests for pre-Apple Silicon Intel MacBook & Touch Bar hardware support."""

import json
import os
import pathlib
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
HELPER = ROOT / "tools/finn-macbook-setup"
UNIT_SRC = ROOT / "base/finn-macbook-quirks.service"
UNIT_ISO = ROOT / "base/airootfs/etc/systemd/system/finn-macbook-quirks.service"
LIBINPUT_QUIRKS = ROOT / "base/airootfs/etc/libinput/local-overrides.quirks"


class MacBookSupportTest(unittest.TestCase):
    def test_helper_is_executable_mit_and_valid_bash(self):
        self.assertTrue(HELPER.is_file())
        self.assertTrue(os.access(HELPER, os.X_OK), "tools/finn-macbook-setup is not executable")
        text = HELPER.read_text(encoding="utf-8")
        self.assertIn("SPDX-License-Identifier: MIT", text)
        res = subprocess.run(["bash", "-n", str(HELPER)], capture_output=True, text=True)
        self.assertEqual(res.returncode, 0, res.stderr)

    def test_detect_json_for_2016_2019_macbooks_and_touch_bar(self):
        cases = [
            ("MacBookPro14,1", True, False, "none", "applespi", "snd_hda_cs8409", False),
            ("MacBookPro14,2", True, True, "t1-ibridge", "bcm5974", "snd_hda_cs8409", True),
            ("MacBookPro13,3", True, True, "t1-ibridge", "bcm5974", "snd_hda_cs8409", True),
            ("MacBookPro15,1", True, True, "t2-bce", "apple-bce", "apple-t2-audio", True),
            ("MacBookPro16,1", True, True, "t2-bce", "apple-bce", "apple-t2-audio", True),
            ("MacBookAir8,1", True, False, "none", "apple-bce", "apple-t2-audio", False),
            ("MacBook10,1", True, False, "none", "applespi", "snd_hda_intel", False),
            ("MacBookPro18,1", False, False, "none", "", "", False),
            ("ThinkPad X1", False, False, "none", "", "", False),
        ]
        for model, supported, has_tb, tb_kind, inp, audio, tiny_dfr in cases:
            res = subprocess.run(
                [str(HELPER), "detect", "--json", "--model", model],
                capture_output=True,
                text=True,
                check=True,
            )
            data = json.loads(res.stdout)
            self.assertEqual(data["supported_intel_macbook"], supported, model)
            self.assertEqual(data["has_touch_bar"], has_tb, model)
            self.assertEqual(data["touch_bar_kind"], tb_kind, model)
            self.assertEqual(data["input_driver"], inp, model)
            self.assertEqual(data["audio_driver"], audio, model)
            self.assertEqual(data["needs_tiny_dfr"], tiny_dfr, model)

    def test_apply_and_revert_touch_bar_and_non_touch_bar(self):
        with tempfile.TemporaryDirectory() as tmp:
            # 2017 MacBook Pro with Touch Bar (T1)
            res = subprocess.run(
                [str(HELPER), "apply", "--model", "MacBookPro14,2", "--root", tmp],
                capture_output=True,
                text=True,
                check=True,
            )
            self.assertIn("MacBookPro14,2", res.stdout)
            self.assertTrue((pathlib.Path(tmp) / "etc/modprobe.d/finn-macbook.conf").is_file())
            self.assertTrue((pathlib.Path(tmp) / "etc/modules-load.d/finn-macbook.conf").is_file())
            self.assertTrue((pathlib.Path(tmp) / "etc/udev/rules.d/90-finn-macbook.rules").is_file())
            self.assertTrue((pathlib.Path(tmp) / "etc/mbpfan.conf").is_file())
            dfr = pathlib.Path(tmp) / "etc/tiny-dfr/config.toml"
            self.assertTrue(dfr.is_file())
            self.assertIn("Fixel Display", dfr.read_text(encoding="utf-8"))

            subprocess.run([str(HELPER), "revert", "--root", tmp], check=True, capture_output=True)
            self.assertFalse(dfr.exists())
            self.assertFalse((pathlib.Path(tmp) / "etc/modprobe.d/finn-macbook.conf").exists())

            # 2017 MacBook Pro without Touch Bar (SPI) should NOT create tiny-dfr config
            subprocess.run(
                [str(HELPER), "apply", "--model", "MacBookPro14,1", "--root", tmp],
                capture_output=True,
                text=True,
                check=True,
            )
            modload = (pathlib.Path(tmp) / "etc/modules-load.d/finn-macbook.conf").read_text(encoding="utf-8")
            self.assertIn("applespi", modload)
            self.assertFalse((pathlib.Path(tmp) / "etc/tiny-dfr/config.toml").exists())

    def test_systemd_unit_parity_and_packaging(self):
        self.assertTrue(UNIT_SRC.is_file())
        self.assertTrue(UNIT_ISO.is_file())
        self.assertEqual(UNIT_SRC.read_bytes(), UNIT_ISO.read_bytes())
        self.assertTrue(LIBINPUT_QUIRKS.is_file())
        self.assertIn("tools/finn-macbook-setup", (ROOT / "Makefile").read_text(encoding="utf-8"))
        self.assertIn("finn-macbook-setup", (ROOT / "tools/CMakeLists.txt").read_text(encoding="utf-8"))


if __name__ == "__main__":
    unittest.main()
