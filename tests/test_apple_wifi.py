"""Apple iMac Wi-Fi: Network subpage, opt-in installer, packages and licences."""

import json
import os
import pathlib
import subprocess
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
QML = ROOT / "apps/settings/ui/SettingsApp.qml"
APPLE_PAGE = ROOT / "apps/settings/ui/AppleWifiPage.qml"
NETWORK_PAGE = ROOT / "apps/settings/ui/NetworkDetailsPage.qml"
FIELD = ROOT / "apps/settings/ui/SettingsTextField.qml"
HPP = ROOT / "apps/settings/settings_controller.hpp"
CPP = ROOT / "apps/settings/settings_controller.cpp"
HELPER = ROOT / "tools/finn-apple-wifi"
CATALOG = ROOT / "src/ui/i18n/tr.json"
DE_CATALOG = ROOT / "src/ui/i18n/de.json"
X86 = ROOT / "base/packages.x86_64"
ARM = ROOT / "base/packages.aarch64"
MAKEFILE = ROOT / "Makefile"
TOOLS_CMAKE = ROOT / "tools/CMakeLists.txt"
NOTICE = ROOT / "NOTICE"
HARDWARE = ROOT / "docs/hardware.md"
MKFINNISO = ROOT / "base/mkfinniso"
INSTALLER = ROOT / "vm/finn-install.sh"


def read(path):
    return path.read_text(encoding="utf-8")


def manifest(path):
    return {
        line.strip()
        for line in read(path).splitlines()
        if line.strip() and not line.lstrip().startswith("#")
    }


class PackagingTest(unittest.TestCase):
    def test_x86_64_ships_the_apple_wifi_packages(self):
        self.assertTrue({"linux-firmware-broadcom", "b43-fwcutter"}.issubset(manifest(X86)))

    def test_aarch64_does_not_ship_the_x86_only_extractor(self):
        self.assertNotIn("b43-fwcutter", manifest(ARM))

    def test_both_install_paths_install_the_helper(self):
        self.assertIn("tools/finn-apple-wifi", read(MAKEFILE))
        self.assertIn("finn-apple-wifi", read(TOOLS_CMAKE))

    def test_iso_and_fallback_installers_check_the_packages(self):
        self.assertIn("linux-firmware-broadcom", read(MKFINNISO))
        self.assertIn("b43-fwcutter", read(MKFINNISO))
        self.assertIn("linux-firmware-broadcom", read(INSTALLER))
        self.assertIn("b43-fwcutter", read(INSTALLER))


class HelperTest(unittest.TestCase):
    def test_helper_is_executable_and_mit(self):
        self.assertTrue(os.access(HELPER, os.X_OK), "tools/finn-apple-wifi is not executable")
        source = read(HELPER)
        self.assertIn("SPDX-License-Identifier: MIT", source)
        self.assertIn("b43-fwcutter", source)

    def test_helper_pins_the_firmware_download(self):
        source = read(HELPER)
        self.assertIn("broadcom-wl-${B43_VERSION}.tar.bz2", source)
        self.assertIn(
            "f1e7067aac5b62b67b8b6e4c517990277804339ac16065eb13c731ff909ae46f",
            source,
        )
        self.assertIn("checksum mismatch", source)

    def test_helper_needs_explicit_licence_acceptance(self):
        run = subprocess.run(
            [str(HELPER), "install-b43"],
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(run.returncode, 2, run.stdout + run.stderr)
        self.assertIn("proprietary", run.stderr)
        self.assertIn("--accept-license", run.stderr)

    def test_wl_install_needs_explicit_licence_acceptance(self):
        run = subprocess.run(
            [str(HELPER), "install-wl"],
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(run.returncode, 2, run.stdout + run.stderr)
        self.assertIn("proprietary", run.stderr)
        self.assertIn("--accept-license", run.stderr)

    def test_wl_uses_packaged_driver_without_unloading_active_devices(self):
        source = read(HELPER).split('if [ "$install_wl" = 1 ]; then')[1].split('\nfi\n')[0]
        self.assertIn('extra/broadcom-wl-dkms', source)
        self.assertIn('modinfo -k', source)
        for command in ("makepkg", "git clone", "pacman -U", "blacklist ", "modprobe -r"):
            self.assertNotIn(command, source)

    def test_network_edits_use_the_selected_uuid(self):
        source = read(CPP)
        self.assertIn('QStringLiteral("/usr/bin/nmcli")', source)
        self.assertIn('NAME,DEVICE,TYPE,UUID', source)
        self.assertIn('QStringLiteral("uuid"), network_details_uuid_', source)
        self.assertNotIn('QStringLiteral("up"), network_details_name_', source)
        self.assertNotIn("waitForFinished", source.split("void SettingsController::probeNetworkDetails()")[1].split("void SettingsController::refreshNetworkDetails()")[0])

    def test_dns_changes_respect_ipv4_state(self):
        controller = read(CPP)
        self.assertIn('fail("Set DNS to Automatic before disabling IPv4.")', controller)
        self.assertIn('fail("Enable IPv4 before changing DNS.")', controller)
        self.assertIn('SettingsCtrl.networkDetailsIpv4Method !== "disabled"', read(NETWORK_PAGE))

    def test_wl_guide_documents_the_licence_and_removal(self):
        guide = read(ROOT / "docs/apple-wifi-broadcom-wl.md")
        self.assertIn("--accept-license", guide)
        self.assertIn("proprietary", guide)
        self.assertIn("pacman -Rns broadcom-wl-dkms", guide)

    def test_helper_syntax(self):
        run = subprocess.run(["bash", "-n", str(HELPER)], text=True, capture_output=True, check=False)
        self.assertEqual(run.returncode, 0, run.stderr)

    def test_helper_help_is_not_an_error(self):
        run = subprocess.run([str(HELPER), "--help"], text=True, capture_output=True, check=False)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("install-b43", run.stdout)
        self.assertIn("install-wl", run.stdout)


APPLE_KEYS = (
    "Apple Wi-Fi",
    "Broadcom Wi-Fi in old iMacs.",
    "Chip",
    "Wi-Fi driver",
    "Back",
    "This downloads Broadcom's proprietary b43 firmware. The firmware is not MIT-licensed. FinnOS's own code stays MIT.",
    "Administrator password",
    "Installing…",
    "Install",
    "Driver GPL-2.0 · Firmware proprietary · FinnOS code MIT",
    "none",
    "no driver",
    "firmware present",
    "firmware missing",
    "The proprietary broadcom-wl driver is in use.",
    "This chip needs Broadcom's proprietary broadcom-wl driver, which FinnOS does not ship. "
    "Use Ethernet or a USB Wi-Fi adapter, or install it below.",
    "This chip needs Broadcom's proprietary broadcom-wl driver, which FinnOS does not ship. "
    "Use Ethernet or a USB Wi-Fi adapter, or install broadcom-wl yourself.",
    "This installs Broadcom's proprietary broadcom-wl driver from the package repository. The driver is "
    "not MIT-licensed. FinnOS's own code stays MIT.",
    "Driver proprietary · FinnOS code MIT",
    "Installing broadcom-wl…",
    "Driver installed. Reconnect to Wi-Fi; reboot if it does not appear.",
    "Driver installation failed.",
    "Driver installation failed: %1",
    "No broadcom-wl install is available for this card.",
    "Could not start the driver installer.",
    "The b43 firmware is missing. Install it to use Wi-Fi.",
    "The Wi-Fi card is present, but no driver is bound. Reboot to load it.",
    "The driver and firmware are present.",
    "The brcmsmac firmware is missing. Reinstall linux-firmware-broadcom.",
    "No Apple Broadcom Wi-Fi card was found.",
    "No b43 firmware install is available for this card.",
    "Enter the administrator password.",
    "finn-apple-wifi is not installed.",
    "sudo is not available on this system.",
    "Could not start the firmware installer.",
    "Firmware installed. Reconnect to Wi-Fi; reboot if it does not appear.",
    "Firmware installation failed.",
    "Firmware installation failed: %1",
    "Installing the b43 firmware…",
)


class LanguageTest(unittest.TestCase):
    def test_turkish_and_german_cover_the_apple_page(self):
        for path in (CATALOG, DE_CATALOG):
            catalog = json.loads(read(path))
            missing = [key for key in APPLE_KEYS if key not in catalog]
            self.assertEqual(missing, [], "%s misses Apple Wi-Fi keys" % path.name)
        self.assertIn("i18n/de.json", read(ROOT / "src/ui/CMakeLists.txt"))

    def test_german_catalog_is_a_nonempty_subset_of_the_source_catalog(self):
        german = json.loads(read(DE_CATALOG))
        source = json.loads(read(CATALOG))
        self.assertTrue(german)
        for key, value in german.items():
            self.assertIn(key, source, "de.json key missing from tr.json: " + key)
            self.assertTrue(value.strip(), "empty German value: " + key)


class SettingsTest(unittest.TestCase):
    def test_apple_wifi_is_a_network_row_and_subpage(self):
        source = read(QML)
        self.assertIn("networkShowAppleWifi", source)
        self.assertIn("SettingsCtrl.appleWifiPresent", source)
        self.assertIn("SettingsCtrl.appleWifiNeedsSetup", source)
        self.assertIn("SettingsCtrl.appleWifiSummary", source)
        self.assertIn("win.networkShowAppleWifi = true", source)
        self.assertIn("AppleWifiPage {", source)
        self.assertIn('win.activeNavId === "network" && win.networkShowAppleWifi', source)
        self.assertIn('if (networkShowAppleWifi) return qsTranslate("FinnOS", "Apple Wi-Fi")', source)
        self.assertIn("NetworkDetailsPage {", source)
        self.assertIn("networkShowAdvanced", source)
        # It is a Network subpage, not a sidebar destination.
        self.assertNotIn('id: "applewifi"', source)

        page = read(APPLE_PAGE)
        self.assertNotIn("SettingsPageHeader {", page)
        self.assertIn("enabled: consent.checked", page)
        self.assertIn("SettingsCtrl.installAppleWifiFirmware", page)
        self.assertNotIn("installOpen", page)
        self.assertIn("ui/AppleWifiPage.qml", read(ROOT / "apps/settings/CMakeLists.txt"))

    def test_apple_row_is_only_shown_when_setup_is_needed(self):
        source = read(QML)
        self.assertIn("visible: SettingsCtrl.appleWifiNeedsSetup", source)
        header = read(HPP)
        self.assertIn("appleWifiNeedsSetup", header)
        controller = read(CPP)
        self.assertIn("apple_wifi_needs_setup_", controller)
        self.assertIn("needs_setup", controller)

    def test_network_details_page_and_controller(self):
        self.assertTrue(NETWORK_PAGE.exists())
        self.assertTrue(FIELD.exists())
        cmake = read(ROOT / "apps/settings/CMakeLists.txt")
        self.assertIn("ui/NetworkDetailsPage.qml", cmake)
        self.assertIn("ui/SettingsTextField.qml", cmake)

        page = read(NETWORK_PAGE)
        for needle in (
            "onNetworkDetailsProbed",
            "applyNetworkDns",
            "applyNetworkIpv4",
            "setNetworkAutoconnect",
            "applyNetworkMtu",
            "DNS servers",
            "Search domains",
            "Subnet mask",
            "Gateway",
            "Automatic",
            "Manual",
            "Disabled",
            "IPv6",
            "Global address",
            "Link-local",
            "MTU",
            "Apply",
        ):
            self.assertIn(needle, page)

        header = read(HPP)
        for needle in (
            "networkDetailsAvailable",
            "networkDetailsIpv6Global",
            "networkDetailsAutoconnect",
            "networkDetailsMtu",
            "applyNetworkDns",
            "applyNetworkIpv4",
            "setNetworkAutoconnect",
            "applyNetworkMtu",
        ):
            self.assertIn(needle, header)
        controller = read(CPP)
        for needle in (
            "ipv4.dns",
            "ipv4.ignore-auto-dns",
            "ipv4.addresses",
            "ipv4.gateway",
            "ipv4.method",
            "disabled",
            "connection.autoconnect",
            "802-3-ethernet.mtu",
            "IP6.ADDRESS",
            "connection",
            "modify",
            "up",
        ):
            self.assertIn(needle, controller)

    def test_controller_probes_broadcom_and_calls_the_helper(self):
        header = read(HPP)
        self.assertIn("appleWifiPresent", header)
        self.assertIn("installAppleWifiFirmware", header)
        source = read(CPP)
        for needle in (
            "/sys/bus/pci/devices",
            "0x14e4",
            "bcm43xx-0.fw",
            "ucode*.fw",
            "b43-fwcutter",
            "--accept-license",
            "/usr/bin/sudo",
            "/usr/local/bin/finn-apple-wifi",
            "NormalExit",
        ):
            self.assertIn(needle, source)

    def test_licence_copy_is_honest(self):
        page = read(APPLE_PAGE)
        self.assertIn("GPL-2.0", page)
        self.assertIn("proprietary", page)
        self.assertIn("MIT", page)
        self.assertIn("not MIT-licensed", page)

        notice = read(NOTICE)
        self.assertIn("linux-firmware-broadcom", notice)
        self.assertIn("b43-fwcutter", notice)
        self.assertIn("does not redistribute", " ".join(notice.split()))

        hardware = read(HARDWARE)
        self.assertIn("GPL-2.0", hardware)
        self.assertIn("proprietary", hardware)
        self.assertIn("MIT", hardware)

    def test_page_offers_the_wl_install_button(self):
        page = read(APPLE_PAGE)
        self.assertIn("appleWifiCanInstallWl", page)
        self.assertIn("appleWifiNeedsWl", page)
        self.assertIn("installAppleWifiWl", page)
        self.assertIn("broadcom-wl driver from the package repository", page)
        controller = read(CPP)
        self.assertIn("install-wl", controller)
        self.assertIn("apple_wifi_can_install_wl_", controller)

    def test_new_strings_have_a_catalog_entry(self):
        catalog = json.loads(read(CATALOG))
        for key in (
            "Apple Wi-Fi",
            "Broadcom Wi-Fi in old iMacs.",
            "Set up",
            "Chip",
            "Driver",
            "Install b43 firmware",
            "Required for this iMac's Wi-Fi.",
            "This downloads Broadcom's proprietary b43 firmware. The firmware is "
            "not MIT-licensed. FinnOS's own code stays MIT.",
            "Administrator password",
            "Installing…",
            "Driver GPL-2.0 · Firmware proprietary · FinnOS code MIT",
            "Network Details",
            "IPv4, DNS, and hardware.",
            "IPv4, IPv6, DNS, and hardware.",
            "Open",
            "DNS servers",
            "Search domains",
            "Subnet mask",
            "Gateway",
            "Automatic",
            "Manual",
            "Disabled",
            "Connect automatically",
            "IPv6",
            "Global address",
            "Link-local",
            "From DHCP",
            "MTU",
            "Enter a valid MTU (576–9000).",
            "Down",
            "No cable",
            "Connecting",
            "Link up",
            "Apply",
            "Network settings applied.",
            "Network settings failed: %1",
        ):
            self.assertIn(key, catalog)


if __name__ == "__main__":
    unittest.main()
