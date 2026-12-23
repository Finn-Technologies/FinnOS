#!/usr/bin/env python3
"""Tests for Apple Silicon hardware bring-up, boot chain, notch UI, and macOS installer."""

import gzip
from contextlib import ExitStack
import hashlib
import io
import json
import os
import pathlib
import plistlib
import re
import runpy
import shutil
import uuid
import zlib
import struct
import subprocess
import tempfile
import unittest
import zipfile
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parent.parent
SETUP_HELPER = ROOT / "tools/finn-apple-silicon-setup"
MAC_INSTALLER = ROOT / "tools/finn-mac-install"
MAC_BOOTSTRAP = ROOT / "tools/finn-mac-install-bootstrap.sh"
ROOTFS_BUILDER = ROOT / "vm/build-apple-silicon-rootfs.sh"
AUDIT_16K = ROOT / "tools/finn-16k-audit"
M1N1_STAGE = ROOT / "base/apple-silicon/finn-m1n1-stage.sh"
FWEXTRACT = ROOT / "base/apple-silicon/finn-apple-fwextract.sh"
PKG_LIST = ROOT / "base/packages.apple-silicon"
UNIT_SRC = ROOT / "base/finn-apple-silicon-quirks.service"
UNIT_ISO = ROOT / "base/airootfs/etc/systemd/system/finn-apple-silicon-quirks.service"
MENUBAR_QML = ROOT / "src/shell/ui/desktop/MacOSMenuBar.qml"


def _make_minimal_elf64(path: pathlib.Path, p_align: int) -> None:
    """Create a minimal synthetic ELF64 binary with one PT_LOAD segment."""
    e_ident = b"\x7fELF" + bytes([2, 1, 1]) + b"\x00" * 9
    ehdr = struct.pack(
        "<16sHHIQQQIHHHHHH",
        e_ident,
        3,       # ET_DYN
        183,     # EM_AARCH64
        1,       # EV_CURRENT
        0,       # e_entry
        64,      # e_phoff
        0,       # e_shoff
        0,       # e_flags
        64,      # e_ehsize
        56,      # e_phentsize
        1,       # e_phnum
        64,      # e_shentsize
        0,       # e_shnum
        0,       # e_shstrndx
    )
    phdr = struct.pack(
        "<IIQQQQQQ",
        1,        # PT_LOAD
        5,        # PF_R | PF_X
        0,        # p_offset
        0,        # p_vaddr
        0,        # p_paddr
        4096,     # p_filesz
        4096,     # p_memsz
        p_align,  # p_align
    )
    path.write_bytes(ehdr + phdr)


class AppleSiliconSupportTest(unittest.TestCase):
    def test_matching_profiles_across_build_and_runtime(self):
        installer = runpy.run_path(str(MAC_INSTALLER))
        profiles = installer["BOARD_BY_TARGET"]
        targets = {t.lower() for t in profiles}
        workflow = (ROOT / ".github/workflows/apple-silicon-release.yml").read_text()
        self.assertEqual(set(re.findall(r"^ +\- ([jk]\d{3}[a-z]*)$", workflow, re.M)), targets)
        header = (ROOT / "src/system/apple_silicon_profile.hpp").read_text()
        cpp = dict(re.findall(r'^\s*\{"([jk]\d{3}[a-z]*)", "([^"]*)", AppleSiliconSoC::', header, re.M))
        self.assertEqual(set(cpp), targets)
        by_model = {model.lower(): tag.lower() for model, tag in installer["BOARD_BY_MODEL"].items()}
        self.assertEqual({model: tag for tag, model in cpp.items() if model}, by_model)
        for tag, profile in profiles.items():
            with self.subTest(tag=tag):
                self.assertEqual(installer["lookup_board"]("", tag + "AP"), profile)
                compatible = "apple,{} apple,{}".format(tag.lower(), profile.device_tree.split("-")[0])
                detected = json.loads(subprocess.check_output(
                    [SETUP_HELPER, "detect", "--compatible", compatible, "--json"]))
                self.assertEqual(detected["dtb_name"], profile.device_tree + ".dtb")
                self.assertEqual(detected["support_tier"], profile.support_tier.lower())
                self.assertEqual(detected["kernel_track"], profile.kernel_track)
                self.assertEqual(detected["has_notch"], profile.has_notch)
                self.assertEqual(detected["board_id"], tag.lower())
                if cpp[tag.lower()]:
                    model = json.loads(subprocess.check_output(
                        [SETUP_HELPER, "detect", "--board", cpp[tag.lower()], "--json"]))
                    self.assertEqual(model["board_id"], tag.lower())
        for board in ("J804AP", "J999AP"):
            self.assertIsNone(installer["lookup_board"]("Mac17,2", board).device_tree)
        self.assertEqual(installer["lookup_board"]("Mac17,2", "").device_tree, "t8142-j704")

    def test_build_profiles_and_early_input(self):
        for tag, dtb in (("j704", "t8142-j704.dtb"), ("j804", "t8152-j804.dtb"),
                         ("j714s", "t6050-j714s.dtb"), ("generic", "*.dtb")):
            plan = json.loads(subprocess.check_output([ROOTFS_BUILDER, "--board", tag, "--dry-run", "--json"]))
            self.assertEqual(plan["dtb"], dtb)
            for item in ("vmlinuz-linux-aurora", "initramfs-linux-aurora.img", "aura-boot.macho"):
                self.assertIn(item, plan["bundle_contents"])
            invalid = subprocess.run([ROOTFS_BUILDER, "--board", tag, "--kernel-track", "asahi-stable",
                                      "--dry-run"], capture_output=True)
            self.assertNotEqual(invalid.returncode, 0)
            with tempfile.TemporaryDirectory() as tmp:
                subprocess.run([SETUP_HELPER, "apply", "--board", tag, "--root", tmp],
                               capture_output=True, check=True)
                etc = pathlib.Path(tmp) / "etc"
                config = (etc / "mkinitcpio.conf.d/90-finn-apple-silicon.conf").read_text()
                self.assertIn("dockchannel-hid", config)
                self.assertIn("spi-hid-apple-of", config)
                self.assertIn("leds-pwm", config)
                self.assertIn("pwm-apple", config)
                self.assertIn("hid-apple-mtp-haptic", config)
                self.assertIn("block asahi filesystems", config)
                self.assertIn("appledrm", config)
                self.assertIn("virtio-mmio?", config)
                self.assertNotIn(" kms ", config)
                self.assertNotIn("autodetect", config)
                self.assertIn("kbd_backlight", (etc / "udev/rules.d/90-finn-apple-silicon.rules").read_text())
                self.assertNotIn("apple_sep", (etc / "modules-load.d/finn-apple-silicon.conf").read_text())
                if tag == "generic":
                    self.assertIn("aura-standard.macho", plan["bundle_contents"])
                    self.assertFalse((etc / "finn/hardware/apple-silicon.conf").exists())

    def test_hardware_status_uses_input_nodes_and_matched_audio_card(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            for number, bus, name in ((0, "0019", "Apple MTP multi-touch"),
                                      (1, "001c", "Apple SPI Keyboard"),
                                      (2, "0019", "Apple MTP actuator"),
                                      (3, "0003", "Apple SPI Trackpad")):
                node = root / f"event{number}/device"
                (node / "id").mkdir(parents=True)
                (node / "name").write_text(name + "\n")
                (node / "id/bustype").write_text(bus + "\n")
                (node / "id/vendor").write_text("05ac\n")
            for n, card in enumerate(("AppleJ700", "AppleJ704", "Other")):
                source = root / f"proc/asound/card{n}/id"
                source.parent.mkdir(parents=True)
                source.write_text(card + "\n")
            profile = root / "usr/share/speakerguardd/apple/j700.conf"
            profile.parent.mkdir(parents=True)
            profile.write_text("fixture")
            code = ('source "$1" detect --board j704 >/dev/null\n'
                    'report_apple_inputs "$2"\nreport_speaker_profile "$2" speakerguardd')
            result = subprocess.check_output(["bash", "-c", code, "check", SETUP_HELPER, str(root)],
                                             text=True)
            self.assertIn("keyboard nodes=1, trackpad nodes=1", result)
            self.assertIn("installed for AppleJ700", result)
            self.assertIn("missing for AppleJ704", result)
            self.assertNotIn("Other", result)

    def test_j713_guard_requires_provisioning(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            card = root / "proc/asound/card4/id"
            card.parent.mkdir(parents=True)
            card.write_text("AppleJ713\n")
            gate = root / "usr/libexec/speakerguardd/speakerguardd-gate"
            gate.parent.mkdir(parents=True)
            gate.touch(mode=0o755)
            code = ('source "$1" detect --board j713 >/dev/null\n'
                    'report_speaker_profile "$2" "$SPEAKER_GUARD"')
            cmd = ["bash", "-c", code, "check", SETUP_HELPER, tmp]
            self.assertIn("provisioning incomplete", subprocess.check_output(cmd, text=True))
            config = root / "etc/speakerguardd/speakerguardd.conf"
            config.parent.mkdir(parents=True)
            config.write_text("SGV2_MACHINE=j713\n")
            self.assertIn("provisioned for AppleJ713", subprocess.check_output(cmd, text=True))

    def test_render_node_and_speaker_guard_selection(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            subprocess.run([SETUP_HELPER, "apply", "--board", "generic", "--root", tmp],
                           check=True, capture_output=True)
            profile = (root / "etc/profile.d/finn-apple-silicon.sh").read_text()
            script = root / "session.sh"
            script.write_text(profile.replace("/sys/class/drm", str(root / "drm")) +
                              '\nprintf "%s" "${FINN_APPLE_AGX_ACTIVE:-none}"\n')
            def probe():
                return subprocess.check_output(["sh", script], text=True,
                                               env={**os.environ, "FINN_APPLE_AGX_ACTIVE": "stale"})
            card = root / "drm/card0/device/uevent"
            card.parent.mkdir(parents=True)
            card.write_text("DRIVER=apple-drm\nOF_COMPATIBLE_0=apple,dcp\n")
            self.assertEqual(probe(), "none")
            render = root / "drm/renderD128/device/uevent"
            render.parent.mkdir(parents=True)
            for name in ("asahi", "aurora", "aurora-g16", "aurora-g18", "simpledrm",
                         "apple-drm", "virtio_gpu"):
                render.write_text(f"DRIVER={name}\n")
                self.assertEqual(probe(), "1" if name.startswith(("asahi", "aurora")) else "none")
        for board, guard in (("j700", "speakerguardd"), ("j713", "speakerguardd"),
                             ("j813", "speakerguardd"), ("j704", "speakersafetyd"),
                             ("j804", "speakersafetyd")):
            output = subprocess.check_output([SETUP_HELPER, "detect", "--board", board], text=True)
            self.assertRegex(output, r"Speaker Safety:\s+" + guard + r"\n")

    def test_new_esp_fskit_fallback_and_cleanup(self):
        mount = runpy.run_path(str(MAC_INSTALLER))["_mount_new_esp"]
        for native in (True, False):
            with self.subTest(native=native), tempfile.TemporaryDirectory() as tmp:
                info = mock.Mock(return_value={"MountPoint": tmp if native else ""})
                verify = mock.Mock()
                with mock.patch.dict(mount.__globals__, _diskutil_info_plist=info, _checked_slice=verify), \
                        mock.patch.object(subprocess, "run") as run, \
                        mock.patch.object(pathlib.Path, "is_mount", side_effect=[True, False]):
                    with self.assertRaisesRegex(RuntimeError, "stage failed"), ExitStack() as mounts:
                        path = mount("disk0", "disk0s4", 100, "id", mounts)
                        self.assertTrue(path.is_dir())
                        raise RuntimeError("stage failed")
                    verify.assert_called_with("disk0", "disk0s4", "esp", 100, "id")
                    self.assertEqual(path.exists(), native)
                    self.assertEqual(run.call_args_list[-1].args[0], ["diskutil", "unmount", "/dev/disk0s4"])
                    self.assertEqual(any(c.args[0][:2] == ["/sbin/mount", "-F"]
                                         for c in run.call_args_list), not native)

    def test_early_firmware_and_loader_budget(self):
        api = runpy.run_path(str(MAC_INSTALLER))
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            initrd, kernel = root / "initramfs.img", root / "vmlinuz"
            initrd.write_bytes(bytes(32))
            options = "root=PARTUUID=" + str(uuid.UUID(int=1)) + " rw quiet splash"
            lines = api["boot_entry"](kernel, initrd, options).splitlines()
            self.assertEqual([s.split()[1] for s in lines if s.startswith("initrd")],
                             ["/vendorfw/firmware.cpio", "/initramfs.img"])
            self.assertEqual(lines[-1], "options " + options)
            check = api["check_initrd_size"]
            check(initrd, (512 << 20) - 32)
            for size in (0, 11, (512 << 20) - 28):
                with self.assertRaises(ValueError):
                    check(initrd, size)
            header = (ROOT / "src/boot/efi_main.c").read_text()
            self.assertIn("FINN_BOOT_INITRD_LIMIT (512U * 1024U * 1024U)", header)

    def test_restore_requires_correct_hardware_and_minimum_os(self):
        api = runpy.run_path(str(MAC_INSTALLER))
        check = api["check_stub"]
        with tempfile.TemporaryDirectory() as tmp:
            directory = pathlib.Path(tmp)
            source = directory / "BuildManifest.plist"
            for data in (b"", b"not a plist", plistlib.dumps([]), plistlib.dumps({})):
                source.write_bytes(data)
                with self.assertRaises(ValueError):
                    check(directory, "t8142-j704")
            identities = [{"Info": {"DeviceClass": tag}} for tag in ("j704ap", "J833ctAP")]
            for version in ("27.1", "27.2", "27.3.1"):
                source.write_bytes(plistlib.dumps({"BuildIdentities": identities, "ProductVersion": version}))
                for tree in ("t8142-j704", "t8152-j833ct"):
                    if version == "27.1":
                        with self.assertRaisesRegex(ValueError, "too old"):
                            check(directory, tree)
                    else:
                        self.assertEqual(check(directory, tree), version)
                with self.assertRaisesRegex(ValueError, "no build identity"):
                    check(directory, "t8152-j804")

    def test_rootfs_must_match_the_kernel_bundle(self):
        api = runpy.run_path(str(MAC_INSTALLER))
        verify = api["verify_rootfs"]
        copy = api["_stream_rootfs"]
        data = bytearray((4 << 20) + 4096)
        data[1080:1082] = bytes.fromhex("53ef")
        data[-1] = 42
        raw = {"size": len(data), "sha256": hashlib.sha256(data).hexdigest()}
        with tempfile.TemporaryDirectory() as tmp:
            directory = pathlib.Path(tmp)
            manifest = directory / "manifest.json"
            for mode, name in (("raw", "root.img"), ("zstd", "root.img.zst")):
                if mode == "zstd" and not shutil.which("zstd"):
                    continue
                path = directory / name
                encoded = (subprocess.check_output(["zstd", "-qc"], input=bytes(data))
                           if mode == "zstd" else data)
                path.write_bytes(encoded)
                records = {"raw": raw, mode: {
                    "size": len(encoded), "sha256": hashlib.sha256(encoded).hexdigest()}}
                manifest.write_text(json.dumps({"rootfs": records}))
                self.assertEqual(verify(directory, path, len(data)), len(data))
                with self.assertRaisesRegex(ValueError, "insufficient"):
                    verify(directory, path, len(data) - 1)
                dest = io.BytesIO()
                copy(path, len(data), raw["sha256"], dest)
                self.assertEqual(dest.getvalue(), data)
                for bad_size in (0, 1, len(data) - 4096, len(data) + 4096):
                    dest = io.BytesIO()
                    with self.assertRaises(ValueError):
                        copy(path, bad_size, raw["sha256"], dest)
                    self.assertLessEqual(dest.tell(), bad_size)
                    self.assertEqual(dest.tell() % 4096, 0)
                with self.assertRaisesRegex(ValueError, "checksum"):
                    copy(path, len(data), "0" * 64)
                with self.assertRaisesRegex(OSError, "Short write"):
                    copy(path, len(data), raw["sha256"], mock.Mock(write=lambda chunk: len(chunk) - 1))
                for wrong in (b"?", encoded[:-1] + b"!"):
                    path.write_bytes(wrong)
                    with self.assertRaisesRegex(ValueError, "does not match"):
                        verify(directory, path)
                manifest.write_text("{}")
                with self.assertRaisesRegex(ValueError, "no rootfs digest"):
                    verify(directory, path)
            path = directory / "not-ext4.img"
            path.write_bytes(bytes(4096))
            with self.assertRaisesRegex(ValueError, "ext4"):
                copy(path, 4096, hashlib.sha256(bytes(4096)).hexdigest())

    def test_device_tree_checks_root_compatible(self):
        check = runpy.run_path(str(MAC_INSTALLER))["validate_tree"]
        compatible = b"apple,j704\0apple,t8142\0apple,arm-platform\0"
        value = compatible.ljust((len(compatible) + 3) & ~3, b"\0")
        body = struct.pack(">5I", 1, 0, 3, len(compatible), 0) + value + struct.pack(">II", 2, 9)
        names = b"compatible\0"
        header = struct.pack(">10I", 0xd00dfeed, 56+len(body)+len(names), 56, 56+len(body),
                             40, 17, 16, 0, len(names), len(body))
        tree = header + bytes(16) + body + names
        check(tree, "t8142-j704")
        for wrong in (tree[:-1], tree[:16], tree.replace(b"compatible", b"other-name"),
                      tree.replace(b"t8142", b"t8152"), tree.replace(b"j704", b"j804")):
            with self.assertRaises(ValueError):
                check(wrong, "t8142-j704")

    def test_storage_requires_a_matching_ans_identifier(self):
        api = runpy.run_path(str(MAC_INSTALLER))
        def tree(extra=b"", name_offset=0):
            def string_prop(value, offset=0):
                return struct.pack(">III", 3, len(value), offset) + value + bytes(-len(value) % 4)
            body = struct.pack(">II", 1, 0) + string_prop(b"apple,j804\0apple,t8152\0")
            if extra:
                body += struct.pack(">I", 1) + b"nvme@0\0\0"
                body += string_prop(extra, name_offset) + struct.pack(">I", 2)
            body += struct.pack(">II", 2, 9)
            names = b"compatible\0description\0"
            header = struct.pack(">10I", 0xd00dfeed, 56 + len(body) + len(names), 56,
                                 56 + len(body), 40, 17, 16, 0, len(names), len(body))
            return header + bytes(16) + body + names

        with tempfile.TemporaryDirectory() as tmp:
            uboot = pathlib.Path(tmp) / "u-boot-nodtb.bin.gz"
            identifier = b"apple,t8152-nvme-ans2\0"
            check = api["check_storage"]
            uboot.write_bytes(gzip.compress(b"apple,t8142-nvme-ans2\0"))
            with self.assertRaisesRegex(ValueError, "lacks the NVMe"):
                check(tree(identifier), "t8152-j804", uboot)
            uboot.write_bytes(gzip.compress(identifier))
            for incomplete in (tree(), tree(identifier, 11), tree(identifier[:-1])):
                with self.assertRaisesRegex(ValueError, "no internal NVMe"):
                    check(incomplete, "t8152-j804", uboot)
            self.assertEqual(check(tree(identifier), "t8152-j804", uboot), "apple,t8152-nvme-ans2")

    def test_4k_partition_boot_fixture(self):
        build = runpy.run_path(str(ROOT / "vm/test-apple-silicon-boot.py"))["gpt_guards"]
        identifier = uuid.UUID(int=17)
        for size in (0, -4096, 4097):
            with self.assertRaises(ValueError):
                build(size, identifier)
        size = 32 << 20
        before, after = build(size, identifier)
        self.assertEqual(len(before), 2 << 20)
        self.assertEqual(len(after), len(before))
        self.assertEqual(before[510:512], bytes.fromhex("55aa"))
        self.assertEqual(before[450], 0xee)
        table = before[8192:24576]
        self.assertEqual(table, after[-5 * 4096:-4096])
        last = (len(before) + size + len(after)) // 4096 - 1
        for hdr, current, backup, lba in ((before[4096:4096+92], 1, last, 2),
                                          (after[-4096:-4096+92], last, 1, last - 4)):
            self.assertEqual(hdr[:8], b"EFI PART")
            self.assertEqual(struct.unpack_from("<QQ", hdr, 24), (current, backup))
            self.assertEqual(struct.unpack_from("<QIII", hdr, 72), (lba, 128, 128, zlib.crc32(table)))
            crc = struct.unpack_from("<I", hdr, 16)[0]
            hdr[16:20] = bytes(4)
            self.assertEqual(zlib.crc32(hdr), crc)
        self.assertEqual(struct.unpack_from("<16sQQ", table, 4 * 128 + 16),
                         (identifier.bytes_le, 512, 512 + size // 4096 - 1))
        self.assertEqual(before[1 << 20:], b"L" * (1 << 20))
        self.assertEqual(after[:1 << 20], b"R" * (1 << 20))

    def test_same_disk_fat32_esp(self):
        api = runpy.run_path(str(ROOT / "vm/test-apple-silicon-boot.py"))
        size = 32 << 20
        uid = uuid.UUID(int=21)
        before, after = api["gpt_guards"](size, uid, True)
        extra = api["ESP_BYTES"] // 4096
        table = before[8192:24576]
        self.assertEqual(table, after[-5 * 4096:-4096])
        esp_guid = uuid.UUID("c12a7328-f81f-11d2-ba4b-00a0c93ec93b")
        self.assertEqual(table[:16], esp_guid.bytes_le)
        self.assertEqual(struct.unpack_from("<QQ", table, 32), (256, 255 + extra))
        self.assertEqual(struct.unpack_from("<QQ", table, 3 * 128 + 32), (256 + extra, 511 + extra))
        self.assertEqual(struct.unpack_from("<16sQQ", table, 4 * 128 + 16),
                         (uid.bytes_le, 512 + extra, 511 + extra + size // 4096))
        last = (len(before) + len(after) + size) // 4096 + extra - 1
        self.assertEqual(struct.unpack_from("<Q", after, len(after) - 4096 + 24)[0], last)
        if shutil.which("mformat") and shutil.which("mcopy"):
            with tempfile.TemporaryDirectory() as tmp:
                scratch = pathlib.Path(tmp)
                efi = scratch / "esp/EFI/BOOT/BOOTAA64.EFI"
                efi.parent.mkdir(parents=True)
                efi.write_bytes(b"EFI fixture")
                api["make_fat_esp"](scratch)
                result = subprocess.check_output(["mcopy", "-i", str(scratch / "esp.img"),
                                                  "::/EFI/BOOT/BOOTAA64.EFI", "-"])
                self.assertEqual(result, efi.read_bytes())

    def test_installed_drivers_must_match_the_boot_tree(self):
        guest = runpy.run_path(str(ROOT / "tests/fixtures/apple_silicon_guest.py"))
        check = guest["check_driver_aliases"]
        name = "t8152-j804"
        with tempfile.TemporaryDirectory() as tmp, mock.patch.dict(check.__globals__, {"log": mock.Mock()}):
            modules = pathlib.Path(tmp)
            tree = modules / "dtbs/apple" / (name + ".dtb")
            tree.parent.mkdir(parents=True)
            tree.write_bytes(b"boot fixture")
            board = {name: {"sha256": hashlib.sha256(tree.read_bytes()).hexdigest(),
                            "drivers": {"dockchannel_hid": ["apple,t8152-mtp-hid"],
                                        "nvme_apple": ["apple,t8152-nvme-ans2"]}}}
            aliases = modules / "modules.alias"
            aliases.write_text("alias of:N*T*Capple,t8152-nvme-ans2 nvme_apple\n"
                               "alias of:N*T*Capple,dockchannel-hid dockchannel_hid\n")
            with self.assertRaisesRegex(RuntimeError, "No dockchannel_hid"):
                check(modules, board)
            with aliases.open("a") as out:
                out.write("alias of:N*T*Capple,t8152-mtp-hid dockchannel_hid\n")
            check(modules, board)
            tree.write_bytes(b"different")
            with self.assertRaisesRegex(RuntimeError, "differs"):
                check(modules, board)

    def test_bootstrap_keys_and_package_policy(self):
        folder = ROOT / "base/apple-silicon"
        script = (folder / "bootstrap-keyring.sh").read_text()
        bootstrap = ROOTFS_BUILDER.read_text()
        keys = list((folder / "keys").glob("*.asc"))
        self.assertEqual(len(keys), 2)
        for key in keys:
            self.assertIn(key.stem, script)
            self.assertRegex(key.stem, r"^[0-9A-F]{40}$")
            self.assertTrue(key.read_text().startswith("-----BEGIN PGP PUBLIC KEY BLOCK-----"))
        for source in (bootstrap, (folder / "finn-apple-silicon.pacman.conf").read_text()):
            self.assertNotIn("TrustAll", source)
            self.assertIn("SigLevel = Required DatabaseOptional", source)
        self.assertIn('pacstrap -K -c -C "$PACMAN_CONF" "$MNT" --gpgdir "$build_keyring"', bootstrap)
        self.assertIn("omarchy-keyring", PKG_LIST.read_text().splitlines())
        self.assertIn("asahi-alarm-keyring", bootstrap)
        subprocess.run(["bash", "-n", str(folder / "bootstrap-keyring.sh")], check=True)

    @unittest.skipUnless(shutil.which("gpg"), "public-key checks require GnuPG")
    def test_bootstrap_rejects_wrong_and_extra_keys_before_import(self):
        folder = ROOT / "base/apple-silicon"
        with tempfile.TemporaryDirectory() as tmp:
            scratch = pathlib.Path(tmp)
            keys = scratch / "keys"
            keys.mkdir()
            home = scratch / "keyring"
            home.mkdir(mode=0o700)
            script = scratch / "bootstrap-keyring.sh"
            shutil.copyfile(folder / script.name, script)
            # Exercise the real public-key parser. Never import or sign a key.
            pacman_key = scratch / "pacman-key"
            pacman_key.write_text('#!/bin/sh\nprintf "%s\\n" "$*" >> "$CALLS"\n')
            pacman_key.chmod(0o700)
            calls = scratch / "calls"
            env = dict(os.environ, CALLS=str(calls), GNUPGHOME=str(home),
                       PATH=str(scratch) + os.pathsep + os.environ["PATH"])
            for source, channel in (("40DF", "aurora"), ("12CE", "asahi")):
                key = next((folder / "keys").glob(source + "*.asc"))
                other = next(p for p in (folder / "keys").glob("*.asc") if p != key)
                target = keys / key.name
                for content in (other.read_bytes(), key.read_bytes() + b"\n" + other.read_bytes(),
                                b"broken", key.read_bytes()):
                    target.write_bytes(content)
                    result = subprocess.run(["bash", str(script), channel, str(home)], env=env,
                                            capture_output=True, text=True)
                    if content == key.read_bytes():
                        self.assertEqual(result.returncode, 0, result.stderr)
                        self.assertEqual(calls.read_text().splitlines(),
                                         [f"--gpgdir {home} --add {target}",
                                          f"--gpgdir {home} --lsign-key {key.stem}"])
                        calls.unlink()
                    else:
                        self.assertNotEqual(result.returncode, 0)
                        self.assertFalse(calls.exists())

    def test_platform_package_selection(self):
        script = ROOT / "vm/build-apple-silicon-platform.sh"
        recipe_dir = ROOT / "base/apple-silicon/platform"
        with tempfile.TemporaryDirectory() as tmp:
            target = pathlib.Path(tmp) / "unbuilt"
            preview = subprocess.check_output([script, "--dry-run", "--out-dir", target], text=True)
            for name in ("aura", "linux-aurora", "uboot-aurora"):
                recipe = (recipe_dir / name / "PKGBUILD").read_text()
                self.assertRegex(recipe, r"sha256sums=\([0-9a-f]{64}\)")
                self.assertIn(re.search(r"_commit=([0-9a-f]{40})", recipe)[1], preview)
            cmd = [ROOTFS_BUILDER, "--platform-dir", target, "--dry-run", "--json", "--board"]
            self.assertEqual(json.loads(subprocess.check_output([*cmd, "j804"]))["platform_dir"], str(target))
            self.assertNotEqual(subprocess.run([*cmd, "j313"], capture_output=True).returncode, 0)
            self.assertFalse(target.exists())

    def test_arm64_efi_linker_keeps_compiler_addends(self):
        # A one-section COFF object with addends emitted by Apple clang.
        # Target starts eight bytes short of a page, then crosses the page.
        linker = runpy.run_path(str(ROOT / "tools/coff2efi.py"))
        words = [0x90000000 | (16 << 3), 0x91000000 | (16 << 10),
                 0xf9400000 | (2 << 10), 0x90000000 | (0x1ffff0 << 3)]
        reloc = b"".join(struct.pack("<IIH", i * 4, 1 if i < 3 else 2, kind)
                         for i, kind in enumerate((4, 6, 7, 4)))
        syms = b"".join(struct.pack("<8sIhHBB", name, offset, 1, 0, 2, 0)
                        for name, offset in ((b"efi_main", 0), (b"target", 4088), (b"next", 4104)))
        body = struct.pack("<4I", *words).ljust(4120, b"\0")
        header = struct.pack("<HHIIIHH", 0xaa64, 1, 0, 60 + len(body) + len(reloc), 3, 0, 0)
        section = struct.pack("<8sIIIIIIHHI", b".text", 0, 0, len(body), 60,
                              60 + len(body), 0, 4, 0, 0x60000020)
        with tempfile.TemporaryDirectory() as tmp:
            obj = pathlib.Path(tmp) / "arm.obj"
            out = obj.with_suffix(".efi")
            obj.write_bytes(header + section + body + reloc + syms + struct.pack("<I", 4))
            linker["link_coff_to_efi"](obj, out)
            pe = out.read_bytes()
            pos, = struct.unpack_from("<I", pe, 0x3c)
            header_size, = struct.unpack_from("<H", pe, pos + 20)
            code, = struct.unpack_from("<I", pe, pos + 24 + header_size + 20)
            self.assertEqual(struct.unpack_from("<4I", pe, code),
                             (0xb0000000, 0x91002000, 0xf9400400, 0x90000000))

    def test_stage1_dispatch_and_crc(self):
        module = runpy.run_path(str(MAC_INSTALLER))
        ident = uuid.UUID("f17a35e6-f987-40aa-a9b9-d97457bcbd06")
        # Small standard boot object. It must fail the M4+ window check.
        template = bytearray(4096)
        struct.pack_into("<I12xII", template, 0, 0xfeedfacf, 1, 72)
        struct.pack_into("<II16sQQQQ", template, 32, 0x19, 72, b"__TEXT_EXEC", 0, 2048, 1024, 2048)
        template[1060:1076] = module["STAGE1_MAGIC"]
        template[1076] = 1
        with self.assertRaises(ValueError):
            module["stage1_offset"](template)
        with tempfile.TemporaryDirectory() as tmp:
            src = pathlib.Path(tmp) / "aura-standard.macho"
            out = src.parent / "personalized"
            src.write_bytes(template)
            with self.assertRaises(ValueError):
                module["personalize_stage1"](src, out, str(uuid.UUID(int=0)))
            module["personalize_stage1"](src, out, str(ident).upper())
            self.assertEqual(src.read_bytes(), template)
            result = out.read_bytes()
            payload = struct.pack("<II40s192s", 1, 0, str(ident).encode(), b";m1n1/boot.bin")
            self.assertEqual(result[1076:1320], payload + struct.pack("<I", zlib.crc32(payload)))
            with self.assertRaises(ValueError):
                module["stage1_offset"](result, False)

    def test_local_firmware_validation(self):
        installer = runpy.run_path(str(MAC_INSTALLER))
        data = struct.pack("<4sIIII12x", b"HIDF", 1, 32, 2, 1) + b"\x81\0"
        path = "apple/tpmtfw-j704.bin"
        manifest = f"FILE {path} SHA256 {hashlib.sha256(data).hexdigest()} SOURCE fixture\n".encode()
        with tempfile.TemporaryDirectory() as tmp:
            d = pathlib.Path(tmp)
            dtb = d / "board.dtb"
            dtb.write_bytes(path.encode() + b"\0apple/mesacal-j704.bin\0")
            cpio = d / "firmware.cpio"
            (d / "manifest.txt").write_bytes(manifest)
            installer["write_cpio_newc"]([("vendorfw/" + path, data, 0),
                                          ("vendorfw/.vendorfw.manifest", manifest, 0)], cpio)
            raw = cpio.read_bytes()
            files, summary = installer["firmware_inputs"](d, dtb)
            self.assertEqual(files, {"firmware.cpio": raw, "manifest.txt": manifest})
            self.assertEqual(summary["missing_optional"], ["apple/mesacal-j704.bin"])
            for invalid in (raw[:-4], raw + b"more", raw.replace(data, b"!" * len(data)),
                            raw.replace(b"vendorfw/apple/", b"vendorfw/../xx/"),
                            raw.replace(b"000081A4", b"0000A1FF"), raw.replace(b"vendorfw/", b"foreignx/")):
                cpio.write_bytes(invalid)
                with self.assertRaises(ValueError):
                    installer["firmware_inputs"](d, dtb)
            cpio.write_bytes(raw)
            dtb.write_bytes(b"apple/tpmtfw-j804.bin\0")
            with self.assertRaisesRegex(ValueError, "tpmtfw-j804"):
                installer["firmware_inputs"](d, dtb)

    def test_preboot_uses_running_volume_group_and_build(self):
        api = runpy.run_path(str(MAC_INSTALLER))
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp).resolve()
            first, live = [str(uuid.UUID(int=i)).upper() for i in (1, 15)]
            for group in (first, live):
                directory = root / group / "restore"
                directory.mkdir(parents=True)
                (directory / "BuildManifest.plist").write_bytes(plistlib.dumps({
                    "ProductVersion": "27.3", "ProductBuildVersion": "26C42",
                    "BuildIdentities": [{"Info": {"DeviceClass": "j704ap"}}]}))
            pb = api["_preboot_group"]({"APFSVolumeGroupID": live.lower()}, root)
            self.assertEqual(pb.name, live)
            self.assertEqual(api["check_stub"](pb / "restore", "t8142-j704", "26C42"), "27.3")
            with self.assertRaisesRegex(ValueError, "build differs"):
                api["check_stub"](pb / "restore", "t8142-j704", "26B123")
            alias = str(uuid.UUID(int=3)).upper()
            (root / alias).symlink_to(root / first)
            for value in ("", "../", str(uuid.UUID(int=0)), str(uuid.uuid4()), alias):
                with self.assertRaises(ValueError):
                    api["_preboot_group"]({"APFSVolumeGroupID": value}, root)

    def test_modern_restore_allocation_stays_inside_requested_capacity(self):
        api = runpy.run_path(str(MAC_INSTALLER))
        with tempfile.TemporaryDirectory() as tmp:
            fixture = pathlib.Path(tmp) / "machine.json"
            for version, stub in (("15.6", 2560), ("26.0", 5722), ("27.3", 5722)):
                fixture.write_text(json.dumps({"model": "MacBookAir10,1", "targettype": "J313AP",
                                               "macos_version": version, "total_gb": 256, "free_gb": 100}))
                host = api["load_mock_host"](str(fixture))
                minimum = api["build_inspect_payload"](host)["storage"]["min_finnos_total_gib"]
                self.assertEqual(minimum, 22 + stub / 1024)
                plan = api["build_install_plan"](host, minimum)
                self.assertTrue(plan.valid)
                self.assertEqual(plan.root_bytes, 21 << 30)
                self.assertIn(f"{stub << 20}B", plan.steps[1]["commands"][0])
                self.assertFalse(api["build_install_plan"](host, minimum - 1 / 1024).valid)
                self.assertFalse(api["build_install_plan"](host, minimum, esp_mib=2048).valid)

    def test_only_count_the_verified_gap_after_the_live_store(self):
        gap = runpy.run_path(str(MAC_INSTALLER))["_adjacent_free_bytes"]
        entries = {}
        for index, start, size in [(3, 2000, 20), (2, 100, 30), (4, 700, 50), (1, 40, 20)]:
            part = f"disk8s{index}"
            entries[part] = {"DeviceIdentifier": part, "ParentWholeDisk": "disk8",
                             "Internal": True, "TotalSize": size, "PartitionMapPartition": True,
                             "PartitionMapPartitionOffset": start}
        with mock.patch.dict(gap.__globals__, {"_diskutil_info_plist": entries.get,
                                               "_list_disk_partitions": lambda disk: list(entries)}):
            self.assertEqual(gap("disk8", "disk8s2"), 570)
            self.assertIsNone(gap("disk8", "disk8s3"))
            self.assertIsNone(gap("disk8", "disk8s7"))
            entries["disk8s4"]["PartitionMapPartitionOffset"] = 130
            self.assertEqual(gap("disk8", "disk8s2"), 0)
            for offset in (129, None, "700"):
                entries["disk8s4"]["PartitionMapPartitionOffset"] = offset
                self.assertIsNone(gap("disk8", "disk8s2"))

    def test_existing_free_space_plan_and_explicit_partition_limit(self):
        with tempfile.TemporaryDirectory() as tmp:
            fixture = pathlib.Path(tmp) / "j704.json"
            params = {"model": "Mac17,2", "targettype": "J704AP", "macos_version": "27.3",
                      "total_gb": 256, "free_gb": 43, "adjacent_free_gb": 80}
            fixture.write_text(json.dumps(params))
            args = [str(MAC_INSTALLER), "--mock-host", str(fixture), "--json", "--use-free-space",
                    "--size-gb", "48.1234"]
            plan = json.loads(subprocess.check_output([*args, "--plan"]))
            self.assertTrue(plan["valid"])
            self.assertNotIn("resizeContainer", json.dumps(plan))
            self.assertEqual(plan["current_container_gib"], plan["new_macos_container_gib"])
            self.assertEqual(plan["remaining_macos_free_gib"], 43)
            self.assertIn("disk0s2", plan["steps"][1]["commands"][0])
            self.assertEqual(plan["stub_gib"] * (1 << 30), 5_999_951_872)
            self.assertEqual(plan["root_bytes"], (int(48.1234 * 1024) - 5722 - 1024) << 20)
            self.assertTrue(plan["steps"][3]["commands"][0].endswith(str(plan["root_bytes"]) + "B"))
            preview = json.loads(subprocess.check_output([*args, "--install", "--dry-run",
                                                          "--i-understand-dual-boot-risks"]))
            self.assertEqual(plan["steps"], preview["steps"])
            for gap in (0, 48):
                fixture.write_text(json.dumps({**params, "free_gb": 150, "adjacent_free_gb": gap}))
                rejected = subprocess.run([*args, "--plan"], capture_output=True)
                self.assertNotEqual(rejected.returncode, 0)
                self.assertIn("contiguous", json.loads(rejected.stdout)["errors"][0])

    def test_partition_identity_and_image_readback(self):
        api = runpy.run_path(str(MAC_INSTALLER))
        check = api["_checked_slice"]
        expected = str(uuid.UUID(int=27))
        record = {"DeviceIdentifier": "disk8s4", "ParentWholeDisk": "disk8", "WholeDisk": False,
                  "Internal": True, "WritableMedia": True, "Content": "Linux Filesystem",
                  "TotalSize": 8192, "DiskUUID": expected.upper()}
        probe = mock.Mock(return_value=record)
        with mock.patch.dict(check.__globals__, {"_diskutil_info_plist": probe}):
            self.assertEqual(check("disk8", "disk8s4", "linux", 4096), expected)
            self.assertEqual(check("disk8", "disk8s4", "linux", 8192, expected), expected)
            for field, value in (("Content", "Apple_APFS_Recovery"), ("Content", "Apple_APFS_ISC"),
                                 ("Internal", False), ("WholeDisk", True), ("WritableMedia", False),
                                 ("DeviceIdentifier", "disk8s3"), ("ParentWholeDisk", "disk2"),
                                 ("DiskUUID", str(uuid.UUID(int=5))), ("DiskUUID", ""),
                                 ("DiskUUID", str(uuid.UUID(int=0))), ("TotalSize", 4095)):
                probe.return_value = {**record, field: value}
                with self.subTest(field=field, value=value), self.assertRaises(RuntimeError):
                    check("disk8", "disk8s4", "linux", 4096, expected)
            with self.assertRaises(RuntimeError):
                check("disk8", "disk2s4", "linux", 4096)
            with self.assertRaises(RuntimeError):
                api["_find_new_partition"](["disk8s1", "disk8s2"], ["disk8s1", "disk8s4"], "ESP")
        with tempfile.TemporaryDirectory() as tmp:
            disk = pathlib.Path(tmp) / "fixture.img"
            payload = b"FinnOS" * 1048576
            wanted = hashlib.sha256(payload).hexdigest()
            disk.write_bytes(payload + bytes(4096))
            api["_verify_written_root"](disk, len(payload), wanted)
            for bad in (payload[:-1], b"?" + payload[1:]):
                disk.write_bytes(bad)
                with self.assertRaisesRegex(RuntimeError, "Startup disk remains unchanged"):
                    api["_verify_written_root"](disk, len(payload), wanted)

    def test_recovery_helper_checks_pair_before_authorization(self):
        import shutil
        write = runpy.run_path(str(MAC_INSTALLER))["_write_recovery_helper"]
        group = str(uuid.UUID(int=12)).upper()
        esp_id = str(uuid.UUID(int=13)).upper()
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            with mock.patch("builtins.print"):
                write(root, group)
            helper = root / "step2.sh"
            subprocess.run(["/bin/sh", "-n", helper], check=True)
            # The helper has access to a private fixture directory and only
            # these command doubles. No real boot or disk utilities are in PATH.
            commands = root / "bin"
            commands.mkdir()
            for tool in ("tr", "cat", "grep", "dirname"):
                (commands / tool).symlink_to(shutil.which(tool))
            fake = {
                "diskutil": 'echo "$3"',
                "plutil": 'case "$2" in DiskUUID) echo "$MOCK_ESP";; *) echo "$MOCK_GROUP";; esac',
                "bputil": 'echo "policy" >> calls; echo "Recovery: Paired"; echo "Custom Boot Object"',
                "kmutil": 'echo "stage1" >> calls',
            }
            for tool, code in fake.items():
                p = commands / tool
                p.write_text("#!/bin/sh\n" + code + "\n")
                p.chmod(0o755)
            esp = root / "esp"
            helper.write_text(helper.read_text().replace("ESP=/Volumes/FINNOS_ESP", 'ESP="$SYS_VOL/esp"'))
            for f in ("loader/entries/finnos.conf", "EFI/BOOT/BOOTAA64.EFI", "m1n1/aura-boot.macho"):
                (esp / f).parent.mkdir(parents=True, exist_ok=True)
                (esp / f).write_bytes(b"fixture")
            def simulate(group_id, partition):
                return subprocess.run(["/bin/sh", helper], cwd=root, capture_output=True,
                                      env={"PATH": str(commands), "MOCK_GROUP": group_id,
                                           "MOCK_ESP": partition}, timeout=3)
            self.assertNotEqual(simulate(group, esp_id).returncode, 0)
            (root / "finn-esp.uuid").write_text(esp_id + "\n")
            self.assertNotEqual(simulate("wrong", esp_id).returncode, 0)
            self.assertNotEqual(simulate(group, "different").returncode, 0)
            self.assertFalse((root / "calls").exists())
            result = simulate(group, esp_id)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual((root / "calls").read_text().splitlines(), ["policy", "stage1"])

    def test_reject_changed_boot_target(self):
        select = runpy.run_path(str(MAC_INSTALLER))["_select_staged_stub"]
        targets = [{"Name": "FinnOS Stub", "Roles": ["System"], "DeviceIdentifier": "test2"}]
        with mock.patch.dict(select.__globals__, {
                "_diskutil_info_plist": lambda path: {"DeviceIdentifier": "test1"},
                "_get_apfs_container": lambda container: {"Volumes": targets}}), mock.patch("subprocess.run") as run:
            with self.assertRaisesRegex(RuntimeError, "changed"):
                select("test", pathlib.Path("/fixture"))
            run.assert_not_called()

    def test_local_restore_inputs_and_radio_aliases(self):
        fw = runpy.run_path(str(ROOT / "tools/finn-apple-firmware"))
        with tempfile.TemporaryDirectory() as tmp:
            directory = pathlib.Path(tmp).resolve()
            kernel = b"test kernel"
            item = {"Info": {"Path": "kernelcache.test"}, "Digest": hashlib.sha384(kernel).digest()}
            identity = {"Info": {"DeviceClass": "j704ap"}, "ApChipID": "0x8142",
                        "Manifest": {"KernelCache": item}}
            manifest = {"BuildIdentities": [identity]}
            (directory / "kernelcache.test").write_bytes(kernel)
            for radio in ("wifi", "bluetooth"):
                (directory / radio).mkdir()
                (directory / radio / "fw").write_bytes(b"radio")
                (directory / radio / "second").symlink_to("fw")
                (directory / radio / "first").symlink_to("second")
            result = fw["request_for"](directory, manifest, "j704", directory)
            self.assertEqual(result["kernel"], kernel)
            self.assertEqual(result["chip"], 0x8142)
            self.assertEqual(result["wifiLinks"], {"first": "fw", "second": "fw"})
            for identities in ([], [identity, identity]):
                with self.assertRaises(ValueError):
                    fw["request_for"](directory, {"BuildIdentities": identities}, "j704", directory)
            with self.assertRaises(ValueError):
                fw["request_for"](directory, manifest, "j804", directory)
            (directory / "wifi" / "external").symlink_to("../kernelcache.test")
            with self.assertRaisesRegex(ValueError, "alias"):
                fw["radio_inputs"](directory / "wifi")
            (directory / "linked").symlink_to("kernelcache.test")
            for path in ("linked", "../other", "/other", "a/../kernelcache.test"):
                with self.assertRaises(ValueError):
                    fw["component"](directory, {**item, "Info": {"Path": path}}, 100)
            (directory / "kernelcache.test").write_bytes(b"wrong")
            with self.assertRaisesRegex(ValueError, "digest mismatch"):
                fw["component"](directory, item, 100)

    def test_centauri_requires_personalized_image(self):
        api = runpy.run_path(str(MAC_INSTALLER))
        path = "apple/centauri/j804-ftab.bin"
        ticket = b"\x30\x06\x16\x04IM4M"
        raw = bytes(32) + b"rkosftab" + bytes(8)
        good = raw[:16] + struct.pack("<II", len(raw), len(ticket)) + raw[24:] + ticket
        with tempfile.TemporaryDirectory() as tmp:
            d = pathlib.Path(tmp)
            dtb = d / "board.dtb"
            dtb.write_bytes(path.encode() + b"\0")
            for blob in (good, raw, good[:-1], good.replace(b"IM4M", b"bad!"),
                         good.replace(b"rkos", b"bad!")):
                manifest = f"FILE {path} SHA256 {hashlib.sha256(blob).hexdigest()}\n".encode()
                (d / "manifest.txt").write_bytes(manifest)
                api["write_cpio_newc"]([("vendorfw/" + path, blob, 0),
                                        ("vendorfw/.vendorfw.manifest", manifest, 0)], d / "firmware.cpio")
                if blob == good:
                    self.assertEqual(api["firmware_inputs"](d, dtb)[1]["missing_optional"], [])
                else:
                    with self.assertRaisesRegex(ValueError, "N1 firmware"):
                        api["firmware_inputs"](d, dtb)

    def test_raw_trackpad_payload_cannot_pass_as_converted_firmware(self):
        api = runpy.run_path(str(MAC_INSTALLER))
        path = "apple/tpmtfw-j704.bin"
        with tempfile.TemporaryDirectory() as tmp:
            d = pathlib.Path(tmp)
            dtb = d / "board.dtb"
            dtb.write_bytes(path.encode() + b"\0")
            for data in (b"raw", b"IM4P" + bytes(60), struct.pack("<4sIIII12x", b"HIDF", 1, 32, 1, 9) + b"a"):
                manifest = f"FILE {path} SHA256 {hashlib.sha256(data).hexdigest()}\n".encode()
                (d / "manifest.txt").write_bytes(manifest)
                api["write_cpio_newc"]([("vendorfw/" + path, data, 0),
                                        ("vendorfw/.vendorfw.manifest", manifest, 0)], d / "firmware.cpio")
                with self.assertRaisesRegex(ValueError, "trackpad firmware"):
                    api["firmware_inputs"](d, dtb)

    def test_boot_controller_firmware_comes_from_checked_archive(self):
        api = runpy.run_path(str(MAC_INSTALLER))
        name = "asmedia/asm2214a-apple.bin"
        blob = b"synthetic controller"
        manifest = f"FILE {name} SHA256 {hashlib.sha256(blob).hexdigest()}\n".encode()
        with tempfile.TemporaryDirectory() as tmp:
            d = pathlib.Path(tmp)
            (d / "manifest.txt").write_bytes(manifest)
            api["write_cpio_newc"]([("vendorfw/" + name, blob, 0),
                                     ("vendorfw/.vendorfw.manifest", manifest, 0)], d / "firmware.cpio")
            dtb = d / "board.dtb"
            dtb.write_bytes(b"no trackpad")
            files, summary = api["firmware_inputs"](d, dtb)
            self.assertEqual(files["u-boot/" + name], blob)
            self.assertEqual(summary["file_count"], 1)

    def firmware_status(self, root, installed):
        result = subprocess.run(
            ["bash", str(FWEXTRACT), "--status", "--esp", str(root / "esp"),
             "--dest", str(root / "firmware")], text=True, capture_output=True)
        self.assertEqual(result.returncode, 0 if installed else 1, result.stdout + result.stderr)
        self.assertIn("firmware_installed=" + ("yes" if installed else "no"), result.stdout.splitlines())
        return result.stdout

    def test_firmware_status_requires_a_payload(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            archive = root / "esp/vendorfw/firmware.cpio"
            archive.parent.mkdir(parents=True)
            self.assertIn("archive=missing", self.firmware_status(root, False))
            archive.touch()
            with self.subTest("empty archive"):
                self.assertIn("archive=empty", self.firmware_status(root, False))
            payload = root / "firmware/apple/isp.bin"
            payload.parent.mkdir(parents=True)
            payload.touch()
            with self.subTest("empty file"):
                self.firmware_status(root, False)
            vendor = root / "firmware/vendor"
            vendor.mkdir()
            digest = hashlib.sha256(b"controller").hexdigest()
            (vendor / ".vendorfw.manifest").write_text(
                f"FILE ../../esp/vendorfw/firmware.cpio SHA256 {digest}\n"
                f"FILE asmedia/controller.bin SHA256 {digest}")
            archive.write_bytes(b"controller")
            with self.subTest("manifest only"):
                self.assertIn("archive=present", self.firmware_status(root, False))
            controller = vendor / "asmedia/controller.bin"
            controller.parent.mkdir()
            controller.write_bytes(b"controller")
            self.firmware_status(root, True)
            self.assertEqual(archive.read_bytes(), b"controller")

    def test_firmware_status_finds_nested_and_large_installs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            nested = root / "firmware/vendor/apple/audio-tuning/board/data.bin"
            nested.parent.mkdir(parents=True)
            nested.write_bytes(b"tuning")
            with self.subTest("nested vendor files"):
                self.firmware_status(root, True)
            nested.unlink()
            radio = root / "firmware/brcm/radio.bin"
            radio.parent.mkdir()
            radio.write_bytes(b"radio")
            # A full directory used to close grep's input early and fail under pipefail.
            for i in range(1024):
                os.link(radio, radio.with_name(f"firmware-variant-{i:04d}.bin"))
            self.firmware_status(root, True)

    @unittest.skipUnless(shutil.which("cpio"), "archive round trip needs cpio")
    def test_firmware_archive_is_listed_before_install(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            source = root / "apple/radio.bin"
            source.parent.mkdir()
            source.write_bytes(b"synthetic firmware")
            archive = root / "esp/vendorfw/firmware.cpio"
            archive.parent.mkdir(parents=True)
            data = subprocess.run(
                ["cpio", "-o", "--format=newc"], cwd=root, input=b"apple/radio.bin\n",
                capture_output=True, check=True).stdout
            dest = root / "output"
            cmd = ["bash", str(FWEXTRACT), "--esp", str(root / "esp"), "--dest", str(dest)]

            # The first file is readable even when the end marker is missing.
            archive.write_bytes(data[:data.index(b"TRAILER!!!")])
            for flags in (["--dry-run"], []):
                with self.subTest(flags=flags):
                    failure = subprocess.run(cmd + flags, capture_output=True)
                    self.assertNotEqual(failure.returncode, 0)
                    self.assertFalse(dest.exists())

            archive.write_bytes(data)
            preview = subprocess.run(cmd + ["--dry-run"], text=True, capture_output=True)
            self.assertEqual(preview.returncode, 0, preview.stderr)
            self.assertIn("archive entries: 1", preview.stdout)
            self.assertFalse(dest.exists())
            marker = archive.with_name("manifest.txt")
            marker.write_text("converted")
            self.assertNotEqual(subprocess.run(cmd, capture_output=True).returncode, 0)
            self.assertFalse(dest.exists())
            marker.unlink()
            install = subprocess.run(
                ["bash", str(FWEXTRACT), "--esp", "esp", "--dest", "output"],
                cwd=root, text=True, capture_output=True)
            self.assertEqual(install.returncode, 0, install.stderr)
            self.assertEqual((dest / "apple/radio.bin").read_bytes(), source.read_bytes())

    def test_executables_and_syntax(self):
        for tool in (SETUP_HELPER, MAC_INSTALLER, MAC_BOOTSTRAP, AUDIT_16K, M1N1_STAGE, FWEXTRACT,
                     ROOT / "tools/finn-apple-firmware", ROOT / "tools/finn-touch-id", ROOT / "tools/finn-touch-id-ready",
                     ROOT / "vm/test-apple-silicon-boot.py", ROOT / "vm/build-apple-silicon-platform.sh"):
            self.assertTrue(tool.is_file(), f"missing {tool}")
            self.assertTrue(os.access(tool, os.X_OK), f"{tool} is not executable")

        for sh_script in (SETUP_HELPER, MAC_BOOTSTRAP, M1N1_STAGE, FWEXTRACT):
            res = subprocess.run(["bash", "-n", str(sh_script)], capture_output=True, text=True)
            self.assertEqual(res.returncode, 0, f"{sh_script}: {res.stderr}")

        for py_script in (MAC_INSTALLER, AUDIT_16K):
            res = subprocess.run(["python3", "-m", "py_compile", str(py_script)], capture_output=True, text=True)
            self.assertEqual(res.returncode, 0, f"{py_script}: {res.stderr}")

    def test_setup_helper_detect_apply_and_revert(self):
        cases = [
            (["--board", "j713"], True, "j713", "experimental", "aurora-edge", True),
            (["--board", "J715AP"], True, "j715", "experimental", "aurora-edge", True),
            (["--board", "j700"], True, "j700", "supported", "aurora-stable", False),
            (["--compatible", "apple,j713,apple,t8132,apple,arm-platform"], True, "j713", "experimental", "aurora-edge", True),
            (["--board", "MacBookPro15,1"], False, "", "unsupported", "", False),
        ]
        for args, is_as, board, tier, track, has_notch in cases:
            res = subprocess.run(
                [str(SETUP_HELPER), "detect", "--json", *args],
                capture_output=True,
                text=True,
                check=True,
            )
            data = json.loads(res.stdout)
            self.assertEqual(data["is_apple_silicon"], is_as, args)
            self.assertEqual(data["board_id"], board, args)
            self.assertEqual(data["support_tier"], tier, args)
            self.assertEqual(data["kernel_track"], track, args)
            self.assertEqual(data["has_notch"], has_notch, args)

        with tempfile.TemporaryDirectory() as tmp:
            subprocess.run(
                [str(SETUP_HELPER), "apply", "--board", "j713", "--root", tmp],
                capture_output=True,
                text=True,
                check=True,
            )
            conf = pathlib.Path(tmp) / "etc/finn/hardware/apple-silicon.conf"
            self.assertTrue(conf.is_file())
            conf_text = conf.read_text(encoding="utf-8")
            self.assertIn("FINN_BOARD_ID=j713", conf_text)
            self.assertIn("FINN_HAS_NOTCH=1", conf_text)
            self.assertIn("FINN_SPEAKER_SAFETY=1", conf_text)
            self.assertTrue((pathlib.Path(tmp) / "etc/modprobe.d/finn-apple-silicon.conf").is_file())
            self.assertTrue((pathlib.Path(tmp) / "etc/modules-load.d/finn-apple-silicon.conf").is_file())
            self.assertTrue((pathlib.Path(tmp) / "etc/mkinitcpio.conf.d/90-finn-apple-silicon.conf").is_file())
            self.assertTrue((pathlib.Path(tmp) / "etc/pipewire/pipewire.conf.d/90-finn-apple-silicon-dsp.conf").is_file())
            self.assertTrue((pathlib.Path(tmp) / "etc/systemd/logind.conf.d/90-finn-apple-silicon.conf").is_file())
            self.assertTrue((pathlib.Path(tmp) / "etc/profile.d/finn-apple-silicon.sh").is_file())
            self.assertTrue((pathlib.Path(tmp) / "etc/udev/rules.d/90-finn-apple-silicon.rules").is_file())
            self.assertTrue((pathlib.Path(tmp) / "etc/libinput/90-finn-apple-silicon.quirks").is_file())

            subprocess.run([str(SETUP_HELPER), "revert", "--root", tmp], check=True, capture_output=True)
            self.assertFalse(conf.exists())
            self.assertFalse((pathlib.Path(tmp) / "etc/mkinitcpio.conf.d/90-finn-apple-silicon.conf").exists())
            self.assertFalse((pathlib.Path(tmp) / "etc/pipewire/pipewire.conf.d/90-finn-apple-silicon-dsp.conf").exists())

    def test_macos_installer_safety_invariants_and_mock_flows(self):
        with tempfile.TemporaryDirectory() as tmp:
            m4_fixture = pathlib.Path(tmp) / "m4_air.json"
            m4_fixture.write_text(
                json.dumps({
                    "system": "Darwin",
                    "arch": "arm64",
                    "model": "Mac16,12",
                    "targettype": "J713AP",
                    "cpu_brand": "Apple M4",
                    "memory_gb": 16.0,
                    "macos_version": "26.2",
                    "filevault": "FileVault is On.",
                    "container_id": "disk3",
                    "store_id": "disk0s2",
                    "disk_id": "disk0",
                    "total_gb": 228.0,
                    "free_gb": 160.0,
                }),
                encoding="utf-8",
            )

            # Default inspect with mock host
            res = subprocess.run(
                [str(MAC_INSTALLER), "--mock-host", str(m4_fixture), "--json"],
                capture_output=True,
                text=True,
                check=True,
            )
            data = json.loads(res.stdout)
            self.assertEqual(data["host"]["normalized_target"], "J713")
            self.assertEqual(data["board_support"]["device_tree"], "t8132-j713")
            self.assertEqual(data["board_support"]["support_tier"], "Experimental")
            self.assertTrue(data["board_support"]["has_notch"])
            self.assertTrue(data["storage"]["can_fit_minimum_install"])

            # Default plan uses 48 GiB and 1024 MiB ESP
            plan_res = subprocess.run(
                [str(MAC_INSTALLER), "--mock-host", str(m4_fixture), "--plan", "--json"],
                capture_output=True,
                text=True,
                check=True,
            )
            default_plan = json.loads(plan_res.stdout)
            self.assertTrue(default_plan["valid"])
            self.assertEqual(default_plan["requested_finnos_gib"], 48.0)
            self.assertEqual(default_plan["esp_mib"], 1024)

            # Dry-run install succeeds with risk flag
            res = subprocess.run(
                [
                    str(MAC_INSTALLER),
                    "--mock-host", str(m4_fixture),
                    "--install", "--size-gb", "48",
                    "--i-understand-dual-boot-risks", "--dry-run", "--json",
                ],
                capture_output=True,
                text=True,
                check=True,
            )
            plan = json.loads(res.stdout)
            self.assertEqual(plan["mode"], "install-dry-run")
            self.assertTrue(plan["read_only"])
            self.assertTrue(plan["valid"])
            self.assertIn("resizeContainer", json.dumps(plan))

            # Missing risk flag MUST be refused
            refused = subprocess.run(
                [str(MAC_INSTALLER), "--mock-host", str(m4_fixture), "--install", "--size-gb", "48", "--dry-run"],
                capture_output=True,
                text=True,
            )
            self.assertNotEqual(refused.returncode, 0)

            # Starving macOS below 40 GiB floor MUST be refused
            starved = subprocess.run(
                [
                    str(MAC_INSTALLER),
                    "--mock-host", str(m4_fixture),
                    "--plan", "--size-gb", "130",
                ],
                capture_output=True,
                text=True,
            )
            self.assertNotEqual(starved.returncode, 0)

            # Intel Mac MUST be refused
            intel_fixture = pathlib.Path(tmp) / "intel.json"
            intel_fixture.write_text(
                json.dumps({
                    "system": "Darwin",
                    "arch": "x86_64",
                    "model": "MacBookPro16,1",
                    "targettype": "J152FAP",
                    "macos_version": "15.0",
                    "total_gb": 500.0,
                    "free_gb": 200.0,
                }),
                encoding="utf-8",
            )
            intel_res = subprocess.run(
                [str(MAC_INSTALLER), "--mock-host", str(intel_fixture), "--plan", "--size-gb", "48"],
                capture_output=True,
                text=True,
            )
            self.assertNotEqual(intel_res.returncode, 0)

    def test_m1n1_stage_and_16k_audit(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = pathlib.Path(tmp)
            esp = tmp_path / "esp"
            esp.mkdir()
            m1n1 = tmp_path / "m1n1.bin"
            dtb = tmp_path / "t8132-j713.dtb"
            uboot = tmp_path / "u-boot-nodtb.bin.gz"
            efi = tmp_path / "finn-bootaa64.efi"
            m1n1.write_bytes(b"M1N1")
            dtb.write_bytes(b"DTB!")
            uboot.write_bytes(b"UBT!")
            efi.write_bytes(b"MZ_EFI")

            subprocess.run(
                [
                    str(M1N1_STAGE),
                    "--esp", str(esp),
                    "--m1n1", str(m1n1),
                    "--dtb", str(dtb),
                    "--uboot", str(uboot),
                    "--boot-efi", str(efi),
                ],
                check=True,
                capture_output=True,
                text=True,
            )
            self.assertEqual((esp / "m1n1/boot.bin").read_bytes(), b"M1N1DTB!UBT!")
            self.assertEqual((esp / "EFI/BOOT/BOOTAA64.EFI").read_bytes(), b"MZ_EFI")

            # 16K audit: verify 16K-aligned passes and 4K-aligned is flagged
            elf_16k = tmp_path / "good16k.elf"
            elf_4k = tmp_path / "bad4k.elf"
            _make_minimal_elf64(elf_16k, 16384)
            _make_minimal_elf64(elf_4k, 4096)
            audit = subprocess.run(
                [str(AUDIT_16K), "--no-source-scan", "--json", str(elf_16k), str(elf_4k)],
                check=True,
                capture_output=True,
                text=True,
            )
            report = json.loads(audit.stdout)
            self.assertEqual(report["summary"]["elf_binaries_scanned"], 2)
            self.assertEqual(report["summary"]["elf_compatible"], 1)
            self.assertEqual(report["summary"]["elf_incompatible"], 1)

    def test_packaging_unit_parity_and_notch_qml_wiring(self):
        self.assertTrue(UNIT_SRC.is_file())
        self.assertTrue(UNIT_ISO.is_file())
        self.assertEqual(UNIT_SRC.read_bytes(), UNIT_ISO.read_bytes())
        self.assertTrue(PKG_LIST.is_file())
        pkg_text = PKG_LIST.read_text(encoding="utf-8")
        for pkg in ("archlinuxarm-keyring", "aura", "uboot-aurora", "speakersafetyd", "aurora-fwextract", "linux-aurora", "mesa-aurora", "vulkan-aurora"):
            self.assertIn(pkg, pkg_text)
        self.assertIn("tools/finn-apple-silicon-setup", (ROOT / "Makefile").read_text(encoding="utf-8"))
        self.assertIn("finn-apple-silicon-setup", (ROOT / "tools/CMakeLists.txt").read_text(encoding="utf-8"))
        qml_text = MENUBAR_QML.read_text(encoding="utf-8")
        self.assertIn("ShellCorona.hasNotch", qml_text)
        self.assertIn("ShellCorona.notchHeight", qml_text)

    def test_prepare_stub_local_ipsw_and_path_traversal_rejection(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = pathlib.Path(tmp)
            good_ipsw = tmp_path / "synthetic.ipsw"
            sysver_bytes = b"<plist>SystemVersion</plist>"
            restore_bytes = b"<plist>Restore</plist>"
            manifest_bytes = b"<plist>BuildManifest</plist>"
            iboot_bytes = b"IBOOT_STUB_PAYLOAD"
            with zipfile.ZipFile(good_ipsw, "w", compression=zipfile.ZIP_DEFLATED) as zf:
                zf.writestr("SystemVersion.plist", sysver_bytes)
                zf.writestr("Restore.plist", restore_bytes)
                zf.writestr("BuildManifest.plist", manifest_bytes)
                zf.writestr("Firmware/all_flash/iBoot.j713.RELEASE.im4p", iboot_bytes)
                zf.writestr("048-huge-os-image.dmg", b"SHOULD_NOT_BE_EXTRACTED")

            out_dir = tmp_path / "stage"
            res = subprocess.run(
                [
                    str(MAC_INSTALLER),
                    "--prepare-stub", str(out_dir),
                    "--local-ipsw", str(good_ipsw),
                    "--json",
                ],
                capture_output=True,
                text=True,
                check=True,
            )
            data = json.loads(res.stdout)
            self.assertEqual(data["mode"], "prepare-stub")
            self.assertFalse(data["dry_run"])
            self.assertEqual(data["source_type"], "local-ipsw")
            self.assertEqual(data["file_count"], 4)

            stub_dir = out_dir / "ipsw-stub"
            self.assertTrue((stub_dir / "SystemVersion.plist").is_file())
            self.assertTrue((stub_dir / "Restore.plist").is_file())
            self.assertTrue((stub_dir / "BuildManifest.plist").is_file())
            self.assertTrue((stub_dir / "Firmware/all_flash/iBoot.j713.RELEASE.im4p").is_file())
            self.assertFalse((stub_dir / "048-huge-os-image.dmg").exists())

            manifest_file = stub_dir / "stub-manifest.json"
            self.assertTrue(manifest_file.is_file())
            manifest = json.loads(manifest_file.read_text(encoding="utf-8"))
            by_path = {entry["path"]: entry for entry in manifest["files"]}
            self.assertEqual(by_path["SystemVersion.plist"]["sha256"], hashlib.sha256(sysver_bytes).hexdigest())
            self.assertEqual(by_path["Firmware/all_flash/iBoot.j713.RELEASE.im4p"]["sha256"], hashlib.sha256(iboot_bytes).hexdigest())

            # Path traversal MUST be rejected before writing anything outside stub_dir
            evil_ipsw = tmp_path / "evil.ipsw"
            with zipfile.ZipFile(evil_ipsw, "w") as zf:
                zf.writestr("SystemVersion.plist", sysver_bytes)
                zf.writestr("Firmware/all_flash/../../escaped.txt", b"EVIL")

            evil_out = tmp_path / "evil-stage"
            refused = subprocess.run(
                [
                    str(MAC_INSTALLER),
                    "--prepare-stub", str(evil_out),
                    "--local-ipsw", str(evil_ipsw),
                    "--json",
                ],
                capture_output=True,
                text=True,
            )
            self.assertNotEqual(refused.returncode, 0)
            self.assertFalse((evil_out / "escaped.txt").exists())
            self.assertFalse((tmp_path / "escaped.txt").exists())

    def test_prepare_stub_and_fetch_release_dry_run_json(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = pathlib.Path(tmp)
            stub_dry_dir = tmp_path / "stub-dry"
            res = subprocess.run(
                [str(MAC_INSTALLER), "--prepare-stub", str(stub_dry_dir), "--dry-run", "--json"],
                capture_output=True,
                text=True,
                check=True,
            )
            stub_plan = json.loads(res.stdout)
            self.assertEqual(stub_plan["mode"], "prepare-stub")
            self.assertTrue(stub_plan["dry_run"])
            self.assertTrue(stub_plan["read_only"])
            self.assertEqual(stub_plan["extraction_method"], "http-range-central-directory")
            self.assertIn("Firmware/all_flash/*", stub_plan["stub_patterns"])
            self.assertFalse(stub_dry_dir.exists())

            rel_dry_dir = tmp_path / "rel-dry"
            res = subprocess.run(
                [
                    str(MAC_INSTALLER),
                    "--fetch-release", str(rel_dry_dir),
                    "--board", "j713",
                    "--dry-run", "--json",
                ],
                capture_output=True,
                text=True,
                check=True,
            )
            rel_plan = json.loads(res.stdout)
            self.assertEqual(rel_plan["mode"], "fetch-release")
            self.assertTrue(rel_plan["dry_run"])
            self.assertTrue(rel_plan["read_only"])
            self.assertEqual(rel_plan["board"], "j713")
            self.assertEqual(rel_plan["release_tag"], "latest")
            self.assertIn("api.github.com/repos/Finn-Technologies/FinnOS/releases/latest", rel_plan["api_url"])
            names = [a["name"] for a in rel_plan["artifacts"]]
            self.assertEqual(
                names,
                [
                    "SHA256SUMS",
                    "finnos-apple-silicon-j713-rootfs.img.zst",
                    "m1n1-bundle-j713.tar.zst",
                ],
            )
            self.assertFalse(rel_dry_dir.exists())

    def test_apple_silicon_rootfs_builder_dry_run_json(self):
        self.assertTrue(ROOTFS_BUILDER.is_file(), f"missing {ROOTFS_BUILDER}")
        self.assertTrue(os.access(ROOTFS_BUILDER, os.X_OK), f"{ROOTFS_BUILDER} is not executable")
        res = subprocess.run(
            [str(ROOTFS_BUILDER), "--board", "j713", "--dry-run", "--json"],
            capture_output=True,
            text=True,
            check=True,
        )
        plan = json.loads(res.stdout)
        self.assertTrue(plan["dry_run"])
        self.assertEqual(plan["board"], "j713")
        self.assertEqual(plan["arch"], "aarch64")
        self.assertEqual(plan["page_size_kb"], 16)
        self.assertEqual(plan["dtb"], "t8132-j713.dtb")
        self.assertTrue(plan["artifacts"]["rootfs"].endswith("finnos-apple-silicon-j713-rootfs.img.zst"))
        self.assertTrue(plan["artifacts"]["m1n1_bundle"].endswith("m1n1-bundle-j713.tar.zst"))
        self.assertTrue(plan["artifacts"]["checksums"].endswith("SHA256SUMS"))


if __name__ == "__main__":
    unittest.main()
