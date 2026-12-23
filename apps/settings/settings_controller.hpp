// C++20 System Settings backend for finn-settings.
// Reads real hardware, OS, display, network, sound, compatibility, and theme
// state — never fakes capabilities when a subsystem is absent.

#ifndef FINN_APPS_SETTINGS_CONTROLLER_HPP
#define FINN_APPS_SETTINGS_CONTROLLER_HPP

#include <QFileSystemWatcher>
#include <QHash>
#include <QList>
#include <QPointer>
#include <QTimer>
#include <QObject>
#include <QProcess>
#include <QString>
#include <QStringList>
#include <QVariantList>
#include <QVariantMap>

#include "system/accounts.hpp"
#include "system/desktop_services.hpp"

namespace finn::apps {

class SettingsController : public QObject {
    Q_OBJECT

    // System / About (Figma 20:98)
    Q_PROPERTY(QString deviceName READ deviceName CONSTANT)
    Q_PROPERTY(QString osName READ osName CONSTANT)
    Q_PROPERTY(QString osVersion READ osVersion CONSTANT)
    Q_PROPERTY(QString kernelVersion READ kernelVersion CONSTANT)
    Q_PROPERTY(QString architecture READ architecture CONSTANT)
    Q_PROPERTY(QString processorPrimary READ processorPrimary CONSTANT)
    Q_PROPERTY(QString processorSuffix READ processorSuffix NOTIFY localeDetailsChanged)
    Q_PROPERTY(QString graphicsPrimary READ graphicsPrimary NOTIFY localeDetailsChanged)
    Q_PROPERTY(QString graphicsSuffix READ graphicsSuffix NOTIFY localeDetailsChanged)
    Q_PROPERTY(QString memoryPrimary READ memoryPrimary NOTIFY localeDetailsChanged)
    Q_PROPERTY(QString memorySuffix READ memorySuffix NOTIFY localeDetailsChanged)
    Q_PROPERTY(QString storagePrimary READ storagePrimary NOTIFY localeDetailsChanged)
    Q_PROPERTY(QString storageSuffix READ storageSuffix NOTIFY localeDetailsChanged)
    Q_PROPERTY(QString displaySummary READ displaySummary NOTIFY displayChanged)
    Q_PROPERTY(QString displayModeNotice READ displayModeNotice NOTIFY displayChanged)
    Q_PROPERTY(QString currentResolution READ currentResolution NOTIFY displayChanged)
    Q_PROPERTY(QStringList availableResolutions READ availableResolutions NOTIFY displayChanged)
    Q_PROPERTY(int currentRefreshRate READ currentRefreshRate NOTIFY displayChanged)
    Q_PROPERTY(QVariantList availableRefreshRates READ availableRefreshRates NOTIFY displayChanged)
    Q_PROPERTY(QString nativeResolution READ nativeResolution NOTIFY displayChanged)
    Q_PROPERTY(bool displaySwitching READ displaySwitching NOTIFY displayChanged)
    Q_PROPERTY(bool displayModesAvailable READ displayModesAvailable NOTIFY displayChanged)
    Q_PROPERTY(double displayScale READ displayScale NOTIFY displayChanged)
    Q_PROPERTY(QString currentUser READ currentUser CONSTANT)
    Q_PROPERTY(QString hostname READ hostname CONSTANT)

    // Network & Hardware (honest availability)
    Q_PROPERTY(bool nmRunning READ nmRunning NOTIFY hardwareChanged)
    Q_PROPERTY(bool wiredConnected READ wiredConnected NOTIFY hardwareChanged)
    Q_PROPERTY(QString wiredLabel READ wiredLabel NOTIFY hardwareChanged)
    Q_PROPERTY(QString ipv4Summary READ ipv4Summary NOTIFY hardwareChanged)
    Q_PROPERTY(QVariantList networkInterfaces READ networkInterfaces NOTIFY hardwareChanged)

    Q_PROPERTY(bool wifiAvailable READ wifiAvailable NOTIFY hardwareChanged)
    Q_PROPERTY(bool wifiEnabled READ wifiEnabled NOTIFY hardwareChanged)
    Q_PROPERTY(bool networkManagerRunning READ networkManagerRunning NOTIFY hardwareChanged)
    Q_PROPERTY(QString wifiMessage READ wifiMessage NOTIFY hardwareChanged)
    Q_PROPERTY(bool wifiConnected READ wifiConnected NOTIFY hardwareChanged)
    Q_PROPERTY(QString wifiSsid READ wifiSsid NOTIFY hardwareChanged)
    Q_PROPERTY(QVariantList wifiNetworks READ wifiNetworks NOTIFY hardwareChanged)
    Q_PROPERTY(QVariantList wifiSavedNetworks READ wifiSavedNetworks NOTIFY hardwareChanged)
    Q_PROPERTY(bool wifiSavedBusy READ wifiSavedBusy NOTIFY hardwareChanged)
    Q_PROPERTY(QString wifiSavedMessage READ wifiSavedMessage NOTIFY hardwareChanged)
    Q_PROPERTY(int wifiSavedPriority READ wifiSavedPriority NOTIFY hardwareChanged)
    Q_PROPERTY(QString wifiSavedMetered READ wifiSavedMetered NOTIFY hardwareChanged)
    Q_PROPERTY(QString wifiSavedMacMode READ wifiSavedMacMode NOTIFY hardwareChanged)
    Q_PROPERTY(bool wifiSavedProfileLoaded READ wifiSavedProfileLoaded NOTIFY hardwareChanged)
    Q_PROPERTY(bool wifiJoinBusy READ wifiJoinBusy NOTIFY hardwareChanged)
    Q_PROPERTY(QString wifiJoinMessage READ wifiJoinMessage NOTIFY hardwareChanged)

    // VPN, proxy, hostname, cloned MAC and the captive-portal state.
    Q_PROPERTY(QVariantList vpnProfiles READ vpnProfiles NOTIFY hardwareChanged)
    Q_PROPERTY(bool vpnBusy READ vpnBusy NOTIFY hardwareChanged)
    Q_PROPERTY(QString vpnMessage READ vpnMessage NOTIFY hardwareChanged)
    Q_PROPERTY(QString vpnSummary READ vpnSummary NOTIFY hardwareChanged)
    Q_PROPERTY(QString proxyMode READ proxyMode NOTIFY hardwareChanged)
    Q_PROPERTY(QString proxyHttp READ proxyHttp NOTIFY hardwareChanged)
    Q_PROPERTY(QString proxyHttps READ proxyHttps NOTIFY hardwareChanged)
    Q_PROPERTY(QString proxyNoProxy READ proxyNoProxy NOTIFY hardwareChanged)
    Q_PROPERTY(bool proxyBusy READ proxyBusy NOTIFY hardwareChanged)
    Q_PROPERTY(QString proxyMessage READ proxyMessage NOTIFY hardwareChanged)
    Q_PROPERTY(QString hostnameName READ hostnameName NOTIFY hardwareChanged)
    Q_PROPERTY(bool hostnameBusy READ hostnameBusy NOTIFY hardwareChanged)
    Q_PROPERTY(QString hostnameMessage READ hostnameMessage NOTIFY hardwareChanged)
    Q_PROPERTY(QString networkDetailsClonedMac READ networkDetailsClonedMac NOTIFY networkDetailsChanged)
    Q_PROPERTY(bool captivePortal READ captivePortal NOTIFY hardwareChanged)

    // Apple iMac Broadcom Wi-Fi (b43 / brcmsmac), a Network subpage.
    Q_PROPERTY(bool appleWifiPresent READ appleWifiPresent NOTIFY hardwareChanged)
    Q_PROPERTY(QString appleWifiChip READ appleWifiChip NOTIFY hardwareChanged)
    Q_PROPERTY(QString appleWifiDriver READ appleWifiDriver NOTIFY hardwareChanged)
    Q_PROPERTY(bool appleWifiCanInstall READ appleWifiCanInstall NOTIFY hardwareChanged)
    Q_PROPERTY(bool appleWifiCanInstallWl READ appleWifiCanInstallWl NOTIFY hardwareChanged)
    Q_PROPERTY(bool appleWifiNeedsWl READ appleWifiNeedsWl NOTIFY hardwareChanged)
    Q_PROPERTY(bool appleWifiInstalling READ appleWifiInstalling NOTIFY hardwareChanged)
    Q_PROPERTY(QString appleWifiSummary READ appleWifiSummary NOTIFY hardwareChanged)
    Q_PROPERTY(QString appleWifiStatus READ appleWifiStatus NOTIFY hardwareChanged)
    Q_PROPERTY(QString appleWifiInstallMessage READ appleWifiInstallMessage NOTIFY hardwareChanged)
    Q_PROPERTY(bool appleWifiNeedsSetup READ appleWifiNeedsSetup NOTIFY hardwareChanged)
    Q_PROPERTY(QString appleWifiInstallProgress READ appleWifiInstallProgress NOTIFY appleWifiProgressChanged)
    Q_PROPERTY(QString appleWifiInstallElapsed READ appleWifiInstallElapsed NOTIFY appleWifiProgressChanged)
    Q_PROPERTY(QVariantList appleWifiChecks READ appleWifiChecks NOTIFY hardwareChanged)
    Q_PROPERTY(bool appleWifiHelperMissing READ appleWifiHelperMissing NOTIFY hardwareChanged)
    Q_PROPERTY(bool appleWifiCanRemove READ appleWifiCanRemove NOTIFY hardwareChanged)
    Q_PROPERTY(bool appleWifiRemoving READ appleWifiRemoving NOTIFY hardwareChanged)

    Q_PROPERTY(bool bluetoothAvailable READ bluetoothAvailable NOTIFY hardwareChanged)
    Q_PROPERTY(bool bluetoothEnabled READ bluetoothEnabled NOTIFY hardwareChanged)
    Q_PROPERTY(QString bluetoothSubtitle READ bluetoothSubtitle NOTIFY hardwareChanged)
    Q_PROPERTY(QString bluetoothControllerName READ bluetoothControllerName NOTIFY hardwareChanged)
    Q_PROPERTY(QVariantList bluetoothDevices READ bluetoothDevices NOTIFY hardwareChanged)

    Q_PROPERTY(bool audioAvailable READ audioAvailable NOTIFY hardwareChanged)
    Q_PROPERTY(double outputVolume READ outputVolume NOTIFY hardwareChanged)
    Q_PROPERTY(bool audioMuted READ audioMuted NOTIFY hardwareChanged)
    Q_PROPERTY(QString volumeIcon READ volumeIcon NOTIFY hardwareChanged)
    Q_PROPERTY(bool speakerProfileMissing READ speakerProfileMissing NOTIFY hardwareChanged)
    Q_PROPERTY(QString audioDeviceName READ audioDeviceName NOTIFY hardwareChanged)
    Q_PROPERTY(QVariantList audioSinks READ audioSinks NOTIFY hardwareChanged)

    Q_PROPERTY(bool keyboardLightAvailable READ keyboardLightAvailable NOTIFY hardwareChanged)
    Q_PROPERTY(double keyboardLight READ keyboardLight NOTIFY hardwareChanged)
    Q_PROPERTY(bool brightnessAvailable READ brightnessAvailable NOTIFY hardwareChanged)
    Q_PROPERTY(double brightness READ brightness NOTIFY hardwareChanged)
    Q_PROPERTY(QString brightnessDevice READ brightnessDevice NOTIFY hardwareChanged)

    Q_PROPERTY(bool batteryAvailable READ batteryAvailable NOTIFY hardwareChanged)
    Q_PROPERTY(int batteryPercent READ batteryPercent NOTIFY hardwareChanged)
    Q_PROPERTY(bool batteryCharging READ batteryCharging NOTIFY hardwareChanged)
    Q_PROPERTY(bool batteryDischarging READ batteryDischarging NOTIFY hardwareChanged)
    Q_PROPERTY(bool acOnline READ acOnline NOTIFY hardwareChanged)
    Q_PROPERTY(QString batteryState READ batteryState NOTIFY hardwareChanged)
    Q_PROPERTY(QString batteryText READ batteryText NOTIFY hardwareChanged)
    Q_PROPERTY(QString batteryIcon READ batteryIcon NOTIFY hardwareChanged)
    Q_PROPERTY(QString networkIcon READ networkIcon NOTIFY hardwareChanged)

    // Network details: IPv4, DNS, and hardware for the active connection.
    Q_PROPERTY(bool networkDetailsAvailable READ networkDetailsAvailable NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsName READ networkDetailsName NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsDevice READ networkDetailsDevice NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsType READ networkDetailsType NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsIpv4Method READ networkDetailsIpv4Method NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsAddress READ networkDetailsAddress NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsNetmask READ networkDetailsNetmask NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsGateway READ networkDetailsGateway NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsDnsMode READ networkDetailsDnsMode NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsDnsServers READ networkDetailsDnsServers NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsDnsCurrent READ networkDetailsDnsCurrent NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsSearchDomains READ networkDetailsSearchDomains NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsMac READ networkDetailsMac NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsDriver READ networkDetailsDriver NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsSpeed READ networkDetailsSpeed NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsIpv6Global READ networkDetailsIpv6Global NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsIpv6LinkLocal READ networkDetailsIpv6LinkLocal NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsIpv6Gateway READ networkDetailsIpv6Gateway NOTIFY networkDetailsChanged)
    Q_PROPERTY(bool networkDetailsAutoconnect READ networkDetailsAutoconnect NOTIFY networkDetailsChanged)
    Q_PROPERTY(int networkDetailsMtu READ networkDetailsMtu NOTIFY networkDetailsChanged)
    Q_PROPERTY(QString networkDetailsMessage READ networkDetailsMessage NOTIFY networkDetailsChanged)
    Q_PROPERTY(bool networkDetailsBusy READ networkDetailsBusy NOTIFY networkDetailsChanged)

    // Sound. There is no system-sound player and no sound files in the
    // image, so these settings are retained for compatibility but reported
    // unavailable: the Sound page draws them disabled rather than letting a
    // slider that can never play anything look live.
    Q_PROPERTY(QString alertSound READ alertSound WRITE setAlertSound NOTIFY soundChanged)
    Q_PROPERTY(QStringList alertSoundChoices READ alertSoundChoices CONSTANT)
    Q_PROPERTY(double alertVolume READ alertVolume WRITE setAlertVolume NOTIFY soundChanged)
    Q_PROPERTY(bool startupSound READ startupSound WRITE setStartupSound NOTIFY soundChanged)
    Q_PROPERTY(bool uiSounds READ uiSounds WRITE setUiSounds NOTIFY soundChanged)
    Q_PROPERTY(bool volumeFeedback READ volumeFeedback WRITE setVolumeFeedback NOTIFY soundChanged)
    Q_PROPERTY(bool systemSoundsAvailable READ systemSoundsAvailable CONSTANT)

    // Pointer & Scrolling
    Q_PROPERTY(double pointerSpeed READ pointerSpeed WRITE setPointerSpeed NOTIFY pointerSettingsChanged)
    Q_PROPERTY(double fingerSpeed READ fingerSpeed WRITE setFingerSpeed NOTIFY pointerSettingsChanged)
    Q_PROPERTY(double trackpadSpeed READ trackpadSpeed WRITE setTrackpadSpeed NOTIFY pointerSettingsChanged)
    Q_PROPERTY(double scrollSpeed READ scrollSpeed WRITE setScrollSpeed NOTIFY pointerSettingsChanged)
    Q_PROPERTY(bool tapToClick READ tapToClick WRITE setTapToClick NOTIFY pointerSettingsChanged)
    Q_PROPERTY(QVariantMap displaySchedule READ displaySchedule NOTIFY appearanceChanged)
    Q_PROPERTY(bool naturalScroll READ naturalScroll WRITE setNaturalScroll NOTIFY pointerSettingsChanged)

    // Security & Lock
    Q_PROPERTY(int autoLockMinutes READ autoLockMinutes WRITE setAutoLockMinutes NOTIFY securityChanged)

    // Language & Keyboard Layout
    Q_PROPERTY(QString systemLocale READ systemLocale NOTIFY languageChanged)
    Q_PROPERTY(QString systemLanguageLabel READ systemLanguageLabel NOTIFY languageChanged)
    Q_PROPERTY(QVariantList availableLanguages READ availableLanguages CONSTANT)
    Q_PROPERTY(QString keyboardLayout READ keyboardLayout NOTIFY keyboardChanged)
    Q_PROPERTY(QString keyboardVariant READ keyboardVariant NOTIFY keyboardChanged)
    Q_PROPERTY(QString keyboardLayoutLabel READ keyboardLayoutLabel NOTIFY keyboardChanged)
    Q_PROPERTY(QVariantList availableKeyboardLayouts READ availableKeyboardLayouts CONSTANT)
    Q_PROPERTY(QVariantList availableKeyboardVariants READ availableKeyboardVariants CONSTANT)

    // Users & Accounts
    Q_PROPERTY(QVariantList systemUsers READ systemUsers NOTIFY usersChanged)
    Q_PROPERTY(bool accountListError READ accountListError NOTIFY usersChanged)
    Q_PROPERTY(bool userActionBusy READ userActionBusy NOTIFY usersChanged)
    Q_PROPERTY(bool sudoPasswordRequired READ sudoPasswordRequired NOTIFY usersChanged)
    Q_PROPERTY(bool accountStatusKnown READ accountStatusKnown NOTIFY usersChanged)
    Q_PROPERTY(bool currentUserIsAdmin READ currentUserIsAdmin NOTIFY usersChanged)
    Q_PROPERTY(QVariantList importResults READ importResults NOTIFY usersChanged)
    Q_PROPERTY(QString importResultsCsv READ importResultsCsv NOTIFY usersChanged)

    // Wallpapers
    Q_PROPERTY(QVariantList availableWallpapers READ availableWallpapers NOTIFY wallpapersChanged)
    Q_PROPERTY(QString wallpaperPath READ wallpaperPath NOTIFY appearanceChanged)
    Q_PROPERTY(QString lockWallpaperPath READ lockWallpaperPath NOTIFY appearanceChanged)
    Q_PROPERTY(QString effectiveWallpaperPath READ effectiveWallpaperPath NOTIFY appearanceChanged)
    Q_PROPERTY(QString effectiveLockWallpaperPath READ effectiveLockWallpaperPath NOTIFY appearanceChanged)
    Q_PROPERTY(bool lockMatchesDesktop READ lockMatchesDesktop NOTIFY appearanceChanged)
    Q_PROPERTY(QString defaultWallpaperPath READ defaultWallpaperPath CONSTANT)

    // Compatibility runtimes & Updates
    Q_PROPERTY(QVariantList compatRuntimes READ compatRuntimes CONSTANT)
    Q_PROPERTY(QString updateStatus READ updateStatus NOTIFY updateChanged)
    Q_PROPERTY(QString updateDetail READ updateDetail NOTIFY updateChanged)
    Q_PROPERTY(QString updateChannel READ updateChannel NOTIFY updateChanged)
    Q_PROPERTY(bool updateKeyProvisioned READ updateKeyProvisioned NOTIFY updateChanged)
    Q_PROPERTY(bool updateChecking READ updateChecking NOTIFY updateChanged)
    Q_PROPERTY(bool updateAvailable READ updateAvailable NOTIFY updateChanged)
    Q_PROPERTY(bool updateApplying READ updateApplying NOTIFY updateChanged)
    Q_PROPERTY(QString availableVersion READ availableVersion NOTIFY updateChanged)
    Q_PROPERTY(QString updateLayout READ updateLayout NOTIFY updateChanged)
    Q_PROPERTY(QString updateActiveSlot READ updateActiveSlot NOTIFY updateChanged)
    Q_PROPERTY(QString updateLastCheck READ updateLastCheck NOTIFY updateChanged)
    Q_PROPERTY(QString updateDownloadSize READ updateDownloadSize NOTIFY updateChanged)
    Q_PROPERTY(bool updateIsDelta READ updateIsDelta NOTIFY updateChanged)
    Q_PROPERTY(bool updateStaged READ updateStaged NOTIFY updateChanged)
    Q_PROPERTY(QString updateReleaseNotes READ updateReleaseNotes NOTIFY updateChanged)
    Q_PROPERTY(QVariantList updateSections READ updateSections NOTIFY updateChanged)

public:
    explicit SettingsController(QObject* parent = nullptr);

    QString deviceName() const { return device_name_; }
    QString osName() const { return os_name_; }
    QString osVersion() const { return os_version_; }
    QString kernelVersion() const { return kernel_version_; }
    QString architecture() const { return arch_; }
    QString processorPrimary() const { return cpu_primary_; }
    QString processorSuffix() const { return cpu_suffix_; }
    QString graphicsPrimary() const { return gpu_primary_; }
    QString graphicsSuffix() const { return gpu_suffix_; }
    QString memoryPrimary() const { return mem_primary_; }
    QString memorySuffix() const { return mem_suffix_; }
    QString storagePrimary() const { return disk_primary_; }
    QString storageSuffix() const { return disk_suffix_; }
    QString displaySummary() const { return display_summary_; }
    QString displayModeNotice() const { return display_mode_notice_; }
    QString currentResolution() const { return current_resolution_; }
    QStringList availableResolutions() const { return available_resolutions_; }
    int currentRefreshRate() const { return current_refresh_rate_; }
    QVariantList availableRefreshRates() const;
    QString nativeResolution() const { return native_resolution_; }
    bool displaySwitching() const { return display_switching_; }
    bool displayModesAvailable() const { return display_modes_available_; }
    double displayScale() const;
    QString currentUser() const { return current_user_; }
    QString hostname() const { return hostname_; }

    bool nmRunning() const { return services_.network().nm_running; }
    bool wiredConnected() const { return services_.network().wired_connected; }
    QString wiredLabel() const { return services_.network().wired_label; }
    QString ipv4Summary() const { return services_.network().ipv4_summary; }
    QVariantList networkInterfaces() const;

    bool networkManagerRunning() const { return services_.network().nm_running; }
    QString wifiMessage() const { return wifi_message_; }
    bool wifiAvailable() const { return services_.network().wifi_hardware; }
    bool wifiEnabled() const { return services_.network().wifi_enabled; }
    bool wifiConnected() const { return wifiEnabled() && !services_.network().active_wifi_ssid.isEmpty(); }
    QString wifiSsid() const;
    QVariantList wifiNetworks() const;
    QVariantList wifiSavedNetworks() const { return wifi_saved_networks_; }
    bool wifiSavedBusy() const { return wifi_saved_busy_; }
    QString wifiSavedMessage() const { return wifi_saved_message_; }
    int wifiSavedPriority() const { return wifi_saved_priority_; }
    QString wifiSavedMetered() const { return wifi_saved_metered_; }
    QString wifiSavedMacMode() const { return wifi_saved_mac_mode_; }
    bool wifiSavedProfileLoaded() const { return wifi_saved_profile_loaded_; }
    bool wifiJoinBusy() const { return wifi_join_busy_; }
    QString wifiJoinMessage() const { return wifi_join_message_; }
    QVariantList vpnProfiles() const { return vpn_profiles_; }
    bool vpnBusy() const { return vpn_busy_; }
    QString vpnMessage() const { return vpn_message_; }
    QString vpnSummary() const { return vpn_summary_; }
    QString proxyMode() const { return proxy_mode_; }
    QString proxyHttp() const { return proxy_http_; }
    QString proxyHttps() const { return proxy_https_; }
    QString proxyNoProxy() const { return proxy_no_proxy_; }
    bool proxyBusy() const { return proxy_busy_; }
    QString proxyMessage() const { return proxy_message_; }
    QString hostnameName() const { return hostname_name_; }
    bool hostnameBusy() const { return hostname_busy_; }
    QString hostnameMessage() const { return hostname_message_; }
    QString networkDetailsClonedMac() const { return network_details_cloned_mac_; }
    bool captivePortal() const { return captive_portal_; }

    bool appleWifiPresent() const { return apple_wifi_present_; }
    QString appleWifiChip() const { return apple_wifi_chip_; }
    QString appleWifiDriver() const { return apple_wifi_driver_; }
    bool appleWifiCanInstall() const { return apple_wifi_can_install_; }
    bool appleWifiCanInstallWl() const { return apple_wifi_can_install_wl_; }
    bool appleWifiNeedsWl() const { return apple_wifi_needs_wl_; }
    bool appleWifiInstalling() const { return apple_wifi_installing_; }
    QString appleWifiSummary() const { return apple_wifi_summary_; }
    QString appleWifiStatus() const { return apple_wifi_status_; }
    QString appleWifiInstallMessage() const { return apple_wifi_install_message_; }
    bool appleWifiNeedsSetup() const { return apple_wifi_needs_setup_; }
    QString appleWifiInstallProgress() const { return apple_wifi_install_progress_; }
    QString appleWifiInstallElapsed() const { return apple_wifi_install_elapsed_; }
    QVariantList appleWifiChecks() const { return apple_wifi_checks_; }
    bool appleWifiHelperMissing() const { return apple_wifi_helper_missing_; }
    bool appleWifiCanRemove() const { return apple_wifi_can_remove_; }
    bool appleWifiRemoving() const { return apple_wifi_removing_; }

    bool bluetoothAvailable() const { return services_.bluetooth().available; }
    bool bluetoothEnabled() const { return services_.bluetooth().powered; }
    QString bluetoothSubtitle() const;
    QString bluetoothControllerName() const { return services_.bluetooth().controller_name; }
    QVariantList bluetoothDevices() const;

    bool audioAvailable() const { return services_.audio().available; }
    double outputVolume() const { return services_.audio().volume_percent / 100.0; }
    bool audioMuted() const { return services_.audio().muted; }
    QString volumeIcon() const;
    bool speakerProfileMissing() const { return speaker_guard_unverified_; }
    QString audioDeviceName() const;
    QVariantList audioSinks() const;

    bool keyboardLightAvailable() const { return services_.keyboardLight().available; }
    double keyboardLight() const { return services_.keyboardLight().percent / 100.0; }
    Q_INVOKABLE void setKeyboardLight(double v) { services_.setKeyboardLight(qRound(v * 100)); }
    bool brightnessAvailable() const { return services_.backlight().available; }
    double brightness() const { return services_.backlight().percent / 100.0; }
    QString brightnessDevice() const {
        return QString::fromStdString(services_.backlight().device);
    }

    bool batteryAvailable() const { return services_.battery().available; }
    int batteryPercent() const { return services_.battery().capacity_percent; }
    bool batteryCharging() const { return services_.battery().charging; }
    bool batteryDischarging() const { return services_.battery().discharging; }
    bool acOnline() const { return services_.battery().ac_online; }
    QString batteryState() const;
    QString batteryText() const;
    QString batteryIcon() const;
    QString networkIcon() const;

    bool networkDetailsAvailable() const { return network_details_available_; }
    QString networkDetailsName() const { return network_details_name_; }
    QString networkDetailsDevice() const { return network_details_device_; }
    QString networkDetailsType() const { return network_details_type_; }
    QString networkDetailsIpv4Method() const { return network_details_ipv4_method_; }
    QString networkDetailsAddress() const { return network_details_address_; }
    QString networkDetailsNetmask() const { return network_details_netmask_; }
    QString networkDetailsGateway() const { return network_details_gateway_; }
    QString networkDetailsDnsMode() const { return network_details_dns_mode_; }
    QString networkDetailsDnsServers() const { return network_details_dns_servers_; }
    QString networkDetailsDnsCurrent() const { return network_details_dns_current_; }
    QString networkDetailsSearchDomains() const { return network_details_search_domains_; }
    QString networkDetailsMac() const { return network_details_mac_; }
    QString networkDetailsDriver() const { return network_details_driver_; }
    QString networkDetailsSpeed() const { return network_details_speed_; }
    QString networkDetailsIpv6Global() const { return network_details_ipv6_global_; }
    QString networkDetailsIpv6LinkLocal() const { return network_details_ipv6_link_local_; }
    QString networkDetailsIpv6Gateway() const { return network_details_ipv6_gateway_; }
    bool networkDetailsAutoconnect() const { return network_details_autoconnect_; }
    int networkDetailsMtu() const { return network_details_mtu_; }
    QString networkDetailsMessage() const { return network_details_message_; }
    bool networkDetailsBusy() const { return network_details_busy_; }

    QString alertSound() const { return alert_sound_; }
    void setAlertSound(const QString& sound);
    QStringList alertSoundChoices() const;

    double alertVolume() const { return alert_volume_; }
    void setAlertVolume(double v);

    bool startupSound() const { return startup_sound_; }
    void setStartupSound(bool on);

    bool uiSounds() const { return ui_sounds_; }
    void setUiSounds(bool on);

    bool volumeFeedback() const { return volume_feedback_; }
    void setVolumeFeedback(bool on);

    // Always false today: no sound files ship and nothing plays them.
    bool systemSoundsAvailable() const { return false; }

    double pointerSpeed() const { return pointer_speed_; }
    double fingerSpeed() const { return finger_speed_; }
    double trackpadSpeed() const { return trackpad_speed_; }
    void setPointerSpeed(double v);
    void setFingerSpeed(double v);
    void setTrackpadSpeed(double v);
    double scrollSpeed() const { return scroll_speed_; }
    void setScrollSpeed(double v);
    bool tapToClick() const;
    void setTapToClick(bool enabled);
    QVariantMap displaySchedule() const;
    Q_INVOKABLE bool setSchedule(bool eye, bool manual, bool scheduled, int start, int end);
    bool naturalScroll() const { return natural_scroll_; }
    void setNaturalScroll(bool on);

    int autoLockMinutes() const { return auto_lock_minutes_; }
    void setAutoLockMinutes(int minutes);

    QString systemLocale() const { return system_locale_; }
    QString systemLanguageLabel() const;
    QVariantList availableLanguages() const;
    QString keyboardLayout() const { return kb_layout_; }
    QString keyboardVariant() const { return kb_variant_; }
    QString keyboardLayoutLabel() const;
    QVariantList availableKeyboardLayouts() const;
    QVariantList availableKeyboardVariants() const;

    QVariantList availableWallpapers() const { return wallpapers_; }
    QString wallpaperPath() const;
    QString lockWallpaperPath() const;
    QString effectiveWallpaperPath() const;
    QString effectiveLockWallpaperPath() const;
    bool lockMatchesDesktop() const;
    QString defaultWallpaperPath() const;

    QVariantList compatRuntimes() const { return compat_runtimes_; }
    QString updateStatus() const { return update_status_; }
    QString updateDetail() const { return update_detail_; }
    QString updateChannel() const { return update_channel_; }
    bool updateKeyProvisioned() const { return update_key_provisioned_; }
    bool updateChecking() const { return update_checking_; }
    bool updateAvailable() const { return update_available_; }
    bool updateApplying() const { return update_applying_; }
    QString availableVersion() const { return available_version_; }
    QString updateLayout() const { return update_layout_; }
    QString updateActiveSlot() const { return update_active_slot_; }
    QString updateLastCheck() const { return update_last_check_; }
    QString updateDownloadSize() const { return update_download_size_; }
    bool updateIsDelta() const { return update_is_delta_; }
    bool updateStaged() const { return update_staged_; }
    QString updateReleaseNotes() const { return update_release_notes_; }
    QVariantList updateSections() const { return update_sections_; }

    Q_INVOKABLE void refreshHardware();
    Q_INVOKABLE void toggleWifi();
    Q_INVOKABLE void scanWifi();
    Q_INVOKABLE void connectWifi(const QString& ssid, const QString& password = QString());
    Q_INVOKABLE void installAppleWifiFirmware(const QString& adminPassword = QString());
    Q_INVOKABLE void installAppleWifiWl(const QString& adminPassword = QString());
    Q_INVOKABLE void removeAppleWifiWl(const QString& adminPassword = QString());
    Q_INVOKABLE void refreshAppleWifi();
    Q_INVOKABLE void rebootForAppleWifi();
    Q_INVOKABLE void copyAppleWifiReport();
    Q_INVOKABLE void forgetWifi(const QString& name, const QString& adminPassword = QString());
    Q_INVOKABLE void setWifiAutoconnect(const QString& name, bool enabled,
                                        const QString& adminPassword = QString());
    Q_INVOKABLE void loadWifiSavedProfile(const QString& name);
    Q_INVOKABLE void setWifiSavedPriority(const QString& name, int priority,
                                          const QString& adminPassword = QString());
    Q_INVOKABLE void setWifiSavedMetered(const QString& name, const QString& metered,
                                         const QString& adminPassword = QString());
    Q_INVOKABLE void setWifiSavedMacMode(const QString& name, const QString& mode,
                                         const QString& adminPassword = QString());
    Q_INVOKABLE void joinWifi(const QString& ssid, const QString& password,
                              const QString& security, const QString& username,
                              const QString& caCertPath, bool hidden,
                              const QString& adminPassword = QString(),
                              const QString& eapMethod = QStringLiteral("peap"),
                              const QString& clientCert = QString(),
                              const QString& clientKey = QString());
    Q_INVOKABLE void clearWifiJoinMessage();
    Q_INVOKABLE void refreshVpn();
    Q_INVOKABLE void vpnConnect(const QString& name, const QString& adminPassword = QString());
    Q_INVOKABLE void vpnDisconnect(const QString& name, const QString& adminPassword = QString());
    Q_INVOKABLE void vpnImport(const QString& path, const QString& adminPassword = QString());
    Q_INVOKABLE void clearVpnMessage();
    Q_INVOKABLE void setProxy(const QString& mode, const QString& http,
                              const QString& https, const QString& noProxy);
    Q_INVOKABLE void clearProxyMessage();
    Q_INVOKABLE void setHostname(const QString& name, const QString& adminPassword = QString());
    Q_INVOKABLE void clearHostnameMessage();
    Q_INVOKABLE void applyNetworkClonedMac(const QString& value,
                                           const QString& adminPassword = QString());
    Q_INVOKABLE void setWifiDeviceManaged(const QString& device, bool managed,
                                          const QString& adminPassword = QString());
    Q_INVOKABLE void openCaptivePortal();
    Q_INVOKABLE void refreshNetworkDetails();
    Q_INVOKABLE void clearNetworkDetailsMessage();
    Q_INVOKABLE void applyNetworkDns(const QString& mode, const QString& servers,
                                     const QString& searchDomains,
                                     const QString& adminPassword = QString());
    Q_INVOKABLE void applyNetworkIpv4(const QString& mode, const QString& address,
                                      const QString& netmask, const QString& gateway,
                                      const QString& adminPassword = QString());
    Q_INVOKABLE void setNetworkAutoconnect(bool enabled,
                                           const QString& adminPassword = QString());
    Q_INVOKABLE void applyNetworkMtu(int mtu, const QString& adminPassword = QString());
    Q_INVOKABLE void toggleBluetooth();
    Q_INVOKABLE void toggleBluetoothDevice(const QString& address, bool connect);
    Q_INVOKABLE void setOutputVolume(double v);
    Q_INVOKABLE void setAudioMuted(bool m);
    Q_INVOKABLE void setDefaultAudioSink(int sinkId);
    Q_INVOKABLE void setBrightnessLevel(double v);
    Q_INVOKABLE void applyResolution(const QString& resolution);
    Q_INVOKABLE void applyRefreshRate(int refreshRate);
    Q_INVOKABLE void applyDisplayMode(const QString& resolution, int refreshRate);
    Q_INVOKABLE void applyDisplayScale(double scale);
    Q_INVOKABLE void applyCustomDisplayMode(int width, int height, int refreshRate);
    Q_INVOKABLE void previewAlertSound();
    Q_INVOKABLE void applyWallpaper(const QString& path);
    Q_INVOKABLE void applyLockWallpaper(const QString& path);
    Q_INVOKABLE void applyBothWallpapers(const QString& path);
    Q_INVOKABLE void setLockMatchesDesktop(bool sync);
    Q_INVOKABLE void resetWallpaperToDefault();
    Q_INVOKABLE bool importWallpaperFile(const QString& sourcePath,
                                         const QString& target = QStringLiteral("both"));
    Q_INVOKABLE void removeCustomWallpaper(const QString& path);
    Q_INVOKABLE void refreshWallpapers();
    Q_INVOKABLE QVariantList photoPickerPlaces() const;
    Q_INVOKABLE QVariantList listPhotoPickerDir(const QString& dirPath = QString()) const;
    Q_INVOKABLE QString parentDirOf(const QString& dirPath) const;
    Q_INVOKABLE void checkForUpdates();
    Q_INVOKABLE void applyUpdate(const QString& adminPassword = QString());
    QVariantList systemUsers() const { return system_users_; }
    bool accountListError() const { return account_list_error_; }
    bool userActionBusy() const { return user_action_busy_; }
    bool sudoPasswordRequired() const { return sudo_password_required_; }
    bool accountStatusKnown() const { return status_known_; }
    bool currentUserIsAdmin() const;
    QVariantList importResults() const { return import_results_; }
    QString importResultsCsv() const { return import_results_csv_; }

    Q_INVOKABLE void refreshUsers();
    // Asks the session broker to end this login. The login service stops this
    // process as part of the teardown, so this never navigates or closes a
    // window: a window that closed itself would look like a crash.
    Q_INVOKABLE void logOut();
    Q_INVOKABLE void unlockAccountStatus(const QString& adminPassword);
    Q_INVOKABLE QVariantList parseAccountRows(const QString& text);
    Q_INVOKABLE void createAccount(const QString& fullName, const QString& username,
                                   const QString& password, bool isAdmin,
                                   const QString& avatarColor, const QString& adminPassword);
    Q_INVOKABLE void createAccounts(const QString& text, const QString& adminPassword);
    Q_INVOKABLE void setAccountRole(const QString& username, bool isAdmin,
                                    const QString& adminPassword);
    Q_INVOKABLE void setAccountEnabled(const QString& username, bool enabled,
                                       const QString& adminPassword);
    Q_INVOKABLE void changeAccountPassword(const QString& username, const QString& newPassword,
                                           const QString& adminPassword, bool mustChange);
    Q_INVOKABLE void deleteAccount(const QString& username, const QString& adminPassword,
                                   bool removeHome);
    Q_INVOKABLE void copyImportResults();
    Q_INVOKABLE void saveImportResults();
    Q_INVOKABLE void setSystemLanguage(const QString& localeCode);
    Q_INVOKABLE void setKeyboardLayout(const QString& layout, const QString& variant = QString());
    Q_INVOKABLE void copySystemSummary();

    void refreshLanguage();

signals:
    void localeDetailsChanged();
    void hardwareChanged();
    void appleWifiInstallFinished(bool ok, const QString& message);
    // Separate from hardwareChanged: the build clock ticks every second and
    // must not wake every binding on the page.
    void appleWifiProgressChanged();
    void networkDetailsProbed();
    void networkDetailsChanged();
    void displayChanged();
    void soundChanged();
    void pointerSettingsChanged();
    void securityChanged();
    void languageChanged();
    void keyboardChanged();
    void appearanceChanged();
    void wallpapersChanged();
    void updateChanged();
    void usersChanged();
    // The account whose password the helper actually changed, so the page can
    // close its form only on success.
    void passwordChanged(const QString& username);
    void toastRequested(const QString& message, const QString& severity);

private:
    void probeHardwareStatic();
    void probeAppleWifi();
    void startAppleWifiInstall(const QString& subcommand, bool wl, const QString& unavailable,
                               const QString& starting, const QString& start_error,
                               const QString& adminPassword);
    void runAppleWifiHelper(const QString& subcommand, bool with_license, bool removing,
                            const QString& starting, const QString& start_error,
                            const QString& adminPassword);
    void appendAppleWifiOutput(const QByteArray& chunk);
    void probeAppleWifiChecks();
    void probeWifiSaved();
    void runWifiSavedCommand(const QStringList& nmcli_args, const QString& adminPassword,
                             const QString& progress, bool reload_after = true);
    void probeVpn();
    void runVpnCommand(const QString& action, const QStringList& args, const QString& name,
                       const QString& adminPassword);
    void readProxyFile();
    void runProxyTool(const QStringList& args, const QString& done_message);
    void probeWifiDevices();
    void probeConnectivity();
    void probeNetworkDetails();
    void runNetworkDetailsCommand(const QList<QStringList>& commands,
                                  const QString& adminPassword);
    void startNetworkDetailsCommand();
    void handleNetworkDetailsFinished(bool ok, const QString& out, const QString& err);
    Q_INVOKABLE void probeDisplayModes();
    bool watching_wallpapers_ = false;
    void probeWallpapers();
    void probeCompatRuntimes();
    void probeUpdateStatus();
    void loadPersistedSettings();
    void probeAccounts();
    void runHelper(const QString& verb, const QStringList& args, const QByteArray& secret,
                   const QString& adminPassword, bool quiet);
    void handleHelperFinished(const QString& verb, bool ok, const QByteArray& out,
                              const QByteArray& err);
    void refreshStatus(const QString& adminPassword);

    void setupWallpaperWatchers();
    QString userWallpapersDir() const;

    finn::sys::FinnDesktopServices services_;
    QProcess display_process_;
    QProcess apple_wifi_process_;
    QProcess network_details_process_;
    QFileSystemWatcher wallpaper_watcher_;

    QString wifi_message_;
    bool apple_wifi_present_ = false;
    QString apple_wifi_chip_;
    QString apple_wifi_driver_;
    bool apple_wifi_firmware_present_ = false;
    bool apple_wifi_can_install_ = false;
    bool apple_wifi_can_install_wl_ = false;
    bool apple_wifi_needs_wl_ = false;
    bool apple_wifi_installing_ = false;
    bool apple_wifi_install_wl_ = false;
    QString apple_wifi_summary_;
    QString apple_wifi_status_;
    QString apple_wifi_install_message_;
    bool apple_wifi_needs_setup_ = false;
    QString apple_wifi_subcommand_;
    bool apple_wifi_can_remove_ = false;
    bool apple_wifi_removing_ = false;
    bool apple_wifi_helper_missing_ = false;
    QVariantList apple_wifi_checks_;
    QString apple_wifi_install_progress_;
    QString apple_wifi_install_elapsed_;
    QStringList apple_wifi_progress_lines_;
    QString apple_wifi_progress_buffer_;
    QString apple_wifi_output_;
    int apple_wifi_install_seconds_ = 0;
    QTimer apple_wifi_timer_;
    QTimer wifi_saved_probe_timer_;
    QTimer wifi_join_timer_;
    QTimer vpn_timer_;
    QTimer hostname_timer_;
    QProcess wifi_saved_process_;
    bool wifi_saved_busy_ = false;
    // False for a delete: reloading the profile would report the profile
    // that was just removed as missing.
    bool wifi_saved_reload_after_ = true;
    QString wifi_saved_message_;
    QVariantList wifi_saved_networks_;
    // The saved-profile list is read in the background: a slow NetworkManager
    // must not freeze the page on every state change.
    QProcess wifi_saved_probe_;
    bool wifi_saved_probe_running_ = false;
    bool wifi_saved_probe_pending_ = false;
    // The saved-profile page reads the editable properties of one profile.
    QString wifi_saved_profile_name_;
    int wifi_saved_priority_ = 0;  // -1 low, 0 normal, 1 high
    QString wifi_saved_metered_ = QStringLiteral("unknown");
    QString wifi_saved_mac_mode_ = QStringLiteral("preserve");
    bool wifi_saved_profile_loaded_ = false;
    QProcess wifi_join_process_;
    bool wifi_join_busy_ = false;
    bool wifi_join_timed_out_ = false;
    QString wifi_join_message_;
    QString wifi_join_ssid_;
    // VPN
    QVariantList vpn_profiles_;
    QString vpn_summary_;
    bool vpn_probe_running_ = false;
    QProcess vpn_process_;
    bool vpn_busy_ = false;
    QString vpn_message_;
    QString vpn_action_;
    // Proxy
    QString proxy_mode_ = QStringLiteral("none");
    QString proxy_http_;
    QString proxy_https_;
    QString proxy_no_proxy_;
    QProcess proxy_process_;
    bool proxy_busy_ = false;
    QString proxy_message_;
    // Hostname
    QString hostname_name_;
    QProcess hostname_process_;
    bool hostname_busy_ = false;
    QString hostname_message_;
    // Wi-Fi devices by NetworkManager and the captive portal state.
    QVariantList wifi_devices_;
    bool wifi_devices_running_ = false;
    bool captive_portal_ = false;
    QProcess connectivity_process_;
    bool connectivity_running_ = false;
    qint64 connectivity_checked_ms_ = 0;
    QString network_details_cloned_mac_;
    QString device_name_;
    QString os_name_;
    QString os_version_;
    QString kernel_version_;
    QString arch_;
    QString cpu_primary_;
    QString cpu_suffix_;
    QString gpu_primary_;
    QString gpu_suffix_;
    QString mem_primary_;
    QString mem_suffix_;
    QString disk_primary_;
    QString disk_suffix_;
    QString display_summary_;
    QString current_resolution_;
    QStringList available_resolutions_;
    int current_refresh_rate_ = 0;
    QHash<QString, QList<int>> resolution_refresh_rates_;
    QString native_resolution_;
    bool display_switching_ = false;
    bool display_modes_available_ = false;
    QString display_mode_notice_;
    QString current_user_;
    QString hostname_;

    bool network_details_busy_ = false;
    bool network_details_available_ = false;
    bool network_details_wireless_ = false;
    QString network_details_name_;
    QString network_details_uuid_;
    bool network_probe_running_ = false;
    void readNetworkProfile(const QString& active);
    void parseNetworkProfile(const QString& config);
    void networkProbeFailed(const char* message);
    QString network_details_device_;
    QString network_details_type_;
    QString network_details_ipv4_method_;
    QString network_details_address_;
    QString network_details_netmask_;
    QString network_details_gateway_;
    QString network_details_dns_mode_;
    QString network_details_dns_servers_;
    QString network_details_dns_current_;
    QString network_details_search_domains_;
    QString network_details_mac_;
    QString network_details_driver_;
    QString network_details_speed_;
    QString network_details_ipv6_global_;
    QString network_details_ipv6_link_local_;
    QString network_details_ipv6_gateway_;
    bool network_details_autoconnect_ = false;
    int network_details_mtu_ = 0;
    QString network_details_message_;
    QString network_details_nmcli_;
    QList<QStringList> network_details_commands_;
    int network_details_command_index_ = 0;
    QString network_details_password_;

    QString alert_sound_;
    double alert_volume_ = 0.72;
    bool startup_sound_ = true;
    bool ui_sounds_ = true;
    bool volume_feedback_ = true;
    double pointer_speed_ = 1.0;
    double finger_speed_ = 1.0;
    double trackpad_speed_ = 0.85;
    double scroll_speed_ = 1.0;
    bool speaker_guard_unverified_ = false;
    void checkSpeakerGuard();
    bool natural_scroll_ = true;
    // Trailing-edge debounce for slider drags: the setters update the
    // in-memory values (and the UI) on every move, but the settings file
    // writes land once the drag settles instead of on every pointer-move.
    QTimer pointer_persist_timer_;
    bool pointer_persist_connected_ = false;
    void schedulePointerPersist();
    QPointer<QProcess> sudo_probe_;
    QPointer<QProcess> update_probe_;
    int auto_lock_minutes_ = 5;
    QString system_locale_ = QStringLiteral("en_US.UTF-8");
    QString kb_layout_ = QStringLiteral("us");
    QString kb_variant_;

    QVariantList wallpapers_;
    QVariantList compat_runtimes_;
    finn::sys::AccountPaths account_paths_;
    finn::sys::AccountPolicy account_policy_;
    QVariantList system_users_;
    bool account_list_error_ = false;
    bool user_action_busy_ = false;
    bool sudo_password_required_ = true;
    bool status_known_ = false;
    QHash<QString, QVariantMap> status_map_;
    QString password_target_;
    QVariantList import_results_;
    QString import_results_csv_;
    QString update_status_;
    QString update_detail_;
    QString update_channel_ = QStringLiteral("stable");
    bool update_key_provisioned_ = false;
    bool update_checking_ = false;
    bool update_available_ = false;
    bool update_applying_ = false;
    QString available_version_;
    QString update_layout_;
    QString update_active_slot_;
    QString update_last_check_;
    QString update_download_size_;
    bool update_is_delta_ = false;
    bool update_staged_ = false;
    QString update_release_notes_;
    QVariantList update_sections_;
};

}  // namespace finn::apps

#endif  // FINN_APPS_SETTINGS_CONTROLLER_HPP
