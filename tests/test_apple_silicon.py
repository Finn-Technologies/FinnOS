#!/usr/bin/env python3
"""Tests for Apple Silicon hardware bring-up, boot chain, notch UI, and macOS installer."""

import json
import os
import pathlib
import struct
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parent.parent
SETUP_HELPER = ROOT / "tools/finn-apple-silicon-setup"
MAC_INSTALLER = ROOT / "tools/finn-mac-install"
MAC_BOOTSTRAP = ROOT / "tools/finn-mac-install-bootstrap.sh"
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
    def test_executables_and_syntax(self):
        for tool in (SETUP_HELPER, MAC_INSTALLER, MAC_BOOTSTRAP, AUDIT_16K, M1N1_STAGE, FWEXTRACT):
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
        for pkg in ("m1n1", "uboot-asahi", "speakersafetyd", "asahi-fwextract", "linux-aurora"):
            self.assertIn(pkg, pkg_text)
        self.assertIn("tools/finn-apple-silicon-setup", (ROOT / "Makefile").read_text(encoding="utf-8"))
        self.assertIn("finn-apple-silicon-setup", (ROOT / "tools/CMakeLists.txt").read_text(encoding="utf-8"))
        qml_text = MENUBAR_QML.read_text(encoding="utf-8")
        self.assertIn("ShellCorona.hasNotch", qml_text)
        self.assertIn("ShellCorona.notchHeight", qml_text)


if __name__ == "__main__":
    unittest.main()
