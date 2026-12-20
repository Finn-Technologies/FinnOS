"""Exercise the offline chroot's package setup without touching host trust."""

from pathlib import Path
import subprocess
import tempfile
import unittest


SCRIPT = (Path(__file__).resolve().parents[1] / "vm/finn-chroot.sh").read_text()
KEYRING = SCRIPT[SCRIPT.index("initialize_package_keys() ("):SCRIPT.index('\n: "${ROOTUUID')]


class InstalledKeyringTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.ring = Path(tmp.name) / "pacman" / "gnupg"

    def run_setup(self, fail=""):
        commands = r"""
set -euo pipefail
pacman-key() {
    test "$1" = --gpgdir && test "$2" = "$target" || exit 90
    echo "$3"
    if [ "$3" = "$failure" ]; then return 2; fi
    case "$3" in
        --init) mkdir -p "$target"; echo test > "$target/trustdb.gpg" ;;
        --populate)
            test -s "$target/trustdb.gpg"
            if [ "$failure" != empty ]; then echo keys > "$target/pubring.gpg"; fi ;;
        *) exit 91 ;;
    esac
}
gpgconf() {
    test "$*" = "--homedir $target --kill all"
    echo stopped
}
target=$1
failure=$2
"""
        return subprocess.run(["bash", "-c", commands + KEYRING + '\ninitialize_package_keys "$target"',
                               "test", self.ring, fail], text=True, capture_output=True)

    def test_bootstrap_without_live_keys_and_keep_existing_trust(self):
        result = self.run_setup()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout.splitlines(), ["--init", "--populate", "stopped"])
        public = self.ring / "pubring.gpg"
        public.write_text("existing school trust")
        again = self.run_setup()
        self.assertEqual(again.returncode, 0, again.stderr)
        self.assertEqual(again.stdout, "")
        self.assertEqual(public.read_text(), "existing school trust")

    def test_reject_missing_keys_or_initialization_failure(self):
        for failure in ("--init", "--populate", "empty"):
            with self.subTest(failure=failure):
                result = self.run_setup(failure)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("stopped", result.stdout)
                if failure == "--init":
                    self.assertNotIn("--populate", result.stdout)

    def test_refuse_redirected_keyring(self):
        self.ring.parent.mkdir()
        self.ring.symlink_to(self.ring.parent)
        result = self.run_setup()
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertFalse((self.ring.parent / "pubring.gpg").exists())

    def test_offline_configuration_only(self):
        base = SCRIPT[SCRIPT.index('if [ "$REPAIR_ONLY" != 1 ]'):SCRIPT.index('    step "accounts"')]
        self.assertIn('if [ "$OFFLINE" = 1 ]; then\n        step "package keyring"\n'
                      '        initialize_package_keys /etc/pacman.d/gnupg\n'
                      '        enable_base_mirrors /etc/pacman.d/mirrorlist\n    fi', base)


class InstalledMirrorsTest(unittest.TestCase):
    template = """## Worldwide
#Server = http://plain.example.test/$repo/os/$arch
#Server = https://one.example.test/$repo/os/$arch
#Server = https://two.example.test/path/$repo/os/$arch
#Server = https://unused.example.test/$repo/os/$arch

## Local
#Server = https://local.example.test/$repo/os/$arch
"""

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.file = Path(tmp.name) / "mirrorlist"
        self.file.write_text(self.template)

    def configure(self, state="unmodified", offline="1", reinstall="0", arch="x86_64"):
        script = r"""
set -euo pipefail
pacman() {
    test "$*" = "--color never -Qii pacman-mirrorlist" && test "$LC_ALL" = C || exit 90
    test "$state" != unknown || return 1
    printf 'Backup Files    : %s [%s]\n' "$target" "$state"
}
target=$1 state=$2 OFFLINE=$3 REINSTALL=$4 CHROOT_ARCH=$5
"""
        subprocess.run(["bash", "-c", script + KEYRING + '\nenable_base_mirrors "$target"',
                        "test", self.file, state, offline, reinstall, arch], check=True, capture_output=True)
        self.assertFalse(list(self.file.parent.glob("mirrorlist.*")))

    def test_select_two_shipped_https_servers_only_once(self):
        self.configure()
        expected = self.template.replace("#Server = https", "Server = https", 2)
        self.assertEqual(self.file.read_text(), expected)
        self.assertEqual(self.file.stat().st_mode & 0o777, 0o644)
        self.configure()
        self.assertEqual(self.file.read_text(), expected)

    def test_leave_other_installations_and_local_policy_alone(self):
        for options in ({"state": "modified"}, {"state": "unknown"}, {"offline": "0"},
                        {"arch": "aarch64"}, {"reinstall": "1"}):
            with self.subTest(options=options):
                self.configure(**options)
                self.assertEqual(self.file.read_text(), self.template)
        for text in (" Server = https://site.example.test/$repo/os/$arch\n" + self.template,
                     self.template.replace("Worldwide", "Regional"), "# No servers\n"):
            self.file.write_text(text)
            self.configure()
            self.assertEqual(self.file.read_text(), text)

    def test_missing_and_redirected_lists(self):
        self.file.unlink()
        self.configure()
        self.assertFalse(self.file.exists())
        target = self.file.parent / "private"
        target.write_text(self.template)
        self.file.symlink_to(target)
        self.configure()
        self.assertTrue(self.file.is_symlink())
        self.assertEqual(target.read_text(), self.template)
