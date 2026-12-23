"""The runtime package is the thing the OTA frontend installs.

Host checks cover the source archive, version, asset name and required files.
The archive test stops at the makepkg boundary and needs no network.
"""

import hashlib
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import tempfile
import unittest


ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


class RuntimeReleaseTest(unittest.TestCase):

    def read(self, *parts):
        with open(os.path.join(ROOT, *parts), "r", encoding="utf-8") as handle:
            return handle.read()

    def test_version_is_a_pacman_version(self):
        version = self.read("VERSION").strip()
        self.assertRegex(version, r"^[0-9]+(\.[0-9]+)+([A-Z]|([._+~-][0-9A-Za-z]+)*)$")

    @unittest.skipUnless(getattr(os, "getuid", lambda: 0)() and shutil.which("git") and shutil.which("sha256sum"),
                         "requires a non-root packaging user, git and sha256sum")
    def test_runtime_sources_exclude_local_files_and_stale_build_outputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "checkout"
            tools = Path(tmp) / "commands"
            tools.mkdir()
            (root / "scripts").mkdir(parents=True)
            script = root / "scripts/build-runtime-pkg.sh"
            shutil.copy2(Path(ROOT) / "scripts" / script.name, script)
            (root / "VERSION").write_text("1.0.0\n")
            (root / "source file").write_text("tracked\n")
            env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
            subprocess.run(["git", "init", "-q"], cwd=root, check=True, env=env)
            subprocess.run(["git", "add", "."], cwd=root, check=True, env=env)
            (root / "source file").write_text("working copy\n")
            (root / "draft.txt").touch()
            for stale in ("rust/target/debug/finn-open", "src/boot/finn-bootx64.efi"):
                path = root / stale
                path.parent.mkdir(parents=True)
                path.touch()

            # Inspect the actual source tarball and stop before any compilation.
            probe = tools / "makepkg"
            probe.write_text("#!/bin/sh\nset -e\ntar -tzf finnos-runtime.tar.gz\n"
                             "tar -xOzf finnos-runtime.tar.gz 'finnos-runtime/source file'\nexit 77\n")
            probe.chmod(0o755)
            (tools / "fakeroot").symlink_to(probe)
            (tools / "uname").write_text("#!/bin/sh\necho aarch64\n")
            (tools / "uname").chmod(0o755)
            env["PATH"] = f"{tools}:{env['PATH']}"
            for checkout in (True, False):
                if not checkout:
                    (root / ".git").rename(Path(tmp) / "metadata")
                    (root / "draft.txt").unlink()
                with self.subTest(checkout=checkout):
                    result = subprocess.run([str(script)], cwd=root, text=True, capture_output=True, env=env)
                    self.assertEqual(result.returncode, 77, result.stderr)
                    self.assertIn("working copy", result.stdout)
                    self.assertNotIn("draft.txt", result.stdout)
                    self.assertNotIn("rust/target/", result.stdout)
                    self.assertNotIn("finn-bootx64.efi", result.stdout)

    def test_builder_is_executable_and_names_the_release_asset(self):
        path = os.path.join(ROOT, "scripts", "build-runtime-pkg.sh")
        mode = os.stat(path).st_mode
        self.assertTrue(mode & stat.S_IXUSR)
        body = self.read("scripts", "build-runtime-pkg.sh")
        self.assertIn("finnos-runtime-$VERSION-$ARCH.pkg.tar.zst", body)
        self.assertIn("sha256sum", body)
        self.assertIn("makepkg", body)

    def test_package_carries_the_runtime_not_just_the_binaries(self):
        body = self.read("scripts", "build-runtime-pkg.sh")
        for path in (
            "usr/share/finn/version",
            "usr/lib/systemd/system/finn-comp.service",
            "usr/lib/systemd/system/finn-session.service",
            "usr/lib/systemd/system/finn-shell.service",
            "usr/lib/systemd/system/finn-wallpaper.service",
            "usr/lib/sysusers.d/finn.conf",
            "usr/lib/tmpfiles.d/finn.conf",
            "usr/lib/systemd/system/seatd.service.d/finn-runtime.conf",
            "usr/lib/tmpfiles.d/finn-seatd.conf",
        ):
            with self.subTest(path=path):
                self.assertIn(path, body)

    def test_desktop_packages_can_share_a_root_with_the_filesystem(self):
        with tempfile.TemporaryDirectory() as tmp:
            recipe = Path(ROOT) / "base/pkgbuilds/finn-filesystem/PKGBUILD"
            subprocess.run(["bash", "-ec", 'source "$1"; package; printf "%s\\n" "${backup[@]}" > "$2"',
                            "stage", str(recipe), f"{tmp}/backup"], check=True,
                           env={**os.environ, "pkgdir": tmp, "startdir": str(recipe.parent)})
            inventory = "var/lib/finn/installed"
            self.assertTrue((Path(tmp) / inventory).read_text().strip())
            self.assertIn(inventory, (Path(tmp) / "backup").read_text().splitlines())
            for script, alternative in (("scripts/build-runtime-pkg.sh", "finnos-compose"),
                                        ("base/pkgbuilds/finnos-compose/PKGBUILD", "finnos-runtime")):
                with self.subTest(script=script):
                    body = self.read(script)
                    self.assertIn(f"conflicts=('{alternative}')", body)
                    for path in ("usr/lib/tmpfiles.d/finn.conf", "usr/lib/sysusers.d/finn.conf",
                                 "etc/ld.so.conf.d/finn-runtime.conf"):
                        self.assertFalse((Path(tmp) / path).exists(), path)
                        self.assertIn(path, body)
                    self.assertIn("/usr/local/lib", body)

    def test_pdf_and_qml_are_runtime_dependencies(self):
        for script in ("scripts/build-runtime-pkg.sh", "base/pkgbuilds/finnos-compose/PKGBUILD"):
            with self.subTest(script=script):
                body = self.read(script)
                depends = re.search(r"^depends=\(([^)]*)\)", body, re.MULTILINE)
                self.assertIsNotNone(depends)
                packages = set(re.findall(r"'([^']+)'", depends.group(1)))
                self.assertFalse({"qt6-webengine", "qt6-declarative", "qt6-svg", "libcups", "qpdf"} - packages)

    def test_login_and_recovery_packages_include_their_service_dependencies(self):
        units = {"finn-greeter.service", "finn-recovery.service", "finn-session.service"}
        for name in tuple(units):
            service = self.read("base", name)
            for line in re.findall(r"^(?:Wants|Requires)=(.*)$", service, re.MULTILINE):
                units.update(unit for unit in line.split() if unit.startswith("finn-"))
        for script in ("scripts/build-runtime-pkg.sh", "base/pkgbuilds/finnos-compose/PKGBUILD"):
            with self.subTest(script=script):
                body = self.read(script)
                for unit in units:
                    self.assertIn(unit, body)
                self.assertIn("usr/lib/pam.d/finn-login-auth", body)
                self.assertIn("'pam'", body)
                self.assertIn("'pambase'", body)
                for path in ("bin/finn-greeter", "libexec/finn-login-auth", "bin/recovery-mode"):
                    self.assertIn(path, body)

    def test_runtime_packages_leave_the_system_cursor_alias_to_its_owner(self):
        for script in ("scripts/build-runtime-pkg.sh", "base/pkgbuilds/finnos-compose/PKGBUILD"):
            with self.subTest(script=script):
                body = self.read(script)
                self.assertRegex(body, r"rm -f [^\n]*pkgdir/usr/share/icons/default/index\.theme")
                for theme in ("finn-light", "finn-dark"):
                    self.assertIn(f"/usr/share/icons/{theme}/cursors/left_ptr", body)

    def test_workflow_publishes_the_same_asset_the_frontend_looks_for(self):
        body = self.read(".github", "workflows", "runtime.yml")
        self.assertIn("finnos-runtime-${version}-${arch}.pkg.tar.zst", body)
        self.assertIn("softprops/action-gh-release", body)
        self.assertIn("sha256sum -c", body)

    def test_make_install_writes_the_version_the_frontend_reads(self):
        body = self.read("Makefile")
        self.assertIn("VERSION $(DESTDIR)/usr/share/finn/version", body)

    def test_the_hardware_page_names_the_reference_machine(self):
        body = self.read("docs", "hardware.md")
        self.assertIn("aarch64 development VM", body)
        self.assertIn("Not verified", body)


class FinnRepoToolingTest(unittest.TestCase):
    """Verify FinnOS package repo layout, key custody guards, and mirrorlists."""

    def read(self, *parts):
        with open(os.path.join(ROOT, *parts), "r", encoding="utf-8") as handle:
            return handle.read()

    def test_pacman_conf_puts_signed_finnos_repo_before_upstream(self):
        conf = self.read("base", "pacman.conf")
        finnos_m = re.search(r"(?m)^\[finnos\]\s*$", conf)
        core_m = re.search(r"(?m)^\[core\]\s*$", conf)
        extra_m = re.search(r"(?m)^\[extra\]\s*$", conf)
        self.assertIsNotNone(finnos_m)
        self.assertIsNotNone(core_m)
        self.assertIsNotNone(extra_m)
        self.assertLess(finnos_m.start(), core_m.start())
        self.assertLess(finnos_m.start(), extra_m.start())

        section = conf[finnos_m.start():core_m.start()]
        self.assertIn("SigLevel = Required", section)
        self.assertIn("Server = https://repo.finnos.org/$repo/os/$arch", section)

    def test_repo_directory_and_mirrorlist_template_exist(self):
        self.assertTrue(os.path.isfile(os.path.join(ROOT, "repo", "README.md")))
        mirrorlist = self.read("repo", "finnos-mirrorlist")
        self.assertIn("https://repo.finnos.org/$repo/os/$arch", mirrorlist)
        self.assertNotIn("geo.mirror.pkgbuild.com", mirrorlist)

        for script in ("gen-signing-key.sh", "publish.sh"):
            path = os.path.join(ROOT, "repo", script)
            self.assertTrue(os.path.isfile(path), script)
            self.assertTrue(os.stat(path).st_mode & stat.S_IXUSR, script)
            syntax = subprocess.run(
                ["bash", "-n", path],
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                check=False,
            )
            self.assertEqual(syntax.returncode, 0, syntax.stderr)

    def test_gen_signing_key_refuses_in_repo_directory_and_allows_outside_dry_run(self):
        script = os.path.join(ROOT, "repo", "gen-signing-key.sh")
        in_repo = subprocess.run(
            [script, "--key-dir", os.path.join(ROOT, "repo", "private"), "--dry-run"],
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
        )
        self.assertNotEqual(in_repo.returncode, 0)
        self.assertIn("inside the git repository", in_repo.stderr)

        with tempfile.TemporaryDirectory() as outside:
            ok = subprocess.run(
                [script, "--key-dir", outside, "--dry-run"],
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                check=False,
            )
            self.assertEqual(ok.returncode, 0, ok.stderr)
            self.assertIn("verified outside repo", ok.stdout)

    def test_publish_script_dry_run_and_validation(self):
        script = os.path.join(ROOT, "repo", "publish.sh")
        with tempfile.TemporaryDirectory() as tmp:
            pkg = os.path.join(tmp, "finn-filesystem-0.1.0-1-x86_64.pkg.tar.zst")
            with open(pkg, "wb") as handle:
                handle.write(b"stub-package")
            repo_dir = os.path.join(tmp, "repo")
            res = subprocess.run(
                [
                    script,
                    "--arch",
                    "x86_64",
                    "--gpg-key",
                    "0123456789ABCDEF",
                    "--repo-dir",
                    repo_dir,
                    "--rsync",
                    "deploy@repo.finnos.org:/srv/repo/",
                    "--dry-run",
                    pkg,
                ],
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                check=False,
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertIn(os.path.join(repo_dir, "finnos", "os", "x86_64"), res.stdout)
            self.assertIn("repo-add --verify --sign --key 0123456789ABCDEF", res.stdout)
            self.assertIn("rsync -avz --delete-after --delay-updates", res.stdout)

            missing_key = subprocess.run(
                [script, "--arch", "x86_64", "--dry-run", pkg],
                env={k: v for k, v in os.environ.items() if k != "FINN_GPG_KEY"},
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                check=False,
            )
            self.assertNotEqual(missing_key.returncode, 0)

    def test_finnos_keyring_pkgbuild_and_checksums(self):
        pkgdir = os.path.join(ROOT, "base", "pkgbuilds", "finnos-keyring")
        pkgbuild = self.read("base", "pkgbuilds", "finnos-keyring", "PKGBUILD")
        self.assertIn("pkgname=finnos-keyring", pkgbuild)
        self.assertIn("install=finnos-keyring.install", pkgbuild)
        self.assertIn("etc/pacman.d/finnos-mirrorlist", pkgbuild)
        self.assertIn("if [ ! -s \"$srcdir/finnos.gpg\" ]", pkgbuild)

        for fname in ("finnos.gpg", "finnos-trusted", "finnos-revoked"):
            path = os.path.join(pkgdir, fname)
            self.assertTrue(os.path.isfile(path), fname)
            with open(path, "rb") as handle:
                digest = hashlib.sha256(handle.read()).hexdigest()
            self.assertIn(digest, pkgbuild, fname)

    def test_installer_replaces_hardcoded_geo_mirror_with_finnos_mirrorlist(self):
        installer = self.read("vm", "finn-install.sh")
        self.assertNotIn("geo.mirror.pkgbuild.com", installer)
        self.assertIn("/etc/pacman.d/finnos-mirrorlist", installer)
        self.assertIn("$MNT/etc/pacman.d/finnos-mirrorlist", installer)
        self.assertIn("fallback", installer.lower())

        setup = self.read("base", "setup.sh")
        chroot = self.read("vm", "finn-chroot.sh")
        self.assertIn("/etc/pacman.d/finnos-mirrorlist", setup)
        self.assertIn("/etc/pacman.d/finnos-mirrorlist", chroot)

    def test_docs_repo_exists_and_links_ota(self):
        doc = self.read("docs", "repo.md")
        self.assertIn("(ota.md)", doc)
        self.assertIn("repo/gen-signing-key.sh", doc)
        self.assertIn("repo/publish.sh", doc)
        self.assertIn("finnos-keyring", doc)
        self.assertIn("SigLevel = Required", doc)

    def test_settings_update_runs_finn_update_as_root(self):
        # `finn-update apply` writes /dev/disk/by-partlabel/FINNOS_<slot>, so an
        # unprivileged QProcess is exit 1 every time (the "Update failed (exit
        # 1)" the Settings page used to show). It has to go through sudo, and
        # the page has to offer the password when one is needed.
        ctrl = self.read("apps", "settings", "settings_controller.cpp")
        self.assertIn("void SettingsController::applyUpdate(const QString& adminPassword)", ctrl)
        self.assertIn("QStringLiteral(\"sudo\")", ctrl)
        self.assertIn("geteuid() != 0", ctrl)
        self.assertIn('QStringLiteral("-S")', ctrl)
        # Ensure updater precedes its own flags (--json apply), never appended after them.
        self.assertIn("sudo_args << updater << full_args;", ctrl)
        self.assertNotIn("full_args.append(updater);", ctrl)

        settings_qml = self.read("apps", "settings", "ui", "SettingsApp.qml")
        self.assertIn("UpdatePage {", settings_qml)
        update_qml = self.read("apps", "settings", "ui", "UpdatePage.qml")
        self.assertIn("SettingsCtrl.applyUpdate(updAdminPw.text)", update_qml)
        self.assertIn("SettingsCtrl.sudoPasswordRequired", update_qml)

    def test_ota_units_and_makefile_install_are_wired(self):
        makefile = self.read("Makefile")
        for needle in (
            "src/ota/finn-update",
            "src/ota/finn_ota/*.py",
            "ota/grub-ab.cfg",
            "finn-update-check.service",
            "finn-update-check.timer",
            "finn-boot-health.service",
        ):
            self.assertIn(needle, makefile)

        for unit in (
            "finn-update-check.service",
            "finn-update-check.timer",
            "finn-boot-health.service",
        ):
            self.assertEqual(
                self.read("base", unit),
                self.read("base", "airootfs", "etc", "systemd", "system", unit),
                unit,
            )

    def test_ota_trust_anchor_ships_in_the_image(self):
        # finn-update-check.service is gated on /etc/finn/ota/pubkey.pem. If
        # nothing stages that file the unit never runs and every machine
        # reports "Up to date (local build)" forever, so the anchor is part
        # of the wiring, not a deployment detail.
        walrus = self.read("base", "setup.sh")
        self.assertIn("ota/finnos-ota-pubkey.pem", walrus)
        self.assertIn("/etc/finn/ota/pubkey.pem", walrus)

        chroot = self.read("vm", "finn-chroot.sh")
        self.assertIn("ota/finnos-ota-pubkey.pem", chroot)
        self.assertIn("/etc/finn/ota/pubkey.pem", chroot)

        mkfinniso = self.read("base", "mkfinniso")
        self.assertIn("stage_ota_trust_key", mkfinniso)
        self.assertIn("/etc/finn/ota/pubkey.pem", mkfinniso)

        makefile = self.read("Makefile")
        self.assertIn("ota/finnos-ota-pubkey.pem", makefile)
        self.assertIn("/etc/finn/ota/pubkey.pem", makefile)

    def test_ota_public_key_is_an_spki_pem(self):
        body = self.read("ota", "finnos-ota-pubkey.pem")
        self.assertIn("BEGIN PUBLIC KEY", body)
        self.assertIn("END PUBLIC KEY", body)
        self.assertNotIn("PRIVATE KEY", body)

    def test_installer_and_chroot_support_ab_slots_and_security_defaults(self):
        installer_sh = self.read("vm", "finn-install.sh")
        for flag in ("--hostname", "--timezone", "--ab-slots", "FINNOS_A", "FINNOS_B", "FINNOS_DATA"):
            self.assertIn(flag, installer_sh)

        chroot_sh = self.read("vm", "finn-chroot.sh")
        self.assertIn("passwd -l root", chroot_sh)
        self.assertNotIn("root:%s", chroot_sh)
        self.assertIn("FINN_AB_SLOTS", chroot_sh)
        self.assertIn("09_finnos_ab", chroot_sh)
        self.assertIn("finn-update-check.timer", chroot_sh)
        self.assertIn("finn-boot-health.service", chroot_sh)

        setup_sh = self.read("base", "setup.sh")
        self.assertIn("FINN_DEV_VM", setup_sh)
        self.assertIn("%wheel ALL=(ALL:ALL) ALL", setup_sh)
        self.assertIn("finn-update-check.timer", setup_sh)
        self.assertIn("offline/unprovisioned", setup_sh)

    def test_gui_installer_fixes_invocation_and_zoneinfo(self):
        cpp = self.read("apps", "recovery-mode", "main.cpp")
        self.assertIn("finn::kFinnInstallBin", cpp)
        self.assertIn("plan_install", cpp)
        self.assertNotIn("btrfs + FAT32 ESP", cpp)
        # Pillar A: user/hostname/timezone configuration belongs strictly to OOBE, never USB Recovery install.
        self.assertNotIn('"--hostname"', cpp)
        self.assertNotIn('"--timezone"', cpp)
        self.assertIn("QProcess::MergedChannels", cpp)
        self.assertIn("QProcess::NormalExit", cpp)
        self.assertIn("PageInstallProgress", cpp)
        self.assertIn("FinnTerminalWidget", cpp)
        engine = self.read("src", "recovery", "recovery_engine.cpp")
        self.assertIn('"--disk"', engine)
        self.assertIn('"--ab-slots"', engine)
        self.assertIn('"--yes"', engine)
        self.assertIn('"dualboot-resize"', engine)
        self.assertIn('"reinstall"', engine)
        self.assertIn('"repair-boot"', engine)
        profiledef = self.read("base", "profiledef.sh")
        self.assertIn('["/usr/local/bin/recovery-mode"]="0:0:755"', profiledef)
        iso_yml = self.read(".github", "workflows", "iso.yml")
        self.assertIn("test -x /tmp/live/usr/local/bin/recovery-mode", iso_yml)

    def test_release_iso_ota_and_scheduled_publish_wiring(self):
        # The current release always matches the tree's VERSION; the tag,
        # the ISO names, and the OTA manifest version all derive from it.
        version = self.read("VERSION").strip()
        self.assertRegex(version, r"^\d+\.\d+\.\d+[A-Z]?$")

        iso_yml = self.read(".github", "workflows", "iso.yml")
        # 0.0.1B is the first public ISO release; only 0.0.1A stays excluded.
        self.assertIn("'!v0.0.1A'", iso_yml)
        self.assertNotIn("'!v0.0.1[A-E]'", iso_yml)
        # Rename ISO before hashing so `sha256sum -c` checks the final filename.
        mv_idx = iso_yml.index('mv finnos.iso "finnos-${GITHUB_REF_NAME}-x86_64.iso"')
        sha_idx = iso_yml.index('sha256sum "finnos-${GITHUB_REF_NAME}-x86_64.iso"')
        self.assertLess(mv_idx, sha_idx)

        ota_yml = self.read(".github", "workflows", "ota-release.yml")
        self.assertIn("draft:", ota_yml)
        self.assertIn("attach_iso:", ota_yml)
        self.assertIn("runtime_artifact_run:", ota_yml)

        publish_py = self.read("ota", "publish")
        self.assertIn('"--draft"', publish_py)
        self.assertIn('"--extra-asset"', publish_py)

        sched_yml = self.read(".github", "workflows", "scheduled-release.yml")
        # The 0.0.1B one-shot schedule is gone; publishing is manual-only
        # and defaults to no tag rather than silently re-publishing 0.0.1B.
        self.assertNotIn("cron:", sched_yml)
        self.assertNotIn("'v0.0.1B'", sched_yml)
        self.assertIn("verify_manifest", sched_yml)
        self.assertIn("ota/finnos-ota-pubkey.pem", sched_yml)
        self.assertIn("draft=false", sched_yml)

        ci_yml = self.read(".github", "workflows", "ci.yml")
        self.assertIn("ota/verify-ab-linux.sh", ci_yml)
        self.assertIn("build-arm64:", ci_yml)
        self.assertIn("ubuntu-24.04-arm", ci_yml)

    def test_arm64_release_iso_runtime_and_ota_wiring(self):
        iso_yml = self.read(".github", "workflows", "iso.yml")
        self.assertIn("iso-arm64:", iso_yml)
        self.assertIn("ubuntu-24.04-arm", iso_yml)
        self.assertIn("finnos-${GITHUB_REF_NAME}-aarch64.iso", iso_yml)
        self.assertIn("finnos-iso-aarch64", iso_yml)

        runtime_yml = self.read(".github", "workflows", "runtime.yml")
        self.assertIn("runtime-arm64:", runtime_yml)
        self.assertIn("finnos-runtime-aarch64", runtime_yml)
        self.assertIn("ubuntu-24.04-arm", runtime_yml)

        ota_yml = self.read(".github", "workflows", "ota-release.yml")
        self.assertIn("finnos-iso-aarch64", ota_yml)
        self.assertIn("finnos-runtime-aarch64", ota_yml)
        self.assertIn("--arch \"$OTA_ARCH\"", ota_yml)

        sched_yml = self.read(".github", "workflows", "scheduled-release.yml")
        self.assertIn("ARCHES=(x86_64 aarch64)", sched_yml)

        slot_builder = self.read("ota", "build-slot-image")
        self.assertIn("--arch", slot_builder)
        self.assertIn("/finn/aarch64/airootfs.sfs", slot_builder)

        mkfinniso = self.read("base", "mkfinniso")
        self.assertIn("build_native_aarch64", mkfinniso)
        self.assertIn("BOOTAA64.EFI", mkfinniso)


if __name__ == "__main__":
    unittest.main()
