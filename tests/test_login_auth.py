"""Wiring tests for the login service, the greeter, and the PAM stack.

Task 2 proves the policy in C++; these assert the image that carries it: two
units and their live mirrors, the greeter account on every install path, and a
PAM stack with no way in that skips the password. Nothing here needs a display,
PAM, or a root session.
"""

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
        self.assertNotIn("finn-login-auth", gate)
        self.assertNotIn("finn-greeter", gate)
        # The two new enables are gated on their own binaries.
        self.assertIn("-x /usr/local/libexec/finn-login-auth", setup)
        self.assertIn("-x /usr/local/bin/finn-greeter", setup)

    def test_no_password_reaches_argv_or_a_log(self):
        source = (ROOT / "tools/finn-login-auth.cpp").read_text()
        self.assertNotIn('"--password"', source)
        self.assertIn("SO_PEERCRED", source)
        self.assertIn("fchmod", source)
        self.assertLess(source.index("fchmod"), source.index("listen("))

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


if __name__ == "__main__":
    unittest.main()
