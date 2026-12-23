"""Exercise the actual Lima setup and watcher without starting a VM."""

import os
import shutil
import subprocess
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
        # Only the unprivileged archive transfer runs. Parse the other remote
        # commands so quoting errors fail even without an SSH server.
        script(self.work / "ssh", r"""
[[ "$1" = test-guest ]]
printf '%s\n' "$2" >> "$CALLS"
bash -n -c "$2"
case "$2" in
    'test "$(id -u)" -eq 0') [[ "${ROOT_LOGIN:-0}" = 1 ]] ;;
    *db.lck*) [[ "$2" = 'test ! -e /var/lib/pacman/db.lck' && ! -e "$HOME/db.lck" ]] ;;
    'mkdir -p '*tar*) cd "$HOME"; bash -ec "$2" ;;
    'bash -e -o pipefail -s') bash -n ;;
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
