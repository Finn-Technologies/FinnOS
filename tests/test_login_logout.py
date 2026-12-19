"""Logout and first-boot handoff through finn-login-auth."""

import shutil
import subprocess
import tempfile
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
        # The success reply leaves before the broker stops, and a request that
        # cannot be recorded is refused rather than reported as a logout.
        self.assertIn("ERR could not record the logout", logout)
        self.assertLess(logout.index("OK logging out"), logout.index("g_quit = 1"))


class OobeHandoffTest(unittest.TestCase):
    def run_handoff(self, user="ada", failure="", no_restart=False):
        # Exercise the privileged branch without creating accounts or touching
        # the host manager. Only shell builtins and these doubles are available.
        helper = (ROOT / "tools/finn-oobe-apply").read_text()
        login = "/usr/local/libexec/finn-login-auth"
        begin = helper.index("    if ! " + login + " --login-user")
        handoff = helper[begin:helper.index("\nelse\n", begin)].replace(login, "login_auth")
        script = r"""
set -euo pipefail
exec 3>&1
USERNAME_VAL=$1
USER_HOME=/home/$1
failure=$2
FINN_OOBE_NO_RESTART=$3
login_auth() { echo "login $*"; [[ $failure != login ]]; }
id() { [[ "$*" = "-u $USERNAME_VAL" && $failure != uid ]] && echo 1042; }
systemctl() { echo "$*"; [[ $failure != "$1" ]]; }
loginctl() { echo "$*"; [[ $failure != linger ]]; }
systemd-run() { echo "queue $*" >&3; [[ $failure != queue ]]; }
rm() { echo "remove $*"; }
"""
        with tempfile.TemporaryDirectory() as path:
            return subprocess.run(
                [shutil.which("bash"), "-c", script + handoff + "\necho ready",
                 "handoff", user, failure, str(int(no_restart))],
                text=True, capture_output=True, env={"PATH": path}, timeout=5)

    def test_oobe_reloads_the_new_user_before_queueing_services(self):
        result = self.run_handoff()
        self.assertEqual(result.returncode, 0, result.stderr)
        lines = result.stdout.splitlines()
        self.assertEqual(lines[:2], ["login --login-user ada --no-restart", "daemon-reload"])
        self.assertEqual(lines[2], "start user@1042.service")
        self.assertEqual(lines[3], "disable-linger finn")
        queued = [line for line in lines if line.startswith("queue ")]
        self.assertEqual(len(queued), 1)
        self.assertIn("--timer-property=AccuracySec=", queued[0])
        self.assertIn("systemctl restart finn-session.service finn-shell.service finn-wallpaper.service",
                      queued[0])
        self.assertEqual(lines[-1], "ready")

    def test_oobe_does_not_seal_a_failed_handoff(self):
        for step in ("login", "daemon-reload", "uid", "start", "linger", "queue"):
            with self.subTest(step=step):
                result = self.run_handoff(failure=step)
                self.assertNotEqual(result.returncode, 0)
                self.assertNotIn("ready", result.stdout)
                self.assertIn("remove -f /home/ada/.config/finn/oobe_complete", result.stdout)
                if step != "queue":
                    self.assertNotIn("queue ", result.stdout)

    def test_oobe_skips_unnecessary_and_suppressed_restarts(self):
        for user, no_restart in (("finn", False), ("ada", True)):
            with self.subTest(user=user):
                result = self.run_handoff(user=user, no_restart=no_restart)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertNotIn("queue ", result.stdout)
                self.assertNotIn("disable-linger", result.stdout)
                self.assertIn("ready", result.stdout)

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

    def test_oobe_failure_reopens_oobe_and_does_not_start_the_greeter(self):
        helper = (ROOT / "tools/finn-oobe-apply").read_text()
        handoff = helper.index("finn-login-auth --login-user")
        failure = helper[handoff:]
        # The per-user marker was written before the handoff and would suppress
        # the next OOBE run, so the failure branch removes it. The greeter is no
        # help before the system marker exists, so it is not started.
        self.assertIn(".config/finn/oobe_complete", failure)
        self.assertIn("rm -f \"$USER_HOME/.config/finn/oobe_complete\"", failure)
        self.assertIn("OOBE will run again", failure)
        self.assertNotIn("systemctl start finn-greeter.service", helper)
        # The failure exits before the system completion marker is written.
        self.assertIn("exit 1", failure)
        self.assertLess(handoff + failure.index("exit 1"),
                        helper.index('> "$COMPLETE_MARKER"'))

    def test_oobe_records_the_primary_user_before_the_handoff(self):
        helper = (ROOT / "tools/finn-oobe-apply").read_text()
        primary = helper.index('PRIMARY_USER_FILE="$(rpath /var/lib/finn/primary_user)"')
        handoff = helper.index("finn-login-auth --login-user")
        self.assertLess(primary, handoff)
        self.assertIn('printf \'%s\\n\' "$USERNAME_VAL" > "$PRIMARY_USER_FILE"',
                      helper[primary:handoff])
        self.assertIn('chmod 0644 "$PRIMARY_USER_FILE"', helper[primary:handoff])

    def test_oobe_keeps_the_out_of_cgroup_restart(self):
        helper = (ROOT / "tools/finn-oobe-apply").read_text()
        self.assertIn("FINN_OOBE_NO_RESTART", helper)
        self.assertIn("systemd-run --unit=finn-oobe-handoff --on-active=1s", helper)


if __name__ == "__main__":
    unittest.main()
