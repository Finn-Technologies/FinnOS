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
