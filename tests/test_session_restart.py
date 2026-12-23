"""Optional real PAM and logind regression test for a disposable FinnOS VM."""

import os
from pathlib import Path
import pwd
import secrets
import stat
import subprocess
import sys
import time
import unittest


MARKER = Path("/run/finn/login-user")
LOGIN = "/run/finn/login.sock"
CLIENT = """
import socket, sys
with socket.socket(socket.AF_UNIX) as s:
    s.settimeout(14)
    s.connect(sys.argv[1])
    s.sendall(sys.stdin.buffer.read())
    print(s.makefile().readline().strip())
"""


def request(account, path, body):
    # Let the kernel establish the real peer identity. Credentials only
    # travel over the child's stdin and the local login socket.
    return subprocess.run(
        [sys.executable, "-I", "-c", CLIENT, path], input=body, stdout=subprocess.PIPE,
        user=account.pw_uid, group=account.pw_gid, extra_groups=(), check=True, timeout=16,
    ).stdout.strip()


def active(unit):
    return subprocess.run(["systemctl", "is-active", "--quiet", unit]).returncode == 0


@unittest.skipUnless(os.environ.get("FINN_TEST_SHARED_LOGIN") == "1",
                     "requires an idle disposable FinnOS VM")
class SharedLoginTest(unittest.TestCase):
    def setUp(self):
        self.assertEqual(os.geteuid(), 0)
        subprocess.run(["systemd-detect-virt", "--vm", "--quiet"], check=True)
        self.assertFalse(MARKER.exists())
        self.assertTrue(active("finn-greeter"))
        self.greeter = pwd.getpwnam("greeter")

    def new_user(self):
        name = "desk" + secrets.token_hex(5)
        home = Path("/home") / name
        self.assertFalse(os.path.lexists(home))
        subprocess.run(["useradd", "-m", "-U", "-d", home, "-G", "finn",
                        "-s", "/bin/bash", name], check=True)
        user = pwd.getpwnam(name)
        self.addCleanup(self.remove_user, user)
        password = secrets.token_urlsafe(24).encode()
        subprocess.run(["chpasswd"], input=name.encode() + b":" + password + b"\n", check=True)
        return user, password

    def remove_user(self, user):
        self.assertEqual(pwd.getpwnam(user.pw_name).pw_uid, user.pw_uid)
        if MARKER.exists() and MARKER.read_text().splitlines() == [user.pw_name, str(user.pw_uid)]:
            subprocess.run(["/usr/local/libexec/finn-login-auth", "--logout"], check=True)
        subprocess.run(["userdel", "-r", user.pw_name], check=True)

    def test_return_during_logind_stop_delay(self):
        first, second = self.new_user(), self.new_user()
        for user, password in (first, first, second, first):
            with self.subTest(user=user.pw_name):
                uid = user.pw_uid
                runtime = Path("/run/user") / str(uid)
                header = f"AUTH {user.pw_name} {len(password)}\n".encode()
                self.assertEqual(request(self.greeter, LOGIN, header + password), b"OK logged-in")
                self.assertEqual(MARKER.read_text().splitlines(), [user.pw_name, str(uid)])
                self.assertTrue(active(f"user@{uid}.service"))
                for unit in ("finn-user-runtime", "finn-session", "finn-shell", "finn-wallpaper"):
                    self.assertTrue(active(unit))
                    owner = subprocess.check_output(
                        ["systemctl", "show", "-p", "User", "--value", unit], text=True)
                    self.assertEqual(owner.strip(), user.pw_name)
                self.assertEqual(stat.S_IMODE(runtime.stat().st_mode), 0o700)
                self.assertEqual(runtime.stat().st_uid, uid)
                self.assertTrue((runtime / "bus").is_socket())
                broker = runtime / "finn/session.sock"
                self.assertEqual(request(user, broker, b"LOGOUT\n"), b"OK logging out")
                deadline = time.monotonic() + 8
                while MARKER.exists() or runtime.exists() or not active("finn-greeter"):
                    self.assertLess(time.monotonic(), deadline)
                    time.sleep(0.05)
                # A slow check from the last login must not outlive its desktop.
                health = subprocess.check_output([
                    "systemctl", "show", "-p", "ActiveState", "--value", "finn-boot-health.service"
                ], text=True)
                self.assertEqual(health.strip(), "inactive")


if __name__ == "__main__":
    unittest.main()
