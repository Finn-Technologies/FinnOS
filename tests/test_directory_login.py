"""Directory login policy checks. No live directory or PAM edits are needed."""

import importlib.util
from pathlib import Path
import pwd
import shutil
import stat
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[1]
spec = importlib.util.spec_from_file_location("enrollment", ROOT / "vm/finn-directory.py")
directory = importlib.util.module_from_spec(spec)
spec.loader.exec_module(directory)
RECORD = "lisa:*:24001:24010:Lisa:/home/lisa:/bin/bash"
USER = pwd.struct_passwd(("lisa", "*", 24001, 24010, "Lisa", "/home/lisa", "/bin/bash"))


class DirectoryLoginTest(unittest.TestCase):
    @unittest.skipUnless(shutil.which("c++"), "requires a C++20 compiler")
    def test_broker_policy(self):
        with tempfile.TemporaryDirectory() as tmp:
            probe = Path(tmp) / "policy"
            subprocess.run(["c++", "-std=c++20", "-Wall", "-Wextra", "-Werror", "-Isrc",
                            "tests/directory_login/policy.cpp", "src/system/accounts.cpp",
                            "-o", probe], cwd=ROOT, check=True)
            subprocess.run([probe], check=True)

    def test_directory_pam_is_separate(self):
        active = [line.split() for line in directory.STACK.read_text().splitlines()
                  if line and not line.startswith("#")]
        self.assertEqual(active, [
            ["auth", "required", "pam_sss.so"], ["account", "required", "pam_sss.so"],
            ["password", "required", "pam_deny.so"], ["session", "required", "pam_deny.so"],
        ])
        self.assertNotIn("pam_sss", (ROOT / "base/airootfs/etc/pam.d/finn-login-auth").read_text())

    def test_bad_names_and_rosters_need_no_provider(self):
        with patch.object(subprocess, "run", side_effect=AssertionError):
            for bad in ("root", "greeter", "nobody", "finn", "../lisa", "-d", "x:y", "ä", "a" * 33):
                with self.assertRaises(directory.EnrollmentError, msg=bad):
                    directory.identity(bad)
            for names in ([], ["a", "a"], [f"u{i}" for i in range(129)]):
                with self.assertRaises(directory.EnrollmentError):
                    directory.plan(names)

    def test_provider_and_nss_must_agree(self):
        result = SimpleNamespace(returncode=0, stdout=RECORD + "\n")
        with patch.object(subprocess, "run", return_value=result) as getent, \
                patch.object(pwd, "getpwnam", return_value=USER), \
                patch.object(pwd, "getpwuid", return_value=USER) as reverse, \
                patch.object(directory.os, "access", return_value=True):
            self.assertEqual(directory.identity("lisa"), USER)
            self.assertEqual(getent.call_args.args[0], ["getent", "-s", "sss", "passwd", "lisa"])
            for old, new in (("lisa:", "different:"), ("24001", "4"), ("24010", "0"),
                             ("/home/lisa", "/home/other"), ("/bin/bash", "/bin/false")):
                result.stdout = RECORD.replace(old, new)
                with self.assertRaises(directory.EnrollmentError):
                    directory.identity("lisa")
            result.stdout = RECORD
            reverse.return_value = SimpleNamespace(pw_name="different")
            with self.assertRaises(directory.EnrollmentError):
                directory.identity("lisa")

    def test_local_collision_or_unsafe_home(self):
        with patch.object(directory, "identity", return_value=USER), \
                patch.object(Path, "read_text") as database, patch.object(Path, "lstat") as meta:
            for bad in (["lisa:x:1000:1000", ""], ["different:x:24001:1000", ""],
                        ["", "group:x:24010:lisa"]):
                database.side_effect = bad
                with self.assertRaisesRegex(directory.EnrollmentError, "conflicting"):
                    directory.plan(["lisa"], True)
            database.side_effect = None
            database.return_value = ""
            for mode, uid in ((stat.S_IFLNK | 0o700, 24001), (stat.S_IFDIR | 0o750, 24001),
                              (stat.S_IFDIR | 0o700, 24002)):
                meta.return_value = SimpleNamespace(st_mode=mode, st_uid=uid)
                with self.assertRaisesRegex(directory.EnrollmentError, "private"):
                    directory.plan(["lisa"], True)
            meta.side_effect = FileNotFoundError()
            with self.assertRaisesRegex(directory.EnrollmentError, "missing home"):
                directory.plan(["lisa"])
            self.assertEqual(directory.plan(["lisa"], True), (
                directory.HEADER + b"lisa:24001:24010\n", [USER]))
            meta.side_effect = None
            meta.return_value = SimpleNamespace(st_mode=stat.S_IFDIR | 0o700, st_uid=24001)
            self.assertEqual(directory.plan(["lisa"], False, True), (
                directory.HEADER + b"lisa:24001:24010\nEnvironment=FINN_DIRECTORY_KCM=1\n", []))

    def test_enrollment_keeps_unmanaged_files_and_rolls_back(self):
        with tempfile.TemporaryDirectory() as tmp:
            dropin, pam = Path(tmp) / "login.conf", Path(tmp) / "pam"
            old = directory.HEADER + b"lisa:24001:24010\n"
            stack = directory.STACK.read_bytes()
            with patch.object(directory, "DROPIN", dropin), patch.object(directory, "PAM", pam), \
                    patch.object(Path, "exists", return_value=False), patch.object(subprocess, "run"), \
                    patch.object(directory, "current") as current, \
                    patch.object(directory, "reload_login") as reload_login:
                current.side_effect = [b"custom", None, stack]
                with self.assertRaises(directory.EnrollmentError):
                    directory.apply(old, [])
                reload_login.assert_not_called()
                current.side_effect = [old, stack, stack]
                reload_login.side_effect = [subprocess.CalledProcessError(1, "restart"), None]
                with self.assertRaises(subprocess.CalledProcessError):
                    directory.apply(directory.HEADER + b"mark:24002:24010\n", [])
                self.assertEqual(dropin.read_bytes(), old)
                self.assertEqual(pam.read_bytes(), stack)
                self.assertEqual(reload_login.call_count, 2)


if __name__ == "__main__":
    unittest.main()
