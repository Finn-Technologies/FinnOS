"""The VPN helper: listing, activation, import and its dry run."""

import os
import pathlib
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
HELPER = ROOT / "tools/finn-vpn"


FAKE_NMCLI = """#!/bin/sh
printf '%s\\n' "$*" >> "$FAKE_LOG"
case "$*" in
  *"connection show"*)
    printf 'Wired:802-3-ethernet:yes\\n'
    printf 'Home VPN:vpn:yes\\n'
    printf 'wg0:wireguard:no\\n'
    printf 'Odd\\\\:Name:vpn:no\\n'
    ;;
esac
exit 0
"""


def read(path):
    return path.read_text(encoding="utf-8")


class FakeNmcli:
    def __init__(self):
        self.dir = tempfile.TemporaryDirectory()
        self.path = pathlib.Path(self.dir.name)
        self.bin = self.path / "nmcli"
        self.log = self.path / "argv.log"
        self.bin.write_text(FAKE_NMCLI, encoding="utf-8")
        self.bin.chmod(0o755)

    def env(self):
        env = os.environ.copy()
        env["NMCLI"] = str(self.bin)
        env["FAKE_LOG"] = str(self.log)
        return env

    def calls(self):
        if not self.log.exists():
            return []
        return self.log.read_text(encoding="utf-8").splitlines()

    def close(self):
        self.dir.cleanup()


class HelperTest(unittest.TestCase):
    def setUp(self):
        self.fake = FakeNmcli()
        self.addCleanup(self.fake.close)

    def run_helper(self, *args):
        return subprocess.run([str(HELPER), *args], text=True,
                              capture_output=True, check=False,
                              env=self.fake.env())

    def test_helper_is_executable_and_parses(self):
        self.assertTrue(os.access(HELPER, os.X_OK))
        run = subprocess.run(["bash", "-n", str(HELPER)], text=True,
                             capture_output=True, check=False)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("SPDX-License-Identifier: MIT", read(HELPER))

    def test_help_lists_every_command(self):
        run = self.run_helper("--help")
        self.assertEqual(run.returncode, 0, run.stderr)
        for command in ("list", "up NAME", "down NAME", "import FILE", "--dry-run"):
            self.assertIn(command, run.stdout)

    def test_list_prints_only_vpn_profiles_sorted(self):
        run = self.run_helper("list")
        self.assertEqual(run.returncode, 0, run.stderr)
        lines = run.stdout.splitlines()
        self.assertEqual(lines, [
            "Home VPN\tvpn\tyes",
            "Odd:Name\tvpn\tno",
            "wg0\twireguard\tno",
        ])
        self.assertNotIn("Wired", run.stdout)
        # A name with a colon is unescaped, the output stays tab separated.
        self.assertIn("Odd:Name\t", run.stdout)

    def test_up_and_down_use_the_profile_name(self):
        self.assertEqual(self.run_helper("up", "Home VPN").returncode, 0)
        self.assertEqual(self.run_helper("down", "wg0").returncode, 0)
        calls = self.fake.calls()
        self.assertEqual(calls[0], "connection up id Home VPN")
        self.assertEqual(calls[1], "connection down id wg0")

    def test_import_uses_the_wireguard_type(self):
        profile = self.fake.path / "corp.conf"
        profile.write_text("[Interface]\nPrivateKey = x\n", encoding="utf-8")
        run = self.run_helper("import", str(profile))
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(
            self.fake.calls()[0],
            "connection import type wireguard file %s" % profile,
        )

    def test_dry_run_never_calls_nmcli(self):
        run = self.run_helper("up", "Home VPN", "--dry-run")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("nmcli", run.stdout)
        self.assertIn("connection up id Home", run.stdout)
        # %q quoting keeps the space inside one argument.
        self.assertIn("Home\\ VPN", run.stdout)
        self.assertEqual(self.fake.calls(), [])

        run = self.run_helper("list", "--dry-run")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("connection show", run.stdout)
        self.assertEqual(self.fake.calls(), [])

    def test_dry_run_still_validates(self):
        profile = self.fake.path / "missing.conf"
        run = self.run_helper("import", str(profile), "--dry-run")
        self.assertEqual(run.returncode, 2)
        self.assertIn("not found", run.stderr)

    def test_empty_names_and_bad_files_are_rejected(self):
        self.assertEqual(self.run_helper("up", "").returncode, 2)
        self.assertEqual(self.run_helper("down", "   ").returncode, 2)
        bad = self.fake.path / "profile.txt"
        bad.write_text("x", encoding="utf-8")
        self.assertEqual(self.run_helper("import", str(bad)).returncode, 2)
        directory = self.fake.path / "dir.conf"
        directory.mkdir()
        self.assertEqual(self.run_helper("import", str(directory)).returncode, 2)

    def test_control_characters_are_rejected(self):
        run = self.run_helper("up", "bad\nname")
        self.assertEqual(run.returncode, 2)
        self.assertIn("control", run.stderr)

    def test_unknown_command_and_missing_nmcli(self):
        self.assertEqual(self.run_helper("frobnicate").returncode, 2)
        self.assertEqual(self.run_helper().returncode, 2)

        env = self.fake.env()
        env["NMCLI"] = str(self.fake.path / "absent")
        run = subprocess.run([str(HELPER), "list"], text=True,
                             capture_output=True, check=False, env=env)
        self.assertEqual(run.returncode, 3)
        self.assertIn("nmcli", run.stderr)


if __name__ == "__main__":
    unittest.main()
