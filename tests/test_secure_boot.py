"""Exercise the signed installer against files only. No block device or live keys."""
import hashlib
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
import uuid
from unittest import mock


ROOT = Path(__file__).resolve().parents[1]
BUILDER = ROOT / "base/mkfinnsecure"
BACKEND = ROOT / "vm/finn-secure-boot.sh"


class SecureBuildTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name)
        self.module = runpy.run_path(str(BUILDER))

    def test_refuses_output_overwrite_and_unpaired_keys(self):
        protected = self.work / "existing.img"
        protected.write_bytes(b"preserve")
        for flags, error in [
                (["--output", str(protected)], "new .img"),
                (["--output", "unused.img", "--key", "key"], "--key and --cert")]:
            run = subprocess.run([sys.executable, str(BUILDER), "--iso", "unused",
                                  "--sha256", "0" * 64, *flags], text=True, capture_output=True)
            self.assertNotEqual(run.returncode, 0)
            self.assertIn(error, run.stderr)
        self.assertEqual(protected.read_bytes(), b"preserve")

    def test_bad_input_digest_prevents_extraction(self):
        iso = self.work / "input.iso"
        iso.write_bytes(b"untrusted")
        with mock.patch("subprocess.run") as invoked:
            with self.assertRaisesRegex(ValueError, "SHA-256"):
                self.module["build"](mock.Mock(iso=iso, sha256="0" * 64), self.work)
            invoked.assert_not_called()

    def test_no_signing_an_independent_kernel(self):
        with mock.patch("subprocess.run") as invoked:
            self.module["sign"](self.work, ("private", "certificate"), "test",
                                "root=UUID=test", self.work / "overlay")
        build, check = [call.args[0] for call in invoked.call_args_list]
        self.assertEqual(build[:2], ("ukify", "build"))
        self.assertIn("--no-sign-kernel", build)
        self.assertEqual(build.count("--initrd"), 2)
        self.assertEqual(check, ("sbverify", "--cert", "certificate", self.work / "test.efi"))

    def test_rejects_changed_loader_package_offline(self):
        name, version, *_ = self.module["PACKAGES"][0]
        (self.work / f"{name}_{version}_amd64.deb").write_bytes(b"unexpected")
        with mock.patch("subprocess.run") as invoked:
            with self.assertRaisesRegex(ValueError, "SHA-256"):
                self.module["loaders"](self.work, self.work, {})
            invoked.assert_not_called()

    def test_signed_overlay_binds_every_payload_and_the_installed_root(self):
        root_id = str(uuid.uuid4())
        payloads = {}
        for i, name in enumerate(("EFI/BOOT/BOOTX64.EFI", "EFI/BOOT/mmx64.efi",
                                  "FINNOS.CER", "finn/installed.efi", self.module["ROOT"])):
            payloads[name] = self.work / str(i)
            payloads[name].write_bytes(name.encode())
        (self.work / "owner.key").write_bytes(b"private")
        with mock.patch("subprocess.run") as invoked:
            self.module["live_overlay"](self.work, 'HOOKS="archiso"', root_id, payloads)
        files = set(invoked.call_args.kwargs["input"].decode().splitlines())
        self.assertEqual(files, {"config", "hooks", "hooks/finnsecure", "finn-secure",
                                 "finn-secure/manifest", "finn-secure/root.uuid",
                                 "finn-secure/finn-install.sh", "finn-secure/finn-chroot.sh",
                                 "finn-secure/finn-secure-boot.sh", "finn-secure/finn-verify-image.py"})
        stage = self.work / "stage"
        self.assertIn('HOOKS="$HOOKS finnsecure"', (stage / "config").read_text())
        self.assertTrue((stage / "hooks/finnsecure").stat().st_mode & 0o111)
        self.assertEqual((stage / "finn-secure/root.uuid").read_text().strip(), root_id)
        manifest = (stage / "finn-secure/manifest").read_text().splitlines()
        self.assertEqual(manifest, [f"{hashlib.sha256(p.encode()).hexdigest()}  {p}"
                                    for p in sorted(payloads)])

    def test_rejects_a_shared_private_key_before_exporting_certificate(self):
        key = self.work / "owner.key"
        key.write_bytes(b"private")
        key.chmod(0o640)
        with mock.patch("subprocess.run") as invoked:
            with self.assertRaisesRegex(ValueError, "only by its owner"):
                self.module["signing_pair"](self.work, self.work, key, self.work / "owner.pem")
            invoked.assert_not_called()


class SecureInstallerTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.work = Path(directory.name)
        (self.work / "efi/efivars").mkdir(parents=True)
        (self.work / "root/usr/bin").mkdir(parents=True)
        (self.work / "root/var/lib/pacman/local").mkdir(parents=True)
        (self.work / "metadata").mkdir()
        self.variable = self.work / "efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"
        self.variable.write_bytes(b"\x07\0\0\0\x01")
        (self.work / "metadata/root.uuid").write_text(str(uuid.uuid4()) + "\n")
        files = ("EFI/BOOT/BOOTX64.EFI", "EFI/BOOT/mmx64.efi", "finn/installed.efi",
                 "finn/x86_64/airootfs.sfs")
        with (self.work / "metadata/manifest").open("w") as manifest:
            for name in files:
                path = self.work / "usb" / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(name.encode())
                manifest.write(f"{hashlib.sha256(name.encode()).hexdigest()}  {name}\n")

    def backend(self, commands):
        setup = """
set -eu -o pipefail
source "$1"
die() { echo "$*" >&2; exit 3; }
uname() { echo x86_64; }
efibootmgr() { exit 99; }
if [ "$(command uname -s)" = Darwin ]; then
    sha256sum() { shasum -a 256 "$@"; }
    install() { mkdir -p "$(dirname "$3")"; cp "$2" "$3"; }
fi
SYS_EFI="$PWD/efi" LIVE_AIROOTFS="$PWD/root" LIVE_BOOTMNT="$PWD/usb"
TABLE_KIND=gpt FIRMWARE_ARG=uefi INSTALL_MODE=clean AB_SLOTS=0 CREATE_RECOVERY_PART=0 IMAGE_ARG=""
"""
        return subprocess.run(["bash", "-c", setup + commands, "_", str(BACKEND)],
                              cwd=self.work, text=True, capture_output=True)

    def test_install_stages_the_disk_image_and_detects_changed_bytes(self):
        result = self.backend("""
secure_preflight "$PWD/metadata"
secure_stage "$LIVE_BOOTMNT" "$PWD/esp"
secure_verify metadata/manifest "$PWD/esp"
""")
        self.assertEqual(result.returncode, 0, result.stderr)
        uki = self.work / "esp/EFI/BOOT/grubx64.efi"
        self.assertEqual(uki.read_bytes(), b"finn/installed.efi")
        uki.write_bytes(b"changed")
        result = self.backend('secure_verify metadata/manifest "$PWD/esp"')
        self.assertIn("failed verification", result.stderr)
        self.assertNotEqual(result.returncode, 0)

    def test_unsupported_layout_and_payload_fail_before_installation(self):
        for flag in ("AB_SLOTS=1", "CREATE_RECOVERY_PART=1", "INSTALL_MODE=repair-boot", "TABLE_KIND=mbr",
                     "FIRMWARE_ARG=bios", "IMAGE_ARG=another.sfs"):
            with self.subTest(flag=flag):
                result = self.backend(flag + '; secure_preflight "$PWD/metadata"')
                self.assertEqual(result.returncode, 3, result.stderr)
        self.variable.write_bytes(b"\x07\0\0\0\0")
        self.assertIn("must be active", self.backend('secure_preflight "$PWD/metadata"').stderr)

    def test_changed_media_fails_preflight(self):
        (self.work / "usb/finn/installed.efi").write_bytes(b"other")
        result = self.backend('secure_preflight "$PWD/metadata"')
        self.assertEqual(result.returncode, 3, result.stderr)
        self.assertIn("Refusing to partition", result.stderr)

    def test_missing_or_invalid_signed_metadata_fails_preflight(self):
        path = self.work / "metadata/root.uuid"
        path.write_text("/dev/sda\n")
        self.assertIn("Invalid signed root UUID",
                      self.backend('secure_preflight "$PWD/metadata"').stderr)
        path.unlink()
        self.assertIn("Missing signed installation metadata",
                      self.backend('secure_preflight "$PWD/metadata"').stderr)
