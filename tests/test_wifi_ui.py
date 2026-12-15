"""Every wireless entry point must report the bounded NetworkManager operation."""
from pathlib import Path
import unittest


ROOT = Path(__file__).resolve().parents[1]


class WifiUiTest(unittest.TestCase):
    def test_every_wifi_page_observes_connection_results(self):
        for source in ("apps/settings/settings_controller.cpp", "apps/oobe/main.cpp",
                       "apps/recovery-mode/main.cpp"):
            with self.subTest(source=source):
                text = (ROOT / source).read_text()
                self.assertTrue("::wifiConnectFinished" in text, "Connection result is discarded")

    def test_recovery_uses_the_shared_nonblocking_network_service(self):
        text = (ROOT / "apps/recovery-mode/main.cpp").read_text()
        network = text.split("void connectWifiNetwork(", 1)[1].split("HostEnvironment host_env_", 1)[0]
        self.assertNotIn("waitForFinished", network, "Network discovery blocks the GUI thread")
        self.assertTrue(".connectWifi(" in network, "Recovery bypasses the association watchdog")

    def test_setup_passphrase_stops_enter_before_wizard_navigation(self):
        text = (ROOT / "apps/oobe/main.cpp").read_text()
        overlay = text.split("class WifiPassphraseOverlay", 1)[1].split("class WifiPassphraseCard", 1)[0]
        self.assertIn("Qt::Key_Return", overlay)
        self.assertIn("Qt::Key_Enter", overlay)

    def test_desktop_permission_is_limited_to_personal_profiles(self):
        name = "50-finn-network.rules"
        for file in ("Makefile", "base/setup.sh", "vm/deploy.sh", "vm/finn-chroot.sh",
                     "scripts/build-runtime-pkg.sh"):
            self.assertIn(name, (ROOT / file).read_text(), file)
        rule = (ROOT / "base/airootfs/etc/polkit-1/rules.d" / name).read_text()
        self.assertIn("NetworkManager.network-control", rule)
        self.assertIn("NetworkManager.settings.modify.own", rule)
        self.assertNotIn("modify.system", rule)
        self.assertNotIn("isInGroup", rule)
        source = (ROOT / "src/system/desktop_services.cpp").read_text()
        self.assertIn('QStringLiteral("private") << QStringLiteral("yes")', source)
