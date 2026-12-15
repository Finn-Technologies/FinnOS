"""Apple iMac Wi-Fi: Network subpage, opt-in installer, packages and licences."""

import json
import os
import pathlib
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]
QML = ROOT / "apps/settings/ui/SettingsApp.qml"
APPLE_PAGE = ROOT / "apps/settings/ui/AppleWifiPage.qml"
NETWORK_PAGE = ROOT / "apps/settings/ui/NetworkDetailsPage.qml"
FIELD = ROOT / "apps/settings/ui/SettingsTextField.qml"
HPP = ROOT / "apps/settings/settings_controller.hpp"
CPP = ROOT / "apps/settings/settings_controller.cpp"
HELPER = ROOT / "tools/finn-apple-wifi"
JOIN_HELPER = ROOT / "tools/finn-wifi-join"
WIFI_JOIN_PAGE = ROOT / "apps/settings/ui/WifiJoinPage.qml"
SAVED_PAGE = ROOT / "apps/settings/ui/SavedWifiPage.qml"
SAVED_LIST_PAGE = ROOT / "apps/settings/ui/SavedWifiListPage.qml"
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
    "The broadcom-wl driver is installed. Restart to load it.",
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
    "Check again",
    "Copy report",
    "Restart now",
    "Restart to load the driver",
    "Running for %1",
    "Remove driver",
    "Remove the proprietary driver. The kernel driver takes over after a restart.",
    "Removing…",
    "Installer missing",
    "/usr/local/bin/finn-apple-wifi is not installed.",
    "Disk space",
    "Less than 1 GB free in /var.",
    "No network connection.",
    "The in-kernel brcmfmac driver handles this card. It needs no proprietary driver.",
    "Driver removed. Restart to return to the in-kernel driver.",
    "Could not remove the driver.",
    "Could not remove the driver: %1",
    "Removing broadcom-wl…",
    "No broadcom-wl driver is in use.",
    "Wi-Fi report copied to the clipboard",
    "Forgetting %1…",
    "Saving…",
    "Could not change the saved network.",
    "Could not change the saved network: %1",
)


class LanguageTest(unittest.TestCase):
    def test_turkish_and_german_cover_the_apple_page(self):
        for path in (CATALOG, DE_CATALOG):
            catalog = json.loads(read(path))
            missing = [key for key in APPLE_KEYS if key not in catalog]
            self.assertEqual(missing, [], "%s misses Apple Wi-Fi keys" % path.name)
        cmake = read(ROOT / "src/ui/CMakeLists.txt")
        self.assertIn("i18n/de.json", cmake)
        self.assertIn("i18n/en.json", cmake)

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


class WlInstallUxTest(unittest.TestCase):
    def test_helper_offers_a_dry_run_and_removal(self):
        source = read(HELPER)
        self.assertIn("--dry-run", source)
        self.assertIn("--dry-run) dry_run=1", source)
        self.assertIn("remove-wl", source)
        self.assertIn("pacman -Rns", source)
        self.assertIn('Dry run. Nothing is installed.', source)

    def test_helper_handles_every_installed_kernel(self):
        source = read(HELPER)
        self.assertIn("/usr/lib/modules/*", source)
        for package in (
            "linux-headers",
            "linux-lts-headers",
            "linux-zen-headers",
            "linux-hardened-headers",
        ):
            self.assertIn(package, source)

    def test_dry_run_still_refuses_to_run_without_root(self):
        run = subprocess.run(
            [str(HELPER), "install-wl", "--accept-license", "--dry-run"],
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertNotEqual(run.returncode, 0)
        self.assertIn("root", run.stderr)

    def test_page_shows_the_build_and_the_way_back(self):
        page = read(APPLE_PAGE)
        for needle in (
            "appleWifiInstallProgress",
            "appleWifiInstallElapsed",
            "Running for %1",
            "fontMono",
            "appleWifiChecks",
            "appleWifiHelperMissing",
            "appleWifiCanRemove",
            "Copy report",
            "Restart now",
            "Remove driver",
        ):
            self.assertIn(needle, page)

        settings = read(QML)
        self.assertIn("refreshAppleWifi", settings)
        self.assertIn('text: qsTranslate("FinnOS", "Check again")', settings)

        controller = read(CPP)
        for needle in (
            "readyReadStandardOutput",
            "appendAppleWifiOutput",
            "probeAppleWifiChecks",
            "last_output_lines",
            "remove-wl",
            "triggerPowerAction",
            "QClipboard",
        ):
            self.assertIn(needle, controller)

    def test_newer_imacs_are_named_without_an_install(self):
        controller = read(CPP)
        self.assertIn('QLatin1String("43ba")', controller)
        self.assertIn('QLatin1String("4464")', controller)
        self.assertIn("BCM43602", controller)
        self.assertIn("BCM4364", controller)
        self.assertIn("brcmfmac", controller)

    def test_sudo_probe_flips_the_password_flag(self):
        source = read(CPP)
        self.assertIn("if (passwordless == sudo_password_required_)", source)
        self.assertNotIn("if (passwordless == !sudo_password_required_)", source)

    def test_wifi_page_lists_saved_networks(self):
        page = read(QML)
        for needle in (
            "wifiSavedNetworks",
            "Saved networks",
            "SavedWifiListPage",
            "wifiShowSavedList",
            "SavedWifiPage",
        ):
            self.assertIn(needle, page)
        saved_list = read(SAVED_LIST_PAGE)
        for needle in ("ListView", "clip: true", "Connects automatically",
                       "wifiSavedNetworks", "profileRequested",
                       "savedList.visibleArea"):
            self.assertIn(needle, saved_list)
        saved = read(SAVED_PAGE)
        for needle in ("setWifiAutoconnect", "forgetWifi", "Connect automatically",
                       "Forget this network", "setWifiSavedPriority",
                       "setWifiSavedMetered", "setWifiSavedMacMode",
                       "loadWifiSavedProfile"):
            self.assertIn(needle, saved)
        controller = read(CPP)
        for needle in (
            "probeWifiSaved",
            "runWifiSavedCommand",
            "802-11-wireless",
            "connection.autoconnect",
            "connection.autoconnect-priority",
            "connection.metered",
            "802-11-wireless.cloned-mac-address",
            "loadWifiSavedProfile",
            'QStringLiteral("delete")',
            'QStringLiteral("modify")',
        ):
            self.assertIn(needle, controller)
        for path in (CATALOG, DE_CATALOG):
            catalog = json.loads(read(path))
            for key in ("Saved networks", "Connects automatically", "Forget"):
                self.assertIn(key, catalog, "%s misses %s" % (path.name, key))


if __name__ == "__main__":
    unittest.main()

class SavedNetworksProbeTest(unittest.TestCase):
    def probe_block(self):
        source = read(CPP)
        start = source.index("void SettingsController::probeWifiSaved()")
        end = source.index("void SettingsController::runWifiSavedCommand", start)
        return source[start:end]

    def test_probe_does_not_block_the_gui_thread(self):
        block = self.probe_block()
        self.assertNotIn("waitForFinished", block)
        self.assertNotIn("waitForStarted", block)
        self.assertNotIn("QProcess process;", block)

    def test_active_comes_from_networkmanager_not_the_profile_name(self):
        source = read(CPP)
        self.assertIn("NAME,TYPE,AUTOCONNECT,ACTIVE", source)
        self.assertIn('fields.at(3) == QLatin1String("yes")', source)
        # The profile name is no longer compared with the active SSID.
        self.assertNotIn("active_wifi_ssid", self.probe_block())

    def test_calls_while_a_probe_runs_are_coalesced(self):
        source = read(CPP)
        self.assertIn("wifi_saved_probe_pending_", source)
        self.assertIn("if (wifi_saved_probe_running_)", source)
        self.assertIn("wifi_saved_probe_", source)

    def test_probe_and_join_have_a_watchdog(self):
        source = read(CPP)
        self.assertIn("wifi_saved_probe_timer_", source)
        self.assertIn("wifi_join_timer_", source)
        self.assertIn("NetworkManager did not answer.", source)
        for path in (CATALOG, DE_CATALOG):
            self.assertIn("NetworkManager did not answer.", json.loads(read(path)))

    def test_join_error_prefix_uses_its_own_length(self):
        source = read(CPP)
        self.assertIn("reason.remove(0, prefix.size())", source)
        self.assertNotIn("reason.remove(0, 21)", source)

    def test_accent_profiles_are_marked_connected(self):
        page = read(QML)
        self.assertIn("modelData.active", page)
        self.assertIn('qsTranslate("FinnOS", "Connected")', page)


class WifiJoinTest(unittest.TestCase):
    def run_join(self, *args):
        return subprocess.run([str(JOIN_HELPER), *args], text=True,
                              capture_output=True, check=False)

    def test_helper_ships_and_is_executable(self):
        self.assertTrue(os.access(JOIN_HELPER, os.X_OK))
        run = subprocess.run(["bash", "-n", str(JOIN_HELPER)], text=True,
                             capture_output=True, check=False)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("finn-wifi-join", read(TOOLS_CMAKE))

    def test_helper_joins_a_hidden_personal_network(self):
        run = self.run_join("--ssid", "Test", "--security", "wpa2-wpa3", "--hidden",
                            "--dry-run")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("connection add", run.stdout)
        self.assertIn("wifi-sec.key-mgmt wpa-psk", run.stdout)
        self.assertIn("802-11-wireless-security.pmf 2", run.stdout)
        self.assertIn("wifi.hidden yes", run.stdout)
        self.assertIn("--ask connection up id Test", run.stdout)
        # The password is read from stdin, never printed into the command.
        self.assertNotIn("--password", run.stdout)
        self.assertNotIn("password=", run.stdout.lower())

    def test_helper_names_every_security_type(self):
        run = self.run_join("--ssid", "Home", "--security", "wpa3", "--dry-run")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("wifi-sec.key-mgmt sae", run.stdout)
        self.assertIn("802-11-wireless-security.pmf 3", run.stdout)

        run = self.run_join("--ssid", "Cafe", "--security", "owe", "--dry-run")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("wifi-sec.key-mgmt owe", run.stdout)
        self.assertNotIn("--ask", run.stdout)

        run = self.run_join("--ssid", "Corp", "--security", "wpa3-eap",
                            "--user", "alice", "--dry-run")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("wifi-sec.key-mgmt wpa-eap", run.stdout)
        self.assertIn("802-11-wireless-security.pmf 3", run.stdout)

    def test_dry_run_needs_no_networkmanager(self):
        env = dict(os.environ)
        env["NMCLI"] = "/nonexistent/nmcli"
        run = subprocess.run(
            [str(JOIN_HELPER), "--ssid", "Home", "--security", "wpa3", "--dry-run"],
            text=True, capture_output=True, check=False, env=env)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("connection add", run.stdout)

    def test_installed_but_stopped_networkmanager(self):
        with tempfile.TemporaryDirectory() as tmp:
            nmcli = pathlib.Path(tmp) / "nmcli"
            calls = pathlib.Path(tmp) / "calls"
            nmcli.write_text('#!/bin/sh\necho "$*" >> "$CALLS"\nexit 8\n')
            nmcli.chmod(0o755)
            env = dict(os.environ, NMCLI=str(nmcli), CALLS=str(calls))
            cmd = [str(JOIN_HELPER), "--ssid", "Fixture", "--security", "wpa3"]
            preview = subprocess.run(cmd + ["--dry-run"], env=env, text=True, capture_output=True)
            self.assertEqual(preview.returncode, 0, preview.stderr)
            self.assertIn("ifname wlan0", preview.stdout)
            real = subprocess.run(cmd, env=env, text=True, capture_output=True)
            self.assertNotEqual(real.returncode, 0)
            self.assertIn("NetworkManager is unavailable", real.stderr)
            self.assertEqual(calls.read_text().splitlines(), ["-t -f DEVICE,TYPE device status"] * 2)

    def test_legacy_security_name_still_joins(self):
        run = self.run_join("--ssid", "Old", "--security", "wpa", "--dry-run")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("wifi-sec.key-mgmt wpa-psk", run.stdout)

    def test_helper_builds_the_enterprise_profile(self):
        cert = pathlib.Path("/etc/ssl/certs/ca-certificates.crt")
        if not cert.exists():
            self.skipTest("no system CA bundle")
        run = self.run_join("--ssid", "Corp", "--security", "wpa-eap",
                            "--user", "alice", "--ca", str(cert), "--hidden",
                            "--dry-run")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("connection add", run.stdout)
        self.assertIn("wifi-sec.key-mgmt wpa-eap", run.stdout)
        self.assertIn("802-1x.eap peap", run.stdout)
        self.assertIn("802-1x.phase2-auth mschapv2", run.stdout)
        self.assertIn("802-1x.identity alice", run.stdout)
        self.assertIn("802-1x.ca-cert", run.stdout)
        self.assertIn("wifi.hidden yes", run.stdout)
        self.assertIn("--ask connection up id Corp", run.stdout)

    def test_helper_builds_an_eap_tls_profile(self):
        cert = pathlib.Path("/etc/ssl/certs/ca-certificates.crt")
        if not cert.exists():
            self.skipTest("no system CA bundle")
        run = self.run_join("--ssid", "Corp", "--security", "wpa-eap",
                            "--user", "alice", "--eap", "tls",
                            "--client-cert", str(cert), "--client-key", str(cert),
                            "--dry-run")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("802-1x.eap tls", run.stdout)
        self.assertIn("802-1x.client-cert", run.stdout)
        self.assertIn("802-1x.private-key", run.stdout)
        self.assertNotIn("802-1x.phase2-auth", run.stdout)

    def test_helper_requires_pmf_for_wpa3(self):
        run = self.run_join("--ssid", "Corp", "--security", "wpa3-eap",
                            "--user", "alice", "--dry-run")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("802-11-wireless-security.pmf 3", run.stdout)
        run = self.run_join("--ssid", "Corp", "--security", "wpa-eap",
                            "--user", "alice", "--pmf", "required", "--dry-run")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("802-11-wireless-security.pmf 3", run.stdout)
        self.assertEqual(self.run_join("--ssid", "Corp", "--security", "wpa-eap",
                                       "--user", "alice", "--pmf", "maybe",
                                       "--dry-run").returncode, 2)

    def test_eap_tls_needs_certificate_and_key(self):
        self.assertEqual(self.run_join("--ssid", "Corp", "--security", "wpa-eap",
                                       "--user", "alice", "--eap", "tls",
                                       "--dry-run").returncode, 2)
        self.assertEqual(self.run_join("--ssid", "Corp", "--security", "wpa-eap",
                                       "--user", "alice", "--eap", "tls",
                                       "--client-cert", "/nope.pem",
                                       "--client-key", "/nope.key",
                                       "--dry-run").returncode, 2)
        self.assertEqual(self.run_join("--ssid", "Corp", "--security", "wpa-eap",
                                       "--user", "alice", "--eap", "leap",
                                       "--dry-run").returncode, 2)

    def test_helper_rejects_bad_input(self):
        self.assertEqual(self.run_join("--security", "wpa", "--dry-run").returncode, 2)
        self.assertEqual(self.run_join("--ssid", "X", "--security", "wpa-eap",
                                       "--dry-run").returncode, 2)
        self.assertEqual(self.run_join("--ssid", "X", "--security", "bogus",
                                       "--dry-run").returncode, 2)
        self.assertEqual(self.run_join("--ssid", "X", "--ca", "/nope.pem",
                                       "--dry-run").returncode, 2)

    def test_page_and_controller_use_the_helper(self):
        page = read(WIFI_JOIN_PAGE)
        for needle in ("Network name", "Hidden network", "User name",
                       "CA certificate", "Client certificate", "Private key",
                       "Method", "WPA2/WPA3", "WPA3", "Enhanced Open",
                       "WPA2-Enterprise", "WPA3-Enterprise",
                       "joinWifi", "wifiJoinBusy"):
            self.assertIn(needle, page)
        settings = read(QML)
        self.assertIn("WifiJoinPage {", settings)
        self.assertIn('qsTranslate("FinnOS", "Other network")', settings)
        self.assertIn("wifiShowJoin", settings)
        controller = read(CPP)
        self.assertIn("finn-wifi-join", controller)
        self.assertIn('QStringLiteral("--security")', controller)
        self.assertIn('QLatin1String("wpa-eap")', controller)

    def test_new_strings_have_german_and_turkish_entries(self):
        for path in (CATALOG, DE_CATALOG):
            catalog = json.loads(read(path))
            for key in ("Other network", "Network name", "Hidden network",
                        "User name", "CA certificate", "Enterprise",
                        "Client certificate", "Private key", "Method",
                        "WPA2/WPA3", "WPA3", "Enhanced Open",
                        "WPA2-Enterprise", "WPA3-Enterprise",
                        "Priority", "Low", "Normal", "High",
                        "Metered network", "Metered", "Not metered",
                        "Random", "Stable",
                        "Random and Stable hide the card address for this network.",
                        "Connected to %1.", "Could not join the network: %1",
                        "Enter the Wi-Fi password."):
                self.assertIn(key, catalog, "%s: %r" % (path.name, key))



if __name__ == "__main__":
    unittest.main()
