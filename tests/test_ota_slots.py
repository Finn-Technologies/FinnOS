"""Regression tests for the two on-disk update backends."""

from __future__ import annotations

import argparse
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

SRC = str(Path(__file__).resolve().parents[1] / "src/ota")
if SRC not in sys.path:
    sys.path.insert(0, SRC)

from finn_ota import backend, cli
from finn_ota.config import OtaConfig


class SlotFixture(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.work = Path(tmp.name)
        self.a, self.b = self.work / "slot-a", self.work / "slot-b"
        self.a.write_bytes(b"system A")
        self.b.write_bytes(b"system B")
        self.image = self.work / "new"
        self.image.write_bytes(b"update")
        self.cmdline = self.work / "cmdline"
        self.cmdline.write_text("root=PARTLABEL=FINNOS_A rw finn.slot=a console=tty0")
        self.boot = self.work / "boot"
        self.entries = self.boot / "loader/entries"
        self.entries.mkdir(parents=True)
        self.entry_a = self.entries / "finnos-a.conf"
        self.entry_a.write_text("title FinnOS (A)\nlinux /finnos/a/vmlinuz\n"
                                "initrd /finnos/a/initramfs.img\n"
                                "options root=PARTLABEL=FINNOS_A rw finn.slot=a console=tty0\n")
        self.kernel = self.boot / "finnos/a/vmlinuz"
        self.kernel.parent.mkdir(parents=True)
        self.kernel.write_bytes(b"kernel")
        self.initrd = self.kernel.with_name("initramfs.img")
        self.initrd.write_bytes(b"initrd")
        self.version = self.work / "version"
        self.version.write_text("0.2.0\n")
        self.state = self.work / "state"
        self.config = OtaConfig(state_dir=str(self.state), version_path=str(self.version))
        options = {
            "boot_dir": str(self.boot), "cmdline_path": str(self.cmdline),
            "slot_a": str(self.a), "slot_b": str(self.b), "version_path": str(self.version),
        }
        self.efi = backend.SystemdBootBackend(**options, state_dir=str(self.state), bootctl_bin="true")
        self.grub = backend.GrubBootBackend(**options, grub_editenv_bin=str(self.work / "missing"))


class UpdateTargetTest(SlotFixture):
    def check_refused_before_download(self, writer, tries=None):
        with patch.object(cli, "_do_download") as download, self.assertRaises(cli.PolicyError):
            cli._do_apply(self.config, writer, argparse.Namespace(tries=tries))
        download.assert_not_called()

    def test_pending_update_and_running_trial_keep_both_slots(self):
        for writer in (self.efi, self.grub):
            with self.subTest(backend=writer.name):
                self.cmdline.write_text("rw finn.slot=a")
                writer.stage_image("b", str(self.image), "0.3.0")
                writer.mark_bootable_once("b", version="0.3.0")
                for running, target in (("a", "b"), ("b", "a")):
                    self.cmdline.write_text(f"rw finn.slot={running}")
                    self.check_refused_before_download(writer)
                    with self.assertRaises(backend.BackendError):
                        writer.stage_image(target, str(self.version), "0.4.0")
                self.assertEqual(self.a.read_bytes(), b"system A")
                self.assertEqual(self.b.read_bytes(), b"update")

    def test_staging_refuses_slots_that_alias_one_another(self):
        self.b.unlink()
        os.link(self.a, self.b)
        for writer in (self.efi, self.grub):
            with self.subTest(backend=writer.name), self.assertRaises(backend.BackendError):
                writer.stage_image("b", str(self.image), "0.3.0")
        self.assertEqual(self.a.read_bytes(), b"system A")
        self.assertTrue(self.b.samefile(self.a))

    def test_invalid_boot_budget_fails_before_download(self):
        for writer, tries in ((self.efi, 0), (self.grub, -1), (self.grub, 4)):
            with self.subTest(backend=writer.name, tries=tries):
                self.check_refused_before_download(writer, tries)
                with self.assertRaises(backend.BackendError):
                    writer.mark_bootable_once("b", tries=tries)

    def test_last_running_attempt_can_commit_but_the_next_stable_boot_can_update(self):
        (self.entries / "finnos-b+0-3.conf").write_text("title FinnOS (B)\n")
        self.cmdline.write_text("rw finn.slot=b")
        self.assertEqual(self.efi.get_status().pending_slot, "b")
        self.assertFalse(self.efi.get_status().slot_committed)
        self.cmdline.write_text("rw finn.slot=a")
        self.assertIsNone(self.efi.get_status().pending_slot)
        self.efi.stage_image("b", str(self.image), "0.4.0")
        self.assertEqual(self.b.read_bytes(), b"update")
