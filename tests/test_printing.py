"""Keep printing available in each image and check the desktop entry points."""

import json
import os
from pathlib import Path
import re
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
PRINTER = ROOT / "src/printing"
VIEWER = ROOT / "build/apps/viewer/finn-viewer"
PLUGINS = ROOT / "build/src/qtplugin"
SESSION_PLUGINS = {
    "styles": PLUGINS / "libfinnstyle.so",
    "platformthemes": PLUGINS / "libfinnplatformtheme.so",
}


class PrintingTest(unittest.TestCase):
    def test_print_stack_on_installed_and_live_images(self):
        required = {"cups", "libcups", "cups-filters", "avahi", "ipp-usb", "qpdf",
                    "ghostscript", "qt6-webengine", "qt6-svg"}
        for arch in ("x86_64", "aarch64", "apple-silicon"):
            packages = set((ROOT / f"base/packages.{arch}").read_text().splitlines())
            self.assertFalse(required - packages, arch)
        runtime = (ROOT / "scripts/build-runtime-pkg.sh").read_text()
        deploy = (ROOT / "vm/deploy.sh").read_text()
        for package in required:
            self.assertIn(f"'{package}'", runtime)
            self.assertIn(package, deploy)
        for path in ("base/setup.sh", "vm/finn-chroot.sh", "vm/deploy.sh"):
            script = (ROOT / path).read_text()
            for unit in ("cups.socket", "cups.path", "avahi-daemon.service"):
                self.assertRegex(script, r"systemctl enable .*" + re.escape(unit), path)
        self.assertIn("org.freedesktop.impl.portal.Print=gtk",
                      (ROOT / "assets/finnos-portals.conf").read_text())

    def test_shortcut_and_actions_use_the_shared_sheet(self):
        for app in ("viewer", "notes", "flourish", "files"):
            qml = (ROOT / f"apps/{app}/ui/{app.title()}App.qml").read_text()
            self.assertIn("PrintSheet {", qml, app)
            self.assertIn("StandardKey.Print", qml, app)
            self.assertIn('qsTranslate("FinnOS", "Print…")', qml, app)
        self.assertIn("onPrintRequested:", (ROOT / "apps/flourish/ui/FlourishApp.qml").read_text())
        files = (ROOT / "apps/files/ui/FilesApp.qml").read_text()
        self.assertIn('id: "print", label: qsTranslate("FinnOS", "Print…")', files)
        self.assertIn('act === "print"', files)
        self.assertIn("printSheet.showFile(path)", files)

    def test_discovery_and_jobs_stay_in_the_sheet(self):
        sheet = (PRINTER / "PrintSheet.qml").read_text()
        for action in ("selectPrinter", "scanNearby", "connectByAddress", "forget",
                       "setDefaultPrinter", "refreshJobs", "cancel"):
            self.assertIn(f"PrintCtrl.{action}(", sheet)
        self.assertNotIn("finn-settings", (PRINTER / "print_controller.cpp").read_text())
        self.assertNotIn("finnprinting", (ROOT / "apps/settings/CMakeLists.txt").read_text())
        self.assertNotIn('id: "printers"', (ROOT / "apps/settings/ui/SettingsApp.qml").read_text())

    def test_catalogs_cover_print_messages_and_placeholders(self):
        files = [*PRINTER.glob("*.cpp"), *PRINTER.glob("*.qml")]
        keys = {"Print…"}
        for path in files:
            keys.update(re.findall(r'(?:qsTranslate\("FinnOS",\s*|tr\(|message\()"([^"]+)"',
                                   path.read_text()))
        for language in ("en", "tr", "de"):
            catalog = json.loads((ROOT / f"src/ui/i18n/{language}.json").read_text())
            for key in keys:
                self.assertTrue(catalog.get(key), (language, key))
                self.assertEqual(sorted(re.findall(r"%\d+", key)),
                                 sorted(re.findall(r"%\d+", catalog[key])), (language, key))

    @unittest.skipUnless(VIEWER.is_file() and all(p.is_file() for p in SESSION_PLUGINS.values()),
                         "requires a built Viewer and FinnOS Qt plugins")
    def test_launch_with_the_session_widget_style_and_no_server(self):
        with tempfile.TemporaryDirectory() as home:
            # An installed style may expect a different version of FinnUI.
            plugins = Path(home) / "qt-plugins"
            for category, plugin in SESSION_PLUGINS.items():
                folder = plugins / category
                folder.mkdir(parents=True)
                (folder / plugin.name).symlink_to(plugin)
            svg = Path(home) / "School issue.svg"
            svg.write_text("<svg xmlns='http://www.w3.org/2000/svg' width='200' height='300'>"
                           "<rect width='200' height='300' fill='blue'/></svg>")
            shot = Path(home) / "preview.png"
            env = dict(os.environ, HOME=home, XDG_CONFIG_HOME=home, XDG_CACHE_HOME=home,
                       QT_QPA_PLATFORM="offscreen", QT_QUICK_BACKEND="software",
                       QT_PLUGIN_PATH=str(plugins), QT_QPA_PLATFORMTHEME="finn",
                       QT_STYLE_OVERRIDE="finn", QT_FORCE_STDERR_LOGGING="1",
                       CUPS_SERVER=f"{home}/missing.sock")
            result = subprocess.run([VIEWER, svg, "--open", "print", "--width", "402",
                                     "--height", "820", "--form-factor", "mobile", "--dark",
                                     "--screenshot", shot, "--screenshot-delay", "750"],
                                    cwd=ROOT, env=env, capture_output=True, text=True, timeout=20)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertTrue(shot.read_bytes().startswith(b"\x89PNG"))
            self.assertNotRegex(result.stderr, r"(PrintSheet\.qml|ReferenceError|TypeError|Binding loop)")


if __name__ == "__main__":
    unittest.main()
