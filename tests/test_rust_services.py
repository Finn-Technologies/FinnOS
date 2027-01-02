import os
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch


ops = runpy.run_path(str(Path(__file__).resolve().parents[1] / "tools/finn-rust-services"))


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
