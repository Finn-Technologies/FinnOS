"""Flourish startup, including an optional offscreen WebEngine render."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]


class FlourishTest(unittest.TestCase):
    def test_first_tab_receives_the_launch_url_before_creation(self):
        qml = (ROOT / "apps/flourish/ui/FlourishApp.qml").read_text()
        self.assertIn("url: normalizeUrl(FlourishInitialUrl)", qml)
        self.assertNotIn('tabsModel.setProperty(0, "url", normalizeUrl(FlourishInitialUrl))', qml)

    @unittest.skipUnless(shutil.which("finn-flourish") and shutil.which("ffmpeg")
                         and os.geteuid() != 0, "requires installed Flourish and ffmpeg as a desktop user")
    def test_software_renderer_opens_requested_page_after_options(self):
        with tempfile.TemporaryDirectory() as home:
            shot = Path(home) / "page.png"
            page = Path(home) / "page.html"
            page.write_text('<style>body{background:rgb(24,128,192)}</style>')
            env = dict(os.environ, HOME=home, XDG_CONFIG_HOME=home, XDG_DATA_HOME=home,
                       XDG_CACHE_HOME=home, QT_QPA_PLATFORM="offscreen", QT_QUICK_BACKEND="software")
            subprocess.run(["finn-flourish", "--light", "--screenshot", str(shot),
                            "--screenshot-delay", "2000", page.as_uri()],
                           env=env, check=True, timeout=20)
            # Sample inside the viewport, away from tab and address chrome.
            pixel = subprocess.check_output([
                "ffmpeg", "-loglevel", "error", "-i", str(shot), "-vf",
                "format=rgb24,crop=1:1:iw/2:ih/2", "-f", "rawvideo", "-"
            ], timeout=10)
            self.assertEqual(len(pixel), 3)
            for actual, expected in zip(pixel, (24, 128, 192)):
                self.assertAlmostEqual(actual, expected, delta=3)
