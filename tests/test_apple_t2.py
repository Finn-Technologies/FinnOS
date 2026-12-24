"""Intel T2 media, offline MacBook setup and local t2linux firmware imports."""

import contextlib
import io
import json
import os
from pathlib import Path
import runpy
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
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
LID = "etc/systemd/logind.conf.d/70-finn-t2.conf"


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

    def test_unrecognized_dmi_text_is_encoded_as_one_json_string(self):
        text = 'Unknown "board"\t\\Model\n123\x01'
        result = json.loads(subprocess.check_output([HELPER, "detect", "--model", text, "--json"]))
        self.assertEqual(result["model"], text)
        self.assertFalse(result["supported_intel_macbook"])

    def test_t2_lid_policy_is_scoped_and_reversible(self):
        policy = self.root / LID
        for model in (AIR, "MacBookPro16,2"):
            apply = [HELPER, "apply", "--root", self.root, "--model", model]
            preview = subprocess.check_output([*apply, "--dry-run"], text=True)
            self.assertIn(LID, preview)
            self.assertFalse(policy.exists())
            subprocess.check_output(apply)
            self.assertIn(policy.read_text(), preview)
            self.assertEqual(policy.read_text().splitlines()[1:], [
                "[Login]", "HandleLidSwitch=lock", "HandleLidSwitchExternalPower=lock",
                "HandleLidSwitchDocked=ignore", "IdleAction=ignore"])
            subprocess.check_output([HELPER, "revert", "--root", self.root])
            self.assertFalse(policy.exists())
        subprocess.check_output([HELPER, "apply", "--root", self.root, "--model", "MacBookAir7,2"])
        self.assertFalse(policy.exists())
        policy.write_text("[Login]\nHandleLidSwitch=ignore\n")
        subprocess.check_output(apply)
        subprocess.check_output([HELPER, "revert", "--root", self.root])
        self.assertEqual(policy.read_text(), "[Login]\nHandleLidSwitch=ignore\n")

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
        # This test captures the staged profile even on a non-Linux host.
        # The separate private-bus test compiles and runs the real monitor.
        stub("stage-cxx", 'while [ "$1" != -o ]; do shift; done; touch "$2"; chmod +x "$2"')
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
            test -x usr/local/libexec/finn-t2-lid
            test -s usr/share/finn/t2/report.py
            test -s usr/lib/systemd/system/finn-t2-lid.service
            grep -qx HandleLidSwitch=lock etc/systemd/logind.conf.d/70-finn-t2.conf
            grep -qx t2bce_audio usr/lib/modules-load.d/finn-t2.conf
            printf 'test image' > "$out/test.iso"
        """)
        stub("lsinitcpio", "printf 'usr/lib/modules/test/%s.ko.zst\\n' " + MODULES)
        env = dict(os.environ, PATH=str(self.root) + os.pathsep + os.environ["PATH"],
                   CAPTURE=str(self.root), CXX="stage-cxx", FINN_SKIP_HOMEBREW="1",
                   FINN_SKIP_LIVE_SUITE="1", FINN_REQUIRE_LIVE_RECOVERY="0",
                   FINN_REPO_URL="file:///test/finnos/os/x86_64")
        result = subprocess.run([BUILDER, "--t2", "--arch=x86_64", self.root / "test.iso"],
                                env=env, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual((self.root / "test.iso").read_bytes(), b"test image")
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
        for name in ("00-finn-t2-boot.hook", "99-finn-t2-boot.hook", "95-finn-t2-input"):
            self.assertEqual((self.root / "t2" / name).read_bytes(),
                             (ROOT / "base/apple-t2" / name).read_bytes())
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


def exercise_lid_monitor(root):
    from gi.repository import Gio, GLib

    props = {"LidClosed": False, "Docked": False}
    queries = []
    manager = "org.freedesktop.login1.Manager"
    obj = "/org/freedesktop/login1"
    bus = Gio.bus_get_sync(Gio.BusType.SESSION)
    xml = f"""<node><interface name="{manager}">
        <property name="LidClosed" type="b" access="read"/>
        <property name="Docked" type="b" access="read"/>
        </interface></node>"""

    def get_property(_bus, _sender, _obj, _iface, name):
        queries.append(name)
        return GLib.Variant("b", props[name])

    bus.register_object(obj, Gio.DBusNodeInfo.new_for_xml(xml).interfaces[0], None, get_property, None)
    Gio.bus_own_name_on_connection(bus, "org.freedesktop.login1", Gio.BusNameOwnerFlags.NONE,
                                   lambda *_: queries.append("ready"), None)

    def wait(predicate):
        deadline = time.monotonic() + 5
        while not predicate():
            if time.monotonic() >= deadline:
                raise AssertionError(f"lid monitor timed out after {queries}")
            GLib.MainContext.default().iteration(False)
            time.sleep(0.005)

    def signal(closed):
        data = {"Other": GLib.Variant("s", "ignored"), "LidClosed": GLib.Variant("b", closed)}
        bus.emit_signal(None, obj, "org.freedesktop.DBus.Properties", "PropertiesChanged",
                        GLib.Variant("(sa{sv}as)", (manager, data, [])))
        bus.flush_sync(None)

    wait(lambda: "ready" in queries)
    request = root / "request"
    (root / "login").touch()
    env = dict(os.environ, DBUS_SYSTEM_BUS_ADDRESS=os.environ["DBUS_SESSION_BUS_ADDRESS"])
    with subprocess.Popen([root / "monitor"], env=env) as monitor:
        try:
            wait(lambda: "LidClosed" in queries)
            props["Docked"] = True
            signal(True)
            wait(lambda: queries.count("Docked") == 1)
            props["Docked"] = False
            for name in ["card0-eDP-1", "card0-DP-1"]:
                (root / "drm" / name).mkdir(parents=True)
                (root / "drm" / name / "status").write_text("connected\n")
            signal(True)
            wait(lambda: queries.count("Docked") == 2)
            # A second dock query proves that the multi-display close ran.
            props["Docked"] = True
            signal(True)
            wait(lambda: queries.count("Docked") == 3)
            assert not request.exists()
            props["Docked"] = False
            (root / "drm/card0-DP-1/status").write_text("disconnected\n")
            signal(True)
            signal(False)
            wait(request.exists)
            assert monitor.poll() is None and request.stat().st_size == 0
        finally:
            monitor.terminate()


class T2LidTest(unittest.TestCase):
    @unittest.skipUnless(sys.platform == "linux" and shutil.which("dbus-run-session") and
                         shutil.which("c++") and shutil.which("pkg-config"), "needs Linux D-Bus tools")
    def test_real_monitor_on_private_bus(self):
        if subprocess.call(["pkg-config", "--exists", "libsystemd"]):
            self.skipTest("needs libsystemd development files")
        try:
            __import__("gi.repository.Gio")
        except ImportError:
            self.skipTest("needs PyGObject")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "common").mkdir()
            header = (ROOT / "src/common/paths.hpp").read_text()
            for var, file in (("kLoginMarkerPath", "login"), ("kLockRequestPath", "request"),
                              ("kDrmClassPath", "drm")):
                path = header.split(var + ' = "', 1)[1].split('"', 1)[0]
                header = header.replace('"' + path + '"', '"' + str(root / file) + '"')
            (root / "common/paths.hpp").write_text(header)
            subprocess.run(["c++", "-std=c++20", "-Wall", "-Wextra", "-Werror", "-I", root,
                            ROOT / "base/apple-t2/finn-t2-lid.cpp", "-lsystemd",
                            "-o", root / "monitor"], check=True)
            subprocess.run(["dbus-run-session", "--", sys.executable, __file__, "--exercise-lid", root],
                           check=True, timeout=25)


class T2UpdateTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.helper = self.bin / HELPER.name
        # Keep the production helper's path and tool search immutable for root.
        script = HELPER.read_text().replace('export PATH="', f'export PATH="{self.bin}:')
        for path in ("/etc/fstab", "/etc/mkinitcpio.d/", "/usr/share/finn/t2/",
                     "/usr/lib/modules/$version/vmlinuz", "/boot/vmlinuz-linux",
                     "/boot/initramfs-linux.img"):
            script = script.replace(path, str(self.root) + path)
        self.helper.write_text(script)
        self.helper.chmod(0o755)
        self.put("etc/fstab", "UUID=boot /boot vfat defaults 0 0\n")
        self.put("etc/mkinitcpio.d/linux-t2.preset", "t2")
        self.put("usr/share/finn/t2/linux-t2.preset", "t2")
        self.put("usr/lib/modules/7.3-t2/vmlinuz", "kernel")
        self.put("boot/vmlinuz-linux", "kernel")
        self.put("device", "esp")
        self.put("other", "different disk")
        self.image = self.put("boot/initramfs-linux.img", "".join(
            f"usr/lib/modules/7.3-t2/kernel/input/{name}.ko.zst\n" for name in MODULES.split()))
        self.tool("pacman", """
            case "$*" in
                -Qq) printf '%s\\n' linux-t2 apple-t2-audio-config ;;
                '-Qlq linux-t2') echo /usr/lib/modules/7.3-t2/vmlinuz ;;
                *) exit 2 ;;
            esac
        """)
        self.tool("lsinitcpio", 'cat "$1"')
        self.tool("findmnt", 'echo "$PWD/device"')

    def put(self, path, text):
        dest = self.root / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(text)
        return dest

    def tool(self, name, script):
        self.put("bin/" + name, "#!/bin/bash\nset -eu\n" + script).chmod(0o755)

    def check(self, expected=None, preflight=None):
        action = "--preflight" if preflight is not None else "--check-live"
        res = subprocess.run([self.helper, "t2-boot", action], input=preflight, text=True,
                             cwd=self.root, capture_output=True)
        if expected:
            self.assertNotEqual(res.returncode, 0, res.stdout)
            self.assertIn(expected, res.stderr)
            if preflight is None:
                self.assertIn("Do not reboot", res.stderr)
        else:
            self.assertEqual(res.returncode, 0, res.stderr)
            if preflight is None:
                self.assertIn("7.3-t2", res.stdout)

    def test_check_the_new_kernel_before_boot(self):
        self.check()
        self.put("boot/vmlinuz-linux", "old")
        self.check("differs from installed")
        self.put("boot/vmlinuz-linux", "kernel")
        self.image.write_text(self.image.read_text().replace("7.3-t2", "7.2-t2"))
        self.check("missing t2bce_dma for 7.3-t2")

    def test_failed_image_reader_cannot_pass_with_partial_output(self):
        self.tool("lsinitcpio", 'cat "$1"; exit 1')
        self.check("cannot verify")

    def test_preflight_protects_the_preset_and_separate_boot_mount(self):
        self.check(preflight="linux-t2\n")
        self.check("overwrite", preflight="linux\nlinux-t2\n")
        self.tool("findmnt", 'if [ "$1" = --fstab ]; then echo "$PWD/device"; else exit 1; fi')
        self.check("mount /boot", preflight="linux-t2")
        self.tool("findmnt", 'if [ "$1" = --fstab ]; then echo "$PWD/device"; else echo "$PWD/other"; fi')
        self.check("mounted /boot partition differs")
        self.put("etc/fstab", "UUID=esp /boot/efi vfat defaults 0 0\n")
        self.check()
        self.put("etc/mkinitcpio.d/linux.preset", "stock")
        self.check("conflicts", preflight="mkinitcpio")
        (self.root / "etc/mkinitcpio.d/linux.preset").unlink()
        self.put("etc/mkinitcpio.d/linux-t2.preset", "other")
        self.check("preset is missing or changed")

    def test_post_hook_only_checks_the_primary_image(self):
        hook = (ROOT / "base/apple-t2/95-finn-t2-input").read_text()
        hook = hook.replace("/usr/local/bin/finn-macbook-setup", str(self.helper))
        hook = hook.replace("/boot/initramfs-linux.img", str(self.image))
        self.image.write_text("")
        alias = self.root / "primary.img"
        alias.symlink_to(self.image)
        for path, ok in ((self.root / "rescue.img", True), (alias, False), (self.image, False)):
            if path == self.image:
                self.image.unlink()
            res = subprocess.run(["bash", "-c", hook, "post", "kernel", path],
                                 cwd=self.root, capture_output=True, text=True)
            self.assertEqual(res.returncode == 0, ok, res.stderr)


class T2ReportTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name).resolve()
        self.report = runpy.run_path(str(ROOT / "base/apple-t2/report.py"))["report"]

    def put(self, name, value):
        dest = self.root / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_text(value)

    def test_report_requires_redaction_and_the_detected_machine(self):
        for args in ([], ["--model", AIR, "--redact"], ["--redact", "--full"]):
            res = subprocess.run([HELPER, "report", *args], capture_output=True, check=False)
            self.assertNotEqual(res.returncode, 0)
            self.assertFalse(res.stdout)

    def test_report_omits_device_names_kernel_suffix_and_log_contents(self):
        private = "TestSerial123 12:34:56:78:9a:bc 00000000-0000-4321-1234-0123456789ab"
        self.put("proc/sys/kernel/osrelease", "7.3.8-" + private)
        self.put("proc/cmdline", "pci=noaer root=UUID=" + private)
        self.put("proc/asound/cards", "[AppleT2x2] " + private)
        self.put("proc/bus/input/devices",
                 f"I: Bus=0003 Vendor=05ac Product=027b Version=0001\nN: Name={private}\n"
                 "H: Handlers=mouse0 event6\n\n"
                 "I: Bus=0003 Vendor=abcd Product=1000 Version=0002\nH: Handlers=event7\n")
        self.put("sys/class/input/event6/dev", "13:70")
        self.put("run/udev/data/c13:70", "E:ID_INPUT_TOUCHPAD=1\nE:ID_SERIAL=" + private)
        self.put("sys/power/suspend_stats/success", "2")
        self.put("sys/power/suspend_stats/fail", private)

        def run(command, *_args):
            if command == "systemctl":
                return "ExecMainStartTimestampMonotonic=1\nExecMainExitTimestampMonotonic=5\nResult=exit-code"
            self.assertEqual(command, "dmesg")
            return f"brcmfmac error {private}\nT2BCE {private}"

        with contextlib.redirect_stdout(io.StringIO()) as stream:
            self.report(self.root, run)
        text = stream.getvalue()
        for expected in ("7.3.8", "pci=noaer", "AppleT2x2", "05ac:027b, touchpad", "USB touchpad",
                         "success count: 2", "fail count: unavailable", "job: exit-code",
                         "brcmfmac: 1", "t2bce: 1"):
            self.assertIn(expected, text)
        for word in [*private.split(), "abcd", "ID_SERIAL", "root=UUID", "event6"]:
            self.assertNotIn(word, text)

    def test_unavailable_evidence_never_looks_like_a_successful_suspend(self):
        def inactive(command, *_args):
            if command == "systemctl":
                return "Result=success\nExecMainStartTimestampMonotonic=0\nExecMainExitTimestampMonotonic=0"
            return None

        with contextlib.redirect_stdout(io.StringIO()) as stream:
            self.report(self.root, inactive)
        text = stream.getvalue()
        for field in ("Kernel version", "Apple input list", "T2 audio profile",
                      "Last completed systemd suspend job", "Kernel error log"):
            self.assertIn(field + ": unavailable", text)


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

    def test_status_ignores_backups_empty_files_and_unrelated_calibration(self):
        self.dest.mkdir()
        other = "brcmbt4377b3-apple,other.ptb"
        for filename in (WIFI + ".bak", BT + ".zst", other, BT[:-4] + ".ptb.bak"):
            (self.dest / filename).write_bytes(b"test")
        (self.dest / WIFI).touch()
        for expected in (0, 1):
            if expected:
                (self.dest / WIFI).write_bytes(b"test")
                (self.dest / (BT[:-4] + ".ptb.xz")).write_bytes(b"test")
            with contextlib.redirect_stdout(io.StringIO()) as stream:
                self.api["installed_status"](self.profile, self.dest)
            text = stream.getvalue()
            lines = text.splitlines()
            self.assertEqual(lines[0], f"Apple Wi-Fi firmware binaries for this family: {expected}")
            self.assertEqual(lines[1], f"BCM4377 Bluetooth .bin and .ptb pairs for the same variant: {expected}")
            if expected:
                self.assertIn("formosa", text)
                self.assertIn("missing", text)
            else:
                self.assertNotIn("(complete)", text)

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

    def test_status_reports_variant_completeness(self):
        self.dest.mkdir()
        for name, data in (
            ("brcmfmac4377b3-pcie.apple,fiji.bin", b"bin"),
            ("brcmfmac4377b3-pcie.apple,fiji.txt", b"txt"),
            ("brcmfmac4377b3-pcie.apple,fiji.clm_blob", b"clm"),
            ("brcmbt4377b3-apple,formosa.bin", b"bt"),
        ):
            (self.dest / name).write_bytes(data)
        with contextlib.redirect_stdout(io.StringIO()) as stream:
            self.api["installed_status"](self.profile, self.dest)
        text = stream.getvalue()
        self.assertIn("  fiji: bin, clm_blob, txt (missing txcap_blob)", text)
        self.assertIn("  formosa: bin (missing ptb)", text)

    def test_archive_accepts_brcm_prefix_and_ignores_unrelated_files(self):
        self.pack([
            ("brcm/", (tarfile.DIRTYPE, "")),
            ("./brcm/", (tarfile.DIRTYPE, "")),
            ("brcm/" + WIFI, b"wifi"),
            ("brcm/brcmfmac4377b3-pcie.apple,fiji.txt", b"txt"),
            ("brcm/README.txt", b"not firmware"),
            ("unrelated.bin", b"junk"),
            (BT, b"bt"),
            ("brcm/" + BT[:-4] + ".ptb", b"ptb"),
        ])
        selected = self.api["select_files"](self.archive, self.profile)
        self.assertEqual(set(selected), {WIFI, WIFI[:-4] + ".txt", BT, BT[:-4] + ".ptb"})
        self.assertEqual(selected[WIFI], b"wifi")
        self.assertEqual(selected[WIFI[:-4] + ".txt"], b"txt")

    def test_preview_shows_variants_and_missing_calibration(self):
        self.pack([(WIFI, b"wifi"), (BT, b"bt"), (BT[:-4] + ".ptb", b"ptb")])
        output = subprocess.check_output([FIRMWARE, self.archive, "--model", AIR], text=True)
        self.assertIn("Apple Wi-Fi variants:", output)
        self.assertIn("fiji: bin (missing txt, clm_blob, txcap_blob)", output)
        self.assertIn("formosa: bin, ptb (complete)", output)
        self.assertIn("Preview only", output)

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
    if len(sys.argv) == 3 and sys.argv[1] == "--exercise-lid":
        exercise_lid_monitor(Path(sys.argv[2]))
    else:
        unittest.main()
