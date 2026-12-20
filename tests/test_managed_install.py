"""Managed profile validation, on-disk results and real installer ordering."""

import grp
import importlib.util
import os
from pathlib import Path
import pwd
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

if __package__:
    from .test_recovery_installer import _InstallerHarness
else:
    from test_recovery_installer import _InstallerHarness

HELPER = Path(__file__).resolve().parents[1] / "vm/finn-provision.py"
spec = importlib.util.spec_from_file_location("provision", HELPER)
provision = importlib.util.module_from_spec(spec)
spec.loader.exec_module(provision)

PROFILE = """[desktop]
locale=de_DE.UTF-8
keyboard=de
browser=flourish.desktop

[settings]
dark=1
reduced_motion=1
accent=#334455
text_scale=1.25

[wifi]
ssid=News;5
psk=test-passphrase%#

[printers]
Newsroom=ipps://print.example.edu:631/ipp/print
"""
PASSWORD = "device-specific-test"
SHARES = """
[smb Editorial]
server=files.example.edu
path=Shared
access=rw
username=editor
password=test-passphrase
[nfs Photos]
server=files.example.edu
path=exports/photos
access=ro
"""


def private(path, text):
    path.write_text(text)
    path.chmod(0o600)
    return path


def populate(image):
    for path in ("usr/local/bin/finn-greeter", "usr/local/libexec/finn-login-auth",
                 "usr/bin/python3", "usr/bin/locale-gen", "usr/bin/chpasswd", "usr/bin/lpadmin",
                 "usr/lib/systemd/system/NetworkManager.service", "usr/lib/systemd/system/cups.service",
                 "usr/lib/systemd/system/NetworkManager-dispatcher.service", "usr/bin/systemctl"):
        (image / path).parent.mkdir(parents=True, exist_ok=True)
        (image / path).touch()
    browser = image / "usr/local/share/applications/flourish.desktop"
    browser.parent.mkdir(parents=True)
    browser.write_text("[Desktop Entry]\nMimeType=x-scheme-handler/https;\n")


class ManagedInstall(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.root = Path(work.name)
        # The test installer has no root privileges to stage profiles in /run.
        environment = patch.dict(os.environ, TMPDIR=str(self.root))
        environment.start()
        self.addCleanup(environment.stop)
        self.profile = private(self.root / "school.ini", PROFILE)
        self.password = private(self.root / "admin", PASSWORD + "\n")

    def check(self, *args):
        result = subprocess.run(
            [sys.executable, "-I", HELPER, "check", self.profile, self.password, *args],
            capture_output=True, text=True, check=False)
        self.check_secrets(result.stdout + result.stderr)
        return result

    def check_secrets(self, output):
        for secret in (PASSWORD, "test-passphrase"):
            self.assertNotIn(secret, output)

    def test_check_rejects_unknown_duplicate_and_unsafe_values(self):
        self.assertEqual(self.check().returncode, 0)
        for original, invalid in (("dark=1", "dark=1\ndark=0"), ("de_DE.UTF-8", "no_such_locale"),
                                  ("keyboard=de", "keyboard=de\n  admin=1"), ("News;5", "ß" * 17),
                                  ("flourish.desktop", "../../app.desktop"), ("dark=1", "run=command"),
                                  ("Newsroom=", "-o="), ("Newsroom=", "a b="),
                                  ("ipps://", "file://"), ("ipps://", "ipp://user:secret@"),
                                  (":631/", ":99999/"), ("text_scale=1.25", "text_scale=nan"),
                                  ("psk=test-passphrase%#", "psk=short"),
                                  ("[printers]", "[DEFAULT]\npassword=test-passphrase\n[printers]")):
            with self.subTest(field=original):
                self.profile.write_text(PROFILE.replace(original, invalid))
                self.assertNotEqual(self.check().returncode, 0)

    def test_secrets_require_private_regular_files_and_single_line(self):
        self.password.chmod(0o644)
        self.assertNotEqual(self.check().returncode, 0)
        for value in ("", "short", PASSWORD + "\nsecond", PASSWORD + ":guest", "x" * 257):
            private(self.password, value)
            self.assertNotEqual(self.check().returncode, 0)
        private(self.password, PASSWORD)
        self.assertNotEqual(self.check("--source", self.root).returncode, 0)
        self.profile.unlink()
        self.profile.symlink_to(self.password)
        self.assertNotEqual(self.check().returncode, 0)

    def test_missing_browser_or_printer_tools(self):
        image = self.root / "image"
        populate(image)
        self.assertEqual(self.check("--image", image).returncode, 0)
        (image / "usr/bin/lpadmin").unlink()
        self.assertNotEqual(self.check("--image", image).returncode, 0)
        self.profile.write_text(PROFILE.split("[printers]")[0])
        self.assertEqual(self.check("--image", image).returncode, 0)
        (image / "usr/local/share/applications/flourish.desktop").write_text("Name=Missing\n")
        self.assertNotEqual(self.check("--image", image).returncode, 0)

    def test_requested_reader_requires_the_speech_stack(self):
        image = self.root / "image"
        populate(image)
        text = PROFILE.replace("dark=1", "dark=1\nscreen_reader=1")
        self.profile.write_text(text)
        self.assertNotEqual(self.check("--image", image).returncode, 0)
        config = provision.parse(text.encode())
        with self.assertRaisesRegex(provision.ProfileError, "speech-dispatcher"):
            provision.check_image(image, config, {"orca", "at-spi2-core"})
        provision.check_image(image, config, {"orca", "at-spi2-core", "speech-dispatcher", "espeak-ng"})
        self.profile.write_text(text.replace("screen_reader=1", "screen_reader=0"))
        self.assertEqual(self.check("--image", image).returncode, 0)

    def test_preferences_merge_and_private_connection(self):
        config = provision.parse(PROFILE.encode())
        settings = self.root / "var/lib/finn/settings"
        settings.parent.mkdir(parents=True)
        settings.write_text("scale=1.5\nkb_layout=us\nkb_variant=intl\ndark=0\n")
        (self.root / "home").mkdir()
        mime = self.root / "etc/xdg/mimeapps.list"
        mime.parent.mkdir(parents=True)
        mime.write_text("[Default Applications]\napplication/pdf=finn-viewer.desktop\n")
        for _ in range(2):
            provision.configure_desktop(self.root, config, pwd.getpwuid(os.getuid()))
        prefs = self.root / "home/finn/.config/finn"
        self.assertEqual((prefs / "settings").read_bytes(), settings.read_bytes())
        self.assertEqual((prefs / "locale.conf").read_text(), "LANG=de_DE.UTF-8\n")
        self.assertEqual((self.root / "etc/vconsole.conf").read_text(), "KEYMAP=de\n")
        self.assertNotIn("kb_variant=", settings.read_text())
        self.assertIn("scale=1.5\n", settings.read_text())
        self.assertEqual(settings.read_text().count("dark="), 1)
        self.assertIn("application/pdf=finn-viewer.desktop", mime.read_text())
        self.assertIn("x-scheme-handler/https=flourish.desktop;", mime.read_text())
        connection = self.root / "etc/NetworkManager/system-connections/finn-wifi.nmconnection"
        self.assertEqual(connection.stat().st_mode & 0o777, 0o600)
        self.assertIn("ssid=78;101;119;115;59;53;", connection.read_text())
        self.assertIn("psk=test-passphrase%#", connection.read_text())
        self.check_secrets(settings.read_text() + mime.read_text())
        template = self.root / "etc/skel/.config/finn/settings"
        self.assertEqual(template.stat().st_mode & 0o777, 0o600)
        self.assertEqual(template.read_text().splitlines(), [
            "dark=1", "reduced_motion=1", "accent=#334455", "text_scale=1.25", "kb_layout=de"])
        self.check_secrets(template.read_text())

    def test_new_homes_get_only_the_explicit_desktop_defaults(self):
        config = provision.parse((PROFILE.split("[settings]")[0] + SHARES).encode())
        (self.root / "home").mkdir()
        system = self.root / "var/lib/finn/settings"
        system.parent.mkdir(parents=True)
        system.write_text("dark=1\nwallpaper=/home/finn/only.jpg\nkb_variant=intl\n")
        provision.configure_desktop(self.root, config, pwd.getpwuid(os.getuid()))
        self.assertEqual((self.root / "etc/skel/.config/finn/settings").read_text(), "kb_layout=de\n")
        self.assertIn("wallpaper=/home/finn/only.jpg", system.read_text())

    def test_preflight_keeps_existing_templates_and_refuses_links(self):
        image = self.root / "image"
        populate(image)
        template = image / "etc/skel/.config/finn/settings"
        template.parent.mkdir(parents=True)
        template.write_text("dark=0\n")
        self.assertNotEqual(self.check("--image", image).returncode, 0)
        self.assertEqual(template.read_text(), "dark=0\n")
        template.unlink()
        template.symlink_to(self.password)
        self.assertNotEqual(self.check("--image", image).returncode, 0)
        template.unlink()
        template.parent.rmdir()
        template.parent.symlink_to(self.root)
        self.assertNotEqual(self.check("--image", image).returncode, 0)
        self.assertEqual(self.password.read_text(), PASSWORD + "\n")
        self.assertFalse((self.root / "settings").exists())

    def test_printer_setup_reports_failure_and_never_builds_a_shell_command(self):
        queues = provision.parse(PROFILE.encode())["printers"]
        pending = private(self.root / "printers.conf", f"Newsroom={queues['Newsroom']}\n")
        with patch.object(provision, "PRINTERS", pending), patch.object(provision.subprocess, "run") as run:
            run.side_effect = subprocess.CalledProcessError(1, "lpadmin")
            with self.assertRaises(subprocess.CalledProcessError):
                provision.install_queues()
            run.assert_called_once_with(["lpadmin", "-h", "/run/cups/cups.sock", "-p", "Newsroom",
                                         "-E", "-v", queues["Newsroom"], "-m", "everywhere",
                                         "-o", "printer-is-shared=false"], check=True, timeout=60)
            self.assertEqual(pending.read_text(), f"Newsroom={queues['Newsroom']}\n")

    def test_unavailable_printer_does_not_block_the_other_queues(self):
        offline = "Offline=ipp://first.example.edu/ipp/print\n"
        ready = "Ready=ipps://second.example.edu/ipp/print\n"
        pending = private(self.root / "printers.conf", offline + ready)
        with patch.object(provision, "PRINTERS", pending), patch.object(provision.subprocess, "run") as run:
            run.side_effect = [subprocess.TimeoutExpired("lpadmin", 60), None, None]
            with self.assertRaises(subprocess.TimeoutExpired):
                provision.install_queues()
            self.assertEqual(pending.read_text(), offline)
            provision.install_queues()
            self.assertFalse(pending.exists())
            self.assertEqual([call.args[0][4] for call in run.call_args_list], ["Offline", "Ready", "Offline"])

    def test_pending_printer_retry_needs_an_active_nonloopback_network(self):
        config = provision.parse((PROFILE.split("[wifi]")[0] + "[printers]\nNews=ipp://p.test/print\n").encode())
        image = self.root / "image"
        populate(image)
        provision.check_image(image, config)
        (image / "usr/lib/systemd/system/NetworkManager-dispatcher.service").unlink()
        with self.assertRaisesRegex(provision.ProfileError, "NetworkManager-dispatcher"):
            provision.check_image(image, config)
        pending = self.root / "printers.conf"
        with patch.object(provision, "PRINTERS", pending):
            provision.printer_dispatcher(image)
            with self.assertRaisesRegex(provision.ProfileError, "dispatcher"):
                provision.printer_dispatcher(image)
        hook = image / "etc/NetworkManager/dispatcher.d/70-finn-printers"
        self.assertEqual(hook.stat().st_mode & 0o777, 0o755)
        script = hook.read_text().replace("/usr/bin/systemctl", "printf '%s\\n'")
        for waiting in (False, True):
            if waiting:
                pending.touch()
            for interface, event in [("lo", "up"), ("eth0", "down"), ("eth0", "up"),
                                     ("tun0", "vpn-up"), ("eth0", "dhcp4-change")]:
                result = subprocess.run(["sh", "-c", script, "hook", interface, event],
                                        text=True, check=True, capture_output=True)
                retry = waiting and interface != "lo" and event != "down"
                args = ["--no-block", "start", provision.PRINTER_UNIT] if retry else []
                self.assertEqual(result.stdout.splitlines(), args)

    def test_shares_preserve_local_mounts_and_keep_credentials_private(self):
        config = provision.parse((PROFILE + SHARES).encode())
        image = self.root / "image"
        populate(image)
        with self.assertRaisesRegex(provision.ProfileError, "mount.cifs"):
            provision.check_image(image, config)
        provision.check_image(image, config, {"cifs-utils", "nfs-utils"})
        fstab = image / "etc/fstab"
        fstab.parent.mkdir()
        fstab.write_text("UUID=example / ext4 defaults 0 1\n")
        provision.configure_shares(image, config, pwd.getpwuid(os.getuid()))
        text = fstab.read_text()
        self.assertTrue(text.startswith("UUID=example / ext4 defaults 0 1\n"))
        self.assertIn("//files.example.edu/Shared /mnt/Editorial cifs rw,", text)
        self.assertIn("files.example.edu:/exports/photos /mnt/Photos nfs ro,", text)
        self.assertEqual(text.count(",noauto,_netdev,nofail,nosuid,nodev,noexec,"), 2)
        self.assertNotIn("x-systemd.automount", text)
        self.assertIn("vers=3.1.1,seal", text)
        self.assertIn("file_mode=0600,dir_mode=0700", text)
        for name in ("Photos", "Editorial"):
            self.assertEqual((image / "mnt" / name).stat().st_mode & 0o777, 0o700)
        self.check_secrets(text)
        creds = image / "etc/finn/smb/Editorial.credentials"
        self.assertIn("password=test-passphrase", creds.read_text())
        self.assertEqual(creds.stat().st_mode & 0o777, 0o600)
        with self.assertRaisesRegex(provision.ProfileError, "mount point"):
            provision.configure_shares(image, config, pwd.getpwuid(os.getuid()))

    def test_smb_group_is_dedicated_empty_and_reused_only_within_one_install(self):
        group = "finn-share-editors"
        share = SHARES.split("[nfs")[0] + f"local_group={group}\n"
        second = share.replace("Editorial", "Design").replace("path=Shared", "path=Design")
        cfg = provision.parse((PROFILE + share + second).encode())
        image = self.root / "image"
        populate(image)
        (image / "etc").mkdir()
        (image / "etc/fstab").touch()
        db = image / "etc/group"
        db.write_text("root:x:0:\n")
        with self.assertRaisesRegex(provision.ProfileError, "groupadd"):
            provision.check_image(image, cfg, {"cifs-utils"})
        (image / "usr/bin/groupadd").touch()
        provision.check_image(image, cfg, {"cifs-utils"})
        db.write_text(f"{group}:x:831:someone\n")
        with self.assertRaisesRegex(provision.ProfileError, "group"):
            provision.check_image(image, cfg, {"cifs-utils"})
        db.write_text("root:x:0:\n")
        record = grp.struct_group((group, "x", 831, []))
        with patch.object(provision.subprocess, "run") as run, patch.object(
                provision.grp, "getgrnam", return_value=record):
            provision.configure_shares(image, cfg, pwd.getpwuid(os.getuid()))
        run.assert_called_once_with(["groupadd", "--system", group], check=True)
        rows = (image / "etc/fstab").read_text().splitlines()
        self.assertEqual(len(rows), 2)
        for row in rows:
            self.assertIn("gid=831,", row)
            self.assertIn("file_mode=0660,dir_mode=0770", row)
            for flag in ("forceuid", "forcegid", "nounix", "seal", "nodev", "nosuid", "noexec"):
                self.assertIn(flag, row.split()[3].split(","))
            self.assertNotIn("noperm", row)
            self.check_secrets(row)

    def test_share_group_rejects_privileged_names_and_nfs(self):
        for name in ("", "root", "wheel", "finn", "users", "finn-share-", "finn-share-1",
                     "finn-share-x,noperm", "finn-share-" + "x" * 22, "../finn-share-office"):
            with self.subTest(name=name), self.assertRaises(provision.ProfileError):
                provision.parse((PROFILE + SHARES.replace("[nfs", f"local_group={name}\n[nfs")).encode())
        with self.assertRaises(provision.ProfileError):
            provision.parse((PROFILE + SHARES + "local_group=finn-share-news\n").encode())

    def test_share_dispatcher_queues_only_the_managed_paths_on_network_events(self):
        image = self.root / "offline"
        populate(image)
        config = provision.parse((PROFILE.split("[wifi]")[0] + SHARES.replace(
            "Editorial", "Editor-A")).encode())
        dispatcher_service = image / "usr/lib/systemd/system/NetworkManager-dispatcher.service"
        dispatcher_service.unlink()
        with self.assertRaisesRegex(provision.ProfileError, "NetworkManager-dispatcher"):
            provision.check_image(image, config, {"cifs-utils", "nfs-utils"})
        fstab = image / "etc/fstab"
        fstab.parent.mkdir()
        fstab.write_text("local /mnt/Other ext4 noauto 0 0\n")
        dispatcher = image / "etc/NetworkManager/dispatcher.d/70-finn-shares"
        dispatcher.parent.mkdir(parents=True)
        dispatcher.write_text("existing")
        with self.assertRaisesRegex(provision.ProfileError, "dispatcher"):
            provision.configure_shares(image, config, pwd.getpwuid(os.getuid()))
        self.assertEqual(dispatcher.read_text(), "existing")
        self.assertFalse((image / "mnt/Photos").exists())
        dispatcher.unlink()
        provision.configure_shares(image, config, pwd.getpwuid(os.getuid()))
        self.assertEqual(dispatcher.stat().st_mode & 0o777, 0o755)
        script = dispatcher.read_text()
        self.check_secrets(script)
        self.assertNotIn("files.example.edu", script)
        self.assertNotIn("/mnt/Other", script)
        # Capture arguments without invoking the host service manager.
        script = script.replace("/usr/bin/systemctl", "printf '%s\\n'")
        for dev, action in (("en0", "up"), ("vpn0", "vpn-up"), ("en0", "dhcp4-change"),
                            ("en0", "dhcp6-change"), ("lo", "up"), ("en0", "down"),
                            ("en0", "pre-up"), ("vpn0", "vpn-down")):
            with self.subTest(dev=dev, action=action):
                result = subprocess.run(["sh", "-c", script, "dispatcher", dev, action],
                                        text=True, check=True, capture_output=True)
                activate = dev != "lo" and action in ("up", "vpn-up", "dhcp4-change", "dhcp6-change")
                expected = ["--no-block", "start", "/mnt/Editor-A", "/mnt/Photos"] if activate else []
                self.assertEqual(result.stdout.splitlines(), expected)

    def test_shares_reject_mount_and_option_injection(self):
        for old, new in (("rw", "rw,suid"), ("Editorial", "../tmp"), ("exports/photos", "../archive"),
                         ("Photos", "editorial"), ("files.example.edu", "x:/home"), ("Shared", "a b"),
                         ("username=editor", "username=editor\n  password=hijack")):
            with self.subTest(change=new):
                self.profile.write_text(PROFILE + SHARES.replace(old, new))
                self.assertNotEqual(self.check().returncode, 0)

    def test_local_packages_require_signatures_and_a_checked_target(self):
        image = self.root / "image"
        populate(image)
        bundle = self.root / "packages"
        bundle.mkdir()
        archive = bundle / "mock-1-1-aarch64.pkg.tar.zst"
        archive.touch()
        with patch.object(provision.subprocess, "run") as run:
            with self.assertRaisesRegex(provision.ProfileError, "signature"):
                provision.prepare_packages(bundle, image, self.root)
            run.assert_not_called()

    def test_no_implicit_erase_or_partial_profile(self):
        h = _InstallerHarness(str(self.root))
        populate(Path(h.airootfs))
        options = ["--profile", str(self.profile), "--admin-password-file", str(self.password)]
        target = ["--disk", h.disk, "--yes"]
        for args in (options, target[:2] + options, target + options[:2], target + options[2:],
                     target + options + ["--mode", "reinstall"], target + options + ["--keyboard", "us"],
                     target + options + ["--mode", "repair-boot"]):
            result = h.run(args)
            self.assertNotEqual(result.returncode, 0)
            self.check_secrets(result.stdout + result.stderr)
        self.profile.write_text(PROFILE + "malformed=test-passphrase\n")
        result = h.run(target + options)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("preflight failed", result.stdout + result.stderr)
        self.assertEqual(list(self.root.glob("finn-profile.*")), [])
        self.check_secrets(result.stdout + result.stderr)
        self.check_secrets(Path(h.log_file).read_text())
        self.assertNotIn("wipefs", h.calls())
        self.assertFalse(h.sfdisk_spec())

    def test_profile_is_piped_only_after_chroot_and_never_logged(self):
        h = _InstallerHarness(str(self.root))
        populate(Path(h.airootfs))
        arch_chroot = Path(h.bin_dir) / "arch-chroot"
        original = arch_chroot.read_text()
        arch_chroot.write_text(original.replace('root="$1"', '''root="$1"
test "$FINN_MANAGED" = 1 && test -z "$FINN_PASSWORD" || exit 90
if [[ "$2" = /usr/bin/python3 ]]; then
    test -x "$root/usr/local/libexec/finn-provision" || exit 91
    test "$5" = apply || exit 92
    IFS= read -r pw
    test "$pw" = device-specific-test || exit 93
    grep -qF 'psk=test-passphrase%#' || exit 94
    echo done > "$root/var/lib/finn/oobe_complete"
    exit 0
fi'''))
        args = ["--disk", h.disk, "--yes", "--profile", str(self.profile),
                "--admin-password-file", str(self.password)]
        result = h.run(args)
        self.check_secrets(result.stdout + result.stderr + h.calls() + Path(h.log_file).read_text())
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn("FINN_INSTALL_COMPLETE", result.stdout)
        self.assertLess(h.calls().index("/root/finn-chroot.sh"), h.calls().index("finn-provision apply"))
        self.assertNotIn("NETWORK_CALL_FORBIDDEN", h.calls())
        self.assertEqual(list(self.root.glob("finn-profile.*")), [])
