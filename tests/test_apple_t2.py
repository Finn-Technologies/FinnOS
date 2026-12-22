"""Intel T2 media, offline MacBook setup and local t2linux firmware imports."""

import io
import json
import os
from pathlib import Path
import runpy
import subprocess
import tarfile
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
HELPER = ROOT / "tools/finn-macbook-setup"
FIRMWARE = ROOT / "tools/finn-t2-firmware"
BUILDER = ROOT / "base/mkfinniso"
AIR = "MacBookAir9,1"
MODULES = "t2bce_dma t2bce_core t2bce_vhci hid-apple hid-magicmouse"
PARAMS = "intel_iommu=on iommu=pt pm_async=off brcmfmac.feature_disable=0x82000"
WIFI = "brcmfmac4377b3-pcie.apple,fiji.bin"
BT = "brcmbt4377b3-apple,formosa.bin"


class T2Test(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()

    def test_air_profile_and_overrides(self):
        profile = json.loads(subprocess.check_output([HELPER, "detect", "--model", AIR, "--json"]))
        self.assertEqual(profile["input_driver"], "t2bce_vhci")
        self.assertEqual(profile["audio_driver"], "t2bce_audio")
        self.assertEqual(profile["bluetooth_driver"], "hci_bcm4377")
        self.assertEqual(profile["initramfs_modules"], MODULES)
        self.assertEqual(profile["kernel_params"], PARAMS)
        self.assertFalse(profile["needs_mbpfan"] or profile["has_touch_bar"])
        subprocess.check_output([HELPER, "apply", "--model", AIR, "--root", self.root])
        config = self.root / "etc/modules-load.d/finn-macbook.conf"
        self.assertEqual(config.read_text().splitlines()[1:], MODULES.split() + ["t2bce_audio"])
        self.assertFalse((self.root / "etc/tiny-dfr").exists())
        self.assertFalse((self.root / "etc/mbpfan.conf").exists())
        local_fan = self.root / "etc/mbpfan.conf"
        local_fan.write_text("custom\n")
        subprocess.check_output([HELPER, "revert", "--root", self.root])
        self.assertEqual(local_fan.read_text(), "custom\n")
        self.assertFalse(config.exists())
        for other in ("MacBookAir7,2", "MacBookAir9,2", "MacBookAir10,1", "MacBookPro16,5"):
            info = json.loads(subprocess.check_output([HELPER, "detect", "--model", other, "--json"]))
            self.assertNotEqual(info["generation"], "t2-2018-2020")

    def test_missing_input_module_fails_image_check(self):
        for missing in MODULES.split():
            files = "".join("drivers/" + mod + (".ko.bak\n" if mod == missing else ".ko.zst\n")
                            for mod in MODULES.split())
            result = subprocess.run([HELPER, "t2-boot", "--check"], input=files, text=True, capture_output=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(missing, result.stderr)

    def test_installer_checks_exact_package_names(self):
        # linux-t2 also satisfies a pacman query for linux.
        required = ["linux-t2", "apple-t2-audio-config"]
        for packages, valid in ((required + ["linux-firmware"], True),
                                (required + ["linux"], False),
                                (["linux-t2"], False), (["linux", required[1]], False)):
            result = subprocess.run([HELPER, "t2-boot", "--check-packages"],
                                    input="\n".join(packages), text=True, capture_output=True)
            self.assertEqual(result.returncode == 0, valid, packages)

    def test_no_generic_fallback(self):
        env = os.environ.copy()
        env.pop("FINN_REPO_URL", None)
        for options in (["--arch=aarch64"], ["--arch=x86_64", "--mode=assemble"],
                        ["--arch=x86_64"], ["--arch=x86_64", "--kernel=other"]):
            res = subprocess.run([BUILDER, "--t2", *options, self.root / "bad.iso"],
                                 env=env, text=True, capture_output=True)
            self.assertNotEqual(res.returncode, 0)
            self.assertIn("--t2", res.stderr)
            self.assertFalse((self.root / "bad.iso").exists())

    def test_t2_native_profile(self):
        def stub(name, script):
            tool = self.root / name
            tool.write_text("#!/bin/bash\nset -eu\n" + script)
            tool.chmod(0o755)

        stub("id", "echo 0")
        stub("mkarchiso", """
            while [ "$#" -gt 0 ]; do
                case "$1" in
                    -o) out="$2"; shift ;;
                    *) profile="$1" ;;
                esac
                shift
            done
            for path in efiboot grub syslinux packages.x86_64 pacman.conf; do
                cp -R "$profile/$path" "$CAPTURE/"
            done
            cd "$profile/airootfs"
            cp -R etc/mkinitcpio.d usr/share/finn/t2 "$CAPTURE/"
            test -x usr/local/bin/finn-t2-firmware
            test -x usr/local/bin/finn-macbook-setup
            grep -qx t2bce_audio usr/lib/modules-load.d/finn-t2.conf
            touch "$out/test.iso"
        """)
        stub("lsinitcpio", "printf 'usr/lib/modules/test/%s.ko.zst\\n' " + MODULES)
        env = dict(os.environ, PATH=str(self.root) + os.pathsep + os.environ["PATH"],
                   CAPTURE=str(self.root), FINN_SKIP_HOMEBREW="1",
                   FINN_SKIP_LIVE_SUITE="1", FINN_REQUIRE_LIVE_RECOVERY="0",
                   FINN_REPO_URL="file:///test/finnos/os/x86_64")
        result = subprocess.run([BUILDER, "--t2", "--arch=x86_64", self.root / "test.iso"],
                                env=env, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        packages = (self.root / "packages.x86_64").read_text().splitlines()
        self.assertIn("linux-t2", packages)
        self.assertIn("apple-t2-audio-config", packages)
        self.assertNotIn("linux", packages)
        self.assertIn("linux", (ROOT / "base/packages.x86_64").read_text().splitlines())
        self.assertIn("SigLevel = Required\nServer = file:///test/finnos/os/x86_64",
                      (self.root / "pacman.conf").read_text())
        self.assertFalse((self.root / "mkinitcpio.d/linux.preset").exists())
        preset = (self.root / "mkinitcpio.d/linux-t2.preset").read_text()
        self.assertIn('/boot/vmlinuz-linux"', preset)
        self.assertIn('/usr/share/finn/t2/mkinitcpio.conf"', preset)
        wrapper = (self.root / "t2/mkinitcpio.conf").read_text()
        for config in ("airootfs", "installed"):
            source = ROOT / "base" / config / "etc/mkinitcpio.conf"
            script = wrapper.replace("/etc/mkinitcpio.conf", str(source)) + 'echo "${MODULES[*]} ${HOOKS[*]}"'
            output = subprocess.check_output(["bash", "-c", script], text=True)
            self.assertIn(MODULES, output)
            self.assertEqual("archiso" in output, config == "airootfs")
            self.assertEqual("virtio_gpu" in output, config == "installed")
        for menu, count in (("efiboot/loader/entries/01-finnos-install.conf", 1),
                            ("efiboot/loader/entries/02-finnos-live.conf", 1),
                            ("syslinux/syslinux.cfg", 2), ("grub/grub.cfg", 1)):
            self.assertEqual((self.root / menu).read_text().count(PARAMS), count, menu)


class T2FirmwareTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.archive = self.root / "firmware.tar"
        self.dest = self.root / "brcm"
        self.api = runpy.run_path(str(FIRMWARE))
        self.profile = json.loads(subprocess.check_output([HELPER, "detect", "--model", AIR, "--json"]))

    def pack(self, entries):
        with tarfile.open(self.archive, "w") as tar:
            for name, data in entries:
                info = tarfile.TarInfo(name)
                if isinstance(data, bytes):
                    info.size = len(data)
                    tar.addfile(info, io.BytesIO(data))
                else:
                    info.type, info.linkname = data
                    tar.addfile(info)

    def test_method_two_local_import(self):
        alias = "brcmfmac4377b3-pcie.apple,fiji-m.bin"
        calibration = "brcmbt4377b3-apple,formosa.ptb"
        self.pack([(WIFI, b"demo"), (alias, (tarfile.LNKTYPE, WIFI)), (BT, b"bt"),
                   (calibration, b"ptb"), ("brcmfmac4364b2-pcie.apple,test.bin", b"another chip")])
        output = subprocess.check_output([FIRMWARE, self.archive, "--model", AIR], text=True)
        self.assertIn("Preview only", output)
        self.assertNotIn("Bluetooth needs", output)
        self.assertEqual(list(self.root.iterdir()), [self.archive])
        selected = self.api["select_files"](self.archive, self.profile)
        self.assertEqual(selected, {WIFI: b"demo", alias: b"demo", BT: b"bt", calibration: b"ptb"})
        self.assertEqual(self.api["install"](selected, self.dest), 4)
        self.assertEqual(self.api["install"](selected, self.dest), 0)
        self.assertEqual((self.dest / alias).read_bytes(), b"demo")

    def test_expected_names_need_no_archive_and_follow_the_model(self):
        for model in (AIR, "MacBookPro16,3", "MacBookAir8,2"):
            output = subprocess.check_output([FIRMWARE, "--expect", "--model", model],
                                             cwd=self.root, text=True)
            self.assertIn(model, output)
            if model == "MacBookAir8,2":
                self.assertIn("brcmfmac4364b3-pcie.apple", output)
                self.assertNotIn("4377", output)
            else:
                self.assertIn("brcmfmac4377b3-pcie.apple", output)
                self.assertIn("brcmbt4377b3-apple,", output)
                self.assertIn(".ptb", output)
                self.assertNotIn("4364", output)
        self.assertEqual(list(self.root.iterdir()), [])

    def test_expected_names_are_preview_only(self):
        for args in (["--expect", "--install", "--accept-license"],
                     ["--expect", "--model", "MacBookAir10,1"],
                     ["--model", AIR]):
            res = subprocess.run([FIRMWARE, *args], cwd=self.root, capture_output=True, text=True)
            self.assertNotEqual(res.returncode, 0)
            self.assertNotIn("Traceback", res.stderr)
        self.assertEqual(list(self.root.iterdir()), [])

    def test_bluetooth_calibration_must_match_its_binary(self):
        other = "brcmfmac4364b3-pcie.apple,other.bin"
        self.pack([(WIFI, b"wifi"), (BT, b"bt"), ("brcmbt4377b3-apple,other.ptb", b"ptb"),
                   (other, b"not for this chip")])
        output = subprocess.check_output([FIRMWARE, self.archive, "--model", AIR], text=True)
        self.assertIn("both .bin and .ptb", output)
        self.assertIn(BT, output)
        self.assertIn(WIFI, output)
        self.assertNotIn(other, output)
        self.assertEqual(list(self.root.iterdir()), [self.archive])

    def test_no_writes_from_model_override_or_missing_consent(self):
        for args in ([], ["--model", AIR, "--accept-license"]):
            result = subprocess.run([FIRMWARE, self.archive, "--install", *args],
                                    capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("--accept-license", result.stderr)

    def test_bluetooth_selection_follows_the_t2_profile(self):
        other = "brcmfmac4364b3-pcie.apple,board.bin"
        self.pack([(WIFI, b"wifi"), (BT, b"bt"), (other, b"other")])
        output = subprocess.check_output([FIRMWARE, self.archive, "--model", AIR], text=True)
        self.assertIn("both .bin and .ptb", output)
        for model in ("MacBookPro15,4", "MacBookPro16,3", "MacBookPro16,1", "MacBookAir8,2"):
            profile = json.loads(subprocess.check_output([HELPER, "detect", "--model", model, "--json"]))
            selected = self.api["select_files"](self.archive, profile)
            if model in ("MacBookPro15,4", "MacBookPro16,3"):
                self.assertEqual(set(selected), {WIFI, BT})
            else:
                self.assertEqual(set(selected), {other})

    def test_conflict_does_not_install_partial_firmware(self):
        self.dest.mkdir()
        (self.dest / BT).write_bytes(b"keep")
        files = {WIFI: b"new", BT: b"conflict"}
        with self.assertRaises(ValueError):
            self.api["install"](files, self.dest)
        self.assertFalse((self.dest / WIFI).exists())
        self.assertEqual((self.dest / BT).read_bytes(), b"keep")
        (self.dest / WIFI).symlink_to(self.dest / BT)
        with self.assertRaises(ValueError):
            self.api["install"]({WIFI: b"keep"}, self.dest)

    def test_reject_wrong_radio_paths_duplicates_and_links(self):
        for entries in ([("brcmfmac4364b2-pcie.apple,test.bin", b"x")],
                        [(WIFI, b"x"), (WIFI, b"y")],
                        [(WIFI, b"x"), ("../bad", b"bad")],
                        [(WIFI, b"x"), (BT, (tarfile.SYMTYPE, WIFI))],
                        [(WIFI, b"x"), (BT, (tarfile.LNKTYPE, "../bad"))]):
            self.pack(entries)
            with self.assertRaises(ValueError):
                self.api["select_files"](self.archive, self.profile)


if __name__ == "__main__":
    unittest.main()
