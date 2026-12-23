"""Base-image compatibility packaging stays wired to the package manager."""

import os
import re
import runpy
import shlex
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


class BaseImageTest(unittest.TestCase):

    def test_assemble_rejects_entries_that_squashfs_would_skip(self):
        verify = runpy.run_path(str(Path(ROOT) / "base/verify-live-root.py"))
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            directory = root / "usr/bin"
            directory.mkdir(parents=True)
            binary = directory / "bash"
            binary.write_bytes(b"payload")
            device = root.stat().st_dev
            # OverlayFS can assign a different device to regular files even
            # when the parent directory is on the expected filesystem.
            with self.assertRaisesRegex(ValueError, "bash.*one filesystem"):
                verify["check_packable_tree"](directory, device + 1)
            with self.assertRaisesRegex(ValueError, "usr.*one filesystem"):
                verify["check_packable_tree"](root, device + 1)
            (root / "bin").symlink_to("usr/bin")
            (root / "dev").symlink_to("/dev")
            (root / "cycle").symlink_to(".")
            verify["check_packable_tree"](root, device)

    def test_assemble_requires_a_populated_root_without_replacing_the_previous_iso(self):
        source = Path(ROOT) / "base"
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "saved.iso"
            out.write_bytes(b"previous")
            for args, error in ((["--mode=assemble"], "--live-root"),
                                ([f"--live-root={source}/airootfs", "--kernel=/dev/null"], "boot file"),
                                (["--mode=native", f"--live-root={source}"], "require assemble mode")):
                result = subprocess.run([source / "mkfinniso", *args, out], text=True,
                                        capture_output=True, check=False)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn(error, result.stderr)
                self.assertEqual(out.read_bytes(), b"previous")

    def test_assemble_checks_target_machine_live_scripts_and_staging_paths(self):
        root = Path(ROOT)
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            live = work / "test root"

            def put(name, data, mode=0o644):
                path = live / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(data)
                path.chmod(mode)
                return path

            def efi(machine):
                header = bytearray(160)
                header[:2] = b"MZ"
                struct.pack_into("<I4sH", header, 60, 64, b"PE\0\0", machine)
                struct.pack_into("<H", header, 88, 0x20b)
                struct.pack_into("<H", header, 156, 10)
                return header

            def check(expected="", output=work / "result.iso", scratch=work):
                result = subprocess.run([
                    sys.executable, "-I", root / "base/verify-live-root.py", arch, live,
                    kernel, initrd, scratch, output,
                ], text=True, capture_output=True, check=False,
                   env={**os.environ, "FINN_REQUIRE_LIVE_RECOVERY": "0", "FINN_REQUIRE_HOMEBREW": "0"})
                self.assertEqual(result.returncode == 0, not expected, result.stderr)
                self.assertIn(expected, result.stderr)

            initrd = put("boot/initramfs-linux.img", b"initramfs")
            put("etc/os-release", b"ID=finnos\n")
            put("usr/bin/arch-chroot", b"#!/bin/bash\n", 0o755)
            launcher = "usr/local/bin/finn-install"
            put(launcher, (root / "base/airootfs" / launcher).read_bytes(), 0o755)
            put("etc/finn/ota/pubkey.pem", (root / "ota/finnos-ota-pubkey.pem").read_bytes())
            put("var/lib/pacman/local/base/desc", b"base")
            put("usr/lib/modules/test/modules.dep", b"module")
            for name in ("finn-install.sh", "finn-chroot.sh", "finn-provision.py", "finn-verify-image.py"):
                put(f"opt/finnos/vm/{name}", (root / "vm" / name).read_bytes(), 0o755)
            ota = root / "src/ota"
            for source in [ota / "finn-update", *(ota / "finn_ota").glob("*.py")]:
                for directory in ("usr/local/bin", "opt/finnos/src/ota"):
                    put(f"{directory}/{source.relative_to(ota)}", source.read_bytes(), 0o755)
            put("etc/systemd/system/finn-boot-health.service", (root / "base/finn-boot-health.service").read_bytes())
            put("usr/share/finn/ota/grub-ab.cfg", (root / "ota/grub-ab.cfg").read_bytes())
            for arch, suffix, elf, pe in (("aarch64", "aa64", 183, 0xaa64), ("x86_64", "x64", 62, 0x8664)):
                with self.subTest(arch=arch):
                    kernel = put("boot/vmlinuz-linux", efi(pe))
                    binary = b"\x7fELF\x02\x01" + bytes(12) + struct.pack("<H", elf)
                    put("usr/bin/bash", binary, 0o755)
                    init = put("usr/lib/systemd/systemd", binary, 0o755)
                    loader = put(f"usr/lib/systemd/boot/efi/systemd-boot{suffix}.efi", efi(pe))
                    check()
                    check("outside", output=live / "inside.iso")
                    check("outside", scratch=live / "tmp")
                    payload = live / "opt/finnos/vm/finn-install.sh"
                    payload.write_bytes(b"old")
                    check("differs from")
                    payload.write_bytes((root / "vm/finn-install.sh").read_bytes())
                    for directory in ("usr/local/bin", "opt/finnos/src/ota"):
                        module = live / directory / "finn_ota/backend.py"
                        module.write_bytes(b"old")
                        check("differs from")
                        module.write_bytes((ota / "finn_ota/backend.py").read_bytes())
                    loader.write_bytes(efi(0x8664 if arch == "aarch64" else 0xaa64))
                    check("target-architecture")
                    loader.write_bytes(efi(pe))
                    kernel.write_bytes(b"truncated")
                    check("EFI header")
                    kernel.write_bytes(efi(pe))
                    init.chmod(0o644)
                    check("must be executable")
                    init.unlink()
                    init.symlink_to(sys.executable)
                    check("external link")
                    init.unlink()

    def test_only_finished_builds_replace_the_output_image(self):
        script = (Path(ROOT) / "base/mkfinniso").read_text()
        output = script[script.index('OUT="${OUT:-$ROOT/finnos-$ARCH.iso}"'):
                        script.index("\n}", script.index("publish_output() {")) + 2]
        build = ('die() { echo "$1" >&2; exit 1; }\n' + output +
                 '\nbegin_output\nprintf "%s" "$data" >"$OUTPUT_DIR/image.iso"\n'
                 'test "$status" = success\npublish_output')
        with tempfile.TemporaryDirectory() as temp:
            work = Path(temp)
            out = work / "previous result.iso"
            out.write_bytes(b"good")

            def run(status, data, dest=out):
                result = subprocess.run(["bash", "-euc", build], cwd=work, capture_output=True, check=False,
                                        env={**os.environ, "TMPDIR": temp, "OUT": dest.name,
                                             "status": status, "data": data})
                self.assertFalse(list(work.glob("*mkfinniso.*")))
                return result.returncode

            self.assertNotEqual(run("failed", "partial"), 0)
            self.assertNotEqual(run("success", ""), 0)
            link = work / "linked.iso"
            link.symlink_to(out)
            self.assertNotEqual(run("success", "bad", link), 0)
            self.assertTrue(link.is_symlink())
            directory = work / "images"
            directory.mkdir()
            self.assertNotEqual(run("success", "bad", directory), 0)
            self.assertEqual(out.read_bytes(), b"good")
            self.assertEqual(run("success", "finished"), 0)
            self.assertEqual(out.read_bytes(), b"finished")

    def test_live_root_uses_target_profile_compression(self):
        if subprocess.run(["bash", "-c", "declare -A file_permissions"],
                          capture_output=True, check=False).returncode:
            self.skipTest("sourcing the build profile needs Bash 4 or above")
        base = Path(ROOT) / "base"
        script = (base / "mkfinniso").read_text()
        pack = re.search(r"^pack_live_root\(\) \(.*?^\)", script, re.DOTALL | re.MULTILINE)
        self.assertIsNotNone(pack)
        self.assertEqual(script.count('pack_live_root "$live"'), 2)
        source = (pack[0] + '\nmksquashfs() { printf "%s\\n" "$@" >&2; }\n'
                  'pack_live_root "live tree" "image file"\n'
                  'test "$FINN_ARCH" = unchanged && test -z "${arch+x}"')
        for target, filter_name in (("aarch64", "arm"), ("x86_64", "x86")):
            with self.subTest(target=target):
                result = subprocess.run(["bash", "-eu", "-c", source], text=True, capture_output=True, check=False,
                                        env={"PATH": os.environ["PATH"], "HERE": str(base),
                                             "ARCH": target, "FINN_ARCH": "unchanged"})
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stderr.splitlines(), [
                    "live tree", "image file", "-noappend", "-comp", "xz", "-Xbcj",
                    filter_name, "-b", "1M", "-Xdict-size", "1M", "-no-progress",
                ])

    def test_assemble_checks_the_exact_live_hook_and_drains_the_listing(self):
        script = (Path(ROOT) / "base/mkfinniso").read_text()
        check = re.search(r"^verify_live_initramfs\(\) \{.*?^\}", script, re.DOTALL | re.MULTILINE)
        self.assertIsNotNone(check)
        self.assertIn('verify_live_initramfs "$INITRAMFS"', script)
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            tools = work / "tools"
            tools.mkdir()
            (tools / "grep").symlink_to(shutil.which("grep"))
            env = {"PATH": str(tools), "HERE": tmp}
            source = ('warn() { echo "$1" >&2; }\ndie() { warn "$1"; exit 1; }\n'
                      + check[0] + '\nverify_live_initramfs "$1"')

            def run(**options):
                return subprocess.run(["/bin/bash", "-eo", "pipefail", "-c", source, "test", "image"],
                                      cwd=work, env={**env, **options}, capture_output=True, check=False)

            self.assertNotEqual(run().returncode, 0)
            self.assertEqual(run(FINN_ALLOW_UNVERIFIED_INITRAMFS="1").returncode, 0)
            helper = tools / "lsinitcpio"
            helper.write_text('#!/bin/sh\n/bin/cat "$2" || exit 1\nexit "${STATUS:-0}"\n')
            helper.chmod(0o755)
            listing = work / "image"
            for path in ("hooks/archiso", "./hooks/archiso", "/hooks/archiso"):
                listing.write_text(path + "\n" + "unrelated\n" * 100000)
                self.assertEqual(run().returncode, 0, path)
            self.assertNotEqual(run(STATUS="1").returncode, 0)
            listing.write_text("hooks/archiso_loop_mnt\nhooks/archiso_pxe_common\nother/hooks/archiso\n")
            self.assertNotEqual(run().returncode, 0)

    def test_viewer_and_printing_have_qt_pdf_on_clean_install(self):
        for profile in ("x86_64", "aarch64", "apple-silicon"):
            with self.subTest(profile=profile):
                packages = (Path(ROOT) / f"base/packages.{profile}").read_text().splitlines()
                self.assertEqual(packages.count("qt6-webengine"), 1)
        self.assertIn("qt6-webengine", (Path(ROOT) / "vm/deploy.sh").read_text().split())

    def test_seatd_binds_inside_its_own_runtime_directory(self):
        root = Path(ROOT)
        overlay = root / "base/airootfs/usr/lib"
        service = "systemd/system/seatd.service.d/finn-runtime.conf"
        clients = "tmpfiles.d/finn-seatd.conf"
        rules = (overlay / service).read_text().splitlines()
        self.assertIn("RuntimeDirectory=seatd", rules)
        self.assertIn("BindPaths=/run/seatd:/run:norbind", rules)
        self.assertFalse(any(line.startswith(("ProtectSystem=", "ReadWritePaths=")) for line in rules))
        self.assertIn("L /run/seatd.sock - - - - seatd/seatd.sock", (overlay / clients).read_text().splitlines())
        for builder in ("base/mkfinniso", "base/setup.sh", "vm/deploy.sh", "vm/finn-chroot.sh",
                        "base/pkgbuilds/finnos-compose/PKGBUILD", "scripts/build-runtime-pkg.sh"):
            with self.subTest(builder=builder):
                source = (root / builder).read_text()
                self.assertIn(service, source)
                self.assertIn(clients, source)

    @unittest.skipUnless(shutil.which("systemd-tmpfiles"), "requires systemd-tmpfiles")
    def test_seatd_tmpfiles_link_is_idempotent(self):
        rule = "usr/lib/tmpfiles.d/finn-seatd.conf"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "run").mkdir()
            (root / rule).parent.mkdir(parents=True)
            shutil.copyfile(Path(ROOT) / "base/airootfs" / rule, root / rule)
            for _ in range(2):
                subprocess.run(["systemd-tmpfiles", "--create", "--root=" + tmp,
                                "finn-seatd.conf"], check=True)
                self.assertEqual(os.readlink(root / "run/seatd.sock"), "seatd/seatd.sock")

    def test_signed_in_desktop_media_support(self):
        root = Path(ROOT)
        for arch in ("aarch64", "x86_64"):
            packages = (root / "base" / ("packages." + arch)).read_text().splitlines()
            self.assertIn("udiskie", packages)
            self.assertIn("udisks2", packages)
        for installer in ("Makefile", "base/setup.sh", "vm/finn-chroot.sh"):
            self.assertIn("50-finn-media.rules", (root / installer).read_text())
        rule = (root / "base/airootfs/etc/polkit-1/rules.d/50-finn-media.rules").read_text()
        self.assertIn('subject.system_unit === "finn-shell.service"', rule)
        self.assertNotIn("filesystem-mount-system", rule)

    def test_runtime_installers_ship_all_udev_rules(self):
        root = Path(ROOT)
        rules = root / "base/airootfs/etc/udev/rules.d"
        expected = {rule.name: rule.read_bytes() for rule in rules.iterdir() if rule.is_file()}
        self.assertTrue(expected)
        with tempfile.TemporaryDirectory() as stage:
            subprocess.run(["make", "-s", "install-udev-rules", "DESTDIR=" + stage],
                           cwd=root, check=True)
            installed = Path(stage) / "etc/udev/rules.d"
            self.assertEqual({f.name: f.read_bytes() for f in installed.iterdir()}, expected)

        # Package and VM deployment both install through the top-level Makefile.
        self.assertRegex((root / "Makefile").read_text(), r"(?m)^install:.*\binstall-udev-rules\b")
        for script, command in (("scripts/build-runtime-pkg.sh", "make install DESTDIR="),
                                ("vm/deploy.sh", "$SUDO make install"),
                                ("base/setup.sh", 'make -C "$ROOT" install-udev-rules')):
            with self.subTest(script=script):
                self.assertIn(command, (root / script).read_text())
        # The installer can also fetch individual files when it has no source tree.
        chroot = (root / "vm/finn-chroot.sh").read_text()
        for name in expected:
            with self.subTest(chroot_rule=name):
                self.assertIn("get /etc/udev/rules.d/" + name +
                              " base/airootfs/etc/udev/rules.d/" + name, chroot)

    def test_pointer_upgrade_preserves_local_rules(self):
        with tempfile.TemporaryDirectory() as stage:
            legacy = Path(stage, "etc/udev/rules.d/99-finn-touchpad.rules")
            legacy.parent.mkdir(parents=True)
            original = '# site-specific input rules\n'
            legacy.write_text(original)
            subprocess.run(["make", "-s", "install-udev-rules", "DESTDIR=" + stage],
                           cwd=ROOT, check=True)
            self.assertEqual(legacy.read_text(), original)

    def test_x86_64_release_manifest_includes_flatpak(self):
        manifest = os.path.join(ROOT, "base", "packages.x86_64")
        with open(manifest, "r", encoding="utf-8") as handle:
            packages = {
                line.strip()
                for line in handle
                if line.strip() and not line.lstrip().startswith("#")
            }
        self.assertIn("flatpak", packages)

    def test_iso_bootstrap_packages_stay_out_of_installed_system_manifests(self):
        for architecture in ("x86_64", "aarch64"):
            manifest = os.path.join(ROOT, "base", "packages." + architecture)
            with open(manifest, "r", encoding="utf-8") as handle:
                packages = {
                    line.strip()
                    for line in handle
                    if line.strip() and not line.lstrip().startswith("#")
                }
            with self.subTest(architecture=architecture):
                self.assertNotIn("archiso", packages)
                self.assertNotIn("mkinitcpio-archiso", packages)
                self.assertNotIn("syslinux", packages)

    def test_live_image_declares_finn_group_before_tmpfiles(self):
        sysusers = os.path.join(ROOT, "base", "airootfs", "usr", "lib", "sysusers.d", "finn.conf")
        tmpfiles = os.path.join(ROOT, "base", "airootfs", "usr", "lib", "tmpfiles.d", "finn.conf")
        compositor = os.path.join(ROOT, "base", "airootfs", "etc", "systemd", "system", "finn-comp.service")
        with open(sysusers, "r", encoding="utf-8") as handle:
            self.assertRegex(handle.read(), r"(?m)^g\s+finn\s+-\s*(?:#.*)?$")
        with open(tmpfiles, "r", encoding="utf-8") as handle:
            self.assertIn("root finn", handle.read())
        with open(compositor, "r", encoding="utf-8") as handle:
            self.assertRegex(handle.read(), r"(?m)^Group=finn$")

    def test_x86_64_manifest_carries_both_cpu_microcode_vendors(self):
        manifest = os.path.join(ROOT, "base", "packages.x86_64")
        with open(manifest, "r", encoding="utf-8") as handle:
            packages = {
                line.strip()
                for line in handle
                if line.strip() and not line.lstrip().startswith("#")
            }
        self.assertTrue({"intel-ucode", "amd-ucode"}.issubset(packages))

        fallback = os.path.join(ROOT, "vm", "finn-install.sh")
        with open(fallback, "r", encoding="utf-8") as handle:
            self.assertIn("intel-ucode amd-ucode", handle.read())

    def test_early_microcode_is_portable_across_x86_build_hosts(self):
        for profile in ("airootfs", "installed"):
            config = Path(ROOT, "base", profile, "etc", "mkinitcpio.conf")
            for machine in ("x86_64", "aarch64"):
                with self.subTest(profile=profile, machine=machine):
                    hooks = subprocess.check_output([
                        "bash", "-ec",
                        ('machine=$1; uname() { echo "$machine"; }; '
                         'source "$2"; printf "%s\\n" "${HOOKS[@]}"'),
                        "profile", machine, config,
                    ], text=True).splitlines()
                    self.assertIn("plymouth", hooks)
                    if machine == "aarch64":
                        self.assertNotIn("microcode", hooks)
                    else:
                        self.assertEqual(hooks.count("microcode"), 1)
                        if "autodetect" in hooks:
                            self.assertLess(hooks.index("microcode"), hooks.index("autodetect"))

    def test_x86_64_release_manifest_includes_gui_runtime_and_wine(self):
        manifest = os.path.join(ROOT, "base", "packages.x86_64")
        with open(manifest, "r", encoding="utf-8") as handle:
            packages = {
                line.strip()
                for line in handle
                if line.strip() and not line.lstrip().startswith("#")
            }
        self.assertTrue({"flatpak", "wine", "wayland", "wayland-protocols",
                         "libxkbcommon"}.issubset(packages))

    def test_x86_64_release_manifest_includes_guest_tools_without_gtk3(self):
        manifest = os.path.join(ROOT, "base", "packages.x86_64")
        with open(manifest, "r", encoding="utf-8") as handle:
            packages = {
                line.strip()
                for line in handle
                if line.strip() and not line.lstrip().startswith("#")
            }
        self.assertTrue(
            {"open-vm-tools", "virtualbox-guest-utils-nox", "qemu-guest-agent"}
            .issubset(packages)
        )
        # virtualbox-guest-utils hard-depends on gtk3, which pacman.conf refuses.
        self.assertNotIn("virtualbox-guest-utils", packages)

        for script_parts in (("base", "setup.sh"), ("vm", "finn-chroot.sh")):
            with open(os.path.join(ROOT, *script_parts), "r", encoding="utf-8") as h:
                text = h.read()
            self.assertIn("vmtoolsd.service", text)
            self.assertIn("vboxservice.service", text)
            self.assertIn("/mnt/hgfs", text)

        helper = os.path.join(ROOT, "tools", "finn-guest-tools")
        self.assertTrue(os.path.isfile(helper))
        self.assertTrue(os.access(helper, os.X_OK))

    def test_arm_manifest_has_flatpak_and_wayland_runtime_but_no_unavailable_wine(self):
        manifest = os.path.join(ROOT, "base", "packages.aarch64")
        with open(manifest, "r", encoding="utf-8") as handle:
            packages = {
                line.strip()
                for line in handle
                if line.strip() and not line.lstrip().startswith("#")
            }
        self.assertTrue({"flatpak", "wayland", "wayland-protocols", "libxkbcommon"}.issubset(packages))
        self.assertNotIn("wine", packages)

    def test_networkmanager_has_a_wifi_supplicant_backend_on_both_arches(self):
        for architecture in ("x86_64", "aarch64"):
            manifest = os.path.join(ROOT, "base", "packages." + architecture)
            with open(manifest, "r", encoding="utf-8") as handle:
                packages = {
                    line.strip()
                    for line in handle
                    if line.strip() and not line.lstrip().startswith("#")
                }
            with self.subTest(architecture=architecture):
                self.assertTrue({"networkmanager", "wpa_supplicant"}.issubset(packages))

        fallback = os.path.join(ROOT, "vm", "finn-install.sh")
        with open(fallback, "r", encoding="utf-8") as handle:
            self.assertIn("networkmanager wpa_supplicant", handle.read())

    def test_disk_installer_enables_only_networkmanager(self):
        chroot = os.path.join(ROOT, "vm", "finn-chroot.sh")
        with open(chroot, "r", encoding="utf-8") as handle:
            script = handle.read()
        self.assertIn("systemctl enable NetworkManager", script)
        self.assertNotIn("systemd-networkd", script)

    def test_multilib_is_applied_only_to_x86_64(self):
        setup = os.path.join(ROOT, "base", "setup.sh")
        mkfinniso = os.path.join(ROOT, "base", "mkfinniso")
        snippet = os.path.join(ROOT, "base", "pacman.multilib.conf")
        with open(setup, "r", encoding="utf-8") as handle:
            setup_text = handle.read()
        with open(mkfinniso, "r", encoding="utf-8") as handle:
            mkfinniso_text = handle.read()
        with open(snippet, "r", encoding="utf-8") as handle:
            snippet_text = handle.read()
        self.assertIn('[ "$ARCH" = "x86_64" ]', setup_text)
        self.assertIn("pacman.multilib.conf", setup_text)
        self.assertIn('[ "$ARCH" = \'x86_64\' ]', mkfinniso_text)
        self.assertIn("pacman.multilib.conf", mkfinniso_text)
        self.assertIn("[multilib]", snippet_text)

        installer = os.path.join(ROOT, "vm", "finn-install.sh")
        chroot = os.path.join(ROOT, "vm", "finn-chroot.sh")
        with open(installer, "r", encoding="utf-8") as handle:
            installer_text = handle.read()
        with open(chroot, "r", encoding="utf-8") as handle:
            chroot_text = handle.read()
        self.assertIn("grep -Fqx '[multilib]' /etc/pacman.conf", installer_text)
        self.assertIn('cat "$SRC/base/pacman.multilib.conf" >> /etc/pacman.conf', installer_text)
        self.assertIn('get "$MULTILIB_CONF" base/pacman.multilib.conf', chroot_text)

    def test_setup_ships_no_package_manager(self):
        setup = os.path.join(ROOT, "base", "setup.sh")
        with open(setup, "r", encoding="utf-8") as handle:
            script = handle.read()
        self.assertNotIn("flatpak init", script)
        self.assertIn("loginctl enable-linger finn", script)

    def test_disk_installer_does_not_init_flatpak(self):
        chroot = os.path.join(ROOT, "vm", "finn-chroot.sh")
        with open(chroot, "r", encoding="utf-8") as handle:
            script = handle.read()
        self.assertNotIn("flatpak init", script)

    def test_every_writer_of_the_installed_list_names_catalogue_apps(self):
        """The shell draws a tile as installed only when the package
        manager's list names an id the catalogue knows. Three install paths
        write that list, and a path that writes a binary name or a missing
        app is a list the shell cannot match to anything."""
        registry = os.path.join(ROOT, "assets", "apps.registry")
        with open(registry, "r", encoding="utf-8") as handle:
            catalogue = {
                line.split("|", 1)[0].strip()
                for line in handle
                if line.strip() and not line.lstrip().startswith("#")
            }
        expected = {
            "settings",
            "files",
            "terminal",
            "deepsystem",
            "notes",
            "store",
            "viewer",
            "monitor",
            "calculator",
            "archive",
            "capture",
            "elaris",
        }
        self.assertTrue(expected.issubset(catalogue))

        writers = (
            os.path.join(ROOT, "base", "setup.sh"),
            os.path.join(ROOT, "vm", "finn-chroot.sh"),
            os.path.join(ROOT, "base", "pkgbuilds", "finn-filesystem", "PKGBUILD"),
        )
        for path in writers:
            with self.subTest(path=path):
                with open(path, "r", encoding="utf-8") as handle:
                    script = handle.read()
                match = re.search(
                    r"printf '([^']*)' > [^\n]*/var/lib/finn/installed",
                    script,
                )
                self.assertIsNotNone(match, path)
                installed = set(match.group(1).split("\\n"))
                installed.discard("")
                self.assertEqual(installed, expected, path)
                self.assertTrue(installed.issubset(catalogue), path)

    def test_installer_does_not_need_dev_fd(self):
        """The live root may not carry /dev/fd, and a process substitution
        that cannot open one is a loop that silently does nothing."""
        installer = os.path.join(ROOT, "vm", "finn-install.sh")
        with open(installer, "r", encoding="utf-8") as handle:
            script = handle.read()
        self.assertNotIn("< <(", script)
        self.assertNotIn("> >(", script)

    def test_live_serial_login_uses_the_inherited_port(self):
        root = Path(ROOT) / "base" / "airootfs"
        for port in ("ttyS0", "ttyAMA0"):
            with self.subTest(port=port):
                unit = root / "etc/systemd/system" / f"serial-getty@{port}.service.d"
                dropin = (unit / "autologin.conf").read_text()
                lines = [line for line in dropin.splitlines() if line.startswith("ExecStart=")]
                self.assertEqual(len(lines), 2)
                self.assertEqual(lines[0], "ExecStart=")
                args = shlex.split(lines[1].replace("$TERM", "vt220"))
                self.assertEqual(args[-3:], ["115200", "-", "vt220"])
                self.assertEqual(args[args.index("--autologin") + 1], "root")
                self.assertIn("ConditionKernelCommandLine=!finn.disk", dropin.splitlines())
                for shell in (".bash_profile", ".zprofile"):
                    self.assertIn(f"/dev/{port}", (root / "root" / shell).read_text())

    def test_live_medium_populates_the_keyring_before_the_installer(self):
        """The live root is read-only and has no keyring of its own. The
        installer's first step is a signed pacman sync, so the medium has to
        put a writable keyring in place and populate it before the tty1
        autologin can start finn-install."""
        units = os.path.join(ROOT, "base", "airootfs", "etc", "systemd", "system")
        with open(os.path.join(units, "etc-pacman.d-gnupg.mount"), "r",
                  encoding="utf-8") as handle:
            mount = handle.read()
        self.assertIn("Where=/etc/pacman.d/gnupg", mount)
        self.assertIn("Type=tmpfs", mount)

        with open(os.path.join(units, "pacman-init.service"), "r",
                  encoding="utf-8") as handle:
            init = handle.read()
        self.assertIn("Requires=etc-pacman.d-gnupg.mount", init)
        self.assertIn("Before=getty@tty1.service", init)
        self.assertIn("ExecStart=/usr/bin/pacman-key --init", init)
        self.assertIn("ExecStart=/usr/bin/pacman-key --populate", init)

        link = os.path.join(
            units, "multi-user.target.wants", "pacman-init.service")
        self.assertTrue(os.path.islink(link), link)

        installer = os.path.join(ROOT, "vm", "finn-install.sh")
        with open(installer, "r", encoding="utf-8") as handle:
            script = handle.read()
        self.assertNotIn("SigLevel = Never", script)
        self.assertIn("pacman-key --init", script)
        self.assertIn("pacman-key --populate", script)

    def test_installed_branding_is_not_the_live_medium(self):
        """The live root's issue and motd tell the reader to run the
        installer. An installed machine must not say that at its login
        console, so the two paths install different files."""
        def read(*parts):
            with open(os.path.join(ROOT, *parts), "r", encoding="utf-8") as handle:
                return handle.read()

        self.assertIn("live medium", read("base", "airootfs", "etc", "issue"))
        for name in ("issue", "motd"):
            installed = read("base", "installed", "etc", name)
            self.assertIn("FinnOS", installed)
            self.assertNotIn("live medium", installed)
            self.assertNotIn("finn-install", installed)

        setup = read("base", "setup.sh")
        self.assertIn('"$HERE/installed/etc/issue" /etc/issue', setup)
        self.assertIn('"$HERE/installed/etc/motd" /etc/motd', setup)
        chroot = read("vm", "finn-chroot.sh")
        self.assertIn("get /etc/issue base/installed/etc/issue", chroot)
        self.assertIn("get /etc/motd base/installed/etc/motd", chroot)

    def test_a_serial_install_keeps_its_serial_console(self):
        """The live medium can see console=ttyS0; the chroot cannot. An
        install driven over serial must hand that answer to the installed
        machine, or the boot after the install is invisible."""
        installer = os.path.join(ROOT, "vm", "finn-install.sh")
        with open(installer, "r", encoding="utf-8") as handle:
            script = handle.read()
        self.assertIn('export FINN_SERIAL="$SERIAL"', script)

        chroot = os.path.join(ROOT, "vm", "finn-chroot.sh")
        with open(chroot, "r", encoding="utf-8") as handle:
            script = handle.read()
        self.assertIn('if [ "${FINN_SERIAL:-0}" = 1 ]; then', script)
        self.assertIn("console=ttyS0,115200 console=tty0", script)
        self.assertIn("systemctl enable serial-getty@ttyS0.service", script)
        self.assertIn("loglevel=3$serial_args", script)
        self.assertIn("loglevel=3%s", script)

    def test_installer_asks_findmnt_for_one_target_at_a_time(self):
        """findmnt accepts one target. A second is a usage error that
        returns 1 without a message, and set -e stops the install there."""
        installer = os.path.join(ROOT, "vm", "finn-install.sh")
        with open(installer, "r", encoding="utf-8") as handle:
            script = handle.read()
        targets = re.findall(r"findmnt -o TARGET,SOURCE,FSTYPE ([^|&;\n]+)", script)
        self.assertEqual({target.strip() for target in targets},
                         {'"$MNT"', '"${MNT}${ESP_MOUNT_REL}"', '"$MNT/data"'})

    def test_app_launcher_units_do_not_set_no_new_privileges(self):
        """finn-session launches every desktop app via posix_spawnp. Because
        PR_SET_NO_NEW_PRIVS is inherited and irreversible, setting
        NoNewPrivileges=yes on finn-session.service breaks sudo in Terminal,
        Settings Update, and Settings User Management."""
        with open(os.path.join(ROOT, "src", "session", "main.cpp"), encoding="utf-8") as f:
            session_src = f.read()
        self.assertIn("posix_spawnp", session_src)

        for unit in ("finn-session.service", "finn-shell.service"):
            for rel in (
                os.path.join("base", unit),
                os.path.join("base", "airootfs", "etc", "systemd", "system", unit),
            ):
                with open(os.path.join(ROOT, rel), encoding="utf-8") as f:
                    text = f.read()
                self.assertNotIn("NoNewPrivileges=yes", text, rel)
                self.assertIn("NoNewPrivileges is omitted", text, rel)

    def test_all_base_service_units_match_airootfs_copies(self):
        """Every systemd unit shipped in base/ must stay byte-identical to its
        mirror in base/airootfs/etc/systemd/system/."""
        base_dir = os.path.join(ROOT, "base")
        airootfs_units = os.path.join(base_dir, "airootfs", "etc", "systemd", "system")
        checked = 0
        for name in sorted(os.listdir(base_dir)):
            if not name.startswith("finn-") or not name.endswith((".service", ".timer")):
                continue
            with open(os.path.join(base_dir, name), encoding="utf-8") as f:
                top = f.read()
            mirror_path = os.path.join(airootfs_units, name)
            self.assertTrue(os.path.isfile(mirror_path), mirror_path)
            with open(mirror_path, encoding="utf-8") as f:
                mirror = f.read()
            self.assertEqual(top, mirror, f"unit drift in {name}")
            checked += 1
        self.assertGreaterEqual(checked, 8)

    def test_performance_tuning_files_ship_in_airootfs(self):
        """Kernel/journal/block tuning must actually reach live and installed
        systems (both are the airootfs overlay), and the background OTA check
        must stay deprioritised below the interactive session."""
        def read(rel):
            with open(os.path.join(ROOT, rel), encoding="utf-8") as f:
                return f.read()

        sysctl = read(os.path.join(
            "base", "airootfs", "etc", "sysctl.d", "99-finnos.conf"))
        self.assertIn("vm.vfs_cache_pressure = 50", sysctl)
        self.assertIn("net.core.rmem_max = 16777216", sysctl)

        journald = read(os.path.join(
            "base", "airootfs", "etc", "systemd", "journald.conf.d", "10-finnos.conf"))
        self.assertIn("Compress=yes", journald)
        self.assertIn("SystemMaxUse=200M", journald)

        udev = read(os.path.join(
            "base", "airootfs", "etc", "udev", "rules.d", "60-finn-io.rules"))
        self.assertIn('ATTR{queue/scheduler}="mq-deadline"', udev)
        self.assertIn("nvme", udev)
        self.assertIn("mmcblk", udev)
        self.assertIn('SUBSYSTEMS=="usb"', udev)
        self.assertIn('DRIVERS=="ufshcd"', udev)
        self.assertIn('ATTR{queue/read_ahead_kb}="512"', udev)

        for rel in (
            os.path.join("base", "finn-update-check.service"),
            os.path.join("base", "airootfs", "etc", "systemd", "system",
                         "finn-update-check.service"),
        ):
            unit = read(rel)
            self.assertIn("Nice=10", unit, rel)
            self.assertIn("IOSchedulingClass=idle", unit, rel)

    def test_update_check_creates_its_state_on_a_fresh_system(self):
        base = Path(ROOT) / "base"
        unit = (base / "finn-update-check.service").read_text()
        self.assertEqual(unit, (base / "airootfs/etc/systemd/system/finn-update-check.service").read_text())
        directives = unit.splitlines()
        self.assertIn("StateDirectory=finn/ota", directives)
        self.assertIn("ProtectSystem=strict", directives)
        self.assertIn("NoNewPrivileges=yes", directives)
        self.assertIn("ConditionPathExists=/etc/finn/ota/pubkey.pem", directives)

    def test_the_catalogue_has_no_first_party_app_without_a_view(self):
        """A native entry is an app the shell draws. An entry whose view and
        launcher do not exist can only be shown as unavailable, so it does
        not belong in the catalogue; Flatpak and winget entries are remote
        and may have no command of their own."""
        registry = os.path.join(ROOT, "assets", "apps.registry")
        native = set()
        with open(registry, "r", encoding="utf-8") as handle:
            for line in handle:
                if not line.strip() or line.lstrip().startswith("#"):
                    continue
                fields = [field.strip() for field in line.split("|")]
                self.assertGreaterEqual(len(fields), 5, line)
                app_id, _, icon, command = fields[:4]
                self.assertTrue(
                    os.path.isfile(os.path.join(ROOT, "assets", "icons", "apps", icon)),
                    line,
                )
                source = fields[5] if len(fields) > 5 else ""
                if source:
                    continue
                self.assertTrue(command, line)
                native.add(app_id)
        self.assertEqual(
            native,
            {
                "settings",
                "files",
                "terminal",
                "deepsystem",
                "notes",
                "store",
                "viewer",
                "monitor",
                "calculator",
                "archive",
                "capture",
                "elaris",
            },
        )

    def test_homebrew_prerequisites_profile_and_session_env_are_wired(self):
        """Homebrew is preinstalled at /home/linuxbrew/.linuxbrew on both x86_64
        and aarch64, exposed to shells and desktop apps, and kept out of root's PATH."""
        prerequisites = {"base-devel", "curl", "git", "procps-ng", "file"}
        for architecture in ("x86_64", "aarch64"):
            manifest = os.path.join(ROOT, "base", "packages." + architecture)
            with open(manifest, "r", encoding="utf-8") as handle:
                packages = {
                    line.strip()
                    for line in handle
                    if line.strip() and not line.lstrip().startswith("#")
                }
            with self.subTest(architecture=architecture):
                self.assertFalse(prerequisites - packages)

        deploy = (Path(ROOT) / "vm/deploy.sh").read_text().replace("\\\n", " ")
        install = next(line for line in deploy.splitlines() if "pacman -S " in line)
        self.assertFalse(prerequisites - set(install.split()), "Missing VM build dependencies")

        profile = os.path.join(ROOT, "base", "airootfs", "etc", "profile.d", "homebrew.sh")
        self.assertTrue(os.path.isfile(profile))
        with open(profile, "r", encoding="utf-8") as handle:
            profile_text = handle.read()
        self.assertIn('[ "$(id -u)" -ne 0 ]', profile_text)
        self.assertIn("/home/linuxbrew/.linuxbrew/bin/brew", profile_text)
        self.assertIn("brew shellenv bash", profile_text)
        self.assertIn("brew shellenv zsh", profile_text)
        self.assertIn("brew shellenv sh", profile_text)

        for rel in (
            os.path.join("base", "finn-session.service"),
            os.path.join("base", "airootfs", "etc", "systemd", "system", "finn-session.service"),
        ):
            with open(os.path.join(ROOT, rel), "r", encoding="utf-8") as handle:
                unit_text = handle.read()
            self.assertIn("HOMEBREW_PREFIX=/home/linuxbrew/.linuxbrew", unit_text, rel)
            self.assertIn("/home/linuxbrew/.linuxbrew/bin", unit_text, rel)
            self.assertIn("XDG_DATA_DIRS=/home/linuxbrew/.linuxbrew/share:", unit_text, rel)

        with open(os.path.join(ROOT, "src", "compat", "desktop_entry.cpp"), "r", encoding="utf-8") as handle:
            desktop_cpp = handle.read()
        self.assertIn("finn::kHomebrewDesktopDir", desktop_cpp)
        self.assertIn("/home/linuxbrew/.linuxbrew/share/icons/hicolor/scalable/apps", desktop_cpp)

        with open(os.path.join(ROOT, "src", "shell", "core", "shell_corona.cpp"), "r", encoding="utf-8") as handle:
            corona_cpp = handle.read()
        self.assertIn("finn::kHomebrewDesktopDir", corona_cpp)

        helper = os.path.join(ROOT, "scripts", "install-homebrew.sh")
        self.assertTrue(os.path.isfile(helper))
        self.assertTrue(os.stat(helper).st_mode & stat.S_IXUSR)
        syntax = subprocess.run(
            ["bash", "-n", helper],
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(syntax.returncode, 0, syntax.stderr)

        for rel in (
            os.path.join("base", "mkfinniso"),
            os.path.join("base", "setup.sh"),
            os.path.join("vm", "finn-chroot.sh"),
            os.path.join("vm", "deploy.sh"),
            os.path.join(".github", "workflows", "iso.yml"),
        ):
            with open(os.path.join(ROOT, rel), "r", encoding="utf-8") as handle:
                text = handle.read()
            self.assertIn("install-homebrew.sh", text, rel)

    def test_install_homebrew_helper_stages_prefix_and_shell_idempotently(self):
        """scripts/install-homebrew.sh stages Homebrew from a local source without
        network, wires /etc/profile.d and /etc/bash.bashrc idempotently, and
        fails honestly under --offline --require when Homebrew is absent."""
        helper = os.path.join(ROOT, "scripts", "install-homebrew.sh")
        with tempfile.TemporaryDirectory() as tmp:
            fake_src = os.path.join(tmp, "fake-brew-repo")
            os.makedirs(os.path.join(fake_src, "bin"), exist_ok=True)
            os.makedirs(os.path.join(fake_src, "Library", "Homebrew"), exist_ok=True)
            with open(os.path.join(fake_src, "bin", "brew"), "w", encoding="utf-8") as handle:
                handle.write("#!/bin/sh\necho 'Homebrew 4.x (fake)'\n")
            with open(os.path.join(fake_src, "Library", "Homebrew", "brew.sh"), "w", encoding="utf-8") as handle:
                handle.write("#!/bin/bash\nexit 0\n")

            dest = os.path.join(tmp, "rootfs")
            os.makedirs(os.path.join(dest, "etc"), exist_ok=True)
            bashrc = os.path.join(dest, "etc", "bash.bashrc")
            with open(bashrc, "w", encoding="utf-8") as handle:
                handle.write("# existing bashrc\n")

            env = os.environ.copy()
            env["FINN_HOMEBREW_SRC"] = fake_src
            for run_idx in range(2):
                res = subprocess.run(
                    [helper, "--dest", dest, "--arch", "x86_64", "--skip-ruby"],
                    env=env,
                    text=True,
                    capture_output=True,
                    check=False,
                )
                self.assertEqual(res.returncode, 0, f"run {run_idx}: {res.stdout}\n{res.stderr}")

            brew_link = os.path.join(dest, "home", "linuxbrew", ".linuxbrew", "bin", "brew")
            brew_real = os.path.join(dest, "home", "linuxbrew", ".linuxbrew", "Homebrew", "bin", "brew")
            self.assertTrue(os.path.islink(brew_link))
            self.assertEqual(os.readlink(brew_link), "../Homebrew/bin/brew")
            self.assertTrue(os.stat(brew_real).st_mode & stat.S_IXUSR)
            for subdir in ("Cellar", "Caskroom", "opt", "var/homebrew/linked"):
                self.assertTrue(
                    os.path.isdir(os.path.join(dest, "home", "linuxbrew", ".linuxbrew", subdir)),
                    subdir,
                )
            self.assertTrue(os.path.isfile(os.path.join(dest, "etc", "profile.d", "homebrew.sh")))
            with open(bashrc, "r", encoding="utf-8") as handle:
                bashrc_text = handle.read()
            self.assertEqual(bashrc_text.count("/etc/profile.d/homebrew.sh"), 2)

            # Offline --require must refuse an empty destination honestly.
            empty_dest = os.path.join(tmp, "empty-rootfs")
            os.makedirs(empty_dest, exist_ok=True)
            offline_env = {k: v for k, v in os.environ.items() if k != "FINN_HOMEBREW_SRC"}
            missing = subprocess.run(
                [helper, "--dest", empty_dest, "--arch", "aarch64", "--offline", "--require"],
                env=offline_env,
                text=True,
                capture_output=True,
                check=False,
            )
            self.assertNotEqual(missing.returncode, 0)
            self.assertIn("not present", missing.stderr)


class BootChainTest(unittest.TestCase):
    """The boot shows the Finn mark, and nothing names another distribution."""

    def read(self, *parts):
        with open(os.path.join(ROOT, *parts), "r", encoding="utf-8") as handle:
            return handle.read()

    def test_every_boot_menu_is_a_silent_finn_boot(self):
        menus = [
            ("base", "boot", "grub", "grub.cfg"),
            ("base", "boot", "syslinux", "syslinux.cfg"),
            ("base", "boot", "loader", "entries", "01-finnos-install.conf"),
            ("base", "boot", "loader", "entries", "02-finnos-live.conf"),
        ]
        for menu in menus:
            with self.subTest(menu=menu[-1]):
                text = self.read(*menu)
                self.assertIn("quiet", text)
                self.assertIn("splash", text)
                self.assertIn("vt.global_cursor_default=0", text)
                self.assertIn("plymouth.ignore-serial-consoles", text)
                self.assertNotIn("Arch Linux", text)

    def test_bootloader_waits_are_short(self):
        syslinux = self.read("base", "boot", "syslinux", "syslinux.cfg")
        self.assertIn("TIMEOUT 30", syslinux)
        loader = self.read("base", "boot", "loader", "loader.conf")
        self.assertIn("timeout 3", loader)
        grub = self.read("base", "boot", "grub", "grub.cfg")
        self.assertIn("set timeout=3", grub)
        # The install entry used to hold the console for ten seconds before
        # finn-install; that wait was most of the perceived boot time.
        self.assertNotIn("sleep 10", self.read("base", "airootfs", "root", ".bash_profile"))
        self.assertNotIn("sleep 10", self.read("base", "airootfs", "root", ".zprofile"))

    def test_plymouth_theme_is_in_both_initramfs_images(self):
        theme = ("base", "airootfs", "usr", "share", "plymouth", "themes", "finnos")
        for name in ("finnos.plymouth", "finnos.script", "mark.png",
                     "bar-track.png", "bar-fill.png", "bar-cap-l.png",
                     "bar-cap-r.png"):
            self.assertTrue(os.path.isfile(os.path.join(ROOT, *theme, name)), name)
        descriptor = self.read(*theme, "finnos.plymouth")
        self.assertIn("ModuleName=script", descriptor)
        script = self.read(*theme, "finnos.script")
        self.assertIn("Window.SetBackgroundTopColor", script)
        self.assertIn("Image(\"mark.png\")", script)
        # A normal boot is the mark plus a macOS-style bar. The bar moves only
        # on real Plymouth progress reports; the sweep is not a fake percentage.
        self.assertIn("bar-track.png", script)
        self.assertIn("bar-fill.png", script)
        self.assertIn("Plymouth.SetBootProgressFunction", script)
        self.assertIn("global.has_progress == 0", script)

        config = self.read("base", "airootfs", "etc", "plymouth", "plymouthd.conf")
        self.assertIn("Theme=finnos", config)
        self.assertIn("ShowDelay=0", config)

        for which in ("airootfs", "installed"):
            initrd = self.read("base", which, "etc", "mkinitcpio.conf")
            with self.subTest(initrd=which):
                self.assertIn("plymouth", initrd)
                self.assertIn("/etc/plymouth/plymouthd.conf", initrd)
                self.assertIn("/usr/share/plymouth/themes/finnos/mark.png", initrd)

    def test_both_manifests_carry_plymouth(self):
        for architecture in ("x86_64", "aarch64"):
            manifest = self.read("base", "packages." + architecture)
            self.assertIn("\nplymouth\n", manifest)

    def test_installed_bootloader_is_a_silent_finn_boot(self):
        chroot = self.read("vm", "finn-chroot.sh")
        self.assertIn('GRUB_DISTRIBUTOR="FinnOS"', chroot)
        self.assertIn("quiet splash vt.global_cursor_default=0", chroot)
        self.assertIn("base/installed/etc/mkinitcpio.conf", chroot)
        self.assertIn("base/airootfs/usr/share/plymouth/themes/finnos", chroot)
        setup = self.read("base", "setup.sh")
        self.assertIn("$HERE/airootfs/usr/share/plymouth/themes/finnos", setup)
        self.assertIn("$HERE/installed/etc/mkinitcpio.conf", setup)

    def test_lock_screen_has_real_triggers(self):
        paths = self.read("src", "common", "paths.hpp")
        self.assertIn("kLockRequestPath", paths)
        comp = self.read("src", "comp", "server.cpp")
        self.assertIn("XKB_KEY_l", comp)
        self.assertIn("request_lock()", comp)
        self.assertIn("read_auto_lock_minutes", comp)
        shell = self.read("src", "shell", "main.cpp")
        self.assertIn("kLockRequestPath", shell)
        self.assertIn("PrepareForSuspend", shell)
        tmpfiles = self.read("base", "finn-tmpfiles.conf")
        self.assertIn("d /run/finn/state 0775 root finn -", tmpfiles)

    def test_lock_screen_has_its_own_settings_backed_wallpaper(self):
        settings = self.read("apps", "settings", "main.cpp")
        self.assertIn("Lock Screen Wallpaper", settings)
        self.assertIn("setLockWallpaper", settings)
        theme = self.read("src", "ui", "finn", "theme.hpp")
        self.assertIn("setLockWallpaper", theme)
        self.assertIn("lockWallpaperPath", theme)
        data = self.read("src", "system", "sys_files.hpp")
        self.assertIn("lock_wallpaper", data)
        persisted = self.read("src", "system", "sys_files.cpp")
        self.assertIn("lock_wallpaper=", persisted)
        screen = self.read("src", "shell", "ui", "common", "LockScreenOverlay.qml")
        self.assertIn("lockWallpaperUrl", screen)
        wallpaper = self.read("src", "shell", "ui", "common", "WallpaperLayer.qml")
        self.assertIn("Image.PreserveAspectCrop", wallpaper)

    def test_ribbon_animation_is_first_setup_only(self):
        # The ribbon "hi." animation plays in finn-oobe's first step. The
        # shell must not draw it over a completed desktop on a normal boot;
        # that boot is the Plymouth mark and its progress bar.
        shell = self.read("src", "shell", "main.cpp")
        self.assertNotIn("BootSplashWindow", shell)
        self.assertNotIn("startBootAnimation", shell)
        self.assertNotIn("FINN_BOOT_SPLASH", shell)

    def test_boot_mark_png_and_oobe_intro_logo_share_exact_size(self):
        """Plymouth's boot mark.png and OOBE's HiIntro Finn logo share one
        pixel size constant (kBootMarkSizePx = 72) so boot -> OOBE has zero jump."""
        mark_path = os.path.join(
            ROOT, "base", "airootfs", "usr", "share", "plymouth", "themes", "finnos", "mark.png"
        )
        with open(mark_path, "rb") as f:
            hdr = f.read(24)
        self.assertEqual(hdr[:8], b"\x89PNG\r\n\x1a\n")
        width, height = struct.unpack(">II", hdr[16:24])
        self.assertEqual((width, height), (72, 72))

        paths_hpp = self.read("src", "common", "paths.hpp")
        self.assertIn("kBootMarkSizePx = 72", paths_hpp)
        components_cpp = self.read("src", "ui", "finn", "components.cpp")
        self.assertIn("finn::kBootMarkSizePx", components_cpp)

    def test_no_distribution_name_in_visible_boot_or_app_copy(self):
        surfaces = [
            ("base", "airootfs", "etc", "os-release"),
            ("base", "airootfs", "etc", "plymouth", "plymouthd.conf"),
            ("base", "airootfs", "usr", "share", "plymouth", "themes",
             "finnos", "finnos.plymouth"),
            ("base", "airootfs", "usr", "share", "plymouth", "themes",
             "finnos", "finnos.script"),
            ("base", "installed", "etc", "issue"),
            ("base", "installed", "etc", "motd"),
            ("apps", "settings", "main.cpp"),
            ("apps", "store", "main.cpp"),
        ]
        for surface in surfaces:
            with self.subTest(surface=surface[-1]):
                self.assertNotIn("Arch Linux", self.read(*surface))


if __name__ == "__main__":
    unittest.main()
