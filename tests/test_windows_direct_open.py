"""Local Windows installers open directly; Finn Store is not involved.

Opening a .exe/.msi file (Files double-click via finn-session APP.OPEN,
finn-open, or the finn-win.desktop MIME handler) must run the interactive
finn-win / Wine installer immediately. It must never be diverted to
`finn-store --install`, and Store's own local-package sheet must refuse
Windows installers rather than installing them.
"""

import re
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


class WindowsDirectOpenTest(unittest.TestCase):
    def test_session_opens_exe_msi_directly_not_via_store(self):
        block = exe_msi_block(read("src/session/main.cpp"))
        self.assertIn("build_wine_launch", block)
        self.assertNotIn('"--install"', block)
        self.assertNotIn('reg.find("store")', block)

    def test_store_install_flag_delegates_windows_files_without_ui(self):
        main = read("apps/store/main.cpp")
        # The delegation sits before the FinnQmlApp is created, so the Store
        # UI is never loaded for a Windows installer.
        self.assertLess(main.index('QStringLiteral("finn-win")'),
                        main.index("FinnQmlApp app"))
        self.assertIn('QStringLiteral(".msi")', main)
        self.assertIn('QStringLiteral(".exe")', main)
        self.assertIn("startDetached", main)
        self.assertIn('QStringLiteral("msiexec")', main)

    def test_store_local_package_sheet_refuses_windows_installers(self):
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
