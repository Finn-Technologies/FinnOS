"""End-to-end tests for first-boot OOBE provisioning helper (tools/finn-oobe-apply)."""

import os
import stat
import subprocess
import tempfile
import unittest


ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
HELPER = os.path.join(ROOT, "tools", "finn-oobe-apply")


class OobeApplyHelperTest(unittest.TestCase):

    def test_help_and_incomplete_records_never_provision(self):
        self.assertNotEqual(os.geteuid(), 0, "Test roots require an unprivileged account")
        valid = "username=ada\npassword=test=only\n"
        for args, data, status in [
            (["--help"], valid, 0), (["-h"], "", 0), (["--unknown"], valid, 2),
            ([], "", 1), ([], "username=ada\n", 1), ([], "password=test\n", 1),
            ([], "username=ada\npassword=\n", 1), ([], valid + "username=bob\n", 1),
            ([], valid + "password=test\n", 1), ([], valid + "bad line\n", 1),
        ]:
            with self.subTest(args=args, data=data), tempfile.TemporaryDirectory() as tmp:
                result = subprocess.run([HELPER, *args], input=data, text=True,
                                        env=dict(os.environ, FINN_OOBE_TEST_ROOT=tmp),
                                        capture_output=True, timeout=5)
                self.assertEqual(result.returncode, status, result.stderr)
                self.assertNotIn("test=only", result.stderr + result.stdout)
                self.assertEqual(os.listdir(tmp), [])

    def test_first_boot_keeps_turkish_q_console_and_xkb_names_separate(self):
        self.assertNotEqual(os.geteuid(), 0, "Test roots require an unprivileged account")
        with tempfile.TemporaryDirectory() as tmp:
            os.makedirs(os.path.join(tmp, "etc"))
            console = os.path.join(tmp, "etc", "vconsole.conf")
            with open(console, "w", encoding="utf-8") as f:
                f.write("KEYMAP=trq\n")
            res = subprocess.run(
                [HELPER], input="kb_layout=tr\nusername=ada\npassword=test=only\n", text=True,
                env=dict(os.environ, FINN_OOBE_TEST_ROOT=tmp), capture_output=True,
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            with open(console, encoding="utf-8") as f:
                self.assertEqual(f.read(), "KEYMAP=trq\n")
            with open(os.path.join(tmp, "var", "lib", "finn", "settings"), encoding="utf-8") as f:
                self.assertIn("kb_layout=tr\n", f.readlines())

    def test_helper_exists_and_is_executable(self):
        self.assertTrue(os.path.isfile(HELPER))
        self.assertTrue(os.stat(HELPER).st_mode & stat.S_IXUSR)

    def test_applies_settings_writes_marker_and_retires_sudoers_once(self):
        with tempfile.TemporaryDirectory() as tmp:
            os.makedirs(os.path.join(tmp, "etc", "sudoers.d"), exist_ok=True)
            os.makedirs(os.path.join(tmp, "etc", "polkit-1", "rules.d"), exist_ok=True)
            with open(os.path.join(tmp, "etc", "locale.gen"), "w", encoding="utf-8") as f:
                f.write("# en_US.UTF-8 UTF-8\n# de_DE.UTF-8 UTF-8\n")
            sudoers_file = os.path.join(tmp, "etc", "sudoers.d", "finn-oobe")
            with open(sudoers_file, "w", encoding="utf-8") as f:
                f.write("finn ALL=(root) NOPASSWD: /usr/local/libexec/finn-oobe-apply\n")

            env = os.environ.copy()
            env["FINN_OOBE_TEST_ROOT"] = tmp
            payload = (
                "locale=de_DE.UTF-8\n"
                "region=DE\n"
                "timezone=Europe/Berlin\n"
                "kb_layout=de\n"
                "kb_variant=nodeadkeys\n"
                "hostname=berlin-ws\n"
                "username=ada\n"
                "full_name=Ada Lovelace\n"
                "password=s3cr3tPass!\n"
                "dark=1\n"
                "screen_zoom_enabled=1\n"
                "avatar_color=indigo\n"
            )
            res = subprocess.run(
                [HELPER],
                input=payload,
                text=True,
                env=env,
                capture_output=True,
                check=False,
            )
            self.assertEqual(res.returncode, 0, res.stderr)

            with open(os.path.join(tmp, "etc", "locale.conf"), "r", encoding="utf-8") as f:
                self.assertEqual(f.read().strip(), "LANG=de_DE.UTF-8")
            with open(os.path.join(tmp, "etc", "hostname"), "r", encoding="utf-8") as f:
                self.assertEqual(f.read().strip(), "berlin-ws")
            with open(os.path.join(tmp, "etc", "hosts"), "r", encoding="utf-8") as f:
                self.assertIn("berlin-ws.localdomain berlin-ws", f.read())
            with open(os.path.join(tmp, "etc", "vconsole.conf"), "r", encoding="utf-8") as f:
                self.assertEqual(f.read().strip(), "KEYMAP=de")
            self.assertEqual(
                os.readlink(os.path.join(tmp, "etc", "localtime")),
                "/usr/share/zoneinfo/Europe/Berlin",
            )
            with open(os.path.join(tmp, "var", "lib", "finn", "settings"), "r", encoding="utf-8") as f:
                settings_txt = f.read()
                self.assertIn("kb_layout=de\n", settings_txt)
                self.assertIn("kb_variant=nodeadkeys\n", settings_txt)
                self.assertIn("dark=1\n", settings_txt)
                self.assertIn("screen_zoom_enabled=1\n", settings_txt)
                self.assertIn("avatar_color=indigo\n", settings_txt)

            self.assertTrue(os.path.isfile(os.path.join(tmp, "var", "lib", "finn", "oobe_complete")))
            self.assertFalse(os.path.exists(sudoers_file))
            wheel_file = os.path.join(tmp, "etc", "sudoers.d", "10-wheel")
            self.assertTrue(os.path.isfile(wheel_file))
            with open(wheel_file, "r", encoding="utf-8") as f:
                self.assertEqual(f.read(), "%wheel ALL=(ALL:ALL) ALL\n")
            self.assertEqual(stat.S_IMODE(os.stat(wheel_file).st_mode), 0o440)

            # Second invocation MUST be rejected once oobe_complete exists.
            second = subprocess.run(
                [HELPER],
                input=payload,
                text=True,
                env=env,
                capture_output=True,
                check=False,
            )
            self.assertNotEqual(second.returncode, 0)
            self.assertIn("already complete", second.stderr)

    def test_rejects_invalid_hostname_timezone_or_username(self):
        for bad_line in (
            "hostname=Bad_Host!\n",
            "timezone=../../etc/passwd\n",
            "username=root\n",
            "username=1bad\n",
        ):
            with self.subTest(bad_line=bad_line.strip()):
                with tempfile.TemporaryDirectory() as tmp:
                    env = os.environ.copy()
                    env["FINN_OOBE_TEST_ROOT"] = tmp
                    res = subprocess.run(
                        [HELPER],
                        input=bad_line,
                        text=True,
                        env=env,
                        capture_output=True,
                        check=False,
                    )
                    self.assertNotEqual(res.returncode, 0)
                    self.assertFalse(
                        os.path.exists(os.path.join(tmp, "var", "lib", "finn", "oobe_complete"))
                    )

    def test_oobe_uses_sudo_probe_and_plain_complete_screen(self):
        with open(os.path.join(ROOT, "apps", "oobe", "main.cpp"), encoding="utf-8") as f:
            oobe_src = f.read()
        with open(os.path.join(ROOT, "apps", "recovery-mode", "main.cpp"), encoding="utf-8") as f:
            rec_src = f.read()
        # Never stat() /etc/sudoers.d/finn-oobe directly (fails on 0750 root:root /etc/sudoers.d).
        self.assertNotIn('QFileInfo::exists(QStringLiteral("/etc/sudoers.d/finn-oobe"))', oobe_src)
        self.assertIn('QStringLiteral("-l"), helper_path', oobe_src)
        self.assertIn("kSystemOobeCompletePath", oobe_src)
        # Spring/Slinky animation removed from both OOBE and Recovery Mode completion pages.
        self.assertNotIn("SlinkyWave", oobe_src)
        self.assertNotIn("SlinkyWave", rec_src)

    def test_setup_and_deploy_stage_oobe_sudoers(self):
        for rel in ("base/setup.sh", "vm/deploy.sh", "vm/finn-chroot.sh"):
            with open(os.path.join(ROOT, rel), encoding="utf-8") as f:
                text = f.read()
            self.assertIn("/etc/sudoers.d/finn-oobe", text, rel)
            self.assertIn("/usr/local/libexec/finn-oobe-apply", text, rel)
        with open(HELPER, encoding="utf-8") as f:
            helper_text = f.read()
        self.assertIn("/etc/sudoers.d/10-wheel", helper_text)
        # The session drop-in is the login service's to write; the helper only
        # invokes it, so the group and runtime-dir rules live in one place.
        self.assertNotIn("SupplementaryGroups=", helper_text)
        self.assertNotIn("user-runtime-dir@", helper_text)
        self.assertIn("finn-login-auth --login-user", helper_text)
        self.assertIn("finn-oobe-handoff", helper_text)
        self.assertIn("/var/lib/finn/primary_user", helper_text)

        with open(os.path.join(ROOT, "src", "shell", "core", "shell_corona.cpp"), encoding="utf-8") as f:
            corona_text = f.read()
        # The shell refreshes its session user after OOBE, but it no longer reads
        # the primary_user file: the lock screen belongs to the account that owns
        # the running session, and the handoff above restarts the session as the
        # provisioned user.
        self.assertIn("loadUsers();", corona_text)
        self.assertNotIn("kPrimaryUserPath", corona_text)

    def test_single_sudoers_policy(self):
        # Every installer and user-provisioning path agrees on /etc/sudoers.d/10-wheel.
        for rel in (
            "base/setup.sh",
            "vm/finn-chroot.sh",
            "vm/deploy.sh",
            "tools/finn-oobe-apply",
        ):
            with open(os.path.join(ROOT, rel), encoding="utf-8") as f:
                text = f.read()
            self.assertIn("/etc/sudoers.d/10-wheel", text, rel)
            self.assertIn("%wheel ALL=(ALL:ALL) ALL", text, rel)

        # Settings writes no sudoers rule itself: finn-accounts applies the
        # canonical rule, whose one definition lives in the shared module.
        with open(os.path.join(ROOT, "tools", "finn-accounts.cpp"), encoding="utf-8") as f:
            helper = f.read()
        self.assertIn("ensure_wheel_sudoers", helper)
        self.assertIn("10-wheel", helper)
        self.assertIn("canonical_wheel_sudoers", helper)
        with open(os.path.join(ROOT, "src", "system", "accounts.cpp"), encoding="utf-8") as f:
            accounts = f.read()
        self.assertIn("%wheel ALL=(ALL:ALL) ALL", accounts)
        self.assertIn("canonical_wheel_sudoers", accounts)

        # OOBE still refuses to create an administrator without a password; the
        # Settings path lets the helper generate one instead.
        with open(os.path.join(ROOT, "apps", "oobe", "main.cpp"), encoding="utf-8") as f:
            oobe_src = f.read()
        self.assertIn("if (pw1.isEmpty())", oobe_src)
        self.assertIn("Administrator accounts require a password", oobe_src)

    def test_oobe_transfers_homebrew_ownership_to_primary_user(self):
        with open(HELPER, encoding="utf-8") as f:
            helper_text = f.read()
        self.assertIn('chown -R "$USERNAME_VAL:$USER_GRP" /home/linuxbrew', helper_text)

        with tempfile.TemporaryDirectory() as tmp:
            os.makedirs(os.path.join(tmp, "home", "linuxbrew", ".linuxbrew"), exist_ok=True)
            env = os.environ.copy()
            env["FINN_OOBE_TEST_ROOT"] = tmp
            res = subprocess.run(
                [HELPER],
                input="hostname=workstation\nusername=ada\nfull_name=Ada\npassword=s3cr3tPass!\n",
                text=True,
                env=env,
                capture_output=True,
                check=False,
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            with open(os.path.join(tmp, "var", "lib", "finn", "provisioned_account"), encoding="utf-8") as f:
                rec = f.read()
            self.assertIn("homebrew_owner=ada\n", rec)


if __name__ == "__main__":
    unittest.main()
