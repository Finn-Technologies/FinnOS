"""Static scans for logout and the OOBE handoff through finn-login-auth.

The OOBE handoff block sits inside the helper's root-only branch, so its
contract is checked by reading the script: one drop-in writer, no linger, and a
failed handoff that stops before the completion marker.
"""

import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent


class LogoutVerbTest(unittest.TestCase):

    def test_logout_writes_one_request_and_exits(self):
        source = (ROOT / "src/session/main.cpp").read_text()
        self.assertIn('if (line == "LOGOUT")', source)
        logout = source[source.index('if (line == "LOGOUT")'):]
        self.assertIn("logout-request", logout)
        self.assertIn("g_quit = 1", logout)
        self.assertIn("OK logging out", logout)
        # The broker writes the request itself, through the shared constant and
        # without a second spelling of the path.
        self.assertIn("write_logout_request", logout)
        self.assertIn("kLogoutRequestPath", source[source.index("bool write_logout_request"):])
        self.assertNotIn('"/run/finn/state/logout-request"', source)


class OobeHandoffTest(unittest.TestCase):

    def test_oobe_writes_no_dropin_of_its_own(self):
        helper = (ROOT / "tools/finn-oobe-apply").read_text()
        self.assertNotIn("10-oobe-user.conf", helper)
        self.assertIn("finn-login-auth", helper)
        self.assertIn("--login-user", helper)
        self.assertIn("--no-restart", helper)
        self.assertNotIn("--linger", helper)
        # The failure must stop OOBE before the completion marker is written.
        self.assertIn("finn-login-auth --login-user",
                      helper[:helper.index('> "$COMPLETE_MARKER"')])
        handoff = helper[helper.index("finn-login-auth --login-user"):]
        self.assertIn("exit 1", handoff[:600])

    def test_oobe_starts_the_greeter_when_the_handoff_fails(self):
        helper = (ROOT / "tools/finn-oobe-apply").read_text()
        handoff = helper[helper.index("finn-login-auth --login-user"):]
        self.assertIn("systemctl start finn-greeter.service", handoff[:600])

    def test_oobe_keeps_the_out_of_cgroup_restart(self):
        helper = (ROOT / "tools/finn-oobe-apply").read_text()
        self.assertIn("FINN_OOBE_NO_RESTART", helper)
        self.assertIn("systemd-run --unit=finn-oobe-handoff --on-active=1s", helper)


if __name__ == "__main__":
    unittest.main()
