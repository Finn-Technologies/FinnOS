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
            "etc/sudoers.d/finn-oobe", "etc/sudoers.d/20-finn-dev",
            "etc/polkit-1/rules.d/49-finn-oobe.rules", "var/lib/systemd/linger/finn",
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


class InstalledStateTest(unittest.TestCase):
    old = "19dd2046-a502-4ddc-b4f1-01e37816cdf9"
    new = "b051d4ab-894f-42c6-881a-a5569fa98a75"

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.work = Path(tmp.name)
        self.live = self.work / "live"
        self.target = self.work / "target"
        self.table = (f"# /dev/vda3\nUUID={self.old}\t/ ext4 rw,lazytime 0 1\n"
                      "UUID=esp /boot vfat rw,fmask=0077 0 2\nUUID=data /data ext4 rw 0 2\n"
                      "//server/News /mnt/News cifs noauto,seal 0 0\n")
        self.put(self.live, "etc/fstab", self.table).chmod(0o600)
        self.put(self.live, "etc/machine-id", "unique")
        for root in (self.live, self.target):
            self.put(root, "etc/passwd", "root:x:0:0:root:/root:/bin/sh\n")
            self.put(root, "etc/group", "root:x:0:\n")
            self.put(root, "etc/shadow", "root:!:0:0:::::\n").chmod(0o400)
            self.put(root, "etc/gshadow", "root:!::\n").chmod(0o400)
        self.put(self.live, "etc/passwd", "root:x:0:0:root:/root:/bin/sh\nfinn:x:1000:1000::/home/finn:/bin/sh\n")

    def put(self, root, relative, value):
        path = root / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(value)
        return path

    def test_transfer_preserves_identity_mounts_and_enabled_units_without_old_software_or_cache(self):
        self.put(self.live, "etc/finn/smb/News.credentials", "private").chmod(0o600)
        self.put(self.live, "var/lib/finn/oobe_complete", "yes")
        self.put(self.live, "var/lib/finn/ota/downloads/cache", "old")
        service = "etc/systemd/system/finn-boot-health.service"
        self.put(self.live, service, "old")
        self.put(self.target, service, "new")
        link = "etc/systemd/system/finn-session.service.wants/finn-boot-health.service"
        (self.live / link).parent.mkdir()
        (self.live / link).symlink_to("../finn-boot-health.service")
        self.put(self.target, "etc/group", "root:x:0:\nnew-service:x:777:\n")
        self.assertFalse(slot.transfer_settings(self.live, self.target, self.new))
        self.assertEqual((self.target / "etc/fstab").read_text(), self.table.replace(self.old, self.new))
        self.assertEqual((self.target / "etc/fstab").stat().st_mode & 0o777, 0o600)
        self.assertEqual((self.target / "etc/finn/smb/News.credentials").stat().st_mode & 0o777, 0o600)
        self.assertEqual((self.target / "mnt/News").stat().st_mode & 0o777, 0o700)
        self.assertEqual((self.target / "etc/machine-id").read_text(), "unique")
        self.assertIn("finn:x:1000:", (self.target / "etc/passwd").read_text())
        self.assertIn("new-service:x:777:", (self.target / "etc/group").read_text())
        self.assertEqual((self.target / link).read_text(), "new")
        self.assertTrue((self.target / "var/lib/finn/oobe_complete").is_file())
        self.assertFalse((self.target / "var/lib/finn/ota").exists())
        self.assertEqual((self.live / "etc/fstab").read_text(), self.table)

    def test_old_health_check_runs_on_login_only_in_the_updated_slot(self):
        system = Path("etc/systemd/system")
        unit = "finn-boot-health.service"
        old = system / "graphical.target.wants" / unit
        new = system / "finn-session.service.wants" / unit
        self.put(self.live, system / unit, "[Install]\nWantedBy=graphical.target\n")
        updated = self.put(self.target, system / unit, "[Install]\nWantedBy=finn-session.service\n")
        (self.live / old).parent.mkdir()
        (self.live / old).symlink_to("/etc/systemd/system/" + unit)
        slot.transfer_settings(self.live, self.target, self.new)
        self.assertTrue((self.live / old).is_symlink())
        self.assertFalse((self.live / new).is_symlink())
        self.assertFalse((self.target / old).is_symlink())
        self.assertTrue((self.target / new).samefile(updated))

    def test_old_desktop_keeps_the_signed_display_rule_and_local_printer_preset(self):
        display = "etc/sudoers.d/finn-display"
        preset = "etc/systemd/system-preset/49-finn-managed.preset"
        rule = (Path(SRC).parents[1] / "tools/finn-display.sudoers").read_text()
        self.put(self.live, "usr/share/finn/version", "0.0.3\n")
        self.put(self.live, "etc/sudoers.d/10-wheel", "site policy\n")
        self.put(self.live, preset, "enable finn-setup-printers.service\n")
        self.put(self.target, "usr/local/share/finn/finn-display.sudoers", rule).chmod(0o644)
        self.put(self.target, "usr/local/bin/finn-display", "release binary").chmod(0o755)
        self.put(self.target, "etc/sudoers.d/finn-oobe", "first boot only")
        slot.transfer_settings(self.live, self.target, self.new)
        self.assertEqual((self.target / display).read_text(), rule)
        self.assertEqual((self.target / display).stat().st_mode & 0o777, 0o440)
        self.assertEqual((self.target / preset).read_text(), (self.live / preset).read_text())
        self.assertEqual((self.target / "etc/sudoers.d/10-wheel").read_text(), "site policy\n")
        self.assertFalse((self.live / display).exists())
        self.assertFalse((self.target / "etc/sudoers.d/finn-oobe").exists())

    def test_display_rule_respects_a_local_override_and_later_removal(self):
        display = "etc/sudoers.d/finn-display"
        version = self.put(self.live, "usr/share/finn/version", "0.0.3\n")
        policy = self.put(self.live, display, "# disabled by administrator\n")
        self.put(self.target, "usr/local/share/finn/finn-display.sudoers", "release rule")
        slot.transfer_settings(self.live, self.target, self.new)
        self.assertEqual((self.target / display).read_text(), policy.read_text())
        policy.unlink()
        self.put(self.live, "usr/local/share/finn/finn-display.sudoers", "previous release")
        slot.transfer_settings(self.live, self.target, self.new)
        self.assertFalse((self.target / display).exists())
        (self.live / "usr/local/share/finn/finn-display.sudoers").unlink()
        version.write_text("0.0.4\n")
        slot.transfer_settings(self.live, self.target, self.new)
        self.assertFalse((self.target / display).exists())

    def test_display_policy_migration_requires_the_matching_restricted_rule(self):
        self.put(self.live, "usr/share/finn/version", "0.0.2\n")
        self.put(self.live, "etc/sudoers.d/10-wheel", "site policy\n")
        self.put(self.target, "usr/local/share/finn/finn-display.sudoers", "unexpected rule\n")
        self.put(self.target, "usr/local/bin/finn-display", "release binary").chmod(0o755)
        with self.assertRaisesRegex(ValueError, "display policy"):
            slot.transfer_settings(self.live, self.target, self.new)
        self.assertFalse((self.live / "etc/sudoers.d/finn-display").exists())

    def test_disabled_or_masked_health_check_is_not_enabled_by_migration(self):
        unit = Path("etc/systemd/system/finn-boot-health.service")
        self.put(self.target, unit, "[Install]\nWantedBy=finn-session.service\n")
        self.put(self.live, unit, "[Install]\nWantedBy=graphical.target\n")
        new = self.target / unit.parent / "finn-session.service.wants" / unit.name
        slot.transfer_settings(self.live, self.target, self.new)
        self.assertFalse(new.is_symlink())
        old = self.live / unit.parent / "graphical.target.wants" / unit.name
        old.parent.mkdir()
        old.symlink_to("../" + unit.name)
        (self.live / unit).unlink()
        (self.live / unit).symlink_to("/dev/null")
        slot.transfer_settings(self.live, self.target, self.new)
        self.assertEqual(os.readlink(self.target / unit), "/dev/null")
        self.assertFalse(new.is_symlink())

    def test_shared_home_mount_survives_the_slot_change(self):
        home = "/data/home /home none bind,x-systemd.requires-mounts-for=/data 0 0\n"
        table, shared = slot.installed_fstab(self.table + home, self.new)
        self.assertTrue(shared)
        self.assertEqual(table, self.table.replace(self.old, self.new) + home)
        for broken in (self.table * 2, self.table.replace("/data", "/other"), self.table + home * 2):
            with self.assertRaises(ValueError):
                slot.installed_fstab(broken, self.new)

    def test_no_new_service_may_take_a_local_uid(self):
        self.put(self.target, "etc/passwd", "other:x:1000:1000::/var/lib/other:/bin/false\n")
        with self.assertRaisesRegex(ValueError, "conflicts"):
            slot.transfer_settings(self.live, self.target, self.new)

    def test_added_accounts_stay_separate_from_unterminated_local_records(self):
        entries = {
            "passwd": ("finn:x:1000:1000::/home/finn:/bin/sh", "print:x:976:976::/:/bin/false"),
            "group": ("finn:x:1000:student", "print:x:976:"),
            "shadow": ("finn:!:0:0:::::", "print:!:0:0:::::"),
            "gshadow": ("finn:!::student", "print:!::"),
        }
        for name, (local, added) in entries.items():
            for root, text in ((self.live, local), (self.target, added + "\n")):
                path = root / "etc" / name
                path.chmod(0o600)
                path.write_text(text)
        slot.transfer_settings(self.live, self.target, self.new)
        for name, (local, added) in entries.items():
            with self.subTest(name=name):
                self.assertEqual((self.target / "etc" / name).read_text(), local + "\n" + added + "\n")
                self.assertEqual((self.live / "etc" / name).read_text(), local)

    def test_live_hooks_and_failed_initramfs_are_rejected(self):
        self.put(self.target, "usr/lib/modules/release-two/modules.dep", "kernel")
        self.put(self.target, "boot/vmlinuz-linux", "kernel")
        old = self.put(self.target, "boot/initramfs-linux.img", "live image")
        config = self.put(self.target, "etc/mkinitcpio.conf", "HOOKS=(base archiso block)")
        with patch.object(subprocess, "run") as run:
            with self.assertRaisesRegex(ValueError, "live installer"):
                slot.rebuild_initramfs(self.target)
            run.assert_not_called()
            config.write_text("# no archiso\nHOOKS=(base block)")
            run.side_effect = [Mock(returncode=0), Mock(returncode=0), Mock(returncode=1)]
            with self.assertRaisesRegex(ValueError, "mkinitcpio"):
                slot.rebuild_initramfs(self.target)
            self.assertIn("release-two", run.call_args.args[0])
            self.assertFalse(old.exists())

    def test_legacy_home_is_published_only_after_complete_offline_copy(self):
        self.put(self.live, "home/finn/notes.txt", "last edit").chmod(0o640)
        data = self.live / "data"
        data.mkdir()
        self.put(self.target, "usr/local/bin/finn_ota/slot.py", "migration helper")
        slot.transfer_settings(self.live, self.target, self.new)
        slot._prepare_home(self.live.resolve(), self.target.resolve(), "a", self.old, False)
        self.assertFalse((data / "home").exists())
        self.assertIn("/data/home /home", (self.target / "etc/fstab").read_text())
        self.assertNotIn("/data/home", (self.live / "etc/fstab").read_text())
        fallback = self.live / "etc/systemd/system/local-fs.target.wants/home.mount"
        self.assertIn("ConditionPathExists=/data/home/.finn-home-ready", fallback.read_text())
        with patch.object(subprocess, "run", side_effect=OSError("full")), self.assertRaises(OSError):
            slot._copy_home(self.live, data, self.old)
        self.assertEqual(list(data.iterdir()), [])
        with patch.object(os, "sync"):
            slot._copy_home(self.live, data, self.old)
        shared = data / "home/finn/notes.txt"
        self.assertEqual(shared.read_text(), "last edit")
        self.assertEqual(shared.stat().st_mode & 0o777, 0o640)
        self.assertEqual((data / "home/.finn-home-ready").read_text().strip(), self.old)
        shared.write_text("later edit")
        with self.assertRaisesRegex(ValueError, "refusing to merge"):
            slot._copy_home(self.live, data, self.old)
        self.assertEqual(shared.read_text(), "later edit")
        self.assertEqual((self.live / "home/finn/notes.txt").read_text(), "last edit")

    def test_slot_kernel_pair_comes_from_new_root_and_requires_both_files(self):
        esp = self.work.resolve() / "esp"
        self.put(esp, "finnos/a/vmlinuz", "old")
        self.put(esp, "finnos/b/vmlinuz", "earlier")
        self.put(self.target, "boot/vmlinuz-linux", "new")
        with self.assertRaisesRegex(ValueError, "initramfs"):
            slot._publish_kernel(self.target.resolve(), esp, "b")
        self.assertEqual((esp / "finnos/b/vmlinuz").read_text(), "earlier")
        self.put(self.target, "boot/initramfs-linux.img", "new initrd")
        slot._publish_kernel(self.target.resolve(), esp, "b")
        self.assertEqual((esp / "finnos/a/vmlinuz").read_text(), "old")
        self.assertEqual((esp / "finnos/b/vmlinuz").read_text(), "new")
        self.assertEqual((esp / "finnos/b/initramfs.img").read_text(), "new initrd")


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
    def test_health_test_mode_cannot_confirm_real_slots(self):
        for writer in (self.efi, self.grub):
            with (
                self.subTest(backend=writer.name),
                patch.object(cli, "load_config", return_value=self.config),
                patch.object(cli, "select_backend", return_value=writer),
                patch.object(writer, "commit_booted_slot") as commit,
                patch("sys.stdout", new_callable=io.StringIO),
            ):
                result = cli.main(["health-check", "--skip-systemd", "--commit", "--json"])
                self.assertEqual(result, cli.EXIT_POLICY)
                commit.assert_not_called()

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


class GrubTrialTest(SlotFixture):
    def test_private_esp_status_follows_trial_expiry_or_confirmation(self):
        record = self.work / "public-status"
        with (
            patch.object(self.grub, "_public_record", return_value=record),
            patch.object(backend, "_boot_id", return_value="first") as boot_id,
        ):
            self.grub._write_grubenv_vars({"unrelated": "not-for-status"})
            self.grub.stage_image("b", str(self.image), "0.3.0")
            self.grub.mark_bootable_once("b")
            self.assertNotIn("unrelated", record.read_text())
            self.assertEqual(record.stat().st_mode & 0o777, 0o644)
            with (
                patch.object(self.grub, "_read_grubenv", side_effect=PermissionError),
                patch.object(os, "geteuid", return_value=1000),
            ):
                status = self.grub.get_status()
                self.assertEqual((status.pending_slot, status.tries_left), ("b", 3))
                boot_id.return_value = "second"
                self.cmdline.write_text("finn.slot=b finn.tries_left=2")
                status = self.grub.get_status()
                self.assertEqual((status.active_slot, status.pending_slot, status.tries_left), ("a", "b", 2))
                self.assertFalse(status.slot_committed)
                self.cmdline.write_text("finn.slot=b")
                self.assertIsNone(self.grub.get_status().tries_left)
                self.cmdline.write_text("finn.slot=a")
                self.assertIsNone(self.grub.get_status().pending_slot)
                self.assertIsNone(self.grub.get_status().slot_versions["b"])
            self.cmdline.write_text("finn.slot=b finn.tries_left=2")
            self.version.write_text("0.3.0")
            self.grub.commit_booted_slot()
            with (
                patch.object(self.grub, "_read_grubenv", side_effect=PermissionError),
                patch.object(os, "geteuid", return_value=1000) as uid,
            ):
                status = self.grub.get_status()
                self.assertIsNone(status.pending_slot)
                self.assertEqual(status.active_slot, "b")
                self.assertEqual(status.slot_versions, {"a": "0.2.0", "b": "0.3.0"})
                uid.return_value = 0
                with self.assertRaises(PermissionError):
                    self.grub.get_status()

    def test_bios_prefers_grub_even_when_disk_can_also_boot_uefi(self):
        with (
            patch.object(backend, "_loader_value", return_value=""),
            patch.object(Path, "is_dir", return_value=True),
            patch.object(Path, "glob", return_value=iter([self.entry_a])),
            patch.object(os.path, "isdir", return_value=False),
        ):
            self.assertIsInstance(backend.select_backend("auto", str(self.state)), backend.GrubBootBackend)
        self.assertIsInstance(backend.select_backend("auto", str(self.state), boot_dir=str(self.boot)),
                              backend.SystemdBootBackend)

    def test_staging_retires_the_old_version_only_when_writing_starts(self):
        self.grub._write_grubenv_vars({"finn_version_b": "0.1.0"})
        with self.assertRaises(backend.BackendError):
            self.grub.stage_image("b", str(self.work / "absent"), "0.3.0")
        self.assertEqual(self.grub.get_status().slot_versions["b"], "0.1.0")
        with patch.object(backend, "seed_slot_boot_files", return_value=False), self.assertRaises(backend.BackendError):
            self.grub.stage_image("b", str(self.image), "0.3.0")
        self.assertIsNone(self.grub.get_status().slot_versions["b"])
        with self.assertRaisesRegex(backend.BackendError, "no recorded version"):
            self.grub.rollback()

    def test_failed_menu_refresh_leaves_no_pending_boot(self):
        self.grub.stage_image("b", str(self.image), "0.3.0")
        self.grub.boot_dir = "/boot"
        with (
            patch.object(backend, "install_menu", return_value=False) as refresh,
            patch.object(backend, "boot_files_dir", side_effect=lambda _, s: str(self.boot / "finnos" / s)),
            self.assertRaisesRegex(backend.BackendError, "menu"),
        ):
            self.grub.mark_bootable_once("b")
        refresh.assert_called_once()
        self.assertIsNone(self.grub.get_status().pending_slot)

    def test_missing_installed_fallback_stops_before_retiring_grub_version(self):
        self.initrd.unlink()
        self.grub.boot_dir = "/boot"
        with (
            patch.object(self.grub, "_status_environment", return_value={"finn_active_slot": "a"}),
            patch.object(backend, "check_layout"),
            patch.object(backend, "boot_files_dir", side_effect=lambda _, s: str(self.boot / "finnos" / s)),
            patch.object(backend, "_write_slot_image") as image,
            patch.object(self.grub, "_write_grubenv_vars") as write,
            self.assertRaisesRegex(backend.BackendError, "initramfs"),
        ):
            self.grub.stage_image("b", str(self.image), "0.3.0")
        image.assert_not_called()
        write.assert_not_called()
        self.assertEqual(self.b.read_bytes(), b"system B")

    def test_absent_boot_files_and_invalid_counters_never_arm_a_slot(self):
        self.grub.stage_image("b", str(self.image), "0.3.0")
        (self.boot / "finnos/b/initramfs.img").write_bytes(b"")
        with self.assertRaisesRegex(backend.BackendError, "initramfs"):
            self.grub.mark_bootable_once("b")
        self.assertIsNone(self.grub.get_status().pending_slot)
        self.grub._write_grubenv_vars({"finn_pending_slot": "b", "finn_tries_left": "12"})
        with self.assertRaisesRegex(backend.BackendError, "boot count"):
            self.grub.get_status()

    def test_cancel_preserves_the_running_slot_and_rejects_a_stale_commit(self):
        self.grub.stage_image("b", str(self.image), "0.3.0")
        self.grub.mark_bootable_once("b")
        self.assertEqual(self.grub.get_status().slot_versions, {"a": "0.2.0", "b": "0.3.0"})
        with self.assertRaisesRegex(backend.BackendError, "trial slot"):
            self.grub.commit_booted_slot()
        with self.assertRaises(backend.BackendError):
            self.grub.mark_bootable_once("b")
        self.cmdline.write_text("finn.slot=b")
        self.assertEqual(self.grub.rollback(), "a")
        with self.assertRaises(backend.BackendError):
            self.grub.commit_booted_slot()
        self.cmdline.write_text("finn.slot=a")
        self.assertIsNone(self.grub.get_status().slot_versions["b"])
        self.assertFalse(self.grub._read_grubenv().get("finn_staged_version_b"))
        self.assertEqual(self.grub._read_grubenv()["finn_show_slots"], "0")

    def test_last_attempt_commits_and_keeps_the_previous_bootable_version(self):
        self.cmdline.write_text("finn.slot=a console=ttyS0,115200 console=tty0")
        self.grub.stage_image("b", str(self.image), "0.3.0")
        self.grub.mark_bootable_once("b", tries=1)
        self.assertEqual(self.grub._read_grubenv().get("finn_serial"), "ttyS0")
        self.grub._write_grubenv_vars({"finn_tries_left": "0"})
        self.cmdline.write_text("finn.slot=b")
        self.version.write_text("0.3.0\n")
        self.assertFalse(self.grub.get_status().slot_committed)
        self.assertEqual(self.grub.commit_booted_slot(), "b")
        self.assertEqual(self.grub.get_status().slot_versions, {"a": "0.2.0", "b": "0.3.0"})
        self.initrd.unlink()
        with self.assertRaisesRegex(backend.BackendError, "initramfs"):
            self.grub.rollback()
        self.assertEqual(self.grub.get_status().active_slot, "b")
        self.initrd.write_bytes(b"initrd")
        self.assertEqual(self.grub.rollback(), "a")


class TrialEntryTest(SlotFixture):
    def setUp(self):
        super().setUp()
        self.loader = self.boot / "loader/loader.conf"
        self.loader.write_text("default finnos-a.conf\ntimeout 3\neditor no\n")
        self.efi.stage_image("b", str(self.image), "0.3.0")
        self.pending = self.entries / "finnos-b+3.conf"

    def test_broken_fallback_preserves_previous_slot_and_loader(self):
        previous = self.entries / "finnos-b.conf"
        previous.write_text("title FinnOS (B)\n")
        self.b.write_bytes(b"previous root")
        default = self.loader.read_bytes()
        for file in (self.initrd, self.entry_a):
            data = file.read_bytes()
            file.unlink()
            with self.subTest(file=file.name), patch.object(self.efi, "_run_bootctl") as bootctl:
                with self.assertRaises(backend.BackendError):
                    self.efi.stage_image("b", str(self.image), "0.4.0")
                with self.assertRaises(backend.BackendError):
                    self.efi.mark_bootable_once("b")
                bootctl.assert_not_called()
                self.assertEqual(self.b.read_bytes(), b"previous root")
                self.assertTrue(previous.exists())
                self.assertFalse(self.pending.exists())
                self.assertEqual(self.loader.read_bytes(), default)
            file.write_bytes(data)

    def test_incomplete_trial_is_reported_without_consuming_or_rearming_it(self):
        self.efi.mark_bootable_once("b")
        initrd = self.boot / "finnos/b/initramfs.img"
        initrd.unlink()
        with patch.object(self.efi, "_run_bootctl") as bootctl, patch("sys.stdout", new_callable=io.StringIO) as out:
            status = cli._status_payload(self.config, self.efi, "test-machine")
            self.assertEqual((status["pending_slot"], status["tries_left"]), ("b", 3))
            self.assertIn(str(initrd), status["notes"])
            cli._emit(status, as_json=False)
            self.assertIn(str(initrd), out.getvalue())
            self.assertFalse(initrd.exists())
            self.assertTrue(self.pending.exists())
            initrd.write_bytes(b"restored")
            with self.assertRaises(backend.BackendError):
                self.efi.mark_bootable_once("b")
            bootctl.assert_not_called()
        initrd.unlink()
        self.assertEqual(self.efi.rollback(), "a")
        self.assertIsNone(self.efi.get_status().pending_slot)
        self.efi.stage_image("b", str(self.image), "0.3.0")
        self.assertEqual(initrd.read_bytes(), self.initrd.read_bytes())
        self.assertIsNone(self.efi.get_status().notes)

    def test_private_esp_uses_loader_records_and_shared_trial_state(self):
        for product in ("finn-boot 1.0", "systemd-boot 262"):
            with patch.object(backend, "_loader_value", return_value=product):
                self.assertIsInstance(backend.select_backend("auto", str(self.state)), backend.SystemdBootBackend)
        with patch.object(backend, "_boot_id", return_value="before-reboot"):
            self.efi.mark_bootable_once("b")
            with patch.object(self.efi, "_scan_entries", return_value={}):
                status = self.efi.get_status()
                self.assertEqual((status.pending_slot, status.tries_left), ("b", 3))
        self.cmdline.write_text("finn.slot=b")
        firmware = {"LoaderBootCountPath": r"\loader\entries\finnos-b+1-2.conf"}
        with (
            patch.object(backend, "_loader_value", side_effect=lambda name: firmware.get(name, "")),
            patch.object(self.efi, "_scan_entries", return_value={}),
        ):
            status = self.efi.get_status()
            self.assertEqual((status.pending_slot, status.tries_left), ("b", 1))
            self.assertFalse(status.slot_committed)
            firmware.clear()
            self.assertIsNone(self.efi.get_status().tries_left)
            firmware["LoaderEntrySelected"] = "finnos-b+0-3.conf"
            self.assertEqual(self.efi.get_status().tries_left, 0)
            self.cmdline.write_text("finn.slot=a")
            self.assertIsNone(self.efi.get_status().pending_slot)
        self.cmdline.write_text("finn.slot=b")
        self.efi.commit_booted_slot()
        with (
            patch.object(self.efi, "_scan_entries", return_value={}),
            patch.object(backend, "_loader_value", return_value="finnos-b+0-3.conf"),
        ):
            status = self.efi.get_status()
            self.assertTrue(status.slot_committed)
            self.assertEqual(status.active_slot, "b")
            self.assertIsNone(status.pending_slot)

    def test_duplicate_slot_entries_refuse_to_guess_which_counter_is_current(self):
        self.pending.write_text("title active trial")
        (self.entries / "finnos-b.conf").write_text("title stale")
        with self.assertRaisesRegex(backend.BackendError, "multiple boot entries"):
            self.efi.get_status()

    def test_trials_keep_console_and_do_not_bless_at_the_greeter(self):
        with patch.object(self.efi, "_is_finn_boot", return_value=False):
            self.efi.mark_bootable_once("b", version="0.3.0")
        self.assertEqual(self.loader.read_text(), "default finnos-?.conf\ntimeout 3\neditor no\n")
        text = self.pending.read_text()
        self.assertIn("root=PARTLABEL=FINNOS_B rw finn.slot=b console=tty0", text)
        self.assertIn("systemd.mask=systemd-bless-boot.service", text)
        self.assertNotIn("FINNOS_A", text)
        self.assertIn("sort-key finnos-0", text)
        with self.assertRaisesRegex(backend.BackendError, "boot the trial"):
            self.efi.commit_booted_slot()
        self.pending.rename(self.entries / "finnos-b+0-3.conf")
        self.cmdline.write_text("rw finn.slot=b")
        self.efi.commit_booted_slot()
        text = (self.entries / "finnos-b.conf").read_text()
        self.assertNotIn("systemd.mask=", text)
        self.assertNotIn("sort-key finnos-0", text)
        self.assertIn("default finnos-b.conf", self.loader.read_text())
        self.assertEqual(self.efi.get_status().slot_versions, {"a": "0.2.0", "b": "0.3.0"})

    def test_failed_selection_restores_loader_configuration(self):
        before = self.loader.read_bytes()
        with patch.object(self.efi, "_run_bootctl", side_effect=[None, backend.BackendError("EFI full")]), \
                self.assertRaisesRegex(backend.BackendError, "EFI full"):
            self.efi.mark_bootable_once("b")
        self.assertEqual(self.loader.read_bytes(), before)
        self.assertEqual(list(self.entries.iterdir()), [self.entry_a])

    def test_rollback_cancels_oneshot_without_promoting_untried_images(self):
        with self.assertRaisesRegex(backend.BackendError, "no confirmed"):
            self.efi.rollback()
        self.efi.mark_bootable_once("b")
        with patch.object(self.efi, "_run_bootctl") as run:
            self.assertEqual(self.efi.rollback(), "a")
        self.assertEqual([c.args for c in run.call_args_list],
                         [("set-oneshot", ""), ("set-default", "finnos-a.conf")])
        self.assertEqual(list(self.entries.iterdir()), [self.entry_a])
        self.assertIsNone(self.efi.get_status().pending_slot)

    def test_inconsistent_live_layout_is_refused_before_writing(self):
        self.efi.boot_dir = "/boot"
        with (
            patch.object(backend, "check_layout", side_effect=ValueError("wrong disk")),
            patch.object(backend, "_write_slot_image") as write,
            self.assertRaisesRegex(backend.BackendError, "wrong disk"),
        ):
            self.efi.stage_image("b", str(self.image), "0.4.0")
        write.assert_not_called()

    def test_preflight_keeps_rollback_but_failed_preparation_after_write_retires_it(self):
        old = self.entries / "finnos-b.conf"
        old.write_text("title previous version")
        with self.assertRaises(backend.BackendError):
            self.efi.stage_image("b", str(self.work / "absent"), "0.4.0")
        self.assertTrue(old.exists())
        with patch.object(backend, "seed_slot_boot_files", return_value=False), self.assertRaises(backend.BackendError):
            self.efi.stage_image("b", str(self.image), "0.4.0")
        self.assertFalse(old.exists())
        with self.assertRaisesRegex(backend.BackendError, "no confirmed"):
            self.efi.rollback()
        self.assertTrue(self.entry_a.exists())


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
