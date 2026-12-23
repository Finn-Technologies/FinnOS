"""Check the school media profile without downloading or installing packages."""

import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from fnmatch import fnmatchcase
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def extracted(path):
    included = True
    for line in (ROOT / "base/pacman.conf").read_text().splitlines():
        if line.startswith("NoExtract"):
            for pattern in line.split("=", 1)[1].split():
                if fnmatchcase(path, pattern.lstrip("!")):
                    included = pattern.startswith("!")
    return included


class SchoolMediaTest(unittest.TestCase):
    def test_arm_console_requires_the_configured_utf8_locale(self):
        script = (ROOT / "base/mkfinniso").read_text()
        start = script.index("generate_live_locale() {")
        function = script[start:script.index("\n}", start) + 2]
        build = script[script.index("build_native_aarch64() {"):]
        call = build.index('generate_live_locale "$live"')
        self.assertLess(build.index('stage_overlay "$live"'), call)
        self.assertLess(call, build.index('arch-chroot "$live" mkinitcpio'))
        live = ROOT / "base/airootfs"
        lang = (live / "etc/locale.conf").read_text().strip().removeprefix("LANG=")
        self.assertIn(lang + " UTF-8", (live / "etc/locale.gen").read_text().splitlines())
        stub = r"""
die() { echo "$1" >&2; exit 1; }
arch-chroot() {
    test "$1" = "$root" || exit 91
    shift
    case "$*" in
        "env LC_ALL=C locale-gen") echo generated; return "$generation" ;;
        "env LC_ALL=$expected_lang locale charmap") echo "$result_encoding" ;;
        *) exit 92 ;;
    esac
}
root=$1 expected_lang=$2 generation=$3 result_encoding=$4
"""
        for status, encoding, ok in ((0, "UTF-8", True), (1, "UTF-8", False),
                                     (0, "ANSI_X3.4-1968", False)):
            with self.subTest(status=status, encoding=encoding):
                result = subprocess.run(["bash", "-euc", stub + function + '\ngenerate_live_locale "$root"',
                                         "test", live, lang, str(status), encoding],
                                        text=True, capture_output=True, check=False)
                self.assertEqual(result.stdout.strip(), "generated")
                self.assertEqual(result.returncode, 0 if ok else 1, result.stderr)

    def test_boot_menus_select_the_installers_serial_console(self):
        script = (ROOT / "base/mkfinniso").read_text()
        start = script.index("stage_boot_menus() {")
        function = script[start:script.index("\n}", start) + 2]
        for arch, console in (("aarch64", "ttyAMA0"), ("x86_64", "ttyS0")):
            with self.subTest(arch=arch), tempfile.TemporaryDirectory() as temp:
                profile = Path(temp)
                subprocess.run(["bash", "-euc", 'HERE=$1 ARCH=$2\n' + function +
                                '\nstage_boot_menus "$3"', "stage", ROOT / "base", arch, profile],
                               check=True)
                entries = list((profile / "efiboot/loader/entries").glob("*.conf"))
                self.assertTrue(entries)
                for entry in [profile / "grub/grub.cfg", *entries]:
                    ports = [word for word in entry.read_text().split()
                             if word.startswith("console=") and ",115200" in word]
                    self.assertEqual(ports, [f"console={console},115200"], entry.name)
                self.assertFalse(list(profile.rglob("*.bak")))

    def test_arm_media_supplies_the_package_builder_key(self):
        manifest = (ROOT / "base/packages.aarch64").read_text()
        self.assertEqual(manifest.splitlines().count("archlinuxarm-keyring"), 1)
        for suffix in (".gpg", "-trusted", "-revoked"):
            self.assertTrue(extracted("usr/share/pacman/keyrings/archlinuxarm" + suffix))

    def test_managed_shares_have_offline_mount_helpers_on_both_architectures(self):
        for arch in ("aarch64", "x86_64"):
            lines = (ROOT / "base" / f"packages.{arch}").read_text().splitlines()
            packages = [line.partition("#")[0].strip() for line in lines]
            for package in ("cifs-utils", "nfs-utils"):
                self.assertEqual(packages.count(package), 1, (arch, package))

    def test_checkout_owner_does_not_control_the_installed_root(self):
        script = (ROOT / "base/mkfinniso").read_text()
        start = script.index("stage_tree() {")
        functions = script[start:script.index("\n}", script.index("stage_sources() {")) + 2]
        with tempfile.TemporaryDirectory() as temp:
            source, dest = Path(temp) / "checkout", Path(temp) / "live"
            overlay = source / "base/airootfs"
            for path in ("etc/systemd/system", "usr/local/bin", "root"):
                (overlay / path).mkdir(parents=True)
            (overlay / "etc").chmod(0o777)
            (overlay / "usr/local/bin/program").write_text("#!/bin/sh\n")
            (overlay / "etc/systemd/system/link").symlink_to("/usr/lib/systemd/system/test.service")
            (source / "vm").mkdir()
            for name in ("finn-directory.py", "finn-login-directory.pam"):
                (source / "vm" / name).write_text(name)
            data = dest / "usr/lib/service"
            data.mkdir(parents=True)
            # On native builders exercise both a foreign checkout and a service
            # identity that must survive staging. Other hosts still check modes.
            if os.geteuid() == 0 and sys.platform == "linux":
                for entry in [source, *source.rglob("*")]:
                    os.chown(entry, 1001, 1001, follow_symlinks=False)
                os.chown(data, 80, 80)
            before = data.stat()
            subprocess.run(["bash", "-euc", 'set -o pipefail\nROOT=$1\nHERE=$1/base\n'
                            'say() { :; }\ndie() { echo "$*"; exit 9; }\n' + functions +
                            '\nstage_overlay "$2"\nstage_sources "$2/opt/finnos"',
                            "stage", source, dest], check=True)
            self.assertEqual((data.stat().st_uid, data.stat().st_gid), (before.st_uid, before.st_gid))
            self.assertTrue((dest / "etc/systemd/system/link").is_symlink())
            for entry in [dest, *dest.rglob("*")]:
                if entry == data:
                    continue
                meta = entry.lstat()
                self.assertEqual(meta.st_uid, os.geteuid(), entry)
                if os.geteuid() == 0 and sys.platform == "linux":
                    self.assertEqual(meta.st_gid, 0, entry)
                if not entry.is_symlink():
                    self.assertFalse(meta.st_mode & 0o022, entry)
            for name in ("finn-directory.py", "finn-login-directory.pam"):
                path = dest / "usr/local/libexec/finn-school" / name
                self.assertEqual(path.read_text(), name)
                self.assertEqual(path.stat().st_mode & 0o777, 0o644)

    def test_translations_survive_package_filtering(self):
        for locale in ("de", "tr"):
            self.assertTrue(extracted(f"usr/share/locale/{locale}/LC_MESSAGES/coreutils.mo"))
            self.assertTrue(extracted(f"usr/share/qt6/translations/qtbase_{locale}.qm"))
        for location in ("resources", "translations"):
            for locale in ("de", "tr", "en-US", "it"):
                path = f"usr/share/qt6/{location}/qtwebengine_locales/{locale}.pak"
                self.assertTrue(extracted(path), path)

    def test_bytecode_filter_preserves_source_and_sourceless_modules(self):
        for prefix in ("usr/lib/python3.14", "usr/lib/python3.14/site-packages/example"):
            self.assertTrue(extracted(prefix + "/module.py"))
            self.assertTrue(extracted(prefix + "/module.pyc"))
            for suffix in ("", ".opt-1", ".opt-2"):
                self.assertFalse(extracted(prefix + f"/__pycache__/module.cpython-314{suffix}.pyc"))

    def test_required_live_recovery_cannot_be_skipped(self):
        script = (ROOT / "base/mkfinniso").read_text()
        start = script.index("stage_live_recovery() {")
        function = script[start:script.index("\n}", start) + 2]
        result = subprocess.run([
            "bash", "-euc", 'die() { echo "$*"; exit 9; }\n' + function +
            '\nFINN_REQUIRE_LIVE_RECOVERY=1 FINN_SKIP_LIVE_SUITE=1 stage_live_recovery unused'
        ], capture_output=True, text=True, check=False)
        self.assertEqual(result.returncode, 9)
        self.assertIn("conflicts", result.stdout)

    @unittest.skipUnless(shutil.which("git"), "needs Git to create a checkout")
    def test_checkout_stages_current_tracked_files_without_local_drafts(self):
        script = (ROOT / "base/mkfinniso").read_text()
        functions = script[script.index("stage_tree() {"):
                           script.index("\n}", script.index("stage_sources() {")) + 2]
        with tempfile.TemporaryDirectory() as temp:
            source, dest = Path(temp) / "checkout", Path(temp) / "live"
            overlay = source / "base/airootfs"
            for path in ("etc/systemd/system", "usr/local/bin", "root"):
                (overlay / path).mkdir(parents=True)
            (source / "vm").mkdir()
            for name in ("finn-directory.py", "finn-login-directory.pam"):
                (source / "vm" / name).write_text(name)
            path = Path("vm/script with spaces\nand newline")
            (source / path).write_text("old")
            (source / "binary").write_bytes(b"\x00#!")
            (overlay / "etc/hostname").write_text("finnos")
            (overlay / "etc/alias").symlink_to("hostname")
            (source / "docs/screens").mkdir(parents=True)
            (source / "docs/screens/preview.png").write_text("screenshot")
            subprocess.run(["git", "init", "-q", source], check=True)
            subprocess.run(["git", "-C", source, "add", "-f", "."], check=True)
            (source / path).write_text("#!/bin/bash\necho changed\n")
            (source / "draft.md").write_text("local")
            (overlay / "etc/local.conf").write_text("private")
            subprocess.run(["bash", "-euo", "pipefail", "-c", 'ROOT=$1\nHERE=$1/base\n'
                            'say() { :; }\ndie() { echo "$*"; exit 9; }\n' + functions +
                            '\nstage_overlay "$2"\nstage_sources "$2/opt/finnos"',
                            "stage", source, dest], check=True)
            payload = dest / "opt/finnos"
            self.assertEqual((payload / path).read_bytes(), (source / path).read_bytes())
            self.assertTrue(os.access(payload / path, os.X_OK))
            self.assertFalse(os.access(payload / "binary", os.X_OK))
            self.assertTrue((dest / "etc/alias").is_symlink())
            self.assertEqual((dest / "etc/alias").read_text(), "finnos")
            self.assertFalse((dest / "etc/local.conf").exists())
            for excluded in (".git", "draft.md", "base/airootfs/etc/local.conf", "docs/screens/preview.png"):
                self.assertFalse((payload / excluded).exists(), excluded)

    def test_source_payload_preserves_artwork_and_drops_local_captures(self):
        script = (ROOT / "base/mkfinniso").read_text()
        start = script.index("stage_tree() {")
        function = script[start:script.index("\n}", script.index("stage_sources() {")) + 2]
        keep = ["assets/wallpaper/field.png", "src/ui/i18n/de.json", "vm/finn-install.sh",
                "docs/networking.md", "base/airootfs/usr/share/plymouth/themes/finnos/mark.png"]
        omit = [".captures/student/desktop.png", "docs/network-settings/dialog.png",
                "docs/system-map.html", "tests/__pycache__/test.cpython-314.pyc",
                "tests/unit/test.dSYM/Contents/Resources/data", "src/boot/finn-bootx64.efi",
                "rust/target/release/finn-open", "dist/old", "disk.qcow2"]
        with tempfile.TemporaryDirectory() as temp:
            source, dest = Path(temp) / "source", Path(temp) / "dest"
            for path in keep + omit:
                (source / path).parent.mkdir(parents=True, exist_ok=True)
                (source / path).write_text("sample")
            subprocess.run(["bash", "-euc", 'ROOT=$1\nsay() { :; }\n' + function +
                            '\nstage_sources "$2"', "stage", source, dest], check=True)
            for path in keep:
                self.assertEqual((dest / path).read_text(), "sample")
            for path in omit:
                self.assertFalse((dest / path).exists(), path)


if __name__ == "__main__":
    unittest.main()
