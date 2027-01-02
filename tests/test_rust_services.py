import os
from pathlib import Path
import runpy
import subprocess
import tempfile
import unittest
from unittest.mock import patch


ops = runpy.run_path(str(Path(__file__).resolve().parents[1] / "tools/finn-rust-services"))


class ImageBuild(unittest.TestCase):
    def test_native_selection_and_failed_build(self):
        source = (Path(__file__).resolve().parents[1] / "base/mkfinniso").read_text()
        start = source.index('case "${FINN_IMAGE_SERVICES:-rust}"')
        block = source[start:source.index("esac", start) + 4]
        script = """
set -eu
src_copy=/build
dest=/stage
ARCH=aarch64
say() { :; }
die() { exit 2; }
cargo() { echo "$*"; return "$build"; }
python3() { echo "$*"; }
""" + block
        for mode, build, status in (("", 0, 0), ("classic", 0, 0), ("bad", 0, 2), ("rust", 1, 1)):
            with self.subTest(mode=mode, build=build):
                result = subprocess.run(["bash", "-c", script], text=True, capture_output=True,
                                        env={"FINN_IMAGE_SERVICES": mode, "build": str(build)})
                self.assertEqual(result.returncode, status, result.stderr)
                if mode in ("classic", "bad"):
                    self.assertEqual(result.stdout, "")
                else:
                    self.assertIn("--bin finn-login-auth --bin finn-session-rs", result.stdout)
                    self.assertEqual("stage-image --root /stage" in result.stdout, build == 0)


class ServiceDeployment(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        root = Path(tmp.name)
        targets = {}
        self.original = {}
        for name in ("login", "broker", "setup"):
            path = root / name
            path.write_bytes(b"original")
            path.chmod(0o755)
            self.original[path] = path.stat().st_ino
            release = root / (name + "-release")
            release.write_bytes(b"\x7fELF\x02\x01" + bytes(12) + b"\xb7\x00")
            targets[path] = release
        self.d = ops["Deployment"](targets)
        self.path = next(iter(targets))
        # Exercise file checks as the owner of the temporary directory.
        mocks = [patch.dict(ops["trusted"].__globals__, ROOT_UID=os.geteuid()),
                 patch("platform.machine", return_value="aarch64")]
        for mock in mocks:
            mock.start()
            self.addCleanup(mock.stop)

    def restored(self):
        self.d.restore()
        self.d.retire()
        self.assertFalse(self.d.store.exists())
        for path, inode in self.original.items():
            self.assertFalse(path.is_symlink())
            self.assertEqual(path.stat().st_ino, inode)
            self.assertEqual(path.read_bytes(), b"original")

    def test_roundtrip(self):
        self.d.stage()
        self.d.activate()
        self.assertEqual(self.d.verify(), "rust")
        for path, release in self.d.targets.items():
            self.assertEqual(path.read_bytes(), release.read_bytes())
        with self.assertRaises(RuntimeError):
            self.d.stage()
        self.restored()

    def test_native_image_survives_copy_and_rollback(self):
        import shutil
        root = self.path.parent.resolve() / "image"
        targets = {Path("/libexec/login"): self.d.targets[self.path],
                   Path("/bin/broker"): self.d.targets[self.path]}
        for path in targets:
            dest = root / path.relative_to("/")
            dest.parent.mkdir(parents=True)
            dest.write_bytes(b"classic")
            dest.chmod(0o755)
        ops["image"](root, targets)
        installed = root.parent / "disk"
        shutil.copytree(root, installed, symlinks=True)
        shutil.rmtree(root)
        deployment = ops["Deployment"]({installed / path.relative_to("/"): binary
                                        for path, binary in targets.items()})
        self.assertTrue((deployment.store / "image").is_file())
        self.assertEqual(deployment.verify(), "rust")
        for path, binary in deployment.targets.items():
            self.assertFalse(path.readlink().is_absolute())
            self.assertEqual(path.read_bytes(), binary.read_bytes())
        deployment.restore()
        deployment.retire()
        for path in deployment.targets:
            self.assertEqual(path.read_bytes(), b"classic")
            self.assertFalse(path.is_symlink())

    def test_image_refuses_host_root(self):
        with self.assertRaises(RuntimeError):
            ops["image"](Path("/"), {})

    def test_image_refuses_parent_link(self):
        root = self.path.parent.resolve() / "stage"
        root.mkdir()
        (root / "bin").symlink_to(self.path.parent)
        with self.assertRaisesRegex(RuntimeError, "symlink in staging path"):
            ops["image"](root, {Path("/bin/login"): self.d.targets[self.path]})
        self.assertFalse(self.d.store.exists())

    def test_legacy_absolute_links_still_roll_back(self):
        self.d.stage()
        self.d.activate()
        for path in self.d.targets:
            ops["link"](self.d.current / path.name, path)
        self.assertEqual(self.d.verify(), "rust")
        self.restored()

    def test_interrupted_before_switch(self):
        self.d.stage()
        ops["link"](self.d.current / self.path.name, self.path)
        self.assertEqual(self.path.read_bytes(), b"original")
        self.restored()

    def test_corrupt_release_allows_recovery(self):
        self.d.stage()
        self.d.activate()
        self.path.write_bytes(b"broken")
        with self.assertRaises(RuntimeError):
            self.d.verify()
        self.restored()

    def test_corrupt_backup_refused(self):
        self.d.stage()
        self.d.activate()
        (self.d.store / "original" / self.path.name).write_bytes(b"changed")
        with self.assertRaises(RuntimeError):
            self.d.restore()
        self.assertEqual(self.d.current.readlink(), Path("rust"))

    def test_unrelated_link_preserved(self):
        self.d.stage()
        self.d.activate()
        ops["link"]("foreign", self.path)
        with self.assertRaises(RuntimeError):
            self.d.restore()
        self.assertEqual(self.path.readlink(), Path("foreign"))

    def test_bad_release_leaves_originals(self):
        self.d.targets[self.path].write_bytes(b"invalid")
        with self.assertRaises(RuntimeError):
            self.d.stage()
        self.assertFalse(self.d.store.exists())
        self.assertEqual(self.path.stat().st_ino, self.original[self.path])
