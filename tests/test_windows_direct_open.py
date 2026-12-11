"""Windows installers with a known alternative open a standalone dialog.

Double-clicking a .exe/.msi (Files via finn-session APP.OPEN, finn-open, or the
finn-win.desktop MIME handler) must ask the app-alternatives list first. A
matched installer opens the centred WindowsInstaller dialog (never the Store
page); an unknown installer still runs directly in finn-win / Wine. Store's
own Install Package sheet keeps refusing Windows installers.
"""

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def read(rel: str) -> str:
    return (ROOT / rel).read_text(encoding="utf-8")


def exe_msi_block(source: str) -> str:
    """The open_path_or_url branch handling .exe/.msi in finn-session."""
    start = source.index('ends_with_ci(t, ".exe")')
    nxt = source.index('if (ends_with_ci(t, ".png")', start)
    return source[start:nxt]


class WindowsInstallerRoutingTest(unittest.TestCase):
    def test_session_asks_the_suggestion_list_then_opens_store(self):
        block = exe_msi_block(read("src/session/main.cpp"))
        self.assertIn("suggest_for_path", block)
        self.assertIn('reg.find("store")', block)
        self.assertIn('"--install"', block)
        # Unknown installers still fall back to the direct Wine path.
        self.assertIn("build_wine_launch", block)

    def test_store_shows_suggestion_for_windows_files(self):
        main = read("apps/store/main.cpp")
        self.assertIn("showWindowsInstaller", main)
        self.assertIn('QStringLiteral(".msi")', main)
        self.assertIn('QStringLiteral(".exe")', main)
        self.assertIn("WindowsInstaller.qml", main)
        # The full Store page must not be loaded for a Windows installer.
        self.assertIn("qml_path", main)
        # The old direct finn-win delegation before the UI is gone.
        self.assertNotIn('QStringLiteral("finn-win")', main)
        self.assertNotIn('QStringLiteral("msiexec")', main)

    def test_store_controller_has_the_suggestion_sheet_and_run_action(self):
        ctrl = read("apps/store/store_controller.cpp")
        for symbol in ("showWindowsInstaller", "installWindowsSuggestion",
                       "openWindowsSuggestion", "runWindowsInstaller"):
            self.assertIn(symbol, ctrl)
        self.assertIn("run_windows", ctrl)
        self.assertIn("windowsInstallerChanged", ctrl)

    def test_store_local_package_sheet_still_refuses_windows_installers(self):
        ctrl = read("apps/store/store_controller.cpp")
        browse = ctrl[ctrl.index("browseLocalPackage()"):]
        browse = browse[:browse.index("inspectLocalPackage(path);")]
        self.assertNotIn("*.exe", browse)
        self.assertNotIn("*.msi", browse)
        inspect = ctrl[ctrl.index("void StoreController::inspectLocalPackage"):]
        start = inspect.index('ends_with_ci(fi.fileName(), ".exe")')
        windows_branch = inspect[start:start + 900]
        self.assertIn("open directly", windows_branch)
        self.assertNotIn("pv.valid = true", windows_branch)

    def test_mime_defaults_point_at_finn_win_not_store(self):
        mimeapps = read("assets/mimeapps.list")
        for mime in ("application/x-ms-dos-executable", "application/x-msi"):
            line = next(ln for ln in mimeapps.splitlines()
                        if ln.startswith(mime + "="))
            self.assertEqual(line, f"{mime}=finn-win.desktop")
        desktop = read("assets/finn-win.desktop")
        self.assertIn("Exec=/usr/local/bin/finn-open %u", desktop)
        self.assertNotIn("finn-store", desktop)


if __name__ == "__main__":
    unittest.main()
