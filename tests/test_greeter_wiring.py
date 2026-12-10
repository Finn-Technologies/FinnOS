"""The greeter is a client of the login service, not a second authority.

These tests inspect `apps/greeter`, which ships in the greeter change rather
than the login-service change, so they live here instead of in
`test_login_auth.py`.
"""

import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class LoginGreeterWiringTest(unittest.TestCase):
    """The greeter asks the service; it never acts on the machine itself."""

    def test_greeter_is_a_client_not_an_authority(self):
        ctrl = (ROOT / "apps/greeter/greeter_controller.cpp").read_text()
        self.assertIn("login_session", ctrl)
        self.assertIn("LoginPaths", ctrl)
        for forbidden in ("useradd", "usermod", "userdel", "passwd", "loginctl", "systemctl"):
            self.assertNotIn(forbidden, ctrl)
        self.assertNotIn("session.sock", ctrl)
        # Error sentences are catalog keys, not string literals handed to setError.
        self.assertIn('translate("FinnOS"', ctrl)

    def test_greeter_is_not_an_app(self):
        self.assertNotIn("greeter", (ROOT / "assets/apps.registry").read_text())
        makefile = (ROOT / "Makefile").read_text()
        self.assertIn("finn-greeter", makefile)


if __name__ == "__main__":
    unittest.main()
