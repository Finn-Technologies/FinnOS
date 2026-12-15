"""Authority and wiring rules of the notification service, checked without a bus."""

import pathlib
import re
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
SHELL = ROOT / "src" / "shell"
SERVICE = (SHELL / "core" / "notification_service.cpp").read_text()


class NotificationServiceWiringTest(unittest.TestCase):
    def test_session_bus_only(self):
        # The service is user-scoped: nothing may claim the system bus.
        for path in (SHELL / "core").glob("notification_*"):
            self.assertNotIn("systemBus", path.read_text(), path.name)
        self.assertIn("QDBusConnection::sessionBus()", (SHELL / "main.cpp").read_text())

    def test_service_is_optional_on_dbus_and_skipped_for_screenshots(self):
        main = (SHELL / "main.cpp").read_text()
        self.assertRegex(main, r"#ifdef FINN_HAVE_QT_DBUS\s+// Applications reach")
        self.assertRegex(main, r"screenshot_path\.isEmpty\(\)\) \{\s+auto\* notifications")
        cmake = (SHELL / "CMakeLists.txt").read_text()
        block = re.search(r"if\(Qt6DBus_FOUND\)(.*?)endif\(\)", cmake, re.S).group(1)
        self.assertIn("core/notification_service.cpp", block)

    def test_only_rendered_capabilities_are_advertised(self):
        caps = re.search(r"getCapabilities\(\) const \{\s+return \{(.*?)\};", SERVICE, re.S).group(1)
        self.assertEqual(re.findall(r'"(\w[\w-]*)"', caps), ["body"])

    def test_untrusted_text_is_rendered_as_plain_text(self):
        for qml in ("ui/common/NotificationStack.qml", "ui/desktop/NotificationCenterPopover.qml"):
            text = (SHELL / qml).read_text()
            for field in ("summary", "body"):
                self.assertRegex(
                    text, rf"text: {field}\n\s+textFormat: Text\.PlainText", f"{qml}: {field}")

    def test_compositor_stays_free_of_notification_knowledge(self):
        for path in (ROOT / "src" / "comp").rglob("*.[ch]pp"):
            self.assertNotIn("org.freedesktop.Notifications", path.read_text(), path.name)


if __name__ == "__main__":
    unittest.main()
