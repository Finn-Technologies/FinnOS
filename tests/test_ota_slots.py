"""Regression tests for the two on-disk update backends."""

from __future__ import annotations

import argparse
import io
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

SRC = str(Path(__file__).resolve().parents[1] / "src/ota")
if SRC not in sys.path:
    sys.path.insert(0, SRC)

from finn_ota import backend, cli, delta, slot
from finn_ota.config import OtaConfig


class SlotImageTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.work = Path(tmp.name)
        self.tree = self.work / "root"
        self.kernel = self.work / "kernel"
        self.kernel.write_bytes(b"target kernel")
        self.config = self.work / "config"
        self.config.write_text("HOOKS=(base block filesystems)")
        for path in ("usr/local/bin/finn-update", "usr/share/finn/version", "usr/lib/modules/new/modules.dep"):
            self.add(path)

    def add(self, relative):
        path = self.tree / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("live")
        return path

    def test_build_removes_live_boot_paths_and_preserves_restricted_modes(self):
        live = [
            "boot/initramfs-linux.img", "root/.bash_profile", "root/.zprofile", "usr/local/bin/finn-install",
            "etc/systemd/system/getty@tty1.service.d/autologin.conf",
            "etc/systemd/system/serial-getty@ttyS0.service.d/autologin.conf",
            "etc/systemd/system/serial-getty@ttyAMA0.service.d/autologin.conf",
            "etc/systemd/system/multi-user.target.wants/pacman-init.service",
            "etc/mkinitcpio.conf.d/archiso.conf", "etc/machine-id", "tmp/.leftover",
        ]
        for relative in live:
            self.add(relative)
        shadow = self.add("etc/shadow")
        shadow.chmod(0o400)
        self.add("etc/mkinitcpio.conf")
        slot.prepare_image(self.tree, self.kernel, self.config)
        for relative in live:
            self.assertFalse(os.path.lexists(self.tree / relative), relative)
        self.assertEqual(shadow.stat().st_mode & 0o777, 0o400)
        self.assertEqual((self.tree / "boot/vmlinuz-linux").read_bytes(), self.kernel.read_bytes())
        self.assertEqual((self.tree / "etc/mkinitcpio.conf").read_bytes(), self.config.read_bytes())

    def test_build_rejects_ambiguous_modules_and_links_out_of_tree(self):
        extra = self.add("usr/lib/modules/old/modules.dep")
        with self.assertRaisesRegex(ValueError, "kernel module"):
            slot.prepare_image(self.tree, self.kernel, self.config)
        extra.unlink()
        (self.tree / "etc").symlink_to(self.work)
        with self.assertRaisesRegex(ValueError, "unsafe directory"):
            slot.prepare_image(self.tree, self.kernel, self.config)
        self.assertFalse((self.work / "mkinitcpio.conf").exists())

    def test_builder_rejects_aliased_input_and_output_before_extraction(self):
        script = Path(SRC).parents[1] / "ota/build-slot-image"
        iso = self.work / "base.iso"
        iso.write_bytes(b"installation image")
        out = self.work / "target.img"
        out.with_suffix(".img.zst").symlink_to(iso)
        for destination in (iso, out, self.tree):
            run = subprocess.run(["bash", str(script), str(iso), str(destination)], check=False,
                                 env={**os.environ, "FINN_SLOT_COMPRESS": "1"}, capture_output=True)
            self.assertNotEqual(run.returncode, 0)
            self.assertIn(b"unsafe slot output", run.stderr)
            self.assertEqual(iso.read_bytes(), b"installation image")

    @unittest.skipUnless(
        sys.platform == "linux" and os.geteuid() == 0 and all(shutil.which(t) for t in
        ("xorriso", "mksquashfs", "unsquashfs", "mkfs.ext4", "e2fsck", "zstd")),
        "image build requires root and the Linux ISO tools",
    )
    def test_compression_failure_preserves_previous_release(self):
        media = self.work / "disc/finn"
        root = media / "aarch64"
        kernel = media / "boot/aarch64"
        root.mkdir(parents=True)
        kernel.mkdir(parents=True)
        shutil.copyfile(self.kernel, kernel / "vmlinuz-linux")
        iso = self.work / "disc.iso"
        subprocess.run(["mksquashfs", self.tree, root / "airootfs.sfs", "-noappend", "-quiet"],
                       check=True, capture_output=True)
        subprocess.run(["xorriso", "-as", "mkisofs", "-R", "-o", iso, media.parent],
                       check=True, capture_output=True)
        previous = self.work / "release.img.zst"
        previous.write_bytes(b"verified")
        compressor = self.work / "zstd"
        compressor.write_text("#!/bin/sh\necho 'compression failed' >&2\nexit 13\n")
        compressor.chmod(0o755)
        build = ["bash", Path(SRC).parents[1] / "ota/build-slot-image", iso, self.work / "release.img"]
        env = {**os.environ, "FINN_SLOT_COMPRESS": "1", "FINN_SLOT_ZSTD_LEVEL": "1"}
        failed = subprocess.run(build, env={**env, "PATH": str(self.work) + ":" + env["PATH"]},
                                capture_output=True, check=False)
        self.assertEqual(failed.returncode, 13, failed.stderr)
        self.assertEqual(previous.read_bytes(), b"verified")
        self.assertFalse(list(self.work.glob(".finn-slot.*")))
        subprocess.run(build, env=env, check=True, capture_output=True)
        subprocess.run(["zstd", "-tq", previous], check=True, capture_output=True)
        self.assertFalse(list(self.work.glob(".finn-slot.*")))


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


class StagingTest(SlotFixture):
    def test_malformed_cache_and_two_overlapping_checks(self):
        self.state.mkdir()
        cache = self.state / "status_cache.json"
        cache.write_text("[]")
        self.assertEqual(cli._load_cache(self.state), {})
        other_writer = self.state / "status_cache.json.tmp"
        other_writer.write_text("incomplete")
        cli._save_cache(self.state, {"last_check": "complete"})
        self.assertEqual(other_writer.read_text(), "incomplete")
        self.assertEqual(cli._load_cache(self.state), {"last_check": "complete"})
        self.assertEqual(cache.stat().st_mode & 0o777, 0o644)

    def test_unpack_uses_private_space_on_verified_data_and_cleans_on_error(self):
        data = self.work / "data"
        data.mkdir()
        payload = {"artifact": {"uncompressed_size": 6 << 30}, "version": "0.3.0"}
        sizes = [Mock(free=3 << 30), Mock(free=7 << 30)]

        def unpack(_src, output, _meta, base_slot_path):
            self.assertEqual(base_slot_path, str(self.a))
            private = Path(output).parent
            self.assertEqual(private.parent, data)
            self.assertEqual(private.stat().st_mode & 0o777, 0o700)
            Path(output).write_bytes(b"partial")
            raise delta.DeltaError("truncated download")

        with (
            patch.object(cli, "_do_download", return_value=(payload, {}, "download")),
            patch.object(cli, "shared_data", return_value=data),
            patch.object(shutil, "disk_usage", side_effect=sizes),
            patch.object(cli, "materialise_slot_image", side_effect=unpack),
            self.assertRaisesRegex(delta.DeltaError, "truncated"),
        ):
            cli._do_apply(self.config, self.efi, argparse.Namespace(tries=1))
        self.assertEqual(list(data.iterdir()), [])
        self.assertEqual(self.b.read_bytes(), b"system B")

    def test_low_space_refuses_to_unpack_in_unmounted_data_directory(self):
        data = self.work / "data"
        data.mkdir()
        self.assertIsNone(slot.shared_data(data, self.a))
        with (
            patch.object(cli, "shared_data", return_value=None),
            patch.object(shutil, "disk_usage", return_value=Mock(free=3 << 30)),
            self.assertRaisesRegex(cli.PolicyError, "free space"),
        ):
            cli._staging_directory(self.config.state_dir, {"uncompressed_size": 6 << 30})

    def test_unpack_rejects_overrun_before_writing_a_chunk(self):
        out = str(self.work / "partial")
        with self.assertRaisesRegex(delta.DeltaError, "size"):
            delta._write_and_hash_stream(io.BytesIO(b"too long"), out, 2)
        self.assertEqual(Path(out).stat().st_size, 0)

    def test_another_writer_cannot_start_and_failure_releases_the_lock(self):
        with (
            cli._writer_lock(str(self.state)),
            self.assertRaisesRegex(cli.PolicyError, "in progress"),
            cli._writer_lock(str(self.state)),
        ):
            self.fail("accepted concurrent update")
        with cli._writer_lock(str(self.state)):
            self.assertTrue(self.state.is_dir())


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


class SlotWriterTest(SlotFixture):
    def test_missing_empty_or_special_files_leave_the_target_intact(self):
        empty = self.work / "empty"
        empty.touch()
        missing = self.work / "missing"
        for target, image in ((self.b, empty), (self.b, missing), (missing, self.image),
                              (self.b, self.b), (self.work, self.image)):
            with self.subTest(target=target.name, image=image.name), self.assertRaises(backend.BackendError):
                backend._write_slot_image(str(target), str(image))
        self.assertEqual(self.b.read_bytes(), b"system B")
        self.assertFalse(missing.exists())

    def test_file_backed_slots_replace_the_file_behind_the_configured_link(self):
        alias = self.work / "alias"
        alias.symlink_to(self.b.name)
        backend._write_slot_image(str(alias), str(self.image))
        self.assertTrue(alias.is_symlink())
        self.assertEqual(self.b.read_bytes(), self.image.read_bytes())

    def test_interrupted_file_write_keeps_old_slot_and_removes_temporary_data(self):
        before = set(self.work.iterdir())
        with patch.object(os, "fsync", side_effect=OSError("I/O failed")), self.assertRaises(backend.BackendError):
            backend._write_slot_image(str(self.b), str(self.image))
        self.assertEqual(self.b.read_bytes(), b"system B")
        self.assertEqual(set(self.work.iterdir()), before)

    def test_filesystem_tools_must_succeed_before_a_slot_can_boot(self):
        for operation, code in (("e2fsck", 4), ("e2fsck", 2), ("resize2fs", 1)):
            result = subprocess.CompletedProcess([operation], code, "failed")
            with (
                self.subTest(operation=operation, code=code),
                patch.object(subprocess, "run", return_value=result),
                self.assertRaisesRegex(backend.BackendError, operation),
            ):
                backend._check_slot_filesystem(str(self.b), operation)
