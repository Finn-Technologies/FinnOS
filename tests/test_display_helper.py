"""Exercise display-mode authorization against disposable files, without a GPU."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
HELPER = ROOT / "build/tools/finn-display"


class DisplayHelper(unittest.TestCase):
    def test_qml_display_probe_is_public(self):
        controller = (ROOT / "apps/settings/settings_controller.hpp").read_text()
        qml = (ROOT / "apps/settings/ui/SettingsApp.qml").read_text()
        self.assertIn("SettingsCtrl.probeDisplayModes()", qml)
        # Private invokables appear in the metaobject but QML cannot call them.
        method = controller.index("Q_INVOKABLE void probeDisplayModes();")
        self.assertGreater(controller.rfind("public:", 0, method),
                           controller.rfind("private:", 0, method))


    def test_installers_limit_the_rule_to_one_helper_invocation(self):
        for path in ("base/setup.sh", "vm/finn-chroot.sh"):
            with self.subTest(path=path), tempfile.TemporaryDirectory() as tmp:
                script = (ROOT / path).read_text()
                lines = [line for line in script.splitlines() if "/etc/sudoers.d/finn-display" in line]
                self.assertEqual(len(lines), 2)
                rule = Path(tmp) / "finn-display"
                subprocess.run(["bash", "-ec", "\n".join(lines).replace("/etc/sudoers.d", tmp)],
                               check=True)
                self.assertEqual(rule.stat().st_mode & 0o777, 0o440)
                self.assertEqual(rule.read_text(),
                                 "%finn ALL=(root) NOPASSWD: /usr/local/bin/finn-display --commit-reported\n")
                self.assertEqual(rule.read_bytes(), (ROOT / "tools/finn-display.sudoers").read_bytes())
                if shutil.which("visudo"):
                    subprocess.run(["visudo", "-cf", rule], check=True, capture_output=True)

    @unittest.skipUnless(sys.platform == "linux" and HELPER.is_file() and shutil.which("unshare"),
                         "requires Linux with a built finn-display")
    def test_fixed_destination_and_session_checks(self):
        if os.geteuid() == 0:
            self.skipTest("requires an ordinary user in a private user namespace")
        with tempfile.TemporaryDirectory() as tmp:
            work = Path(tmp)
            config = work / "kms"
            run = work / "runtime"
            port = work / "drm/card0-Virtual-1"
            config.mkdir()
            (run / "state").mkdir(parents=True)
            port.mkdir(parents=True)
            (port / "status").write_text("connected\n")
            (port / "modes").write_text("1280x800\n1920x1200@60\n")
            marker = run / "login-user"
            marker.write_text("qa\n1200\n")
            mode = config / "kms.json"
            previous = {"hwcursor": False, "outputs": [{"name": "DP1", "mode": "off"},
                        {"name": "Virtual1", "mode": "1280x800", "primary": True}]}
            mode.write_text(json.dumps(previous))
            # Require all three overlays before starting any process that can write.
            isolate = r"""
                set -eu
                mount --bind "$1/runtime" /run/finn || exit 125
                mount --bind "$1/kms" /etc/finn || exit 125
                mount --bind "$1/drm" /sys/class/drm || exit 125
                test "$1/runtime" -ef /run/finn
                test "$1/kms" -ef /etc/finn
                test "$1/drm" -ef /sys/class/drm
                exec "$2" --commit-reported
            """
            def request(text="1920x1200@60\n", uid=1200):
                return subprocess.run(
                    ["unshare", "--user", "--map-root-user", "--mount", "--propagation", "private",
                     "bash", "-c", isolate, "display", work, HELPER],
                    env=dict(os.environ, SUDO_UID=str(uid)), input=text, text=True,
                    capture_output=True, timeout=10)

            saved = request()
            if saved.returncode == 125 or (saved.returncode == 1 and "unshare:" in saved.stderr):
                self.skipTest("private mount overlays unavailable")
            self.assertEqual(saved.returncode, 0, saved.stderr)
            previous["device"] = "/dev/dri/card0"
            previous["outputs"][1]["mode"] = "1920x1200@60"
            self.assertEqual(json.loads(mode.read_text()), previous)
            original = mode.read_bytes()
            for value in ("1280x800@120\n", "1920x1200@50\n", "1920x1200\n1280x800\n",
                          "1280x800", "01920x1200\n", "{}\n", "8" * 900 + "\n"):
                with self.subTest(request=value[:30]):
                    self.assertEqual(request(value).returncode, 2)
                    self.assertEqual(mode.read_bytes(), original)
            self.assertEqual(request(uid=1201).returncode, 77)
            pending = run / "state/logout-request"
            pending.touch()
            self.assertEqual(request().returncode, 77)
            pending.unlink()
            marker.chmod(0o666)
            self.assertEqual(request().returncode, 77)
            marker.unlink()
            self.assertEqual(request().returncode, 77)
            marker.write_text("qa\n1200\n")
            (port / "status").write_text("disconnected\n")
            self.assertEqual(request().returncode, 2)
            self.assertEqual(mode.read_bytes(), original)
            (port / "status").write_text("connected\n")
            mode.write_text("incomplete")
            self.assertEqual(request().returncode, 3)
            self.assertEqual(mode.read_text(), "incomplete")
            mode.unlink()
            mode.symlink_to(marker)
            self.assertEqual(request().returncode, 3)
            self.assertEqual(marker.read_text(), "qa\n1200\n")
            mode.unlink()
            self.assertEqual(request("1280x800\n").returncode, 0)
            self.assertEqual(json.loads(mode.read_text())["outputs"],
                             [{"name": "Virtual1", "mode": "1280x800"}])

            gpu = work / "drm/card0/device"
            gpu.mkdir(parents=True)
            verified = config / "verified-virtual-modes"
            verified.write_text("card0-Virtual-1 2560x1600@60\ncard0-Virtual-1 2560x1440@60\n")
            self.assertEqual(request("2560x1600@60\n").returncode, 2)
            (gpu / "uevent").write_text("PCI_ID=1AF4:1050\n")
            self.assertEqual(request("2560x1440@60\n").returncode, 2)
            self.assertEqual(request("2560x1600@75\n").returncode, 2)
            self.assertEqual(request("2560x1600@60\n").returncode, 0)
            timing = json.loads(mode.read_text())["outputs"][0]["mode"]
            self.assertEqual(timing, "264.384 2560 2608 2640 2720 1600 1603 1608 1620 +hsync -vsync")
            verified.chmod(0o666)
            self.assertEqual(request("2560x1600@60\n").returncode, 2)


if __name__ == "__main__":
    unittest.main()
