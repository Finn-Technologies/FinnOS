"""Wiring tests for account management in the Settings app.

The controller is a display of the shared account policy in src/system and the
root helper in tools; the tests assert the wiring that keeps the two from
diverging. Nothing here needs a display or a root session.
"""

import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
HELPER = ROOT / "build/tools/finn-accounts"


class AccountsWiringTest(unittest.TestCase):
    def test_controller_uses_the_shared_module(self):
        source = (ROOT / "apps/settings/settings_controller.cpp").read_text()
        self.assertIn('finn::sys::list_accounts', source)
        self.assertIn('finn::sys::parse_account_rows', source)

    def test_helper_is_installed_to_libexec(self):
        cmake = (ROOT / "tools/CMakeLists.txt").read_text()
        self.assertIn("finn-accounts", cmake)
        self.assertIn("CMAKE_INSTALL_LIBEXECDIR", cmake)

    def test_settings_page_is_extracted(self):
        self.assertTrue((ROOT / "apps/settings/ui/AccountsPage.qml").exists())
        page = (ROOT / "apps/settings/ui/SettingsApp.qml").read_text()
        self.assertIn("AccountsPage {", page)
        self.assertNotIn("usersCol", page)

    @unittest.skipUnless(HELPER.exists(), "build tools/finn-accounts first")
    def test_import_dry_run_is_all_or_nothing(self):
        with tempfile.TemporaryDirectory() as td:
            fixture = Path(td) / "people.tsv"
            fixture.write_text(
                "Anna Root\tanna\tstandard\t\n"
                "bad name\tbad name\tstandard\t\n"
            )
            result = subprocess.run(
                [str(HELPER), "import", "--file", str(fixture), "--dry-run"],
                capture_output=True, text=True, check=False,
            )
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("DRY-RUN useradd", result.stdout)
