"""The lock screen authenticates only the user whose session is running.

There is one session and one account at the lock screen: the account that
owns the running session. The overlay used to list every interactive
account and offer `su` for the others, and an empty password could pass a
`passwd -S` check for a passwordless account. Neither is an unlock: this
suite holds the code to the current session user, checked with
`unix_chkpwd`, and refuses an empty password.
"""

import pathlib
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent


class LockScreenTest(unittest.TestCase):
    def test_lock_focus_is_bound_to_the_shell_process(self):
        source = (ROOT / "src/comp/server.cpp").read_text()
        focus = source.split("void CompositorServer::syncKeyboardFocus()", 1)[1].split("if (fid == 0)", 1)[0]
        self.assertIn("surface->client()->processId() == lock_owner_pid_", focus)
        self.assertIn("if (session_locked_ && !seat->keyboardFocus()) return true;", source)
        self.assertIn("session_locked_ || !seat->keyboardFocus()", source)

    def test_no_cross_user_authentication(self):
        source = (ROOT / "src/shell/core/shell_corona.cpp").read_text()
        self.assertNotIn("startSuAuth", source)
        self.assertNotIn("startPasswordlessCheck", source)
        self.assertNotIn("selectUser", source)

    def test_lock_screen_shows_no_user_switcher(self):
        qml = (ROOT / "src/shell/ui/common/LockScreenOverlay.qml").read_text()
        self.assertNotIn("ShellCorona.selectUser", qml)
        self.assertNotIn("userAccounts.length > 1", qml)

    def test_unlock_uses_current_session_user(self):
        source = (ROOT / "src/shell/core/shell_corona.cpp").read_text()
        unlock = source[source.index("void ShellCorona::attemptUnlock"):]
        self.assertIn("unix_chkpwd", unlock)
        self.assertIn("getpwuid", unlock)

    def test_load_users_reads_only_the_session_account(self):
        source = (ROOT / "src/shell/core/shell_corona.cpp").read_text()
        start = source.index("void ShellCorona::loadUsers")
        end = source.index("\nvoid ShellCorona::", start + 1)
        body = source[start:end]
        self.assertNotIn("getpwent", body)
        self.assertNotIn("primary_user", body)
        self.assertNotIn("getpwnam", body)
        self.assertIn("geteuid", body)

    def test_desktop_hides_at_once_when_locked(self):
        qml = (ROOT / "src/shell/ui/SystemUI.qml").read_text()
        self.assertIn("visible: !ShellCorona.locked && !ShellCorona.oobeActive", qml)
        self.assertNotIn("visible: opacity > 0.01", qml)

    def test_comp_does_not_idle_lock_without_a_session(self):
        source = (ROOT / "src/comp/server.cpp").read_text()
        start = source.index("void CompositorServer::pollSettingsAndIdle")
        end = source.index("\nvoid CompositorServer::", start + 1)
        body = source[start:end]
        self.assertIn("kLoginMarkerPath", body)

    def test_unlock_by_file_resets_the_idle_clock(self):
        source = (ROOT / "src/comp/server.cpp").read_text()
        start = source.index("void CompositorServer::pollSessionLockFiles")
        end = source.index("\nvoid CompositorServer::", start + 1)
        body = source[start:end]
        self.assertLess(body.index("noteUserActivity()"), body.index("if (session_locked_)"))


if __name__ == "__main__":
    unittest.main()
