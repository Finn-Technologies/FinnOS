"""Exercise the actual Lima setup and watcher without starting a VM."""

import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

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
                                capture_output=True, text=True, timeout=15)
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
