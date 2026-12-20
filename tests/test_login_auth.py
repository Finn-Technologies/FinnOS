"""Wiring tests for the login service, the greeter, and the PAM stack.

Task 2 proves the policy in C++; these assert the image that carries it: two
units and their live mirrors, the greeter account on every install path, and a
PAM stack with no way in that skips the password. Nothing here needs a display,
PAM, or a root session.
"""

import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class LoginUnitTest(unittest.TestCase):
    def unit(self, name):
        return (ROOT / "base" / name).read_text()

    def test_service_is_a_root_unit_outside_bin(self):
        unit = self.unit("finn-login-auth.service")
        self.assertIn("ExecStart=/usr/local/libexec/finn-login-auth", unit)
        self.assertIn("User=root", unit)
        self.assertIn("Restart=on-failure", unit)
        self.assertNotIn("ListenStream", unit)          # binds in-process, not socket-activated
        self.assertNotIn("Network", unit)

    def test_greeter_runs_as_its_own_account(self):
        unit = self.unit("finn-greeter.service")
        for line in ("User=greeter", "Group=greeter", "SupplementaryGroups=finn",
                     "WAYLAND_DISPLAY=/run/finn/wayland-0",
                     "ExecCondition=/usr/local/libexec/finn-login-auth --may-start-greeter",
                     "ExecStart=/usr/local/bin/finn-greeter",
                     "Alias=display-manager.service"):
            self.assertIn(line, unit)

    def test_session_units_refuse_to_start_without_a_login(self):
        for name in ("finn-session.service", "finn-shell.service", "finn-wallpaper.service"):
            unit = self.unit(name)
            self.assertIn("--may-start-session", unit, name)
            self.assertNotIn("user@1000.service", unit, name)
            self.assertIn("10-login-user.conf", unit, name)
        # The shell never pulls a uid-1000 runtime dir or manager; the other two
        # only keep the runtime-dir unit that creates the pre-OOBE directory.
        self.assertNotIn("user-runtime-dir@1000.service", self.unit("finn-shell.service"))

    def test_logind_session_tracks_the_broker_without_adopting_apps(self):
        broker = self.unit("finn-session.service").splitlines()
        self.assertIn("Wants=finn-user-runtime.service", broker)
        self.assertFalse(any(line.startswith("PAMName=") for line in broker))
        runtime = self.unit("finn-user-runtime.service").splitlines()
        for line in ("BindsTo=finn-session.service", "Before=finn-session.service",
                     "PartOf=finn-session.service", "ConditionPathExists=/run/finn/login-user",
                     "ConditionPathExists=/etc/systemd/system/finn-user-runtime.service.d/10-login-user.conf",
                     "PAMName=system-login", "Environment=XDG_SESSION_CLASS=background",
                     "NoNewPrivileges=yes", "ExecStart=/usr/bin/sleep infinity"):
            self.assertIn(line, runtime)
        self.assertNotIn("[Install]", runtime)
        self.assertNotIn("User=root", runtime)

    def test_login_writes_and_removes_the_runtime_account_with_the_broker(self):
        source = (ROOT / "tools/finn-login-auth.cpp").read_text()
        self.assertIn('kUserRuntimeBaseUnit = "finn-user-runtime"', source)
        units = source.split("kDropinServices[]", 1)[1].split("};", 1)[0]
        for name in ("kSessionBaseUnit", "kUserRuntimeBaseUnit", "kShellBaseUnit", "kWallpaperBaseUnit"):
            self.assertIn(name, units)
        for function in ("bool write_login_files(", "void remove_login_files("):
            body = source.split(function, 1)[1].split("\n}", 1)[0]
            self.assertIn(" : kDropinServices)", body)

    def test_runtime_is_shipped_on_every_install_path(self):
        name = "finn-user-runtime.service"
        for script in ("base/setup.sh", "vm/deploy.sh", "vm/finn-chroot.sh"):
            self.assertIn(f"/etc/systemd/system/{name}", (ROOT / script).read_text(), script)
        self.assertIn(f'"{name}:etc/systemd/system/{name}"', (ROOT / "base/mkfinniso").read_text())

    def test_pam_stack_refuses_empty_passwords(self):
        pam = (ROOT / "base/airootfs/etc/pam.d/finn-login-auth").read_text()
        for line in ("auth      required  pam_unix.so",
                     "account   required  pam_unix.so",
                     "password  required  pam_unix.so"):
            self.assertIn(line, pam)
        for forbidden in ("nullok", "pam_systemd", "pam_env", "pam_exec", "pam_rootok"):
            self.assertNotIn(forbidden, pam)

    def test_greeter_account_exists_on_every_path(self):
        sysusers = (ROOT / "base/airootfs/usr/lib/sysusers.d/finn.conf").read_text()
        for line in ("g greeter -", "u greeter", "m greeter finn"):
            self.assertIn(line, sysusers)
        for rel in ("base/setup.sh", "vm/deploy.sh", "vm/finn-chroot.sh"):
            text = (ROOT / rel).read_text()
            self.assertIn("useradd -r", text, rel)
            self.assertIn("finn-login-auth", text, rel)
            self.assertIn("finn-greeter", text, rel)

    def test_shell_keeps_its_order_on_the_broker(self):
        shell = self.unit("finn-shell.service")
        self.assertIn("After=finn-comp.service finn-session.service", shell)
        self.assertIn("Wants=finn-comp.service finn-session.service", shell)
        for name in ("finn-session.service", "finn-shell.service", "finn-wallpaper.service"):
            self.assertNotIn("user@1000.service", self.unit(name), name)

    def test_installed_machine_gets_both_units(self):
        chroot = (ROOT / "vm/finn-chroot.sh").read_text()
        for unit in ("finn-login-auth.service", "finn-greeter.service"):
            self.assertIn(f"get /etc/systemd/system/{unit} base/{unit}", chroot)
        self.assertIn("/etc/pam.d/finn-login-auth", chroot)
        self.assertIn("graphical.target.wants/$unit.service", chroot)
        for name in ("finn-login-auth", "finn-greeter"):
            self.assertIn(name, chroot)

    def test_deploy_does_not_restart_a_skipped_session(self):
        deploy = (ROOT / "vm/deploy.sh").read_text()
        self.assertIn("/run/finn/login-user", deploy)
        self.assertIn("finn-greeter", deploy)

    def test_setup_keeps_the_graphical_gate_separate(self):
        setup = (ROOT / "base/setup.sh").read_text()
        gate = setup[setup.index('missing=""'):setup.index("if [ -z \"$missing\" ]")]
        self.assertIn("finn-comp", gate)
        # The session units' ExecCondition is this binary: without it they are
        # enabled and silently skipped, so it belongs in the gate. The greeter
        # does not — it draws nothing until OOBE has run, and its own enable is
        # gated on its own binary below.
        self.assertIn("finn-login-auth", gate)
        self.assertNotIn("finn-greeter", gate)
        # The two new enables are gated on their own binaries.
        self.assertIn("-x /usr/local/libexec/finn-login-auth", setup)
        self.assertIn("-x /usr/local/bin/finn-greeter", setup)

    def test_no_password_reaches_argv_or_a_log(self):
        source = (ROOT / "tools/finn-login-auth.cpp").read_text()
        self.assertNotIn('"--password"', source)
        self.assertIn("SO_PEERCRED", source)
        # AF_UNIX permissions belong to the path: both calls must be on the
        # socket path and must happen before listen().
        self.assertIn("chmod(paths_.socket", source)
        self.assertIn("lchown(paths_.socket", source)
        self.assertLess(source.index("chmod(paths_.socket"), source.index("listen("))
        self.assertLess(source.index("lchown(paths_.socket"), source.index("listen("))

    def test_the_disc_check_carries_both_units(self):
        iso = (ROOT / "base/mkfinniso").read_text()
        for unit in ("finn-login-auth.service", "finn-greeter.service"):
            self.assertIn(
                f'"{unit}:etc/systemd/system/{unit}"', iso,
                f"{unit} is not in mkfinniso's drift list")
        self.assertIn("^g[[:space:]]+greeter", iso)

    def test_every_package_list_names_pam(self):
        for name in ("packages.x86_64", "packages.aarch64", "packages.x86", "packages.arm"):
            text = (ROOT / "base" / name).read_text()
            self.assertIn("pam", text.splitlines(), name)


class LoginUnitEnableTest(unittest.TestCase):
    """The installers all run `systemctl enable` on these two units, and a unit
    with no [Install] section exits 0 while creating nothing — the offline
    install then aborts on the missing graphical.target.wants link. Enabling
    into a throwaway root is what proves the units can actually be enabled."""

    @unittest.skipUnless(shutil.which("systemctl"), "systemctl is not installed here")
    def test_both_units_enable_for_graphical_target(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            units = root / "etc/systemd/system"
            units.mkdir(parents=True)
            for name in ("finn-login-auth.service", "finn-greeter.service"):
                shutil.copy2(ROOT / "base" / name, units / name)
            result = subprocess.run(
                ["systemctl", f"--root={root}", "enable",
                 "finn-login-auth.service", "finn-greeter.service"],
                capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            for name in ("finn-login-auth", "finn-greeter"):
                link = units / "graphical.target.wants" / f"{name}.service"
                # lexists, not exists: the symlink's target is /etc/... in the
                # throwaway root and does not resolve on this host.
                self.assertTrue(os.path.lexists(link),
                                f"{name} was not enabled for graphical.target")


class SettingsLogoutTest(unittest.TestCase):
    """Signing out is a session action, not an account edit: every account may
    do it, and the lock screen still offers no switcher."""

    def test_settings_logs_out_through_the_broker(self):
        header = (ROOT / "apps/settings/settings_controller.hpp").read_text()
        source = (ROOT / "apps/settings/settings_controller.cpp").read_text()
        page = (ROOT / "apps/settings/ui/AccountsPage.qml").read_text()
        self.assertIn("Q_INVOKABLE void logOut();", header)
        self.assertIn("client.logout", source)
        self.assertIn("SettingsCtrl.logOut()", page)
        lock = (ROOT / "src/shell/ui/common/LockScreenOverlay.qml").read_text()
        self.assertNotIn("Switch user", lock)
        self.assertNotIn("logOut", lock)

    def test_logout_strings_are_in_the_catalog(self):
        catalog = json.loads((ROOT / "src/ui/i18n/tr.json").read_text())
        for key in ("Log out…", "Log out of %1?"):
            self.assertIn(key, catalog)


if __name__ == "__main__":
    unittest.main()
