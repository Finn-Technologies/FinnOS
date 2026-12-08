"""Widget dialogs in QML apps, checked without a display."""

import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent


class WidgetDialogTest(unittest.TestCase):
    def test_apps_with_widget_dialogs_have_a_widget_application(self):
        # Qt aborts the process when a widget such as QFileDialog is created
        # under a QGuiApplication. Store's Install File did exactly that.
        users = [
            path for path in sorted((ROOT / "apps").glob("*/*.cpp"))
            if "QFileDialog::" in path.read_text()
        ]
        self.assertTrue(users)
        header = (ROOT / "src" / "ui" / "qml" / "finn_qml_app.hpp").read_text()
        self.assertRegex(header, r"\bQApplication app_;")


if __name__ == "__main__":
    unittest.main()
