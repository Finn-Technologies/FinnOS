"""The Store's downloads list, checked without a display."""

import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
STORE = ROOT / "apps" / "store"


class DownloadsListTest(unittest.TestCase):
    def test_rows_survive_a_progress_update(self):
        # A Repeater rebuilds every row when its model is replaced. Progress
        # arrives several times a second, so the model must name only which
        # downloads exist, with a signal that fires only when that changes.
        qml = (STORE / "ui" / "StoreApp.qml").read_text()
        header = (STORE / "store_controller.hpp").read_text()
        self.assertNotRegex(qml, r"model:\s*StoreCtrl\.activeDownloads\b")
        self.assertRegex(qml, r"model:\s*StoreCtrl\.activeDownloadIds\b")
        declared = re.search(r"Q_PROPERTY\(QStringList activeDownloadIds [^)]*NOTIFY (\w+)\)", header)
        self.assertIsNotNone(declared)
        self.assertNotEqual(declared.group(1), "taskStatesChanged")


if __name__ == "__main__":
    unittest.main()
