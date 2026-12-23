"""Exercise the actual Lima setup and watcher without starting a VM."""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

VM = Path(__file__).resolve().parents[1] / "vm"


def script(path, body):
    path.write_text("#!/bin/bash\nset -eu\n" + body)
    path.chmod(0o755)


class DevVmTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        work = Path(temp.name)
        self.root = work / "checkout"
        vm = self.root / "vm"
        vm.mkdir(parents=True)
        for name in ("dev.sh", "dev-watch.sh", "lima-setup.sh"):
            shutil.copy2(VM / name, vm)
        self.log = work / "deployments"
        self.env = dict(os.environ, PATH=f"{work}:{os.environ['PATH']}",
                        FINN_LIMA_NAME="preview", FINN_HOST="stale-host",
                        FINN_SSH_OPTS="-F stale-config", LOG=str(self.log))
        script(work / "qemu-system-aarch64", "exit 1")
        script(work / "limactl", """
case "$*" in
    'list -q') echo preview ;;
    'list --format {{.Status}} preview') echo Running ;;
    'list --format {{.Dir}} preview') echo /test/preview ;;
    'shell --workdir / preview sudo bash -c '*) exit 0 ;;
    *) echo "Unexpected limactl arguments: $*" >&2; exit 1 ;;
esac
""")
        # Bound the polling loop without depending on scheduler timing.
        script(work / "sleep", """
count=$(cat "$LOG.polls" 2>/dev/null || echo 0)
echo $((count + 1)) > "$LOG.polls"
if [ "$count" -ge 8 ]; then exit 77; fi
""")
        script(vm / "deploy.sh", """
echo "$FINN_HOST $FINN_SSH_OPTS $(cat source)" >> "$LOG"
case "$(cat source)" in
    first) echo second > source ;;
    second) echo third > source; exit 1 ;;
esac
""")
        (self.root / "source").write_text("first\n")

    def assert_deployments(self, *edits):
        result = subprocess.run(["vm/dev.sh"], cwd=self.root, env=self.env,
                                check=False, capture_output=True, text=True, timeout=15)
        self.assertEqual(result.returncode, 77, result.stderr)
        self.assertEqual(self.log.read_text().splitlines(), [
            f"lima-preview -F /test/preview/ssh.config {edit}"
            for edit in edits
        ])

    def test_watch_keeps_target_and_edits_during_success_and_failure(self):
        self.assert_deployments("first", "second", "third")

    def test_failed_first_build_still_picks_up_the_fix(self):
        (self.root / "source").write_text("second\n")
        self.assert_deployments("second", "third")

    def test_one_shot_still_exits_after_one_deploy(self):
        subprocess.run(["vm/lima-setup.sh"], cwd=self.root, env=self.env,
                       check=True, capture_output=True, timeout=15)
        self.assertEqual(self.log.read_text(), "lima-preview -F /test/preview/ssh.config first\n")


class DeployTest(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.work = Path(temp.name)
        self.root = self.work / "source tree"
        (self.root / "vm").mkdir(parents=True)
        shutil.copy2(VM / "deploy.sh", self.root / "vm")
        self.home = self.work / "guest"
        self.home.mkdir()
        self.calls = self.work / "calls"
        self.env = {k: v for k, v in os.environ.items() if not k.startswith("FINN_")}
        self.env.update(PATH=f"{self.work}:{os.environ['PATH']}", HOME=str(self.home),
                        FINN_HOST="test-guest", CALLS=str(self.calls))
        # Capture the restart script for a separate process with a stub PATH.
        # Only the unprivileged archive transfer runs during this SSH mock.
        script(self.work / "ssh", r"""
[[ "$1" = test-guest ]]
printf '%s\n' "$2" >> "$CALLS"
bash -n -c "$2"
case "$2" in
    'test "$(id -u)" -eq 0') [[ "${ROOT_LOGIN:-0}" = 1 ]] ;;
    *db.lck*) [[ "$2" = 'test ! -e /var/lib/pacman/db.lck' && ! -e "$HOME/db.lck" ]] ;;
    'mkdir -p '*tar*) cd "$HOME"; bash -ec "$2" ;;
    'bash -e -o pipefail -s') bash -n ;;
    *'-- provision '*) cat > "$HOME/user"; bash -n "$HOME/user" ;;
    *'make install'*) printf '%s\n' "$2" > "$HOME/install" ;;
    *'bash -se -o pipefail') cat > "$HOME/restart"; bash -n "$HOME/restart" ;;
esac
""")

    def deploy(self, *args, **env):
        return subprocess.run(["vm/deploy.sh", *args], cwd=self.root, env={**self.env, **env},
                              check=False, capture_output=True, text=True, timeout=15)

    def test_busy_package_manager_stops_deploy_before_sync(self):
        lock = self.home / "db.lck"
        lock.write_text("owner\n")
        result = self.deploy()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("db.lck", result.stderr)
        self.assertEqual(lock.read_text(), "owner\n")
        self.assertNotIn("rm -f /var/lib/pacman/db.lck", self.calls.read_text())
        self.assertFalse((self.home / "finnos").exists())

    def test_misspelled_no_restart_never_touches_the_guest(self):
        result = self.deploy("--no-restar")
        self.assertEqual(result.returncode, 2)
        self.assertFalse(self.calls.exists())

    def test_required_units_and_local_state_survive_redeployment(self):
        result = self.deploy("--no-restart", FINN_SKIP_HOMEBREW="1")
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = self.calls.read_text()
        self.assertIn("bash -se -o pipefail -- provision 1", calls)
        self.assertIn("systemctl enable finn-login-auth finn-greeter finn-recovery", calls)
        self.assertIn("/etc/systemd/system/finn-recovery.service", calls)
        self.assertIn("if [ ! -f /var/lib/finn/installed ]", (self.home / "install").read_text())
        self.assertNotIn("chgrp -R finn /usr/share/finn /var/lib/finn", calls)
        user = (self.home / "user").read_text()
        self.assertNotIn("rm -f /etc/sudoers.d/", user)
        self.assertNotIn("passwd -d", user)
        self.assertIn("useradd -m -g finn", user)
        self.assertIn("runuser -u finn -- flatpak", user)

    @unittest.skipUnless(sys.platform == "linux" and shutil.which("visudo"), "requires guest sudo tools")
    def test_guest_policy_staging_validates_and_preserves_overrides(self):
        result = self.deploy("--no-restart")
        self.assertEqual(result.returncode, 0, result.stderr)
        user = (self.home / "user").read_text()
        policy = user.split("install -d -m755 /etc/sudoers.d", 1)[0]
        for line in user.splitlines():
            if line.strip().startswith("install_rule "):
                policy += line.strip().replace("/etc/sudoers.d/", '"$HOME"/') + "\n"
        rule = self.home / "finn-display"
        override = self.home / "10-wheel"
        override.write_text("# existing rule\n")
        for _ in range(2):
            subprocess.run(["bash", "-eo", "pipefail", "-c", policy], check=True, cwd=self.home, env=self.env)
            self.assertEqual(rule.stat().st_mode & 0o777, 0o440)
            self.assertEqual(rule.read_text(),
                             "%finn ALL=(root) NOPASSWD: /usr/local/bin/finn-display --commit-reported\n")
            self.assertEqual(override.read_text(), "# existing rule\n")
            subprocess.run(["visudo", "-cf", rule], check=True, capture_output=True)

    def restart(self, *, login="", provisioned=True, inactive="", failed_start=False, root=False):
        result = self.deploy(ROOT_LOGIN=str(int(root)))
        self.assertEqual(result.returncode, 0, result.stderr)
        code = (self.home / "restart").read_text()
        code = code.replace("/run/finn/login-user", '"$HOME/login"')
        code = code.replace("/var/lib/finn/", '"$HOME"/')
        (self.home / "primary_user").write_text("owner\n")
        if login:
            (self.home / "login").write_text(login)
        if provisioned:
            (self.home / "oobe_complete").touch()
        commands = self.home / "bin"
        commands.mkdir()
        script(commands / "id", 'case "$*" in *guest) echo 1007 ;; *owner) echo 1001 ;; *) exit 1 ;; esac')
        script(commands / "cat", 'while IFS= read -r line; do echo "$line"; done < "$1"')
        script(commands / "runuser", 'echo "as $*"')
        for name in ("cut", "sleep", "journalctl", "getent"):
            script(commands / name, "exit 0")
        script(commands / "systemctl", """
echo "$*"
case "$1" in
    start) [[ "$FAIL_START" = 0 ]] ;;
    is-active) [[ "$#" = 3 && "$2" = --quiet && "$3" != "$INACTIVE" ]] ;;
esac
""")
        return subprocess.run(["/bin/bash", "-se", "-o", "pipefail"], input=code,
                              env={"PATH": str(commands), "HOME": str(self.home), "INACTIVE": inactive,
                                   "FAIL_START": str(int(failed_start))}, text=True, check=False,
                              timeout=10, capture_output=True)

    def test_signed_in_restart_uses_the_login_account_and_retains_its_broker(self):
        result = self.restart(login="guest\n1007\n", root=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("as -u guest -- env XDG_RUNTIME_DIR=/run/user/1007", result.stdout)
        self.assertLess(result.stdout.index("restart finn-session"), result.stdout.index("restart finn-login-auth"))
        self.assertNotIn("restart finn-comp", result.stdout)
        self.assertNotIn("finn-greeter", result.stdout)

    def test_stale_login_marker_stops_before_service_changes(self):
        result = self.restart(login="guest\n1001\n")
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("start seatd", result.stdout)

    def test_greeter_failure_is_visible_when_the_compositor_is_active(self):
        result = self.restart(inactive="finn-greeter")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("finn-greeter", result.stderr)
        self.assertIn("is-active --quiet finn-comp", result.stdout)
        self.assertNotIn("restart finn-session", result.stdout)
        self.assertLess(result.stdout.index("stop finn-greeter"), result.stdout.index("restart finn-comp"))

    def test_provisioning_checks_the_desktop_without_the_greeter(self):
        result = self.restart(provisioned=False)
        self.assertEqual(result.returncode, 0, result.stderr)
        for name in ("seatd", "finn-comp", "finn-session", "finn-shell", "finn-wallpaper", "finn-login-auth"):
            self.assertIn(f"is-active --quiet {name}", result.stdout)
        self.assertNotIn("is-active --quiet finn-greeter", result.stdout)
        self.assertNotIn("restart finn-greeter", result.stdout)
        self.assertLess(result.stdout.index("stop finn-greeter"), result.stdout.index("restart finn-comp"))

    def test_seat_start_failure_cannot_be_masked_by_optional_audio(self):
        result = self.restart(failed_start=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("restart finn-comp", result.stdout)

    def test_deploy_streams_sources_only_and_quotes_guest_paths(self):
        keep = ("file with spaces", "tests/unit/test_new.cpp", "rust/tools/src/main.rs")
        skip = (".captures/old", "tests/unit/test_new", "tests/unit/test_new.dSYM/metadata",
                "src/boot/old.efi", "src/boot/object.obj", "rust/target/compiler",
                "tests/__pycache__/cached.pyc", "build/cache", "dist/old.iso")
        for name in keep + skip:
            path = self.root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(name)
        (self.root / "alias").symlink_to(keep[0])
        result = self.deploy("--no-restart", FINN_REMOTE="~/project's sources")
        self.assertEqual(result.returncode, 0, result.stderr)
        target = self.home / "project's sources"
        self.assertTrue((target / "alias").is_symlink())
        for name in keep:
            self.assertEqual((target / name).read_text(), name)
        for name in skip:
            self.assertFalse((target / name).exists(), name)
        self.assertNotIn("systemctl restart finn-session", self.calls.read_text())

    @unittest.skipUnless(shutil.which("git"), "requires git")
    def test_git_transfer_respects_local_excludes_and_unstaged_removals(self):
        self.env = {k: v for k, v in self.env.items() if not k.startswith("GIT_")}
        for name in ("deleted.cpp", "README.md", "vm/deploy.sh"):
            (self.root / name).touch()
        for args in (["init", "-q"], ["add", "."]):
            subprocess.run(["git", *args], cwd=self.root, env=self.env, check=True)
        (self.root / "deleted.cpp").unlink()
        (self.root / "README.md").write_text("tracked\n")
        (self.root / ".git/info/exclude").write_text("samples/\n")
        (self.root / "samples").mkdir()
        for name in ("samples/large", "draft.md", ".env.local", "new code.cpp"):
            (self.root / name).write_text(name)
        result = self.deploy("--no-restart")
        self.assertEqual(result.returncode, 0, result.stderr)
        target = self.home / "finnos"
        self.assertEqual((target / "README.md").read_text(), "tracked\n")
        self.assertEqual((target / "new code.cpp").read_text(), "new code.cpp")
        for name in ("deleted.cpp", ".git", "samples", "draft.md", ".env.local"):
            self.assertFalse((target / name).exists(), name)
