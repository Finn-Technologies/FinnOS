// C++20 System Settings backend implementation for finn-settings.

#include "settings_controller.hpp"

#include <FinnSDK/FinnSDK.hpp>
#include "common/paths.hpp"
#include "common/pointer_tuning.hpp"
#include "compat/android_runner.hpp"
#include "compat/wine_runner.hpp"
#include "session/client.hpp"
#include "system/display_modes.hpp"
#include "system/sys_files.hpp"

#include <QClipboard>
#include <QCoreApplication>
#include <QDateTime>
#include <QDesktopServices>
#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QHostAddress>
#include <QImageReader>
#include <QJsonDocument>
#include <QJsonObject>
#include <QLocale>
#include <QNetworkInterface>
#include <QProcess>
#include <QRegularExpression>
#include <QSaveFile>
#include <QScreen>
#include <QSet>
#include <QStandardPaths>
#include <QStorageInfo>
#include <QSysInfo>
#include <QTemporaryFile>
#include <QThread>
#include <QTimer>
#include <QDBusConnection>
#include <QDBusMessage>
#include <QDBusVariant>
#include <QDBusPendingCallWatcher>
#include <QUuid>
#include <QProcessEnvironment>
#include <QUrl>
#include <algorithm>
#include <cmath>
#include <pwd.h>
#include <sys/stat.h>
#include <unistd.h>

#ifdef __APPLE__
#include <sys/sysctl.h>
#endif

namespace finn::apps {
namespace {

QString format_bytes_gb(qint64 bytes) {
    if (bytes <= 0) return QCoreApplication::translate("FinnOS", "Unavailable");
    const double gb = static_cast<double>(bytes) / (1024.0 * 1024.0 * 1024.0);
    if (gb >= 1000.0) {
        return QStringLiteral("%1 TB").arg(QLocale().toString(gb / 1024.0, 'f', 1));
    }
    return QStringLiteral("%1 GB").arg(QLocale().toString(gb, 'f', gb >= 100.0 ? 0 : 1));
}

QString read_first_line(const QString& path) {
    QFile f(path);
    if (!f.open(QIODevice::ReadOnly | QIODevice::Text)) return {};
    return QString::fromUtf8(f.readLine()).trimmed();
}

#ifdef __APPLE__
QString sysctl_string(const char* name) {
    size_t len = 0;
    if (sysctlbyname(name, nullptr, &len, nullptr, 0) != 0 || len == 0) return {};
    QByteArray buf(static_cast<int>(len), '\0');
    if (sysctlbyname(name, buf.data(), &len, nullptr, 0) != 0) return {};
    return QString::fromUtf8(buf.constData()).trimmed();
}

uint64_t sysctl_u64(const char* name) {
    uint64_t val = 0;
    size_t len = sizeof(val);
    if (sysctlbyname(name, &val, &len, nullptr, 0) != 0) return 0;
    return val;
}
#endif

// The Broadcom Wi-Fi cards Apple used in iMacs from 2006 to 2015. b43 and
// brcmsmac cover the 2006-2012 models; the late-2013 to 2015 iMacs carry a
// BCM4360, which only Broadcom's proprietary "wl" driver supports. FinnOS does not ship
// "wl" but names it, so the page says why Wi-Fi is missing instead of offering
// an install that cannot work.
struct AppleWifiChipInfo {
    QString chip;
    QString driver;
};

AppleWifiChipInfo apple_wifi_chip(const QString& id) {
    if (id == QLatin1String("4311") || id == QLatin1String("4312") ||
        id == QLatin1String("4315")) {
        return {QStringLiteral("BCM4311/BCM4312"), QStringLiteral("b43")};
    }
    if (id == QLatin1String("4328") || id == QLatin1String("4329") ||
        id == QLatin1String("432a")) {
        return {QStringLiteral("BCM4321"), QStringLiteral("b43")};
    }
    if (id == QLatin1String("432b") || id == QLatin1String("432c") ||
        id == QLatin1String("432d")) {
        return {QStringLiteral("BCM4322"), QStringLiteral("b43")};
    }
    if (id == QLatin1String("0576") || id == QLatin1String("4353")) {
        return {QStringLiteral("BCM43224"), QStringLiteral("brcmsmac")};
    }
    if (id == QLatin1String("4357")) {
        return {QStringLiteral("BCM43225"), QStringLiteral("brcmsmac")};
    }
    if (id == QLatin1String("4331")) {
        return {QStringLiteral("BCM4331"), QStringLiteral("b43")};
    }
    if (id == QLatin1String("43a0")) {
        return {QStringLiteral("BCM4360"), QStringLiteral("wl")};
    }
    // Newer iMacs than the b43/brcmsmac years. They are listed so the page
    // names the card and says that the in-kernel driver covers it, instead of
    // calling the machine unsupported. No proprietary install is offered.
    if (id == QLatin1String("43ba")) {
        return {QStringLiteral("BCM43602"), QStringLiteral("brcmfmac")};
    }
    if (id == QLatin1String("4464")) {
        return {QStringLiteral("BCM4364"), QStringLiteral("brcmfmac")};
    }
    return {};
}

bool apple_wifi_firmware(const QString& driver) {
    if (driver == QLatin1String("brcmsmac")) {
        // Arch compresses firmware; the kernel loads either form.
        const QString base = QStringLiteral("/usr/lib/firmware/brcm/bcm43xx-0.fw");
        return QFileInfo::exists(base) || QFileInfo::exists(base + QStringLiteral(".zst"));
    }
    if (driver == QLatin1String("b43")) {
        const QDir dir(QStringLiteral("/usr/lib/firmware/b43"));
        return !dir.entryList({QStringLiteral("ucode*.fw")}, QDir::Files).isEmpty();
    }
    return false;
}

// The last lines of a captured program, for a failure message. The reason a
// build stopped is at the end of its output, not in the first 240 characters.
QString last_output_lines(const QString& text, int count) {
    QStringList lines;
    for (const QString& line : text.split(QLatin1Char('\n'))) {
        const QString trimmed = line.trimmed();
        if (!trimmed.isEmpty()) lines << trimmed;
    }
    while (lines.size() > count) lines.removeFirst();
    return lines.join(QLatin1Char('\n'));
}

QStringList split_nmcli_terse(const QString& line) {
    QStringList out;
    QString current;
    bool escaped = false;
    for (const QChar c : line) {
        if (escaped) {
            current += c;
            escaped = false;
        } else if (c == QLatin1Char('\\')) {
            escaped = true;
        } else if (c == QLatin1Char(':')) {
            out << current;
            current.clear();
        } else {
            current += c;
        }
    }
    out << current;
    return out;
}

QString nmcli_field(const QString& output, const QString& key) {
    for (const QString& line : output.split(QLatin1Char('\n'), Qt::SkipEmptyParts)) {
        const int colon = line.indexOf(QLatin1Char(':'));
        if (colon <= 0) continue;
        if (line.left(colon) == key) return line.mid(colon + 1).trimmed();
    }
    return {};
}

QString nmcli_field_prefix(const QString& output, const QString& prefix) {
    for (const QString& line : output.split(QLatin1Char('\n'), Qt::SkipEmptyParts)) {
        if (!line.startsWith(prefix)) continue;
        const int colon = line.indexOf(QLatin1Char(':'));
        if (colon >= 0) return line.mid(colon + 1).trimmed();
    }
    return {};
}

QStringList nmcli_fields_prefix(const QString& output, const QString& prefix) {
    QStringList out;
    for (const QString& line : output.split(QLatin1Char('\n'), Qt::SkipEmptyParts)) {
        if (!line.startsWith(prefix)) continue;
        const int colon = line.indexOf(QLatin1Char(':'));
        if (colon >= 0) out << line.mid(colon + 1).trimmed();
    }
    return out;
}

int prefix_from_netmask(const QString& text) {
    bool ok = false;
    const int direct = text.trimmed().toInt(&ok);
    if (ok && direct >= 1 && direct <= 32) return direct;
    QHostAddress mask(text.trimmed());
    if (mask.protocol() != QAbstractSocket::IPv4Protocol) return -1;
    const quint32 bits = mask.toIPv4Address();
    int prefix = 0;
    bool zero = false;
    for (int i = 31; i >= 0; --i) {
        const bool bit = (bits & (1u << i)) != 0;
        if (bit && zero) return -1;
        if (bit) ++prefix;
        else zero = true;
    }
    return prefix;
}

QString netmask_from_prefix(int prefix) {
    if (prefix < 0 || prefix > 32) return {};
    const quint32 bits = prefix == 0 ? 0u : (0xffffffffu << (32 - prefix));
    return QHostAddress(bits).toString();
}

}  // namespace

SettingsController::SettingsController(QObject* parent)
    : QObject(parent), services_(this), display_process_(this),
      apple_wifi_process_(this), network_details_process_(this),
      wallpaper_watcher_(this) {
    probeHardwareStatic();
    probeAppleWifi();
    probeNetworkDetails();
    probeDisplayModes();

    probeCompatRuntimes();
    loadPersistedSettings();

    // login.defs is advisory, as in list_accounts: an unreadable file leaves
    // the compiled policy in force rather than failing the whole page.
    std::string policy_error;
    finn::sys::load_login_defs(account_paths_.login_defs, account_policy_, &policy_error);

    // Fill the list and check once whether passwordless sudo is available, so
    // the Users UI knows whether to prompt for an administrator password.
    refreshUsers();

    connect(&services_, &finn::sys::FinnDesktopServices::stateUpdated, this, [this]() {
        // The first NetworkManager probe finishes after the constructor, so
        // the saved profiles are read here too, not only on Refresh.
        probeWifiSaved();
        probeVpn();
        probeWifiDevices();
        probeConnectivity();
        emit hardwareChanged();
    });
    connect(&services_, &finn::sys::FinnDesktopServices::wifiConnectFinished,
            this, [this](bool, const QString&, const QString& message) {
                wifi_message_ = message;
                probeWifiSaved();
                emit hardwareChanged();
            });

    // The build clock. A makepkg step can be quiet for a while; a number that
    // moves proves the page is waiting on a running process, not frozen.
    apple_wifi_timer_.setInterval(1000);
    connect(&apple_wifi_timer_, &QTimer::timeout, this, [this]() {
        if (!apple_wifi_installing_) {
            apple_wifi_timer_.stop();
            return;
        }
        ++apple_wifi_install_seconds_;
        apple_wifi_install_elapsed_ =
            QStringLiteral("%1:%2")
                .arg(apple_wifi_install_seconds_ / 60)
                .arg(apple_wifi_install_seconds_ % 60, 2, 10, QLatin1Char('0'));
        emit appleWifiProgressChanged();
    });

    // Read the helper's output as it arrives. The page shows the tail, and the
    // failure message uses the tail too: the failing step is the last one.
    connect(&apple_wifi_process_, &QProcess::readyReadStandardOutput, this, [this]() {
        appendAppleWifiOutput(apple_wifi_process_.readAllStandardOutput());
    });
    connect(&apple_wifi_process_, &QProcess::readyReadStandardError, this, [this]() {
        appendAppleWifiOutput(apple_wifi_process_.readAllStandardError());
    });

    connect(&apple_wifi_process_, &QProcess::errorOccurred, this,
            [this](QProcess::ProcessError error) {
                // waitForStarted already reported a failed start and cleared the
                // flag; the queued signal must not overwrite that message.
                if (error != QProcess::FailedToStart || !apple_wifi_installing_) return;
                const bool wl = apple_wifi_install_wl_;
                apple_wifi_timer_.stop();
                apple_wifi_installing_ = false;
                apple_wifi_removing_ = false;
                apple_wifi_install_wl_ = false;
                apple_wifi_install_message_ = wl
                    ? QCoreApplication::translate("FinnOS", "Could not start the driver installer.")
                    : QCoreApplication::translate("FinnOS",
                                                  "Could not start the firmware installer.");
                emit hardwareChanged();
                emit appleWifiInstallFinished(false, apple_wifi_install_message_);
            });

    connect(&apple_wifi_process_, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this](int exit_code, QProcess::ExitStatus exit_status) {
                const QString subcommand = apple_wifi_subcommand_;
                const QString log = apple_wifi_output_;
                const bool wl = apple_wifi_install_wl_;
                apple_wifi_timer_.stop();
                apple_wifi_installing_ = false;
                apple_wifi_removing_ = false;
                apple_wifi_install_wl_ = false;
                const bool ok = exit_status == QProcess::ExitStatus::NormalExit && exit_code == 0;
                if (ok) {
                    apple_wifi_can_install_ = false;
                    apple_wifi_can_install_wl_ = false;
                    if (subcommand == QLatin1String("remove-wl")) {
                        apple_wifi_can_remove_ = false;
                        apple_wifi_install_message_ = QCoreApplication::translate(
                            "FinnOS",
                            "Driver removed. Restart to return to the in-kernel driver.");
                    } else if (subcommand == QLatin1String("install-wl")) {
                        apple_wifi_install_message_ = QCoreApplication::translate(
                            "FinnOS",
                            "Driver installed. Reconnect to Wi-Fi; reboot if it does not appear.");
                    } else {
                        apple_wifi_install_message_ = QCoreApplication::translate(
                            "FinnOS",
                            "Firmware installed. Reconnect to Wi-Fi; reboot if it does not appear.");
                    }
                    QTimer::singleShot(2000, this, [this]() {
                        probeAppleWifi();
                        emit hardwareChanged();
                    });
                } else {
                    QString reason = last_output_lines(log, 4);
                    if (reason.size() > 320) reason = reason.right(320);
                    if (subcommand == QLatin1String("remove-wl")) {
                        apple_wifi_install_message_ = reason.isEmpty()
                            ? QCoreApplication::translate("FinnOS", "Could not remove the driver.")
                            : QCoreApplication::translate("FinnOS", "Could not remove the driver: %1")
                                  .arg(reason);
                    } else if (wl) {
                        apple_wifi_install_message_ = reason.isEmpty()
                            ? QCoreApplication::translate("FinnOS", "Driver installation failed.")
                            : QCoreApplication::translate("FinnOS", "Driver installation failed: %1")
                                  .arg(reason);
                    } else {
                        apple_wifi_install_message_ = reason.isEmpty()
                            ? QCoreApplication::translate("FinnOS", "Firmware installation failed.")
                            : QCoreApplication::translate("FinnOS", "Firmware installation failed: %1")
                                  .arg(reason);
                    }
                }
                emit hardwareChanged();
                emit appleWifiInstallFinished(ok, apple_wifi_install_message_);
            });

    connect(&wifi_saved_process_, &QProcess::errorOccurred, this,
            [this](QProcess::ProcessError error) {
                if (error != QProcess::FailedToStart) return;
                wifi_saved_busy_ = false;
                wifi_saved_message_ = QCoreApplication::translate(
                    "FinnOS", "Could not change the saved network.");
                emit hardwareChanged();
            });

    connect(&wifi_saved_process_, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this](int code, QProcess::ExitStatus status) {
                const QString err = QString::fromUtf8(
                    wifi_saved_process_.readAllStandardError()).trimmed();
                const QString out = QString::fromUtf8(
                    wifi_saved_process_.readAllStandardOutput()).trimmed();
                wifi_saved_busy_ = false;
                const bool ok = status == QProcess::ExitStatus::NormalExit && code == 0;
                if (ok) {
                    wifi_saved_message_.clear();
                    // The page may be open: show the value NetworkManager
                    // now stored, not the one the button asked for. A deleted
                    // profile is gone, so it is not read again.
                    if (wifi_saved_reload_after_) {
                        if (!wifi_saved_profile_name_.isEmpty())
                            loadWifiSavedProfile(wifi_saved_profile_name_);
                    } else {
                        wifi_saved_profile_name_.clear();
                    }
                } else {
                    QString reason = err.isEmpty() ? out : err;
                    if (reason.size() > 240) reason = reason.left(240) + QStringLiteral("…");
                    wifi_saved_message_ = reason.isEmpty()
                        ? QCoreApplication::translate("FinnOS",
                                                      "Could not change the saved network.")
                        : QCoreApplication::translate(
                              "FinnOS", "Could not change the saved network: %1").arg(reason);
                }
                wifi_saved_reload_after_ = true;
                probeWifiSaved();
                services_.refreshNetwork();
                emit hardwareChanged();
            });

    // A hung NetworkManager must not leave the page waiting forever: a probe
    // that cannot answer in four seconds is killed and the next state change
    // starts a new one.
    wifi_saved_probe_timer_.setSingleShot(true);
    wifi_saved_probe_timer_.setInterval(4000);
    connect(&wifi_saved_probe_timer_, &QTimer::timeout, this, [this]() {
        if (wifi_saved_probe_.state() != QProcess::NotRunning) wifi_saved_probe_.kill();
    });

    // The saved-profile probe runs in the background. One probe at a time;
    // calls that arrive while it runs are folded into one follow-up run.
    connect(&wifi_saved_probe_, &QProcess::errorOccurred, this,
            [this](QProcess::ProcessError error) {
                if (error != QProcess::FailedToStart) return;
                wifi_saved_probe_timer_.stop();
                wifi_saved_probe_running_ = false;
                if (wifi_saved_probe_pending_) {
                    wifi_saved_probe_pending_ = false;
                    probeWifiSaved();
                }
            });
    connect(&wifi_saved_probe_, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this](int code, QProcess::ExitStatus status) {
                wifi_saved_probe_timer_.stop();
                wifi_saved_probe_running_ = false;
                if (status == QProcess::ExitStatus::NormalExit && code == 0) {
                    wifi_saved_networks_.clear();
                    for (const QString& line :
                         QString::fromUtf8(wifi_saved_probe_.readAllStandardOutput())
                             .split(QLatin1Char('\n'), Qt::SkipEmptyParts)) {
                        const QStringList fields = split_nmcli_terse(line);
                        if (fields.size() < 4) continue;
                        if (fields.at(1) != QLatin1String("802-11-wireless")) continue;
                        QVariantMap map;
                        map.insert(QStringLiteral("name"), fields.at(0));
                        map.insert(QStringLiteral("autoconnect"),
                                   fields.at(2) == QLatin1String("yes"));
                        // The profile name can differ from the SSID; NM knows
                        // which profile is active, the name does not.
                        map.insert(QStringLiteral("active"),
                                   fields.at(3) == QLatin1String("yes"));
                        wifi_saved_networks_.append(map);
                    }
                    emit hardwareChanged();
                }
                if (wifi_saved_probe_pending_) {
                    wifi_saved_probe_pending_ = false;
                    probeWifiSaved();
                }
            });

    // The association can take a while, but not forever. nmcli is killed after
    // 30 s and the page says who did not answer.
    wifi_join_timer_.setSingleShot(true);
    wifi_join_timer_.setInterval(30000);
    connect(&wifi_join_timer_, &QTimer::timeout, this, [this]() {
        if (wifi_join_process_.state() == QProcess::NotRunning) return;
        wifi_join_timed_out_ = true;
        wifi_join_process_.kill();
    });

    connect(&wifi_join_process_, &QProcess::errorOccurred, this,
            [this](QProcess::ProcessError error) {
                if (error != QProcess::FailedToStart || !wifi_join_busy_) return;
                wifi_join_timer_.stop();
                wifi_join_busy_ = false;
                wifi_join_message_ = QCoreApplication::translate(
                    "FinnOS", "Could not start the Wi-Fi helper.");
                emit hardwareChanged();
            });

    connect(&wifi_join_process_, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this](int code, QProcess::ExitStatus status) {
                const QString out =
                    QString::fromUtf8(wifi_join_process_.readAllStandardOutput()).trimmed();
                const QString err =
                    QString::fromUtf8(wifi_join_process_.readAllStandardError()).trimmed();
                wifi_join_timer_.stop();
                wifi_join_busy_ = false;
                if (wifi_join_timed_out_) {
                    wifi_join_timed_out_ = false;
                    wifi_join_message_ = QCoreApplication::translate(
                        "FinnOS", "NetworkManager did not answer.");
                    emit hardwareChanged();
                    return;
                }
                const bool ok = status == QProcess::ExitStatus::NormalExit && code == 0;
                if (ok) {
                    wifi_join_message_ = QCoreApplication::translate(
                        "FinnOS", "Connected to %1.").arg(wifi_join_ssid_);
                    probeWifiSaved();
                    services_.refreshNetwork();
                } else {
                    QString reason = last_output_lines(err.isEmpty() ? out : err, 3);
                    const QString prefix = QStringLiteral("finn-wifi-join: error: ");
                    if (reason.startsWith(prefix)) reason.remove(0, prefix.size());
                    if (reason.size() > 240) reason = reason.right(240);
                    wifi_join_message_ = reason.isEmpty()
                        ? QCoreApplication::translate("FinnOS", "Could not join the network.")
                        : QCoreApplication::translate(
                              "FinnOS", "Could not join the network: %1").arg(reason);
                }
                emit hardwareChanged();
            });

    // VPN profiles come from NetworkManager through the same helper the page
    // uses, so list and actions cannot disagree.
    connect(&vpn_process_, &QProcess::errorOccurred, this, [this](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart || !vpn_busy_) return;
        vpn_timer_.stop();
        vpn_busy_ = false;
        vpn_message_ = QCoreApplication::translate("FinnOS", "Could not start the VPN helper.");
        emit hardwareChanged();
    });
    connect(&vpn_process_, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this](int code, QProcess::ExitStatus status) {
                const QString out =
                    QString::fromUtf8(vpn_process_.readAllStandardOutput()).trimmed();
                const QString err =
                    QString::fromUtf8(vpn_process_.readAllStandardError()).trimmed();
                vpn_timer_.stop();
                vpn_busy_ = false;
                const bool ok = status == QProcess::ExitStatus::NormalExit && code == 0;
                if (ok) {
                    if (vpn_action_ == QLatin1String("up"))
                        vpn_message_ = QCoreApplication::translate("FinnOS", "VPN connected.");
                    else if (vpn_action_ == QLatin1String("down"))
                        vpn_message_ = QCoreApplication::translate("FinnOS", "VPN disconnected.");
                    else
                        vpn_message_ = QCoreApplication::translate("FinnOS", "Profile imported.");
                    probeVpn();
                    services_.refreshNetwork();
                } else {
                    QString reason = last_output_lines(err.isEmpty() ? out : err, 3);
                    const QString prefix = QStringLiteral("finn-vpn: error: ");
                    if (reason.startsWith(prefix)) reason.remove(0, prefix.size());
                    if (reason.size() > 200) reason = reason.right(200);
                    vpn_message_ = reason.isEmpty()
                        ? QCoreApplication::translate("FinnOS", "The VPN action failed.")
                        : QCoreApplication::translate("FinnOS", "The VPN action failed: %1")
                              .arg(reason);
                }
                emit hardwareChanged();
            });

    connect(&proxy_process_, &QProcess::errorOccurred, this, [this](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart || !proxy_busy_) return;
        proxy_busy_ = false;
        proxy_message_ = QCoreApplication::translate("FinnOS", "Could not start the proxy helper.");
        emit hardwareChanged();
    });
    connect(&proxy_process_, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this](int code, QProcess::ExitStatus status) {
                const QString err =
                    QString::fromUtf8(proxy_process_.readAllStandardError()).trimmed();
                proxy_busy_ = false;
                if (status == QProcess::ExitStatus::NormalExit && code == 0) {
                    readProxyFile();
                    proxy_message_.clear();
                } else {
                    const QString prefix = QStringLiteral("finn-proxy: error: ");
                    QString reason = last_output_lines(err, 2);
                    if (reason.startsWith(prefix)) reason.remove(0, prefix.size());
                    proxy_message_ = reason.isEmpty()
                        ? QCoreApplication::translate("FinnOS", "The proxy could not be saved.")
                        : QCoreApplication::translate("FinnOS", "The proxy could not be saved: %1")
                              .arg(reason);
                }
                emit hardwareChanged();
            });

    connect(&hostname_process_, &QProcess::errorOccurred, this,
            [this](QProcess::ProcessError error) {
                if (error != QProcess::FailedToStart || !hostname_busy_) return;
                hostname_timer_.stop();
                hostname_busy_ = false;
                hostname_message_ = QCoreApplication::translate(
                    "FinnOS", "Could not change the hostname.");
                emit hardwareChanged();
            });
    connect(&hostname_process_, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this](int code, QProcess::ExitStatus status) {
                const QString err =
                    QString::fromUtf8(hostname_process_.readAllStandardError()).trimmed();
                hostname_timer_.stop();
                hostname_busy_ = false;
                if (status == QProcess::ExitStatus::NormalExit && code == 0) {
                    hostname_name_ = hostname_process_.property("finnHostname").toString();
                    hostname_ = hostname_name_;
                    hostname_message_ = QCoreApplication::translate(
                        "FinnOS", "Hostname changed. Sign in again to see it everywhere.");
                } else {
                    const QString reason = last_output_lines(err, 2);
                    hostname_message_ = reason.isEmpty()
                        ? QCoreApplication::translate("FinnOS", "Could not change the hostname.")
                        : QCoreApplication::translate("FinnOS",
                                                      "Could not change the hostname: %1")
                              .arg(reason);
                }
                emit hardwareChanged();
            });

    vpn_timer_.setSingleShot(true);
    vpn_timer_.setInterval(40000);
    connect(&vpn_timer_, &QTimer::timeout, this, [this]() {
        if (vpn_process_.state() != QProcess::NotRunning) vpn_process_.kill();
    });
    hostname_timer_.setSingleShot(true);
    hostname_timer_.setInterval(15000);
    connect(&hostname_timer_, &QTimer::timeout, this, [this]() {
        if (hostname_process_.state() != QProcess::NotRunning) hostname_process_.kill();
    });

    hostname_name_ = QSysInfo::machineHostName();
    readProxyFile();

    connect(&network_details_process_, &QProcess::errorOccurred, this,
            [this](QProcess::ProcessError error) {
                if (error != QProcess::FailedToStart) return;
                network_details_busy_ = false;
                network_details_password_.clear();
                network_details_commands_.clear();
                network_details_message_ = QCoreApplication::translate(
                    "FinnOS", "Could not start NetworkManager.");
                emit networkDetailsChanged();
            });

    connect(&network_details_process_, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this](int exit_code, QProcess::ExitStatus exit_status) {
                const QString out =
                    QString::fromUtf8(network_details_process_.readAllStandardOutput()).trimmed();
                const QString err =
                    QString::fromUtf8(network_details_process_.readAllStandardError()).trimmed();
                handleNetworkDetailsFinished(
                    exit_status == QProcess::ExitStatus::NormalExit && exit_code == 0, out, err);
            });

    connect(&display_process_, &QProcess::errorOccurred, this,
            [this](QProcess::ProcessError error) {
                if (error != QProcess::FailedToStart) return;
                display_switching_ = false;
                emit displayChanged();
                emit toastRequested(
                    QCoreApplication::translate("FinnOS", "Could not start finn-display"),
                    QStringLiteral("warning"));
            });

    connect(&display_process_, &QProcess::finished, this,
            [this](int exit_code, QProcess::ExitStatus) {
                const QString message =
                    QString::fromUtf8(display_process_.readAllStandardError()).trimmed();
                const QString requested = pending_resolution_;
                const int requested_hz = pending_refresh_hz_;
                display_switching_ = false;
                if (exit_code != 0) {
                    emit toastRequested(
                        QCoreApplication::translate("FinnOS", "Could not switch display mode: %1")
                            .arg(message.isEmpty() ? QStringLiteral("finn-display failed") : message),
                        QStringLiteral("warning"));
                    probeDisplayModes();
                    return;
                }
                emit toastRequested(
                    QCoreApplication::translate("FinnOS", "Applying %1 @ %2 Hz...")
                        .arg(requested)
                        .arg(requested_hz > 0 ? QString::number(requested_hz)
                                              : QCoreApplication::translate("FinnOS", "auto")),
                    QStringLiteral("info"));
                QTimer::singleShot(2200, this, [this, requested, requested_hz]() {
                    probeDisplayModes();
                    const bool matches = current_resolution_ == requested &&
                                         (requested_hz == 0 || current_refresh_rate_ == requested_hz);
                    emit toastRequested(
                        matches ? QCoreApplication::translate("FinnOS", "Display mode applied: %1 @ %2 Hz")
                                      .arg(current_resolution_)
                                      .arg(current_refresh_rate_ > 0
                                               ? QString::number(current_refresh_rate_)
                                               : QCoreApplication::translate("FinnOS", "auto"))
                                : QCoreApplication::translate(
                                      "FinnOS",
                                      "Display mode request was not confirmed; the compositor reports %1 @ %2 Hz")
                                      .arg(current_resolution_)
                                      .arg(current_refresh_rate_ > 0
                                               ? QString::number(current_refresh_rate_)
                                               : QCoreApplication::translate("FinnOS", "unknown")),
                        matches ? QStringLiteral("success") : QStringLiteral("warning"));
                });
            });

    connect(&finn::ui::FinnThemeManager::instance(),
            &finn::ui::FinnThemeManager::themeChanged, this, [this]() {
                loadPersistedSettings();
                emit appearanceChanged();
                emit soundChanged();
                emit keyboardChanged();
                emit displayChanged();
                emit pointerSettingsChanged();
            });

    QFile model(QString::fromLatin1(finn::kDeviceTreeCompatible));
    if (model.open(QIODevice::ReadOnly) && model.readAll().split('\0').contains("apple,j713")) {
        speaker_guard_unverified_ = true;
        auto* guardTimer = new QTimer(this);
        connect(guardTimer, &QTimer::timeout, this, &SettingsController::checkSpeakerGuard);
        guardTimer->start(10000);
        checkSpeakerGuard();
    }
    services_.refreshAll();
    update_key_provisioned_ = QFileInfo::exists(QStringLiteral("/etc/finn/ota/pubkey.pem"));
    update_status_ = QCoreApplication::translate("FinnOS", "Not checked yet");
    probeUpdateStatus();
}

void SettingsController::probeHardwareStatic() {
    hostname_ = QSysInfo::machineHostName();
    if (hostname_.isEmpty()) hostname_ = QStringLiteral("finn-device");

    const struct passwd* cur_pw = ::getpwuid(::getuid());
    const QString user = (cur_pw && cur_pw->pw_name && cur_pw->pw_name[0] != '\0')
        ? QString::fromLocal8Bit(cur_pw->pw_name)
        : qEnvironmentVariable("USER");
    current_user_ = user.isEmpty() ? QStringLiteral("finn") : user;
    if (!current_user_.isEmpty()) {
        current_user_[0] = current_user_[0].toUpper();
    }

    os_name_ = QStringLiteral("FinnOS");
    QString ver = read_first_line(QStringLiteral("/usr/share/finn/version"));
    if (ver.isEmpty()) ver = read_first_line(QStringLiteral("VERSION"));
    os_version_ = ver.isEmpty() ? QCoreApplication::translate("FinnOS", "Unavailable") : ver;
    kernel_version_ = QSysInfo::kernelType() + QLatin1Char(' ') + QSysInfo::kernelVersion();
    arch_ = QSysInfo::currentCpuArchitecture();

    // Device name. A missing or generic DMI product is reported as missing,
    // never replaced with an invented model name.
    QString product = read_first_line(QStringLiteral("/sys/class/dmi/id/product_name"));
    if (product.isEmpty() || product.contains(QStringLiteral("Standard PC"), Qt::CaseInsensitive) ||
        product.contains(QStringLiteral("To be filled"), Qt::CaseInsensitive) ||
        product.contains(QStringLiteral("Unknown"), Qt::CaseInsensitive)) {
        product = QCoreApplication::translate("FinnOS", "Unavailable");
    }
    device_name_ = product;

    // CPU probe
    QString cpu_raw;
#ifdef __APPLE__
    cpu_raw = sysctl_string("machdep.cpu.brand_string");
#else
    QFile cpuinfo(QStringLiteral("/proc/cpuinfo"));
    if (cpuinfo.open(QIODevice::ReadOnly | QIODevice::Text)) {
        const QStringList lines = QString::fromUtf8(cpuinfo.readAll()).split(QLatin1Char('\n'));
        for (const QString& line : lines) {
            if (line.startsWith(QStringLiteral("model name")) ||
                line.startsWith(QStringLiteral("Model")) ||
                line.startsWith(QStringLiteral("Hardware"))) {
                cpu_raw = line.section(QLatin1Char(':'), 1).trimmed();
                if (!cpu_raw.isEmpty()) break;
            }
        }
    }
#endif
    cpu_raw.remove(QStringLiteral("(R)"));
    cpu_raw.remove(QStringLiteral("(TM)"));
    cpu_raw = cpu_raw.simplified();
    if (cpu_raw.contains(QStringLiteral(" @ "))) {
        cpu_primary_ = cpu_raw.section(QStringLiteral(" @ "), 0, 0).trimmed();
        cpu_suffix_ = cpu_raw.section(QStringLiteral(" @ "), 1).trimmed();
    } else if (cpu_raw.isEmpty()) {
        // Unreadable /proc/cpuinfo: the architecture is a fact, the CPU
        // model is not. idealThreadCount is the host's own view of its
        // threads, not the CPU's core count, so no suffix is invented.
        cpu_primary_ = arch_;
        cpu_suffix_ = QCoreApplication::translate("FinnOS", "Model unavailable");
    } else {
        cpu_primary_ = cpu_raw;
        cpu_suffix_.clear();
    }

    // Graphics probe. The DRM vendor id names the GPU vendor; anything
    // else is reported unavailable instead of a stack name dressed as one.
#ifdef __APPLE__
    gpu_primary_ = cpu_primary_.contains(QStringLiteral("Apple"), Qt::CaseInsensitive)
                       ? QCoreApplication::translate("FinnOS", "Apple Integrated GPU")
                       : QCoreApplication::translate("FinnOS", "Unavailable");
    gpu_suffix_ = QStringLiteral("Qt 6 RHI");
#else
    gpu_primary_ = QCoreApplication::translate("FinnOS", "Unavailable");
    gpu_suffix_.clear();
    QDir drm_dir(QStringLiteral("/sys/class/drm"));
    for (const QString& entry : drm_dir.entryList(QStringList{QStringLiteral("card*")}, QDir::Dirs)) {
        if (entry.contains(QLatin1Char('-'))) continue;
        const QString vendor = read_first_line(drm_dir.filePath(entry + QStringLiteral("/device/vendor"))).toLower();
        if (vendor == QLatin1String("0x8086")) gpu_primary_ = QCoreApplication::translate("FinnOS", "Intel Graphics");
        else if (vendor == QLatin1String("0x1002")) gpu_primary_ = QStringLiteral("AMD Radeon");
        else if (vendor == QLatin1String("0x10de")) gpu_primary_ = QCoreApplication::translate("FinnOS", "NVIDIA Graphics");
        else if (vendor == QLatin1String("0x1af4")) gpu_primary_ = QStringLiteral("VirtIO GPU");
        if (!vendor.isEmpty()) break;
    }
#endif

    // Memory probe
    qint64 mem_bytes = 0;
#ifdef __APPLE__
    mem_bytes = static_cast<qint64>(sysctl_u64("hw.memsize"));
#else
    QFile meminfo(QStringLiteral("/proc/meminfo"));
    if (meminfo.open(QIODevice::ReadOnly | QIODevice::Text)) {
        const QStringList lines = QString::fromUtf8(meminfo.readAll()).split(QLatin1Char('\n'));
        for (const QString& line : lines) {
            if (line.startsWith(QStringLiteral("MemTotal:"))) {
                const QStringList parts = line.simplified().split(QLatin1Char(' '));
                if (parts.size() >= 2) {
                    mem_bytes = parts[1].toLongLong() * 1024LL;
                }
                break;
            }
        }
    }
#endif
    mem_primary_ = mem_bytes > 0 ? format_bytes_gb(mem_bytes)
                                 : QCoreApplication::translate("FinnOS", "Unavailable");
#ifdef __APPLE__
    mem_suffix_ = QCoreApplication::translate("FinnOS", "Unified Memory");
#else
    mem_suffix_.clear();
#endif

    // Storage probe (combine / and separate /data volume on A/B installs so
    // total usable system storage is reported accurately).
    const QStorageInfo root_storage = QStorageInfo::root();
    if (root_storage.isValid() && root_storage.bytesTotal() > 0) {
        qint64 total_bytes = root_storage.bytesTotal();
        qint64 avail_bytes = root_storage.bytesAvailable();
        const QStorageInfo data_storage(QStringLiteral("/data"));
        if (data_storage.isValid() && data_storage.bytesTotal() > 0 &&
            data_storage.device() != root_storage.device()) {
            total_bytes += data_storage.bytesTotal();
            avail_bytes += data_storage.bytesAvailable();
        }
        disk_primary_ = format_bytes_gb(total_bytes);
        disk_suffix_ = QCoreApplication::translate("FinnOS", "%1 available").arg(format_bytes_gb(avail_bytes));
    } else {
        disk_primary_ = QCoreApplication::translate("FinnOS", "Unavailable");
        disk_suffix_ = QCoreApplication::translate("FinnOS", "No root volume");
    }

    // Display probe. An unreported refresh rate stays unreported: 60 Hz
    // would be a guess presented as the panel's timing.
    if (QScreen* s = QGuiApplication::primaryScreen()) {
        const QSize sz = s->size();
        const int hz = qRound(s->refreshRate());
        display_summary_ = hz > 0
                               ? QStringLiteral("%1 x %2 @ %3 Hz")
                                     .arg(sz.width())
                                     .arg(sz.height())
                                     .arg(hz)
                               : QStringLiteral("%1 x %2")
                                     .arg(sz.width())
                                     .arg(sz.height());
    } else {
        display_summary_ = QCoreApplication::translate("FinnOS", "Headless display");
    }
}

QString SettingsController::userWallpapersDir() const {
    const QString home = QDir::homePath();
    if (home.isEmpty()) return {};
    return QDir(home).filePath(QString::fromLatin1(finn::kUserWallpapersRel));
}

QString SettingsController::defaultWallpaperPath() const {
    const QStringList candidates = {
        QString::fromLatin1(finn::kDefaultWallpaperPath),
        QDir::currentPath() + QStringLiteral("/assets/wallpaper/default.webp"),
        QStringLiteral("assets/wallpaper/default.webp"),
    };
    for (const QString& c : candidates) {
        if (QFileInfo::exists(c)) {
            const QString canon = QFileInfo(c).canonicalFilePath();
            return canon.isEmpty() ? QFileInfo(c).absoluteFilePath() : canon;
        }
    }
    return QString::fromLatin1(finn::kDefaultWallpaperPath);
}

void SettingsController::setupWallpaperWatchers() {
    const QString user_wp = userWallpapersDir();
    if (!user_wp.isEmpty()) {
        QDir().mkpath(user_wp);
    }
    const QStringList dirs = {
        QString::fromLatin1(finn::kWallpaperDir),
        user_wp,
        QStandardPaths::writableLocation(QStandardPaths::DownloadLocation),
        QStandardPaths::writableLocation(QStandardPaths::PicturesLocation),
        QDir::homePath() + QStringLiteral("/Pictures/Wallpapers"),
    };
    for (const QString& d : dirs) {
        if (!d.isEmpty() && QFileInfo::exists(d) && !wallpaper_watcher_.directories().contains(d)) {
            wallpaper_watcher_.addPath(d);
        }
    }
    connect(&wallpaper_watcher_, &QFileSystemWatcher::directoryChanged, this,
            [this](const QString&) { refreshWallpapers(); });
}

void SettingsController::probeWallpapers() {
    wallpapers_.clear();
    const QString user_wp_dir = userWallpapersDir();
    const QString default_wp = defaultWallpaperPath();

    struct SourceSpec {
        QString dir;
        QString source;
        QString label;
        bool removable;
        QDir::SortFlags sort;
        int limit;
    };

    const QString downloads_dir = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
    const QString pictures_dir = QStandardPaths::writableLocation(QStandardPaths::PicturesLocation);
    const QList<SourceSpec> sources = {
        {QString::fromLatin1(finn::kWallpaperDir), QStringLiteral("system"), QStringLiteral("FinnOS"), false, QDir::Name, 64},
        {QStringLiteral("assets/wallpaper"), QStringLiteral("system"), QStringLiteral("FinnOS"), false, QDir::Name, 64},
        {user_wp_dir, QStringLiteral("imported"), QStringLiteral("My Wallpapers"), true, QDir::Time, 64},
        {downloads_dir, QStringLiteral("downloads"), QStringLiteral("Downloads"), false, QDir::Time, 32},
        {pictures_dir, QStringLiteral("pictures"), QStringLiteral("Pictures"), false, QDir::Time, 32},
        {QDir::homePath() + QStringLiteral("/Pictures/Wallpapers"), QStringLiteral("pictures"), QStringLiteral("Pictures"), false, QDir::Time, 32},
    };

    const QStringList filters = {
        QStringLiteral("*.webp"), QStringLiteral("*.jpg"), QStringLiteral("*.jpeg"),
        QStringLiteral("*.png"),  QStringLiteral("*.bmp"), QStringLiteral("*.avif"),
    };

    QSet<QString> seen;
    auto pretty_name = [](const QFileInfo& fi, bool is_default) -> QString {
        if (is_default) return QStringLiteral("FinnOS Default");
        QString base = fi.completeBaseName();
        base.replace(QLatin1Char('_'), QLatin1Char(' '));
        base.replace(QLatin1Char('-'), QLatin1Char(' '));
        base = base.simplified();
        if (!base.isEmpty()) base[0] = base[0].toUpper();
        return base.isEmpty() ? fi.fileName() : base;
    };

    auto append_entry = [&](const QString& raw_path, const QString& source,
                            const QString& label, bool removable) {
        QFileInfo fi(raw_path);
        if (!fi.exists() || !fi.isFile()) return;
        const QString full = fi.canonicalFilePath().isEmpty() ? fi.absoluteFilePath() : fi.canonicalFilePath();
        if (seen.contains(full)) return;
        seen.insert(full);

        const bool is_default = (full == default_wp) ||
                                (source == QLatin1String("system") &&
                                 fi.fileName().compare(QStringLiteral("default.webp"), Qt::CaseInsensitive) == 0);
        QVariantMap m;
        m.insert(QStringLiteral("name"), pretty_name(fi, is_default));
        m.insert(QStringLiteral("fileName"), fi.fileName());
        m.insert(QStringLiteral("path"), full);
        m.insert(QStringLiteral("url"), QUrl::fromLocalFile(full).toString());
        m.insert(QStringLiteral("source"), source);
        m.insert(QStringLiteral("sourceLabel"), label);
        m.insert(QStringLiteral("removable"), removable);
        m.insert(QStringLiteral("isDefault"), is_default);
        wallpapers_.append(m);
    };

    for (const auto& spec : sources) {
        if (spec.dir.isEmpty()) continue;
        QDir d(spec.dir);
        if (!d.exists()) continue;
        const QStringList files = d.entryList(filters, QDir::Files | QDir::Readable, spec.sort);
        int added = 0;
        for (const QString& fname : files) {
            if (added >= spec.limit) break;
            append_entry(d.absoluteFilePath(fname), spec.source, spec.label, spec.removable);
            ++added;
        }
    }

    // Ensure any custom active desktop/lock wallpaper outside the scanned folders stays visible.
    const QString cur_desk = wallpaperPath();
    if (!cur_desk.isEmpty() && QFileInfo::exists(cur_desk)) {
        append_entry(cur_desk, QStringLiteral("imported"), QStringLiteral("Custom"), false);
    }
    const QString cur_lock = lockWallpaperPath();
    if (!cur_lock.isEmpty() && QFileInfo::exists(cur_lock)) {
        append_entry(cur_lock, QStringLiteral("imported"), QStringLiteral("Custom"), false);
    }
}

void SettingsController::refreshWallpapers() {
    // Defer indexing personal photos until Appearance is actually opened.
    if (!watching_wallpapers_) {
        watching_wallpapers_ = true;
        setupWallpaperWatchers();
    }
    probeWallpapers();
    emit wallpapersChanged();
}

void SettingsController::probeCompatRuntimes() {
    compat_runtimes_.clear();
    auto add_probe = [this](const QString& name, const QString& kind,
                            const QString& bin_name, const QString& desc) {
        const bool found = !QStandardPaths::findExecutable(bin_name).isEmpty();
        QVariantMap m;
        m.insert(QStringLiteral("name"), name);
        m.insert(QStringLiteral("kind"), kind);
        m.insert(QStringLiteral("available"), found);
        m.insert(QStringLiteral("status"), found ? QStringLiteral("Installed") : QStringLiteral("Not installed"));
        m.insert(QStringLiteral("description"), desc);
        compat_runtimes_.append(m);
    };

    add_probe(QStringLiteral("Linux Flatpak"), QStringLiteral("Linux"),
              QStringLiteral("flatpak"), QStringLiteral("Sandboxed Linux desktop apps"));
    const auto wine_rt = finn::compat::probe_wine_runtime();
    {
        QVariantMap m;
        m.insert(QStringLiteral("name"), QStringLiteral("Windows (Wine / finn-win)"));
        m.insert(QStringLiteral("kind"), QStringLiteral("Windows"));
        m.insert(QStringLiteral("available"), wine_rt.ready);
        m.insert(QStringLiteral("status"), wine_rt.ready ? QStringLiteral("Installed") : QStringLiteral("Not installed"));
        m.insert(QStringLiteral("description"), QString::fromStdString(wine_rt.summary));
        compat_runtimes_.append(m);
    }
    add_probe(QStringLiteral("Finn Android Runtime"), QStringLiteral("Android"),
              QStringLiteral("finn-android"), QStringLiteral("Native APK / DEX application runner"));
    add_probe(QStringLiteral("Finn Darwin Runtime"), QStringLiteral("macOS"),
              QStringLiteral("finn-darwin"), QStringLiteral("Mach-O / SwiftUI / AppKit compatibility layer"));
    add_probe(QStringLiteral("Finn OpenHarmony Runtime"), QStringLiteral("HarmonyOS"),
              QStringLiteral("finn-ohos"), QStringLiteral("HAP / ArkUI bytecode compatibility layer"));
}

void SettingsController::loadPersistedSettings() {
    auto& tm = finn::ui::FinnThemeManager::instance();
    alert_sound_ = tm.alertSound();
    alert_volume_ = std::clamp(static_cast<double>(tm.alertVolume()) / 100.0, 0.0, 1.0);
    startup_sound_ = tm.startupSound();
    ui_sounds_ = tm.uiSounds();
    volume_feedback_ = tm.volumeFeedback();

    const auto merged = finn::sys::load_merged_settings();
    pointer_speed_ = finn::input::clamp_pointer_speed(merged.pointer_speed);
    finger_speed_ = finn::input::clamp_pointer_speed(merged.finger_speed);
    trackpad_speed_ = finn::input::clamp_pointer_speed(merged.trackpad_speed);
    scroll_speed_ = finn::input::clamp_scroll_speed(merged.scroll_speed);
    natural_scroll_ = merged.natural_scroll;
    auto_lock_minutes_ = merged.auto_lock_minutes;
    kb_layout_ = merged.kb_layout.empty()
                     ? QStringLiteral("us")
                     : QString::fromStdString(merged.kb_layout).trimmed().toLower();
    kb_variant_ = QString::fromStdString(merged.kb_variant).trimmed().toLower();

    const auto detected_locale = finn::sys::configured_locale();
    QString detected = QString::fromStdString(detected_locale);
    if (detected.isEmpty() || detected == QLatin1String("C") || detected == QLatin1String("POSIX")) {
        detected = QStringLiteral("en_US.UTF-8");
    }
    system_locale_ = detected;
}

QVariantList SettingsController::availableLanguages() const {
    struct LangEntry {
        const char* code;
        const char* name;
        const char* native_name;
    };
    static constexpr LangEntry kLangs[] = {
        {"en_US.UTF-8", "English (United States)", "English (US)"},
        {"en_GB.UTF-8", "English (United Kingdom)", "English (UK)"},
        {"es_ES.UTF-8", "Spanish", "Español"},
        {"fr_FR.UTF-8", "French", "Français"},
        {"de_DE.UTF-8", "German", "Deutsch"},
        {"it_IT.UTF-8", "Italian", "Italiano"},
        {"pt_BR.UTF-8", "Portuguese (Brazil)", "Português (Brasil)"},
        {"pt_PT.UTF-8", "Portuguese (Portugal)", "Português"},
        {"nl_NL.UTF-8", "Dutch", "Nederlands"},
        {"sv_SE.UTF-8", "Swedish", "Svenska"},
        {"nb_NO.UTF-8", "Norwegian", "Norsk"},
        {"da_DK.UTF-8", "Danish", "Dansk"},
        {"fi_FI.UTF-8", "Finnish", "Suomi"},
        {"pl_PL.UTF-8", "Polish", "Polski"},
        {"tr_TR.UTF-8", "Turkish", "Türkçe"},
        {"ru_RU.UTF-8", "Russian", "Русский"},
        {"uk_UA.UTF-8", "Ukrainian", "Українська"},
        {"ar_SA.UTF-8", "Arabic", "العربية"},
        {"hi_IN.UTF-8", "Hindi", "हिन्दी"},
        {"ja_JP.UTF-8", "Japanese", "日本語"},
        {"ko_KR.UTF-8", "Korean", "한국어"},
        {"zh_CN.UTF-8", "Chinese (Simplified)", "简体中文"},
    };
    QVariantList out;
    for (const auto& l : kLangs) {
        QVariantMap m;
        m.insert(QStringLiteral("code"), QString::fromLatin1(l.code));
        m.insert(QStringLiteral("name"), QString::fromUtf8(l.name));
        m.insert(QStringLiteral("nativeName"), QString::fromUtf8(l.native_name));
        out.append(m);
    }
    return out;
}

QString SettingsController::systemLanguageLabel() const {
    const QVariantList langs = availableLanguages();
    for (const QVariant& v : langs) {
        const QVariantMap m = v.toMap();
        if (m.value(QStringLiteral("code")).toString().compare(system_locale_, Qt::CaseInsensitive) == 0) {
            return m.value(QStringLiteral("name")).toString();
        }
    }
    return system_locale_;
}

void SettingsController::setSystemLanguage(const QString& localeCode) {
    const QString cleaned = localeCode.trimmed();
    if (cleaned.isEmpty() || cleaned == system_locale_) return;
    // Reject anything outside standard locale characters (letters, digits, _, -, .)
    static const QRegularExpression kLocaleRe(QStringLiteral("^[A-Za-z0-9_.@-]{2,32}$"));
    if (!kLocaleRe.match(cleaned).hasMatch()) return;

    const QString path = QDir::home().filePath(QString::fromLatin1(finn::kUserLocaleRel));
    QDir().mkpath(QFileInfo(path).absolutePath());
    QSaveFile file(path);
    const QByteArray contents = ("LANG=" + cleaned + "\nLC_ALL=" + cleaned + "\n").toUtf8();
    if (!file.open(QIODevice::WriteOnly) || file.write(contents) != contents.size() || !file.commit()) {
        emit toastRequested(QCoreApplication::translate("FinnOS", "Could not save the language preference"),
                            QStringLiteral("error"));
        return;
    }

    // Best-effort system-wide localectl update (non-blocking, no interactive auth prompt)
    const QString localectl = QStandardPaths::findExecutable(QStringLiteral("localectl"));
    if (!localectl.isEmpty()) {
        QProcess::startDetached(localectl,
                                {QStringLiteral("--no-ask-password"),
                                 QStringLiteral("set-locale"),
                                 QStringLiteral("LANG=") + cleaned});
    }

}

void SettingsController::refreshLanguage() {
    const QString previous = system_locale_;
    system_locale_ = QString::fromStdString(finn::sys::configured_locale());
    probeHardwareStatic();
    if (!update_checking_ && !update_applying_) probeUpdateStatus();
    emit localeDetailsChanged();
    emit hardwareChanged();
    emit displayChanged();
    emit languageChanged();
    if (system_locale_ != previous) {
        emit toastRequested(QCoreApplication::translate("FinnOS", "Language set to %1")
                                .arg(systemLanguageLabel()), QStringLiteral("success"));
    }
}

QVariantList SettingsController::availableKeyboardLayouts() const {
    struct KbEntry {
        const char* code;
        const char* name;
        const char* sample;
    };
    static constexpr KbEntry kLayouts[] = {
        {"us", "English (US)", "QWERTY"},
        {"gb", "English (UK)", "QWERTY (£)"},
        {"de", "German", "QWERTZ"},
        {"fr", "French", "AZERTY"},
        {"es", "Spanish", "QWERTY (Ñ)"},
        {"it", "Italian", "QWERTY"},
        {"pt", "Portuguese", "QWERTY"},
        {"br", "Portuguese (Brazil)", "ABNT2"},
        {"nl", "Dutch", "QWERTY"},
        {"se", "Swedish", "QWERTY (ÅÄÖ)"},
        {"no", "Norwegian", "QWERTY (ÆØÅ)"},
        {"dk", "Danish", "QWERTY (ÆØÅ)"},
        {"fi", "Finnish", "QWERTY (ÄÖ)"},
        {"ch", "Swiss", "QWERTZ"},
        {"ca", "Canadian", "QWERTY"},
        {"pl", "Polish", "QWERTY"},
        {"tr", "Turkish", "QWERTY"},
        {"ru", "Russian", "ЙЦУКЕН"},
        {"ua", "Ukrainian", "ЙЦУКЕН"},
        {"gr", "Greek", "Ελληνικά"},
        {"ar", "Arabic", "العربية"},
        {"il", "Hebrew", "עברית"},
        {"in", "Indian", "InScript"},
        {"jp", "Japanese", "JIS"},
        {"kr", "Korean", "2-Bulsik"},
    };
    QVariantList out;
    for (const auto& k : kLayouts) {
        QVariantMap m;
        m.insert(QStringLiteral("code"), QString::fromLatin1(k.code));
        m.insert(QStringLiteral("name"), QString::fromUtf8(k.name));
        m.insert(QStringLiteral("sample"), QString::fromUtf8(k.sample));
        out.append(m);
    }
    return out;
}

QVariantList SettingsController::availableKeyboardVariants() const {
    struct VarEntry {
        const char* code;
        const char* name;
    };
    static constexpr VarEntry kVariants[] = {
        {"", "Standard"},
        {"intl", "International (dead keys)"},
        {"dvorak", "Dvorak"},
        {"colemak", "Colemak"},
        {"nodeadkeys", "No dead keys"},
        {"mac", "Macintosh"},
    };
    QVariantList out;
    for (const auto& v : kVariants) {
        QVariantMap m;
        m.insert(QStringLiteral("code"), QString::fromLatin1(v.code));
        m.insert(QStringLiteral("name"), QString::fromUtf8(v.name));
        out.append(m);
    }
    return out;
}

QString SettingsController::keyboardLayoutLabel() const {
    QString base = kb_layout_.toUpper();
    const QVariantList layouts = availableKeyboardLayouts();
    for (const QVariant& v : layouts) {
        const QVariantMap m = v.toMap();
        if (m.value(QStringLiteral("code")).toString() == kb_layout_) {
            base = m.value(QStringLiteral("name")).toString();
            break;
        }
    }
    if (!kb_variant_.isEmpty()) {
        const QVariantList vars = availableKeyboardVariants();
        for (const QVariant& v : vars) {
            const QVariantMap m = v.toMap();
            if (m.value(QStringLiteral("code")).toString() == kb_variant_) {
                return base + QStringLiteral(" — ") + m.value(QStringLiteral("name")).toString();
            }
        }
        return base + QStringLiteral(" (") + kb_variant_ + QLatin1Char(')');
    }
    return base;
}

void SettingsController::setKeyboardLayout(const QString& layout, const QString& variant) {
    const QString clean_layout = layout.trimmed().toLower();
    const QString clean_variant = variant.trimmed().toLower();
    if (clean_layout.isEmpty()) return;
    static const QRegularExpression kKbRe(QStringLiteral("^[a-z0-9_-]{1,24}$"));
    if (!kKbRe.match(clean_layout).hasMatch()) return;
    if (!clean_variant.isEmpty() && !kKbRe.match(clean_variant).hasMatch()) return;

    if (!finn::ui::FinnThemeManager::instance().setKeyboardLayout(clean_layout, clean_variant)) {
        emit toastRequested(QStringLiteral("Failed to save keyboard layout"),
                            QStringLiteral("error"));
        return;
    }

    kb_layout_ = clean_layout;
    kb_variant_ = clean_variant;

    // Best-effort system-wide XKB keymap sync via localectl (non-blocking).
    const QString localectl = QStandardPaths::findExecutable(QStringLiteral("localectl"));
    if (!localectl.isEmpty()) {
        QProcess::startDetached(localectl,
                                {QStringLiteral("--no-ask-password"),
                                 QStringLiteral("set-x11-keymap"),
                                 clean_layout, QString(), clean_variant});
    }

    emit keyboardChanged();
    emit toastRequested(
        QStringLiteral("Keyboard layout set to %1").arg(keyboardLayoutLabel()),
        QStringLiteral("success"));
}

QVariantList SettingsController::networkInterfaces() const {
    QVariantList out;
    const auto ifaces = QNetworkInterface::allInterfaces();
    for (const QNetworkInterface& iface : ifaces) {
        if (!iface.isValid()) continue;
        if (iface.flags().testFlag(QNetworkInterface::IsLoopBack)) continue;
        const QString name = iface.name();
        if (name.startsWith(QLatin1String("lo"))) continue;

        const bool up = iface.flags().testFlag(QNetworkInterface::IsUp);
        const bool running = iface.flags().testFlag(QNetworkInterface::IsRunning);
        QString ipv4;
        QString ipv6;
        for (const QNetworkAddressEntry& entry : iface.addressEntries()) {
            const QHostAddress addr = entry.ip();
            if (addr.isLoopback()) continue;
            if (addr.protocol() == QAbstractSocket::IPv4Protocol && ipv4.isEmpty()) {
                ipv4 = addr.toString();
            } else if (addr.protocol() == QAbstractSocket::IPv6Protocol && !addr.isLinkLocal()
                       && ipv6.isEmpty()) {
                ipv6 = addr.toString();
            }
        }

        QString kind = QStringLiteral("Network");
        switch (iface.type()) {
            case QNetworkInterface::Ethernet: kind = QStringLiteral("Ethernet"); break;
            case QNetworkInterface::Wifi:     kind = QStringLiteral("Wi-Fi"); break;
            case QNetworkInterface::Virtual:  kind = QStringLiteral("Virtual"); break;
            default:
                if (name.startsWith(QLatin1String("wl"))) kind = QStringLiteral("Wi-Fi");
                else if (name.startsWith(QLatin1String("en")) || name.startsWith(QLatin1String("eth")))
                    kind = QStringLiteral("Ethernet");
                break;
        }

        QString speed;
        const QString speed_raw = read_first_line(
            QStringLiteral("/sys/class/net/%1/speed").arg(name));
        bool ok_spd = false;
        const int mbps = speed_raw.toInt(&ok_spd);
        if (ok_spd && mbps > 0) {
            speed = mbps >= 1000
                        ? QStringLiteral("%1 Gb/s").arg(mbps / 1000.0, 0, 'f', (mbps % 1000) == 0 ? 0 : 1)
                        : QStringLiteral("%1 Mb/s").arg(mbps);
        }

        const bool connected = up && running && (!ipv4.isEmpty() || !ipv6.isEmpty());
        QString state;
        if (!up) state = QStringLiteral("Down");
        else if (!running) state = kind == QLatin1String("Wi-Fi")
            ? QStringLiteral("Connecting") : QStringLiteral("No cable");
        else if (connected) state = QStringLiteral("Connected");
        else state = QStringLiteral("Link up");
        QVariantMap m;
        m.insert(QStringLiteral("name"), name);
        m.insert(QStringLiteral("type"), kind);
        m.insert(QStringLiteral("connected"), connected);
        m.insert(QStringLiteral("up"), up && running);
        m.insert(QStringLiteral("state"), state);
        m.insert(QStringLiteral("ipv4"), ipv4);
        m.insert(QStringLiteral("ipv6"), ipv6);
        m.insert(QStringLiteral("mac"), iface.hardwareAddress());
        m.insert(QStringLiteral("speed"), speed);
        m.insert(QStringLiteral("wifi"), kind == QLatin1String("Wi-Fi"));
        bool managed = true;
        for (const QVariant& v : wifi_devices_) {
            const QVariantMap w = v.toMap();
            if (w.value(QStringLiteral("device")).toString() == name) {
                managed = w.value(QStringLiteral("managed")).toBool();
                break;
            }
        }
        m.insert(QStringLiteral("managed"), managed);
        out.append(m);
    }
    return out;
}

QString SettingsController::batteryState() const {
    return QCoreApplication::translate("FinnOS", services_.battery().state.c_str());
}

QString SettingsController::batteryText() const {
    return batteryAvailable()
        ? QCoreApplication::translate("FinnOS", "%1% · %2").arg(batteryPercent()).arg(batteryState())
        : batteryState();
}

QString SettingsController::wifiSsid() const {
    const auto& n = services_.network();
    if (!n.wifi_hardware) return QCoreApplication::translate("FinnOS", "No Wi-Fi hardware detected");
    if (!n.wifi_enabled) return QCoreApplication::translate("FinnOS", "Off");
    if (!n.active_wifi_ssid.isEmpty()) return n.active_wifi_ssid;
    return QCoreApplication::translate("FinnOS", "Not connected");
}

QVariantList SettingsController::wifiNetworks() const {
    QVariantList out;
    for (const auto& ap : services_.network().networks) {
        QVariantMap m;
        m.insert(QStringLiteral("ssid"), ap.ssid);
        m.insert(QStringLiteral("strength"), ap.signal);
        m.insert(QStringLiteral("secured"), ap.secured);
        m.insert(QStringLiteral("active"), ap.active);
        out.append(m);
    }
    return out;
}

QString SettingsController::bluetoothSubtitle() const {
    const auto& bt = services_.bluetooth();
    if (!bt.available) return QCoreApplication::translate("FinnOS", "No Bluetooth adapter detected");
    if (!bt.powered) return QCoreApplication::translate("FinnOS", "Off");
    if (!bt.controller_name.isEmpty()) return bt.controller_name;
    return QCoreApplication::translate("FinnOS", "On");
}

QVariantList SettingsController::bluetoothDevices() const {
    QVariantList out;
    for (const auto& dev : services_.bluetooth().devices) {
        QVariantMap m;
        m.insert(QStringLiteral("address"), dev.address);
        m.insert(QStringLiteral("name"), dev.name);
        m.insert(QStringLiteral("connected"), dev.connected);
        m.insert(QStringLiteral("paired"), dev.paired);
        out.append(m);
    }
    return out;
}

QString SettingsController::volumeIcon() const {
    const auto& a = services_.audio();
    if (!a.available || a.muted || a.volume_percent <= 0) {
        return QStringLiteral("volume-mute");
    }
    if (a.volume_percent < 34) return QStringLiteral("volume-min");
    if (a.volume_percent < 67) return QStringLiteral("volume-02");
    return QStringLiteral("volume-max");
}

void SettingsController::checkSpeakerGuard() {
    auto query = QDBusMessage::createMethodCall(QStringLiteral("org.freedesktop.systemd1"),
        QStringLiteral("/org/freedesktop/systemd1/unit/speakerguardd_2eservice"),
        QStringLiteral("org.freedesktop.DBus.Properties"), QStringLiteral("Get"));
    query << QStringLiteral("org.freedesktop.systemd1.Unit") << QStringLiteral("ActiveState");
    auto* watcher = new QDBusPendingCallWatcher(QDBusConnection::systemBus().asyncCall(query, 2000), this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this, [this, watcher] {
        const auto reply = watcher->reply();
        watcher->deleteLater();
        const bool unverified = reply.type() != QDBusMessage::ReplyMessage ||
            reply.arguments().value(0).value<QDBusVariant>().variant().toString() != QStringLiteral("active");
        if (unverified == speaker_guard_unverified_) return;
        speaker_guard_unverified_ = unverified;
        emit hardwareChanged();
    });
}

QString SettingsController::audioDeviceName() const {
    const auto& a = services_.audio();
    if (!a.available) {
        if (!a.sinks.isEmpty()) return tr("Select an output");
        return a.backend == finn::sys::AudioBackend::None
            ? QCoreApplication::translate("FinnOS", "Audio service unavailable")
            : QCoreApplication::translate("FinnOS", "No audio output detected");
    }
    return a.sink_name.isEmpty()
        ? QCoreApplication::translate("FinnOS", "Default Output") : a.sink_name;
}

QVariantList SettingsController::audioSinks() const {
    QVariantList out;
    for (const auto& s : services_.audio().sinks) {
        QVariantMap m;
        m.insert(QStringLiteral("id"), s.id);
        m.insert(QStringLiteral("name"), s.name);
        m.insert(QStringLiteral("isDefault"), s.is_default);
        out.append(m);
    }
    return out;
}

QString SettingsController::batteryIcon() const {
    const auto& b = services_.battery();
    if (!b.available) return QStringLiteral("plug");
    if (b.charging) return QStringLiteral("battery-charging");
    if (b.capacity_percent <= 15) return QStringLiteral("battery-empty");
    if (b.capacity_percent <= 35) return QStringLiteral("battery-low");
    if (b.capacity_percent <= 75) return QStringLiteral("battery-medium");
    return QStringLiteral("battery-full");
}

QString SettingsController::networkIcon() const {
    const auto& n = services_.network();
    if (n.wifi_hardware && n.wifi_enabled && !n.active_wifi_ssid.isEmpty()) {
        return QStringLiteral("wifi");
    }
    if (n.wired_connected) return QStringLiteral("ethernet");
    if (n.wifi_hardware && n.wifi_enabled) return QStringLiteral("wifi");
    return QStringLiteral("wifi-off");
}

QStringList SettingsController::alertSoundChoices() const {
    return {
        QStringLiteral("Default"),
        QStringLiteral("Crystal"),
        QStringLiteral("Glass"),
        QStringLiteral("Pulse"),
        QStringLiteral("Subtle"),
    };
}

void SettingsController::setAlertSound(const QString& sound) {
    if (sound == alert_sound_) return;
    alert_sound_ = sound;
    finn::ui::FinnThemeManager::instance().setAlertSound(sound);
    emit soundChanged();
}

void SettingsController::setAlertVolume(double v) {
    const double clamped = std::clamp(v, 0.0, 1.0);
    if (std::abs(clamped - alert_volume_) < 0.002) return;
    alert_volume_ = clamped;
    finn::ui::FinnThemeManager::instance().setAlertVolume(qRound(clamped * 100.0));
    emit soundChanged();
}

void SettingsController::setStartupSound(bool on) {
    if (on == startup_sound_) return;
    startup_sound_ = on;
    finn::ui::FinnThemeManager::instance().setStartupSound(on);
    emit soundChanged();
}

void SettingsController::setUiSounds(bool on) {
    if (on == ui_sounds_) return;
    ui_sounds_ = on;
    finn::ui::FinnThemeManager::instance().setUiSounds(on);
    emit soundChanged();
}

void SettingsController::setVolumeFeedback(bool on) {
    if (on == volume_feedback_) return;
    volume_feedback_ = on;
    finn::ui::FinnThemeManager::instance().setVolumeFeedback(on);
    emit soundChanged();
}

void SettingsController::setPointerSpeed(double v) {
    const double clamped = finn::input::clamp_pointer_speed(v);
    if (std::abs(clamped - pointer_speed_) < 0.005) return;
    pointer_speed_ = clamped;
    schedulePointerPersist();
    emit pointerSettingsChanged();
}

void SettingsController::setFingerSpeed(double v) {
    const double clamped = finn::input::clamp_pointer_speed(v);
    if (std::abs(clamped - finger_speed_) < 0.005) return;
    finger_speed_ = clamped;
    schedulePointerPersist();
    emit pointerSettingsChanged();
}

void SettingsController::setTrackpadSpeed(double v) {
    const double clamped = finn::input::clamp_pointer_speed(v);
    if (std::abs(clamped - trackpad_speed_) < 0.005) return;
    trackpad_speed_ = clamped;
    schedulePointerPersist();
    emit pointerSettingsChanged();
}

void SettingsController::setScrollSpeed(double v) {
    const double clamped = finn::input::clamp_scroll_speed(v);
    if (std::abs(clamped - scroll_speed_) < 0.005) return;
    scroll_speed_ = clamped;
    schedulePointerPersist();
    emit pointerSettingsChanged();
}

void SettingsController::schedulePointerPersist() {
    // Persist on the trailing edge: a drag fires one setter call per
    // pointer-move, and each save rewrites the settings file twice with
    // watcher notifications in every process.
    if (!pointer_persist_connected_) {
        pointer_persist_connected_ = true;
        connect(&pointer_persist_timer_, &QTimer::timeout, this, [this]() {
            auto& theme = finn::ui::FinnThemeManager::instance();
            // Saving emits themeChanged synchronously. Snapshot the whole drag first.
            const double mouse = pointer_speed_, pad = trackpad_speed_;
            const double wheel = scroll_speed_, fingers = finger_speed_;
            if (mouse != theme.pointerSpeed()) theme.setPointerSpeed(mouse);
            if (pad != theme.trackpadSpeed()) theme.setTrackpadSpeed(pad);
            if (wheel != theme.scrollSpeed()) theme.setScrollSpeed(wheel);
            if (fingers != theme.fingerSpeed()) theme.setFingerSpeed(fingers);
        });
    }
    pointer_persist_timer_.setSingleShot(true);
    pointer_persist_timer_.setInterval(120);
    pointer_persist_timer_.start();
}

bool SettingsController::tapToClick() const {
    return finn::ui::FinnThemeManager::instance().settings().tap_to_click;
}

void SettingsController::setTapToClick(bool enabled) {
    if (!finn::ui::FinnThemeManager::instance().setTapToClick(enabled)) emit pointerSettingsChanged();
}

QVariantMap SettingsController::displaySchedule() const {
    const auto& theme = finn::ui::FinnThemeManager::instance();
    const auto& s = theme.settings();
    return {{QStringLiteral("eye"), theme.eyeCareActive()},
            {QStringLiteral("eyeSchedule"), s.eye_schedule},
            {QStringLiteral("eyeStart"), s.eye_start}, {QStringLiteral("eyeEnd"), s.eye_end},
            {QStringLiteral("darkSchedule"), s.dark_schedule},
            {QStringLiteral("darkStart"), s.dark_start}, {QStringLiteral("darkEnd"), s.dark_end}};
}

bool SettingsController::setSchedule(bool eye, bool manual, bool scheduled, int start, int end) {
    return finn::ui::FinnThemeManager::instance().setDisplaySchedule(eye, manual, scheduled, start, end);
}

void SettingsController::setNaturalScroll(bool on) {
    if (on == natural_scroll_) return;
    natural_scroll_ = on;
    finn::ui::FinnThemeManager::instance().setNaturalScroll(on);
    emit pointerSettingsChanged();
}

void SettingsController::setAutoLockMinutes(int minutes) {
    const int clamped = std::clamp(minutes, 0, 120);
    if (clamped == auto_lock_minutes_) return;
    auto_lock_minutes_ = clamped;
    auto merged = finn::sys::load_merged_settings();
    merged.auto_lock_minutes = clamped;
    finn::sys::save_settings(merged);
    emit securityChanged();
}

QString SettingsController::wallpaperPath() const {
    return finn::ui::FinnThemeManager::instance().wallpaperPath();
}

QString SettingsController::lockWallpaperPath() const {
    return finn::ui::FinnThemeManager::instance().lockWallpaperPath();
}

QString SettingsController::effectiveWallpaperPath() const {
    const QString cur = wallpaperPath();
    if (!cur.isEmpty() && QFileInfo::exists(cur)) {
        const QString canon = QFileInfo(cur).canonicalFilePath();
        return canon.isEmpty() ? cur : canon;
    }
    return defaultWallpaperPath();
}

QString SettingsController::effectiveLockWallpaperPath() const {
    const QString cur = lockWallpaperPath();
    if (!cur.isEmpty() && QFileInfo::exists(cur)) {
        const QString canon = QFileInfo(cur).canonicalFilePath();
        return canon.isEmpty() ? cur : canon;
    }
    return effectiveWallpaperPath();
}

bool SettingsController::lockMatchesDesktop() const {
    const QString cur = lockWallpaperPath();
    if (cur.isEmpty() || !QFileInfo::exists(cur)) return true;
    return effectiveLockWallpaperPath() == effectiveWallpaperPath();
}

void SettingsController::refreshHardware() {
    services_.refreshAll();
    probeDisplayModes();
    probeAppleWifi();
    probeNetworkDetails();
    probeWifiSaved();
    emit hardwareChanged();
}

void SettingsController::probeAppleWifi() {
    apple_wifi_present_ = false;
    apple_wifi_needs_setup_ = false;
    apple_wifi_chip_.clear();
    apple_wifi_driver_.clear();
    apple_wifi_firmware_present_ = false;
    apple_wifi_can_install_ = false;
    apple_wifi_can_install_wl_ = false;
    apple_wifi_needs_wl_ = false;
    apple_wifi_can_remove_ = false;
    apple_wifi_helper_missing_ = false;
    apple_wifi_checks_.clear();
    apple_wifi_summary_.clear();
    apple_wifi_status_.clear();

    auto t = [](const char* text) {
        return QCoreApplication::translate("FinnOS", text);
    };

    const QString model = read_first_line(QStringLiteral("/sys/class/dmi/id/product_name"));
    const QString vendor = read_first_line(QStringLiteral("/sys/class/dmi/id/sys_vendor"));
    const bool apple = vendor.contains(QLatin1String("Apple"), Qt::CaseInsensitive) ||
                       model.startsWith(QLatin1String("iMac")) ||
                       model.startsWith(QLatin1String("Mac"));
    if (!apple) return;

    const QDir pci(QStringLiteral("/sys/bus/pci/devices"));
    for (const QString& id : pci.entryList(QDir::Dirs | QDir::NoDotAndDotDot, QDir::Name)) {
        const QString dir = pci.filePath(id);
        if (read_first_line(dir + QStringLiteral("/vendor")) != QLatin1String("0x14e4")) {
            continue;
        }
        if (!read_first_line(dir + QStringLiteral("/class"))
                 .startsWith(QLatin1String("0x0280"))) {
            continue;
        }
        QString device = read_first_line(dir + QStringLiteral("/device"));
        if (device.startsWith(QLatin1String("0x"))) device = device.mid(2);
        const AppleWifiChipInfo info = apple_wifi_chip(device);
        if (info.chip.isEmpty()) continue;

        apple_wifi_present_ = true;
        apple_wifi_chip_ = info.chip;
        const QString link = QFile::symLinkTarget(dir + QStringLiteral("/driver"));
        const QString bound_driver = link.isEmpty() ? QString() : QFileInfo(link).fileName();
        // bcma-pci-bridge and ssb are the bus bridges, not a Wi-Fi driver.
        const bool bound = bound_driver == QLatin1String("b43") ||
                           bound_driver == QLatin1String("brcmsmac") ||
                           bound_driver == QLatin1String("wl");
        apple_wifi_driver_ = bound ? bound_driver : t("none");

        QString effective = apple_wifi_driver_;
        if (effective != QLatin1String("b43") && effective != QLatin1String("brcmsmac") &&
            effective != QLatin1String("wl")) {
            effective = info.driver;
        }
        apple_wifi_needs_wl_ = info.driver == QLatin1String("wl");
        apple_wifi_firmware_present_ =
            effective != QLatin1String("wl") && apple_wifi_firmware(effective);
        apple_wifi_can_install_ =
            effective == QLatin1String("b43") && !apple_wifi_firmware_present_ &&
            !QStandardPaths::findExecutable(QStringLiteral("b43-fwcutter")).isEmpty();
        // The wl installation needs the root-owned helper; the page runs it through
        // sudo, so a user copy in the Homebrew prefix is not enough.
        const QFileInfo wl_tool(QStringLiteral("/usr/local/bin/finn-apple-wifi"));
        const bool wl_tool_ok = wl_tool.isExecutable() && wl_tool.ownerId() == 0;
        // The package stays installed after the first start, so a restart of
        // Settings must not offer the install card again. The pacman local
        // database lists the package before the module is bound.
        const bool wl_installed =
            !QDir(QStringLiteral("/var/lib/pacman/local"))
                 .entryList({QStringLiteral("broadcom-wl-dkms-*")},
                            QDir::Dirs | QDir::NoDotAndDotDot)
                 .isEmpty();
        apple_wifi_can_install_wl_ =
            info.driver == QLatin1String("wl") && apple_wifi_driver_ != QLatin1String("wl") &&
            wl_tool_ok && !wl_installed;
        apple_wifi_helper_missing_ =
            info.driver == QLatin1String("wl") && apple_wifi_driver_ != QLatin1String("wl") &&
            !wl_tool_ok;
        // A remove card when the proprietary module is in use or installed but
        // not loaded yet, so a user who restarts Settings before rebooting can
        // still undo the install.
        apple_wifi_can_remove_ =
            apple_wifi_driver_ == QLatin1String("wl") ||
            (info.driver == QLatin1String("wl") && wl_installed);
        apple_wifi_needs_setup_ =
            apple_wifi_can_install_ ||
            (!bound && info.driver != QLatin1String("wl")) ||
            (effective == QLatin1String("brcmsmac") && !apple_wifi_firmware_present_) ||
            (info.driver == QLatin1String("wl") && apple_wifi_driver_ != QLatin1String("wl"));

        if (apple_wifi_driver_ == QLatin1String("wl")) {
            apple_wifi_status_ = t("The proprietary broadcom-wl driver is in use.");
        } else if (info.driver == QLatin1String("wl")) {
            if (apple_wifi_can_install_wl_) {
                apple_wifi_status_ = t("This chip needs Broadcom's proprietary broadcom-wl driver, which FinnOS does not ship. Use Ethernet or a USB Wi-Fi adapter, or install it below.");
            } else if (wl_installed) {
                apple_wifi_status_ = t("The broadcom-wl driver is installed. Restart to load it.");
            } else {
                apple_wifi_status_ = t("This chip needs Broadcom's proprietary broadcom-wl driver, which FinnOS does not ship. Use Ethernet or a USB Wi-Fi adapter, or install broadcom-wl yourself.");
            }
        } else if (info.driver == QLatin1String("brcmfmac")) {
            apple_wifi_status_ = t("The in-kernel brcmfmac driver handles this card. It needs no proprietary driver.");
        } else if (!apple_wifi_firmware_present_ && effective == QLatin1String("b43")) {
            apple_wifi_status_ = t("The b43 firmware is missing. Install it to use Wi-Fi.");
        } else if (!bound) {
            apple_wifi_status_ = t("The Wi-Fi card is present, but no driver is bound. Reboot to load it.");
        } else if (apple_wifi_firmware_present_) {
            apple_wifi_status_ = t("The driver and firmware are present.");
        } else {
            apple_wifi_status_ =
                t("The brcmsmac firmware is missing. Reinstall linux-firmware-broadcom.");
        }

        QStringList parts;
        parts << apple_wifi_chip_ << (bound ? apple_wifi_driver_ : t("no driver"));
        if (info.driver != QLatin1String("wl") && apple_wifi_driver_ != QLatin1String("wl") &&
            info.driver != QLatin1String("brcmfmac")) {
            parts << (apple_wifi_firmware_present_ ? t("firmware present") : t("firmware missing"));
        }
        apple_wifi_summary_ = parts.join(QStringLiteral(" · "));
        break;
    }

    if (!apple_wifi_present_) {
        apple_wifi_status_ = t("No Apple Broadcom Wi-Fi card was found.");
    }
    probeAppleWifiChecks();
}

void SettingsController::startAppleWifiInstall(const QString& subcommand, bool wl,
                                               const QString& unavailable,
                                               const QString& starting,
                                               const QString& start_error,
                                               const QString& adminPassword) {
    if (apple_wifi_installing_) return;
    if (wl ? !apple_wifi_can_install_wl_ : !apple_wifi_can_install_) {
        apple_wifi_install_message_ = unavailable;
        emit hardwareChanged();
        return;
    }
    apple_wifi_install_wl_ = wl;
    runAppleWifiHelper(subcommand, true, false, starting, start_error, adminPassword);
}

void SettingsController::runAppleWifiHelper(const QString& subcommand, bool with_license,
                                            bool removing, const QString& starting,
                                            const QString& start_error,
                                            const QString& adminPassword) {
    auto t = [](const char* text) {
        return QCoreApplication::translate("FinnOS", text);
    };
    auto fail = [this, &t](const char* text) {
        apple_wifi_installing_ = false;
        apple_wifi_removing_ = false;
        apple_wifi_install_wl_ = false;
        apple_wifi_install_message_ = t(text);
        emit hardwareChanged();
    };
    if (sudo_password_required_ && adminPassword.isEmpty()) {
        fail("Enter the administrator password.");
        return;
    }
    // Absolute, root-owned paths: the session PATH starts with the
    // user-owned Homebrew prefix, and a fake helper there must never receive
    // the administrator password.
    const QString tool = QStringLiteral("/usr/local/bin/finn-apple-wifi");
    const QFileInfo tool_info(tool);
    if (!tool_info.isExecutable() || tool_info.ownerId() != 0) {
        fail("finn-apple-wifi is not installed.");
        return;
    }
    const QString sudo = QStringLiteral("/usr/bin/sudo");
    const QFileInfo sudo_info(sudo);
    if (!sudo_info.isExecutable() || sudo_info.ownerId() != 0) {
        fail("sudo is not available on this system.");
        return;
    }

    QStringList args;
    if (sudo_password_required_) {
        args << QStringLiteral("-S") << QStringLiteral("-p") << QString();
    } else {
        args << QStringLiteral("-n");
    }
    args << tool << subcommand;
    if (with_license) args << QStringLiteral("--accept-license");

    apple_wifi_subcommand_ = subcommand;
    apple_wifi_installing_ = true;
    apple_wifi_removing_ = removing;
    apple_wifi_install_message_ = starting;
    apple_wifi_install_progress_.clear();
    apple_wifi_progress_lines_.clear();
    apple_wifi_progress_buffer_.clear();
    apple_wifi_output_.clear();
    apple_wifi_install_seconds_ = 0;
    apple_wifi_install_elapsed_ = QStringLiteral("0:00");
    emit appleWifiProgressChanged();
    emit hardwareChanged();
    apple_wifi_process_.setProcessChannelMode(QProcess::SeparateChannels);
    apple_wifi_process_.start(sudo, args);
    if (!apple_wifi_process_.waitForStarted(5000)) {
        apple_wifi_installing_ = false;
        apple_wifi_removing_ = false;
        apple_wifi_install_wl_ = false;
        apple_wifi_install_message_ = start_error;
        emit hardwareChanged();
        emit appleWifiInstallFinished(false, apple_wifi_install_message_);
        return;
    }
    if (sudo_password_required_) {
        apple_wifi_process_.write(adminPassword.toUtf8() + '\n');
        apple_wifi_process_.closeWriteChannel();
    }
    apple_wifi_timer_.start();
}

void SettingsController::installAppleWifiFirmware(const QString& adminPassword) {
    startAppleWifiInstall(
        QStringLiteral("install-b43"), false,
        QCoreApplication::translate("FinnOS", "No b43 firmware install is available for this card."),
        QCoreApplication::translate("FinnOS", "Installing the b43 firmware…"),
        QCoreApplication::translate("FinnOS", "Could not start the firmware installer."),
        adminPassword);
}

void SettingsController::installAppleWifiWl(const QString& adminPassword) {
    startAppleWifiInstall(
        QStringLiteral("install-wl"), true,
        QCoreApplication::translate("FinnOS", "No broadcom-wl install is available for this card."),
        QCoreApplication::translate("FinnOS", "Installing broadcom-wl…"),
        QCoreApplication::translate("FinnOS", "Could not start the driver installer."),
        adminPassword);
}

void SettingsController::removeAppleWifiWl(const QString& adminPassword) {
    if (apple_wifi_installing_ || apple_wifi_removing_) return;
    if (!apple_wifi_can_remove_) {
        apple_wifi_install_message_ = QCoreApplication::translate(
            "FinnOS", "No broadcom-wl driver is in use.");
        emit hardwareChanged();
        return;
    }
    apple_wifi_install_wl_ = true;
    runAppleWifiHelper(
        QStringLiteral("remove-wl"), false, true,
        QCoreApplication::translate("FinnOS", "Removing broadcom-wl…"),
        QCoreApplication::translate("FinnOS", "Could not start the driver installer."),
        adminPassword);
}

void SettingsController::refreshAppleWifi() {
    // A fresh check starts clean: an old failure or success note must not sit
    // next to a driver state that was read a second later.
    apple_wifi_install_message_.clear();
    probeAppleWifi();
    emit hardwareChanged();
}

void SettingsController::rebootForAppleWifi() {
    services_.triggerPowerAction(QStringLiteral("reboot"));
}

// A plain-text report for a bug report: hardware, state, what the checks found.
// Nothing secret is in it; no passwords and no Wi-Fi keys.
void SettingsController::copyAppleWifiReport() {
    QStringList lines;
    lines << QStringLiteral("FinnOS Apple Wi-Fi report");
    lines << QStringLiteral("model: %1")
                 .arg(read_first_line(QStringLiteral("/sys/class/dmi/id/product_name")));
    lines << QStringLiteral("chip: %1").arg(apple_wifi_chip_);
    lines << QStringLiteral("driver: %1").arg(apple_wifi_driver_);
    lines << QStringLiteral("broadcom-wl needed: %1")
                 .arg(apple_wifi_needs_wl_ ? QStringLiteral("yes") : QStringLiteral("no"));
    const QFileInfo helper(QStringLiteral("/usr/local/bin/finn-apple-wifi"));
    lines << QStringLiteral("helper: %1")
                 .arg(helper.isExecutable() ? QStringLiteral("installed")
                                            : QStringLiteral("missing"));
    lines << QStringLiteral("kernel: %1").arg(QSysInfo::kernelVersion());
    lines << QStringLiteral("status: %1").arg(apple_wifi_status_);
    for (const QVariant& check : apple_wifi_checks_) {
        const QVariantMap map = check.toMap();
        lines << QStringLiteral("check %1: %2")
                     .arg(map.value(QStringLiteral("label")).toString(),
                          map.value(QStringLiteral("ok")).toBool()
                              ? QStringLiteral("ok")
                              : QStringLiteral("failed") +
                                    QStringLiteral(" (%1)")
                                        .arg(map.value(QStringLiteral("hint")).toString()));
    }
    if (QClipboard* clipboard = QGuiApplication::clipboard()) {
        clipboard->setText(lines.join(QLatin1Char('\n')));
    }
    emit toastRequested(
        QCoreApplication::translate("FinnOS", "Wi-Fi report copied to the clipboard"),
        QStringLiteral("success"));
}

// The visible tail: the last finished lines plus the one being written now.
void SettingsController::appendAppleWifiOutput(const QByteArray& chunk) {
    if (chunk.isEmpty()) return;
    apple_wifi_output_ += QString::fromUtf8(chunk);
    if (apple_wifi_output_.size() > 20000) {
        apple_wifi_output_ = apple_wifi_output_.right(20000);
    }

    QString text = apple_wifi_progress_buffer_ + QString::fromUtf8(chunk);
    text.replace(QLatin1Char('\r'), QLatin1Char('\n'));
    const QStringList lines = text.split(QLatin1Char('\n'));
    apple_wifi_progress_buffer_ = lines.last();
    for (int i = 0; i + 1 < lines.size(); ++i) {
        QString line = lines.at(i).trimmed();
        if (line.isEmpty()) continue;
        if (line.size() > 100) line = line.left(99) + QStringLiteral("…");
        if (!apple_wifi_progress_lines_.isEmpty() &&
            apple_wifi_progress_lines_.last() == line) {
            continue;
        }
        apple_wifi_progress_lines_ << line;
        while (apple_wifi_progress_lines_.size() > 3) apple_wifi_progress_lines_.removeFirst();
    }

    QStringList shown = apple_wifi_progress_lines_;
    const QString partial = apple_wifi_progress_buffer_.trimmed();
    if (!partial.isEmpty()) {
        shown << (partial.size() > 100 ? QStringLiteral("…") + partial.right(99) : partial);
    }
    while (shown.size() > 4) shown.removeFirst();
    const QString progress = shown.join(QLatin1Char('\n'));
    if (progress != apple_wifi_install_progress_) {
        apple_wifi_install_progress_ = progress;
        emit appleWifiProgressChanged();
    }
}

void SettingsController::probeAppleWifiChecks() {
    apple_wifi_checks_.clear();
    if (!apple_wifi_present_ || !apple_wifi_needs_wl_) return;
    auto entry = [](const QString& label, bool ok, const QString& hint) {
        QVariantMap map;
        map.insert(QStringLiteral("label"), label);
        map.insert(QStringLiteral("ok"), ok);
        map.insert(QStringLiteral("hint"), hint);
        return QVariant(map);
    };

    const QStorageInfo var(QStringLiteral("/var"));
    const bool space_ok = !var.isValid() || var.bytesAvailable() >= 1024LL * 1024 * 1024;
    apple_wifi_checks_ << entry(
        QCoreApplication::translate("FinnOS", "Disk space"), space_ok,
        space_ok ? QString()
                 : QCoreApplication::translate("FinnOS", "Less than 1 GB free in /var."));

    // A short reachability probe, off the UI thread. A missing connection
    // should show before the password is entered, not as a pacman error later.
    auto set_internet = [this](bool ok) {
        const QString label = QCoreApplication::translate("FinnOS", "Internet");
        for (int i = apple_wifi_checks_.size() - 1; i >= 0; --i) {
            if (apple_wifi_checks_.at(i).toMap().value(QStringLiteral("label")).toString() ==
                label) {
                apple_wifi_checks_.removeAt(i);
            }
        }
        QVariantMap map;
        map.insert(QStringLiteral("label"), label);
        map.insert(QStringLiteral("ok"), ok);
        map.insert(QStringLiteral("hint"),
                   ok ? QString()
                      : QCoreApplication::translate("FinnOS", "No network connection."));
        apple_wifi_checks_.prepend(QVariant(map));
        emit hardwareChanged();
    };
    const QString nmcli = QStandardPaths::findExecutable(QStringLiteral("nmcli"));
    if (nmcli.isEmpty()) {
        set_internet(false);
        return;
    }
    auto* probe = new QProcess(this);
    probe->setProcessChannelMode(QProcess::SeparateChannels);
    QProcessEnvironment env = QProcessEnvironment::systemEnvironment();
    env.insert(QStringLiteral("LC_ALL"), QStringLiteral("C"));
    probe->setProcessEnvironment(env);
    connect(probe, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [probe, set_internet](int code, QProcess::ExitStatus status) {
                const QString answer =
                    QString::fromUtf8(probe->readAllStandardOutput()).trimmed();
                probe->deleteLater();
                // NetworkManager answers full, limited, portal or none.
                set_internet(status == QProcess::ExitStatus::NormalExit && code == 0 &&
                             answer == QLatin1String("full"));
            });
    connect(probe, &QProcess::errorOccurred, this,
            [probe, set_internet](QProcess::ProcessError error) {
                if (error != QProcess::FailedToStart) return;
                probe->deleteLater();
                set_internet(false);
            });
    probe->start(nmcli, {QStringLiteral("networking"), QStringLiteral("connectivity"),
                         QStringLiteral("check")});
}

// Saved Wi-Fi connections come from NetworkManager, not from a FinnOS file:
// `nmcli connection show` lists the profiles a user created, including the
// ones made by another desktop session.
void SettingsController::probeWifiSaved() {
    if (!services_.network().nm_running) {
        if (!wifi_saved_networks_.isEmpty()) {
            wifi_saved_networks_.clear();
            emit hardwareChanged();
        }
        return;
    }
    const QString nmcli = QStandardPaths::findExecutable(QStringLiteral("nmcli"));
    if (nmcli.isEmpty()) return;
    if (wifi_saved_probe_running_) {
        wifi_saved_probe_pending_ = true;
        return;
    }

    wifi_saved_probe_running_ = true;
    wifi_saved_probe_timer_.start();
    wifi_saved_probe_.setProcessChannelMode(QProcess::SeparateChannels);
    QProcessEnvironment env = QProcessEnvironment::systemEnvironment();
    env.insert(QStringLiteral("LC_ALL"), QStringLiteral("C"));
    wifi_saved_probe_.setProcessEnvironment(env);
    // ACTIVE comes from NetworkManager, so a profile whose name differs from
    // its SSID is still marked as connected.
    wifi_saved_probe_.start(nmcli, {QStringLiteral("-t"), QStringLiteral("-f"),
                                    QStringLiteral("NAME,TYPE,AUTOCONNECT,ACTIVE"),
                                    QStringLiteral("connection"), QStringLiteral("show")});
}

void SettingsController::runWifiSavedCommand(const QStringList& nmcli_args,
                                             const QString& adminPassword,
                                             const QString& progress, bool reload_after) {
    if (wifi_saved_busy_) return;
    auto t = [](const char* text) {
        return QCoreApplication::translate("FinnOS", text);
    };
    if (sudo_password_required_ && adminPassword.isEmpty()) {
        wifi_saved_message_ = t("Enter the administrator password.");
        emit hardwareChanged();
        return;
    }
    const QString nmcli = QStandardPaths::findExecutable(QStringLiteral("nmcli"));
    if (nmcli.isEmpty()) {
        wifi_saved_message_ = t("NetworkManager is unavailable");
        emit hardwareChanged();
        return;
    }
    const QString sudo = QStringLiteral("/usr/bin/sudo");
    if (!QFileInfo(sudo).isExecutable()) {
        wifi_saved_message_ = t("sudo is not available on this system.");
        emit hardwareChanged();
        return;
    }

    QStringList args;
    if (sudo_password_required_) {
        args << QStringLiteral("-S") << QStringLiteral("-p") << QString();
    } else {
        args << QStringLiteral("-n");
    }
    args << nmcli << nmcli_args;

    wifi_saved_busy_ = true;
    wifi_saved_message_ = progress;
    emit hardwareChanged();
    wifi_saved_process_.setProcessChannelMode(QProcess::SeparateChannels);
    wifi_saved_process_.start(sudo, args);
    if (!wifi_saved_process_.waitForStarted(3000)) {
        wifi_saved_busy_ = false;
        wifi_saved_message_ = t("Could not change the saved network.");
        emit hardwareChanged();
        return;
    }
    // Only a started command can reload its profile afterwards.
    wifi_saved_reload_after_ = reload_after;
    if (sudo_password_required_) {
        wifi_saved_process_.write(adminPassword.toUtf8() + '\n');
        wifi_saved_process_.closeWriteChannel();
    }
}

void SettingsController::forgetWifi(const QString& name, const QString& adminPassword) {
    if (name.trimmed().isEmpty()) return;
    runWifiSavedCommand(
        {QStringLiteral("connection"), QStringLiteral("delete"), name}, adminPassword,
        QCoreApplication::translate("FinnOS", "Forgetting %1…").arg(name), false);
}

void SettingsController::setWifiAutoconnect(const QString& name, bool enabled,
                                            const QString& adminPassword) {
    if (name.trimmed().isEmpty()) return;
    runWifiSavedCommand(
        {QStringLiteral("connection"), QStringLiteral("modify"), name,
         QStringLiteral("connection.autoconnect"),
         enabled ? QStringLiteral("yes") : QStringLiteral("no")},
        adminPassword, QCoreApplication::translate("FinnOS", "Saving…"));
}

// Priority is a three-way choice on the page: low, normal or high. The
// profile keeps a number, so a value set by another tool maps to the nearest
// choice instead of being overwritten just by opening the page.
void SettingsController::setWifiSavedPriority(const QString& name, int priority,
                                              const QString& adminPassword) {
    if (name.trimmed().isEmpty()) return;
    const int value = priority > 0 ? 10 : (priority < 0 ? -10 : 0);
    runWifiSavedCommand(
        {QStringLiteral("connection"), QStringLiteral("modify"), name,
         QStringLiteral("connection.autoconnect-priority"), QString::number(value)},
        adminPassword, QCoreApplication::translate("FinnOS", "Saving…"));
}

void SettingsController::setWifiSavedMetered(const QString& name, const QString& metered,
                                             const QString& adminPassword) {
    if (name.trimmed().isEmpty()) return;
    const QString value = (metered == QLatin1String("yes") || metered == QLatin1String("no"))
        ? metered : QStringLiteral("unknown");
    runWifiSavedCommand(
        {QStringLiteral("connection"), QStringLiteral("modify"), name,
         QStringLiteral("connection.metered"), value},
        adminPassword, QCoreApplication::translate("FinnOS", "Saving…"));
}

void SettingsController::setWifiSavedMacMode(const QString& name, const QString& mode,
                                             const QString& adminPassword) {
    if (name.trimmed().isEmpty()) return;
    QString value = mode;
    if (value != QLatin1String("random") && value != QLatin1String("stable"))
        value = QStringLiteral("preserve");
    runWifiSavedCommand(
        {QStringLiteral("connection"), QStringLiteral("modify"), name,
         QStringLiteral("802-11-wireless.cloned-mac-address"), value},
        adminPassword, QCoreApplication::translate("FinnOS", "Saving…"));
}

void SettingsController::clearWifiJoinMessage() {
    if (wifi_join_message_.isEmpty()) return;
    wifi_join_message_.clear();
    emit hardwareChanged();
}

// Hidden SSIDs and the WPA security types are not offered by `device wifi
// connect` alone, so a root-owned helper does the nmcli work. The password
// goes to the helper through stdin, never through argv.
void SettingsController::joinWifi(const QString& ssid, const QString& password,
                                  const QString& security, const QString& username,
                                  const QString& caCertPath, bool hidden,
                                  const QString& adminPassword,
                                  const QString& eapMethod,
                                  const QString& clientCert, const QString& clientKey) {
    if (wifi_join_busy_) return;
    auto t = [](const char* text) {
        return QCoreApplication::translate("FinnOS", text);
    };
    const QString name = ssid.trimmed();
    const bool eap = security == QLatin1String("wpa-eap")
                  || security == QLatin1String("wpa3-eap");
    const bool open = security == QLatin1String("open");
    const bool owe = security == QLatin1String("owe");
    const bool noPassword = open || owe;
    const bool tls = eap && eapMethod == QLatin1String("tls");
    const QString ca = caCertPath.trimmed();
    const QString cert = clientCert.trimmed();
    const QString key = clientKey.trimmed();
    if (name.isEmpty()) {
        wifi_join_message_ = t("Enter the network name.");
        emit hardwareChanged();
        return;
    }
    if (eap && username.trimmed().isEmpty()) {
        wifi_join_message_ = t("Enter the user name for this network.");
        emit hardwareChanged();
        return;
    }
    if (!noPassword && !tls && password.isEmpty()) {
        wifi_join_message_ = t("Enter the Wi-Fi password.");
        emit hardwareChanged();
        return;
    }
    if (!ca.isEmpty() && !QFileInfo::exists(ca)) {
        wifi_join_message_ = t("The certificate file does not exist.");
        emit hardwareChanged();
        return;
    }
    if (tls && (cert.isEmpty() || key.isEmpty())) {
        wifi_join_message_ = t("Choose a client certificate and its private key.");
        emit hardwareChanged();
        return;
    }
    if (tls && (!QFileInfo::exists(cert) || !QFileInfo::exists(key))) {
        wifi_join_message_ = t("The client certificate or key does not exist.");
        emit hardwareChanged();
        return;
    }
    if (sudo_password_required_ && adminPassword.isEmpty()) {
        wifi_join_message_ = t("Enter the administrator password.");
        emit hardwareChanged();
        return;
    }
    const QString helper = QStandardPaths::findExecutable(QStringLiteral("finn-wifi-join"));
    const QFileInfo helper_info(helper);
    if (helper.isEmpty() || !helper_info.isExecutable() || helper_info.ownerId() != 0) {
        wifi_join_message_ = t("The Wi-Fi helper is missing.");
        emit hardwareChanged();
        return;
    }
    const QString sudo = QStringLiteral("/usr/bin/sudo");
    if (!QFileInfo(sudo).isExecutable()) {
        wifi_join_message_ = t("sudo is not available on this system.");
        emit hardwareChanged();
        return;
    }

    QStringList args;
    if (sudo_password_required_) {
        args << QStringLiteral("-S") << QStringLiteral("-p") << QString();
    } else {
        args << QStringLiteral("-n");
    }
    args << helper << QStringLiteral("--ssid") << name
         << QStringLiteral("--security") << security;
    if (!username.trimmed().isEmpty()) {
        args << QStringLiteral("--user") << username.trimmed();
    }
    if (!ca.isEmpty()) args << QStringLiteral("--ca") << ca;
    if (eap) args << QStringLiteral("--eap") << (tls ? QStringLiteral("tls")
                                                     : QStringLiteral("peap"));
    if (tls) args << QStringLiteral("--client-cert") << cert
                  << QStringLiteral("--client-key") << key;
    if (hidden) args << QStringLiteral("--hidden");

    wifi_join_ssid_ = name;
    wifi_join_busy_ = true;
    wifi_join_message_ = t("Joining %1…").arg(name);
    emit hardwareChanged();
    wifi_join_process_.setProcessChannelMode(QProcess::SeparateChannels);
    wifi_join_timer_.start();
    wifi_join_process_.start(sudo, args);
    if (!wifi_join_process_.waitForStarted(3000)) {
        wifi_join_busy_ = false;
        wifi_join_message_ = t("Could not start the Wi-Fi helper.");
        emit hardwareChanged();
        return;
    }
    QByteArray stdin;
    if (sudo_password_required_) stdin.append(adminPassword.toUtf8()).append('\n');
    if (!noPassword && !tls) stdin.append(password.toUtf8()).append('\n');
    wifi_join_process_.write(stdin);
    stdin.fill('\0');
    wifi_join_process_.closeWriteChannel();
}

namespace {
// A slow system bus must not stall Settings or leave an old profile editable.
template<typename Callback>
void queryNetwork(QObject* owner, const QString& binary, const QStringList& args, Callback done) {
    auto* process = new QProcess(owner);
    auto env = QProcessEnvironment::systemEnvironment();
    env.insert(QStringLiteral("LC_ALL"), QStringLiteral("C"));
    process->setProcessEnvironment(env);
    QObject::connect(process, &QProcess::errorOccurred, owner, [process, done](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart) return;
        process->deleteLater();
        done(false, QString());
    });
    QObject::connect(process, &QProcess::finished, owner, [process, done](int code, QProcess::ExitStatus status) {
        process->deleteLater();
        done(code == 0 && status == QProcess::NormalExit,
             QString::fromUtf8(process->readAllStandardOutput()));
    });
    QTimer::singleShot(5000, process, [process]() { process->kill(); });
    process->start(binary, args);
}
}

void SettingsController::networkProbeFailed(const char* message) {
    network_probe_running_ = false;
    network_details_message_ = QCoreApplication::translate("FinnOS", message);
    emit networkDetailsChanged();
}

// One multiline read gives the saved-profile page the three properties the
// list does not carry. Runs in the background, like the list probe.
void SettingsController::loadWifiSavedProfile(const QString& name) {
    wifi_saved_profile_name_ = name.trimmed();
    wifi_saved_profile_loaded_ = false;
    wifi_saved_priority_ = 0;
    wifi_saved_metered_ = QStringLiteral("unknown");
    wifi_saved_mac_mode_ = QStringLiteral("preserve");
    // A new profile starts without the previous profile's error.
    wifi_saved_message_.clear();
    emit hardwareChanged();
    if (wifi_saved_profile_name_.isEmpty()) return;
    const QString nmcli = QStandardPaths::findExecutable(QStringLiteral("nmcli"));
    if (nmcli.isEmpty()) {
        wifi_saved_message_ = QCoreApplication::translate("FinnOS", "NetworkManager is unavailable");
        emit hardwareChanged();
        return;
    }
    const QString wanted = wifi_saved_profile_name_;
    queryNetwork(this, nmcli,
                 {QStringLiteral("-t"), QStringLiteral("-e"), QStringLiteral("no"),
                  QStringLiteral("-m"), QStringLiteral("multiline"),
                  QStringLiteral("connection"), QStringLiteral("show"),
                  QStringLiteral("id"), wanted},
                 [this, wanted](bool ok, const QString& config) {
        if (wifi_saved_profile_name_ != wanted) return;
        if (!ok) {
            // Keep the page readable: the options stay disabled, but the
            // message says why instead of leaving a silent dead end.
            wifi_saved_message_ =
                QCoreApplication::translate("FinnOS", "Could not read the saved network.");
            emit hardwareChanged();
            return;
        }
        bool priority_ok = false;
        const int priority = nmcli_field(
            config, QStringLiteral("connection.autoconnect-priority")).toInt(&priority_ok);
        wifi_saved_priority_ = !priority_ok ? 0
            : (priority > 0 ? 1 : (priority < 0 ? -1 : 0));
        const QString metered = nmcli_field(config, QStringLiteral("connection.metered"));
        wifi_saved_metered_ =
            (metered == QLatin1String("yes") || metered == QLatin1String("no"))
                ? metered : QStringLiteral("unknown");
        const QString mac = nmcli_field(
            config, QStringLiteral("802-11-wireless.cloned-mac-address"));
        wifi_saved_mac_mode_ =
            (mac == QLatin1String("random") || mac == QLatin1String("stable"))
                ? mac : QStringLiteral("preserve");
        wifi_saved_profile_loaded_ = true;
        emit hardwareChanged();
    });
}

void SettingsController::refreshVpn() {
    probeVpn();
}

// Same helper the page uses; list is a plain nmcli read, so it stays cheap.
void SettingsController::probeVpn() {
    if (vpn_probe_running_) return;
    const QString helper = QStandardPaths::findExecutable(QStringLiteral("finn-vpn"));
    if (helper.isEmpty()) return;
    vpn_probe_running_ = true;
    queryNetwork(this, helper, {QStringLiteral("list")}, [this](bool ok, const QString& out) {
        vpn_probe_running_ = false;
        if (!ok) return;
        vpn_profiles_.clear();
        QString active;
        for (const QString& line : out.split(QLatin1Char('\n'), Qt::SkipEmptyParts)) {
            const QStringList fields = line.split(QLatin1Char('\t'));
            if (fields.size() < 3) continue;
            QVariantMap map;
            map.insert(QStringLiteral("name"), fields.at(0));
            map.insert(QStringLiteral("type"), fields.at(1));
            map.insert(QStringLiteral("active"), fields.at(2) == QLatin1String("yes"));
            if (fields.at(2) == QLatin1String("yes")) active = fields.at(0);
            vpn_profiles_.append(map);
        }
        if (!active.isEmpty()) {
            vpn_summary_ = QCoreApplication::translate("FinnOS", "%1 connected").arg(active);
        } else if (vpn_profiles_.isEmpty()) {
            vpn_summary_ = QCoreApplication::translate("FinnOS", "No profiles");
        } else {
            vpn_summary_ = QCoreApplication::translate("FinnOS", "%1 profiles")
                               .arg(vpn_profiles_.size());
        }
        emit hardwareChanged();
    });
}

void SettingsController::runVpnCommand(const QString& action, const QStringList& args,
                                       const QString& name, const QString& adminPassword) {
    if (vpn_busy_) return;
    auto t = [](const char* text) {
        return QCoreApplication::translate("FinnOS", text);
    };
    if (name.trimmed().isEmpty()) return;
    if (sudo_password_required_ && adminPassword.isEmpty()) {
        vpn_message_ = t("Enter the administrator password.");
        emit hardwareChanged();
        return;
    }
    const QString helper = QStandardPaths::findExecutable(QStringLiteral("finn-vpn"));
    const QFileInfo info(helper);
    if (helper.isEmpty() || !info.isExecutable() || info.ownerId() != 0) {
        vpn_message_ = t("The VPN helper is missing.");
        emit hardwareChanged();
        return;
    }
    const QString sudo = QStringLiteral("/usr/bin/sudo");
    if (!QFileInfo(sudo).isExecutable()) {
        vpn_message_ = t("sudo is not available on this system.");
        emit hardwareChanged();
        return;
    }
    QStringList full;
    if (sudo_password_required_) {
        full << QStringLiteral("-S") << QStringLiteral("-p") << QString();
    } else {
        full << QStringLiteral("-n");
    }
    full << helper << args;

    vpn_action_ = action;
    vpn_busy_ = true;
    vpn_message_ = action == QLatin1String("up")
        ? t("Connecting…")
        : (action == QLatin1String("down") ? t("Disconnecting…") : t("Importing…"));
    emit hardwareChanged();
    vpn_process_.setProcessChannelMode(QProcess::SeparateChannels);
    vpn_process_.start(sudo, full);
    if (!vpn_process_.waitForStarted(3000)) {
        vpn_busy_ = false;
        vpn_message_ = t("Could not start the VPN helper.");
        emit hardwareChanged();
        return;
    }
    vpn_timer_.start();
    if (sudo_password_required_) {
        vpn_process_.write(adminPassword.toUtf8() + '\n');
        vpn_process_.closeWriteChannel();
    }
}

void SettingsController::vpnConnect(const QString& name, const QString& adminPassword) {
    runVpnCommand(QStringLiteral("up"),
                  {QStringLiteral("up"), name.trimmed()}, name, adminPassword);
}

void SettingsController::vpnDisconnect(const QString& name, const QString& adminPassword) {
    runVpnCommand(QStringLiteral("down"),
                  {QStringLiteral("down"), name.trimmed()}, name, adminPassword);
}

void SettingsController::vpnImport(const QString& path, const QString& adminPassword) {
    const QString file = path.trimmed();
    if (!QFileInfo::exists(file) || !file.endsWith(QLatin1String(".conf"))) {
        vpn_message_ = QCoreApplication::translate("FinnOS", "The WireGuard file does not exist.");
        emit hardwareChanged();
        return;
    }
    runVpnCommand(QStringLiteral("import"),
                  {QStringLiteral("import"), file}, file, adminPassword);
}

void SettingsController::clearVpnMessage() {
    if (vpn_message_.isEmpty()) return;
    vpn_message_.clear();
    emit hardwareChanged();
}

// The proxy helper stores values in environment.d; the page can read them but
// a running session keeps its old environment until the next sign-in.
void SettingsController::readProxyFile() {
    const QString helper = QStandardPaths::findExecutable(QStringLiteral("finn-proxy"));
    if (helper.isEmpty()) return;
    queryNetwork(this, helper, {QStringLiteral("get")}, [this](bool ok, const QString& out) {
        if (!ok) return;
        for (const QString& line : out.split(QLatin1Char('\n'), Qt::SkipEmptyParts)) {
            const int eq = line.indexOf(QLatin1Char('='));
            if (eq <= 0) continue;
            const QString key = line.left(eq);
            const QString value = line.mid(eq + 1);
            if (key == QLatin1String("mode"))
                proxy_mode_ = value == QLatin1String("manual") ? QStringLiteral("manual")
                                                               : QStringLiteral("none");
            else if (key == QLatin1String("http"))
                proxy_http_ = value;
            else if (key == QLatin1String("https"))
                proxy_https_ = value;
            else if (key == QLatin1String("no_proxy"))
                proxy_no_proxy_ = value;
        }
        emit hardwareChanged();
    });
}

void SettingsController::setProxy(const QString& mode, const QString& http,
                                  const QString& https, const QString& noProxy) {
    if (proxy_busy_) return;
    auto t = [](const char* text) {
        return QCoreApplication::translate("FinnOS", text);
    };
    const QString helper = QStandardPaths::findExecutable(QStringLiteral("finn-proxy"));
    const QFileInfo info(helper);
    if (helper.isEmpty() || !info.isExecutable()) {
        proxy_message_ = t("The proxy helper is missing.");
        emit hardwareChanged();
        return;
    }
    const bool manual = mode == QLatin1String("manual");
    const QString http_url = http.trimmed();
    if (manual && http_url.isEmpty()) {
        proxy_message_ = t("Enter the HTTP proxy.");
        emit hardwareChanged();
        return;
    }
    QStringList args;
    if (manual) {
        args << QStringLiteral("set") << QStringLiteral("--http") << http_url;
        if (!https.trimmed().isEmpty())
            args << QStringLiteral("--https") << https.trimmed();
        if (!noProxy.trimmed().isEmpty())
            args << QStringLiteral("--no-proxy") << noProxy.trimmed();
    } else {
        args << QStringLiteral("clear");
    }
    proxy_busy_ = true;
    proxy_message_ = t("Saving…");
    emit hardwareChanged();
    proxy_process_.setProcessChannelMode(QProcess::SeparateChannels);
    proxy_process_.start(helper, args);
    if (!proxy_process_.waitForStarted(3000)) {
        proxy_busy_ = false;
        proxy_message_ = t("Could not start the proxy helper.");
        emit hardwareChanged();
    }
}

void SettingsController::clearProxyMessage() {
    if (proxy_message_.isEmpty()) return;
    proxy_message_.clear();
    emit hardwareChanged();
}

void SettingsController::setHostname(const QString& name, const QString& adminPassword) {
    if (hostname_busy_) return;
    auto t = [](const char* text) {
        return QCoreApplication::translate("FinnOS", text);
    };
    const QString host = name.trimmed();
    static const QRegularExpression valid(
        QStringLiteral("^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$"));
    if (!valid.match(host).hasMatch()) {
        hostname_message_ = t("Use 1–63 letters, digits or hyphens; no leading or trailing hyphen.");
        emit hardwareChanged();
        return;
    }
    if (sudo_password_required_ && adminPassword.isEmpty()) {
        hostname_message_ = t("Enter the administrator password.");
        emit hardwareChanged();
        return;
    }
    // Absolute path and root owner: the tool runs through sudo, so a
    // user-writable binary earlier on PATH must never reach it.
    const QString tool = QStringLiteral("/usr/bin/hostnamectl");
    const QFileInfo tool_info(tool);
    if (!tool_info.isExecutable() || tool_info.ownerId() != 0) {
        hostname_message_ = t("hostnamectl is not available.");
        emit hardwareChanged();
        return;
    }
    const QString sudo = QStringLiteral("/usr/bin/sudo");
    if (!QFileInfo(sudo).isExecutable()) {
        hostname_message_ = t("sudo is not available on this system.");
        emit hardwareChanged();
        return;
    }
    QStringList args;
    if (sudo_password_required_) {
        args << QStringLiteral("-S") << QStringLiteral("-p") << QString();
    } else {
        args << QStringLiteral("-n");
    }
    args << tool << QStringLiteral("set-hostname") << host;
    hostname_busy_ = true;
    hostname_message_ = t("Applying…");
    emit hardwareChanged();
    hostname_process_.setProcessChannelMode(QProcess::SeparateChannels);
    hostname_process_.setProperty("finnHostname", host);
    hostname_process_.start(sudo, args);
    if (!hostname_process_.waitForStarted(3000)) {
        hostname_busy_ = false;
        hostname_message_ = t("Could not change the hostname.");
        emit hardwareChanged();
        return;
    }
    hostname_timer_.start();
    if (sudo_password_required_) {
        hostname_process_.write(adminPassword.toUtf8() + '\n');
        hostname_process_.closeWriteChannel();
    }
}

void SettingsController::clearHostnameMessage() {
    if (hostname_message_.isEmpty()) return;
    hostname_message_.clear();
    emit hardwareChanged();
}

void SettingsController::applyNetworkClonedMac(const QString& value,
                                               const QString& adminPassword) {
    if (network_details_busy_) return;
    auto fail = [this](const char* text) {
        network_details_message_ = QCoreApplication::translate("FinnOS", text);
        emit networkDetailsChanged();
    };
    if (!network_details_available_ || network_details_name_.isEmpty()) {
        fail("No active connection.");
        return;
    }
    if (sudo_password_required_ && adminPassword.isEmpty()) {
        fail("Enter the administrator password.");
        return;
    }
    const QString mac = value.trimmed();
    static const QRegularExpression address(
        QStringLiteral("^[0-9A-Fa-f]{2}(:[0-9A-Fa-f]{2}){5}$"));
    if (!mac.isEmpty() && mac != QLatin1String("random") && mac != QLatin1String("stable") &&
        mac != QLatin1String("preserve") && !address.match(mac).hasMatch()) {
        fail("Use a MAC like 02:00:00:00:00:01, random, stable or preserve.");
        return;
    }
    const QString property = network_details_wireless_
        ? QStringLiteral("802-11-wireless.cloned-mac-address")
        : QStringLiteral("802-3-ethernet.cloned-mac-address");
    runNetworkDetailsCommand(
        {{QStringLiteral("connection"), QStringLiteral("modify"), QStringLiteral("uuid"),
          network_details_uuid_, property, mac},
         {QStringLiteral("connection"), QStringLiteral("up"), QStringLiteral("uuid"),
          network_details_uuid_, QStringLiteral("ifname"), network_details_device_}},
        adminPassword);
}

void SettingsController::probeWifiDevices() {
    if (wifi_devices_running_) return;
    const QString nmcli = QStandardPaths::findExecutable(QStringLiteral("nmcli"));
    if (nmcli.isEmpty()) return;
    wifi_devices_running_ = true;
    queryNetwork(this, nmcli,
                 {QStringLiteral("-t"), QStringLiteral("-f"), QStringLiteral("DEVICE,TYPE,STATE"),
                  QStringLiteral("device"), QStringLiteral("status")},
                 [this](bool ok, const QString& out) {
        wifi_devices_running_ = false;
        if (!ok) return;
        wifi_devices_.clear();
        for (const QString& line : out.split(QLatin1Char('\n'), Qt::SkipEmptyParts)) {
            const QStringList fields = split_nmcli_terse(line);
            if (fields.size() < 3 || fields.at(1) != QLatin1String("wifi")) continue;
            QVariantMap map;
            map.insert(QStringLiteral("device"), fields.at(0));
            map.insert(QStringLiteral("managed"), fields.at(2) != QLatin1String("unmanaged"));
            wifi_devices_.append(map);
        }
        emit hardwareChanged();
    });
}

// "Managed no" takes the interface out of NetworkManager without turning the
// radio off for every other card.
void SettingsController::setWifiDeviceManaged(const QString& device, bool managed,
                                             const QString& adminPassword) {
    if (device.trimmed().isEmpty()) return;
    if (sudo_password_required_ && adminPassword.isEmpty()) {
        network_details_message_ = QCoreApplication::translate(
            "FinnOS", "Enter the administrator password.");
        emit networkDetailsChanged();
        return;
    }
    runNetworkDetailsCommand(
        {{QStringLiteral("device"), QStringLiteral("set"), device.trimmed(),
          QStringLiteral("managed"), managed ? QStringLiteral("yes") : QStringLiteral("no")}},
        adminPassword);
}

void SettingsController::probeConnectivity() {
    if (connectivity_running_) return;
    const qint64 now = QDateTime::currentMSecsSinceEpoch();
    if (now - connectivity_checked_ms_ < 10000) return;
    const QString nmcli = QStandardPaths::findExecutable(QStringLiteral("nmcli"));
    if (nmcli.isEmpty()) return;
    connectivity_checked_ms_ = now;
    connectivity_running_ = true;
    auto* probe = new QProcess(this);
    probe->setProcessChannelMode(QProcess::SeparateChannels);
    QProcessEnvironment env = QProcessEnvironment::systemEnvironment();
    env.insert(QStringLiteral("LC_ALL"), QStringLiteral("C"));
    probe->setProcessEnvironment(env);
    connect(probe, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this, probe](int code, QProcess::ExitStatus status) {
                const QString answer =
                    QString::fromUtf8(probe->readAllStandardOutput()).trimmed();
                probe->deleteLater();
                connectivity_running_ = false;
                const bool portal = status == QProcess::ExitStatus::NormalExit && code == 0 &&
                                    answer == QLatin1String("portal");
                if (portal != captive_portal_) {
                    captive_portal_ = portal;
                    emit hardwareChanged();
                }
            });
    connect(probe, &QProcess::errorOccurred, this, [this, probe](QProcess::ProcessError error) {
        if (error != QProcess::FailedToStart) return;
        probe->deleteLater();
        connectivity_running_ = false;
    });
    probe->start(nmcli, {QStringLiteral("networking"), QStringLiteral("connectivity"),
                         QStringLiteral("check")});
}

// Any HTTP request is intercepted by the portal, so the gateway is the best
// first stop. Without one, a plain HTTP page does the same job.
void SettingsController::openCaptivePortal() {
    QString url = QStringLiteral("http://neverssl.com/");
    if (!network_details_gateway_.isEmpty() &&
        QHostAddress(network_details_gateway_).protocol() == QAbstractSocket::IPv4Protocol) {
        url = QStringLiteral("http://%1/").arg(network_details_gateway_);
    }
    QDesktopServices::openUrl(QUrl(url));
}

void SettingsController::probeNetworkDetails() {
    if (network_details_busy_ || network_probe_running_) return;
    network_details_available_ = false;
    network_details_uuid_.clear();
    network_details_name_.clear();
    network_details_device_.clear();
    network_details_type_.clear();
    network_details_ipv4_method_.clear();
    network_details_address_.clear();
    network_details_netmask_.clear();
    network_details_gateway_.clear();
    network_details_dns_mode_.clear();
    network_details_dns_servers_.clear();
    network_details_dns_current_.clear();
    network_details_search_domains_.clear();
    network_details_mac_.clear();
    network_details_driver_.clear();
    network_details_speed_.clear();
    network_details_ipv6_global_.clear();
    network_details_ipv6_link_local_.clear();
    network_details_ipv6_gateway_.clear();
    network_details_autoconnect_ = false;
    network_details_mtu_ = 0;
    network_details_wireless_ = false;

    // The same executable is later run with administrative privileges.
    network_details_nmcli_ = QStringLiteral("/usr/bin/nmcli");
    const QFileInfo tool(network_details_nmcli_);
    if (!tool.isExecutable() || tool.ownerId() != 0)
        return networkProbeFailed("NetworkManager is unavailable");
    network_probe_running_ = true;
    emit networkDetailsChanged();
    queryNetwork(this, network_details_nmcli_,
                 {QStringLiteral("-t"), QStringLiteral("-f"), QStringLiteral("NAME,DEVICE,TYPE,UUID"),
                  QStringLiteral("connection"), QStringLiteral("show"), QStringLiteral("--active")},
                 [this](bool ok, const QString& output) {
        if (!ok) return networkProbeFailed("NetworkManager is unavailable");
        readNetworkProfile(output);
    });
}

void SettingsController::readNetworkProfile(const QString& active) {
    QString name;
    QString device;
    QString type;
    for (const QString& line : active.split(QLatin1Char('\n'), Qt::SkipEmptyParts)) {
        const QStringList fields = split_nmcli_terse(line);
        if (fields.size() != 4 || QUuid(fields[3]).isNull() || fields[1].isEmpty()) continue;
        if (fields[2] == QLatin1String("802-3-ethernet") ||
            fields[2] == QLatin1String("802-11-wireless")) {
            network_details_uuid_ = fields[3];
            name = fields[0];
            device = fields[1];
            type = fields[2];
            break;
        }
    }
    if (name.isEmpty()) return networkProbeFailed("No active connection.");

    network_details_name_ = name;
    network_details_device_ = device;
    network_details_wireless_ = type == QLatin1String("802-11-wireless");
    network_details_type_ = type == QLatin1String("802-11-wireless")
        ? QCoreApplication::translate("FinnOS", "Wi-Fi")
        : QCoreApplication::translate("FinnOS", "Ethernet");

    queryNetwork(this, network_details_nmcli_,
                 {QStringLiteral("-t"), QStringLiteral("-e"), QStringLiteral("no"),
                  QStringLiteral("-m"), QStringLiteral("multiline"), QStringLiteral("connection"),
                  QStringLiteral("show"), QStringLiteral("uuid"), network_details_uuid_},
                 [this](bool ok, const QString& output) {
        if (!ok) return networkProbeFailed("NetworkManager is unavailable");
        parseNetworkProfile(output);
    });
}

void SettingsController::parseNetworkProfile(const QString& config) {
    network_probe_running_ = false;
    const auto& current = config;
    const auto& device = network_details_device_;
    const QString method = nmcli_field(config, QStringLiteral("ipv4.method"));
    const QString configured_address = nmcli_field(config, QStringLiteral("ipv4.addresses"));
    const QString configured_gateway = nmcli_field(config, QStringLiteral("ipv4.gateway"));
    const QString configured_dns = nmcli_field(config, QStringLiteral("ipv4.dns"));
    const QString configured_search = nmcli_field(config, QStringLiteral("ipv4.dns-search"));
    const QString ignore_auto = nmcli_field(config, QStringLiteral("ipv4.ignore-auto-dns"));
    const QString active_address = nmcli_field_prefix(current, QStringLiteral("IP4.ADDRESS"));
    const QString active_gateway = nmcli_field(current, QStringLiteral("IP4.GATEWAY"));
    const QStringList active_dns = nmcli_fields_prefix(current, QStringLiteral("IP4.DNS"));
    const QString active_search = nmcli_field_prefix(current, QStringLiteral("IP4.DOMAIN"));
    const QString autoconnect = nmcli_field(config, QStringLiteral("connection.autoconnect"));
    const QString mtu_ethernet = nmcli_field(config, QStringLiteral("802-3-ethernet.mtu"));
    const QString mtu_wireless = nmcli_field(config, QStringLiteral("802-11-wireless.mtu"));
    const QStringList ipv6_addresses = nmcli_fields_prefix(current, QStringLiteral("IP6.ADDRESS"));
    const QString ipv6_gateway = nmcli_field(current, QStringLiteral("IP6.GATEWAY"))
        .section(QLatin1Char('%'), 0, 0);

    if ((method != "auto" && method != "manual" && method != "disabled") ||
        (autoconnect != "yes" && autoconnect != "no") ||
        nmcli_field(config, QStringLiteral("GENERAL.DEVICES")) != device)
        return networkProbeFailed("Network settings failed.");
    const bool manual = method == QLatin1String("manual");
    QString address = manual ? configured_address : active_address;
    if (address.isEmpty()) address = active_address;
    QString prefix;
    const int slash = address.indexOf(QLatin1Char('/'));
    if (slash >= 0) {
        prefix = address.mid(slash + 1);
        address = address.left(slash);
    }

    network_details_ipv4_method_ = manual ? QStringLiteral("manual")
        : (method == QLatin1String("disabled") ? QStringLiteral("disabled")
                                               : QStringLiteral("auto"));
    network_details_address_ = address;
    network_details_netmask_ = prefix.isEmpty() ? QString() : netmask_from_prefix(prefix.toInt());
    network_details_gateway_ = manual && !configured_gateway.isEmpty()
        ? configured_gateway : active_gateway;
    const bool dns_manual =
        ignore_auto.compare(QLatin1String("yes"), Qt::CaseInsensitive) == 0;
    network_details_dns_mode_ = dns_manual ? QStringLiteral("manual")
                                           : QStringLiteral("auto");
    network_details_dns_current_ = active_dns.join(QStringLiteral(", "));
    network_details_dns_servers_ = dns_manual ? configured_dns
                                              : network_details_dns_current_;
    network_details_search_domains_ = configured_search.isEmpty() ? active_search : configured_search;
    network_details_mac_ = read_first_line(
        QStringLiteral("/sys/class/net/%1/address").arg(device)).toUpper();
    const QString driver_link = QFile::symLinkTarget(
        QStringLiteral("/sys/class/net/%1/device/driver").arg(device));
    network_details_driver_ = driver_link.isEmpty()
        ? QCoreApplication::translate("FinnOS", "Unknown")
        : QFileInfo(driver_link).fileName();
    const QString speed_raw = read_first_line(
        QStringLiteral("/sys/class/net/%1/speed").arg(device));
    bool speed_ok = false;
    const int mbps = speed_raw.toInt(&speed_ok);
    network_details_speed_ = (speed_ok && mbps > 0)
        ? (mbps >= 1000
               ? QStringLiteral("%1 Gb/s").arg(mbps / 1000.0, 0, 'f', (mbps % 1000) == 0 ? 0 : 1)
               : QStringLiteral("%1 Mb/s").arg(mbps))
        : QCoreApplication::translate("FinnOS", "Unknown");
    network_details_autoconnect_ =
        autoconnect.compare(QLatin1String("yes"), Qt::CaseInsensitive) == 0;
    network_details_cloned_mac_ = nmcli_field(
        current, network_details_wireless_
                     ? QStringLiteral("802-11-wireless.cloned-mac-address")
                     : QStringLiteral("802-3-ethernet.cloned-mac-address"));
    bool mtu_ok = false;
    const QString mtu_text = mtu_ethernet.isEmpty() ? mtu_wireless : mtu_ethernet;
    const int mtu = mtu_text.toInt(&mtu_ok);
    network_details_mtu_ = mtu_ok && mtu > 0 ? mtu : read_first_line(
        QStringLiteral("/sys/class/net/%1/mtu").arg(device)).toInt();
    for (const QString& address : ipv6_addresses) {
        const QString clean = address.section(QLatin1Char('/'), 0, 0);
        if (clean.startsWith(QLatin1String("fe80"), Qt::CaseInsensitive)) {
            if (network_details_ipv6_link_local_.isEmpty())
                network_details_ipv6_link_local_ = clean;
        } else if (network_details_ipv6_global_.isEmpty()) {
            network_details_ipv6_global_ = clean;
        }
    }
    network_details_ipv6_gateway_ = ipv6_gateway;
    if (network_details_message_ != QCoreApplication::translate("FinnOS", "Network settings applied."))
        network_details_message_.clear();
    network_details_available_ = true;
    emit networkDetailsChanged();
    emit networkDetailsProbed();
}

void SettingsController::refreshNetworkDetails() {
    if (network_details_busy_) return;
    probeNetworkDetails();
}

void SettingsController::clearNetworkDetailsMessage() {
    if (network_details_message_.isEmpty()) return;
    network_details_message_.clear();
    emit networkDetailsChanged();
}

void SettingsController::applyNetworkDns(const QString& mode, const QString& servers,
                                         const QString& searchDomains,
                                         const QString& adminPassword) {
    if (network_details_busy_) return;
    auto fail = [this](const char* text) {
        network_details_message_ = QCoreApplication::translate("FinnOS", text);
        emit networkDetailsChanged();
    };
    if (!network_details_available_ || network_details_name_.isEmpty()) {
        fail("No active connection.");
        return;
    }
    if (network_details_ipv4_method_ == QLatin1String("disabled")) {
        fail("Enable IPv4 before changing DNS.");
        return;
    }
    if (sudo_password_required_ && adminPassword.isEmpty()) {
        fail("Enter the administrator password.");
        return;
    }

    QStringList args{QStringLiteral("connection"), QStringLiteral("modify"),
                     QStringLiteral("uuid"), network_details_uuid_};
    if (mode == QLatin1String("manual")) {
        const QStringList dns = servers.split(QRegularExpression(QStringLiteral("[,\\s]+")),
                                              Qt::SkipEmptyParts);
        if (dns.isEmpty()) {
            fail("Enter valid DNS servers.");
            return;
        }
        for (const QString& server : dns) {
            QHostAddress address(server);
            if (address.protocol() != QAbstractSocket::IPv4Protocol) {
                fail("Enter valid DNS servers.");
                return;
            }
        }
        const QStringList search = searchDomains.split(
            QRegularExpression(QStringLiteral("[,\\s]+")), Qt::SkipEmptyParts);
        static const QRegularExpression domain_re(
            QStringLiteral("^[A-Za-z0-9]([A-Za-z0-9.-]*[A-Za-z0-9])?$"));
        for (const QString& domain : search) {
            if (!domain_re.match(domain).hasMatch()) {
                fail("Enter valid search domains.");
                return;
            }
        }
        args << QStringLiteral("ipv4.dns") << dns.join(QLatin1Char(' '))
             << QStringLiteral("ipv4.dns-search") << search.join(QLatin1Char(' '))
             << QStringLiteral("ipv4.ignore-auto-dns") << QStringLiteral("yes");
    } else {
        args << QStringLiteral("ipv4.dns") << QString()
             << QStringLiteral("ipv4.dns-search") << QString()
             << QStringLiteral("ipv4.ignore-auto-dns") << QStringLiteral("no");
    }
    runNetworkDetailsCommand(
        {args, {QStringLiteral("connection"), QStringLiteral("up"), QStringLiteral("uuid"), network_details_uuid_, QStringLiteral("ifname"), network_details_device_}},
        adminPassword);
}

void SettingsController::applyNetworkIpv4(const QString& mode, const QString& address,
                                          const QString& netmask, const QString& gateway,
                                          const QString& adminPassword) {
    if (network_details_busy_) return;
    auto fail = [this](const char* text) {
        network_details_message_ = QCoreApplication::translate("FinnOS", text);
        emit networkDetailsChanged();
    };
    if (!network_details_available_ || network_details_name_.isEmpty()) {
        fail("No active connection.");
        return;
    }
    if (sudo_password_required_ && adminPassword.isEmpty()) {
        fail("Enter the administrator password.");
        return;
    }

    QStringList args{QStringLiteral("connection"), QStringLiteral("modify"),
                     QStringLiteral("uuid"), network_details_uuid_};
    if (mode == QLatin1String("manual")) {
        QHostAddress parsed(address.trimmed());
        if (parsed.protocol() != QAbstractSocket::IPv4Protocol) {
            fail("Enter a valid IPv4 address.");
            return;
        }
        const int prefix = prefix_from_netmask(netmask);
        if (prefix < 1 || prefix > 32) {
            fail("Enter a valid subnet mask.");
            return;
        }
        if (!gateway.trimmed().isEmpty()) {
            QHostAddress parsed_gateway(gateway.trimmed());
            if (parsed_gateway.protocol() != QAbstractSocket::IPv4Protocol) {
                fail("Enter a valid gateway.");
                return;
            }
        }
        args << QStringLiteral("ipv4.method") << QStringLiteral("manual")
             << QStringLiteral("ipv4.addresses")
             << (address.trimmed() + QLatin1Char('/') + QString::number(prefix))
             << QStringLiteral("ipv4.gateway") << gateway.trimmed();
    } else if (mode == QLatin1String("disabled")) {
        // NetworkManager rejects manual DNS on a disabled IPv4 profile.
        if (network_details_dns_mode_ == QLatin1String("manual")) {
            fail("Set DNS to Automatic before disabling IPv4.");
            return;
        }
        args << QStringLiteral("ipv4.method") << QStringLiteral("disabled")
             << QStringLiteral("ipv4.addresses") << QString()
             << QStringLiteral("ipv4.gateway") << QString();
    } else {
        args << QStringLiteral("ipv4.method") << QStringLiteral("auto")
             << QStringLiteral("ipv4.addresses") << QString()
             << QStringLiteral("ipv4.gateway") << QString();
    }
    runNetworkDetailsCommand(
        {args, {QStringLiteral("connection"), QStringLiteral("up"), QStringLiteral("uuid"), network_details_uuid_, QStringLiteral("ifname"), network_details_device_}},
        adminPassword);
}

void SettingsController::setNetworkAutoconnect(bool enabled, const QString& adminPassword) {
    if (network_details_busy_) return;
    auto fail = [this](const char* text) {
        network_details_message_ = QCoreApplication::translate("FinnOS", text);
        emit networkDetailsChanged();
    };
    if (!network_details_available_ || network_details_name_.isEmpty()) {
        fail("No active connection.");
        return;
    }
    if (sudo_password_required_ && adminPassword.isEmpty()) {
        fail("Enter the administrator password.");
        return;
    }
    runNetworkDetailsCommand(
        {{QStringLiteral("connection"), QStringLiteral("modify"), QStringLiteral("uuid"), network_details_uuid_,
          QStringLiteral("connection.autoconnect"),
          enabled ? QStringLiteral("yes") : QStringLiteral("no")}},
        adminPassword);
}

void SettingsController::applyNetworkMtu(int mtu, const QString& adminPassword) {
    if (network_details_busy_) return;
    auto fail = [this](const char* text) {
        network_details_message_ = QCoreApplication::translate("FinnOS", text);
        emit networkDetailsChanged();
    };
    if (!network_details_available_ || network_details_name_.isEmpty()) {
        fail("No active connection.");
        return;
    }
    if (sudo_password_required_ && adminPassword.isEmpty()) {
        fail("Enter the administrator password.");
        return;
    }
    if (mtu < 576 || mtu > 9000) {
        fail("Enter a valid MTU (576–9000).");
        return;
    }
    const QString property = network_details_wireless_
        ? QStringLiteral("802-11-wireless.mtu")
        : QStringLiteral("802-3-ethernet.mtu");
    runNetworkDetailsCommand(
        {{QStringLiteral("connection"), QStringLiteral("modify"), QStringLiteral("uuid"), network_details_uuid_,
          property, QString::number(mtu)},
         {QStringLiteral("connection"), QStringLiteral("up"), QStringLiteral("uuid"), network_details_uuid_, QStringLiteral("ifname"), network_details_device_}},
        adminPassword);
}

void SettingsController::runNetworkDetailsCommand(const QList<QStringList>& commands,
                                                  const QString& adminPassword) {
    if (commands.isEmpty()) return;
    network_details_commands_ = commands;
    network_details_command_index_ = 0;
    network_details_password_ = adminPassword;
    network_details_busy_ = true;
    network_details_message_ = QCoreApplication::translate("FinnOS", "Applying…");
    emit networkDetailsChanged();
    startNetworkDetailsCommand();
}

void SettingsController::startNetworkDetailsCommand() {
    if (network_details_command_index_ >= network_details_commands_.size()) {
        handleNetworkDetailsFinished(true, {}, {});
        return;
    }
    const QString sudo = QStringLiteral("/usr/bin/sudo");
    const QFileInfo sudo_info(sudo);
    if (!sudo_info.isExecutable() || sudo_info.ownerId() != 0) {
        network_details_busy_ = false;
        network_details_message_ = QCoreApplication::translate(
            "FinnOS", "sudo is not available on this system.");
        network_details_commands_.clear();
        network_details_password_.clear();
        emit networkDetailsChanged();
        return;
    }

    QStringList args;
    if (sudo_password_required_) {
        args << QStringLiteral("-S") << QStringLiteral("-p") << QString();
    } else {
        args << QStringLiteral("-n");
    }
    args << network_details_nmcli_ << network_details_commands_[network_details_command_index_];
    network_details_process_.setProcessChannelMode(QProcess::SeparateChannels);
    network_details_process_.start(sudo, args);
    if (!network_details_process_.waitForStarted(5000)) {
        network_details_busy_ = false;
        network_details_message_ = QCoreApplication::translate(
            "FinnOS", "Could not start NetworkManager.");
        network_details_commands_.clear();
        network_details_password_.clear();
        emit networkDetailsChanged();
        return;
    }
    if (sudo_password_required_) {
        network_details_process_.write(network_details_password_.toUtf8() + '\n');
        network_details_process_.closeWriteChannel();
    }
}

void SettingsController::handleNetworkDetailsFinished(bool ok, const QString& out,
                                                      const QString& err) {
    if (!network_details_busy_) return;
    if (!ok) {
        QString reason = err.isEmpty() ? out : err;
        if (reason.size() > 240) reason = reason.left(240) + QStringLiteral("…");
        network_details_busy_ = false;
        network_details_message_ = reason.isEmpty()
            ? QCoreApplication::translate("FinnOS", "Network settings failed.")
            : QCoreApplication::translate("FinnOS", "Network settings failed: %1").arg(reason);
        network_details_commands_.clear();
        network_details_password_.clear();
        emit networkDetailsChanged();
        return;
    }
    ++network_details_command_index_;
    if (network_details_command_index_ < network_details_commands_.size()) {
        startNetworkDetailsCommand();
        return;
    }
    network_details_busy_ = false;
    network_details_message_ = QCoreApplication::translate(
        "FinnOS", "Network settings applied.");
    network_details_commands_.clear();
    network_details_password_.clear();
    QTimer::singleShot(300, this, [this]() {
        probeNetworkDetails();
        services_.refreshNetwork();
        emit hardwareChanged();
    });
    emit networkDetailsChanged();
}

void SettingsController::toggleWifi() {
    if (!services_.network().wifi_hardware) return;
    services_.setWifiEnabled(!services_.network().wifi_enabled);
}

void SettingsController::scanWifi() {
    if (!services_.network().wifi_hardware) return;
    services_.refreshNetwork();
    emit toastRequested(QStringLiteral("Scanning for Wi-Fi networks"), QStringLiteral("info"));
}

void SettingsController::connectWifi(const QString& ssid, const QString& password) {
    if (!services_.network().wifi_hardware || ssid.trimmed().isEmpty()) return;
    wifi_message_ = tr("Connecting to %1…").arg(ssid);
    emit hardwareChanged();
    services_.connectWifi(ssid, password);
}

void SettingsController::toggleBluetooth() {
    if (!services_.bluetooth().available) return;
    services_.setBluetoothPowered(!services_.bluetooth().powered);
}

void SettingsController::toggleBluetoothDevice(const QString& address, bool connect_dev) {
    if (!services_.bluetooth().available || address.trimmed().isEmpty()) return;
    services_.toggleBluetoothDevice(address.trimmed(), connect_dev);
}

void SettingsController::setOutputVolume(double v) {
    if (!services_.audio().available) return;
    services_.setVolumePercent(qRound(std::clamp(v, 0.0, 1.0) * 100.0));
}

void SettingsController::setAudioMuted(bool m) {
    if (!services_.audio().available) return;
    services_.setMuted(m);
}

void SettingsController::setDefaultAudioSink(int sinkId) {
    services_.setDefaultAudioSink(sinkId);
}

void SettingsController::setBrightnessLevel(double v) {
    if (!services_.backlight().available) return;
    services_.setBrightnessPercent(qRound(std::clamp(v, 0.01, 1.0) * 100.0));
}

void SettingsController::probeDisplayModes() {
    const auto probe = finn::sys::probe_display_modes();
    available_resolutions_.clear();
    resolution_refresh_rates_.clear();
    native_resolution_.clear();
    display_modes_available_ = probe.hardware_detected && !probe.modes.empty();

    int live_hz = 0;
    if (QScreen* screen = QGuiApplication::primaryScreen()) {
        const int rate = qRound(screen->refreshRate());
        if (rate >= 24 && rate <= 480) live_hz = rate;
    }

    // Determine the display's native aspect ratio so Settings only surfaces
    // resolutions native to the panel and GPU (no ultrawide/cinema pillarbox).
    double native_aspect = 0.0;
    for (const auto& mode : probe.modes) {
        if (mode.native && mode.width > 0 && mode.height > 0) {
            native_aspect = static_cast<double>(mode.width) / static_cast<double>(mode.height);
            native_resolution_ = QStringLiteral("%1x%2").arg(mode.width).arg(mode.height);
            break;
        }
    }
    if (native_aspect <= 0.0 && !probe.modes.empty()) {
        const auto& first = probe.modes.front();
        if (first.width > 0 && first.height > 0) {
            native_aspect = static_cast<double>(first.width) / static_cast<double>(first.height);
        }
    }

    auto collectModes = [&](bool require_edid, bool require_native_aspect) {
        for (const auto& mode : probe.modes) {
            if (require_edid && probe.edid_present && !mode.edid_reported) continue;
            if (require_native_aspect && native_aspect > 0.0 && mode.width > 0 && mode.height > 0) {
                const double aspect = static_cast<double>(mode.width) / static_cast<double>(mode.height);
                if (std::abs(aspect - native_aspect) / native_aspect > 0.035) continue;
            }
            const QString res =
                QStringLiteral("%1x%2").arg(mode.width).arg(mode.height);
            if (!available_resolutions_.contains(res)) available_resolutions_.append(res);
            if (mode.refresh_mhz > 0) {
                QList<int>& rates = resolution_refresh_rates_[res];
                if (!rates.contains(mode.refresh_mhz)) rates.append(mode.refresh_mhz);
                std::sort(rates.begin(), rates.end());
            }
            if (mode.native && native_resolution_.isEmpty()) native_resolution_ = res;
        }
    };

    collectModes(true, true);
    // On virtual GPUs whose EDID lists only a single detailed timing, fall back
    // to kernel-advertised DRM modes so the resolution picker is not stuck on one choice.
    if (available_resolutions_.size() <= 1 && probe.modes.size() > 1) {
        collectModes(false, true);
    }
    if (available_resolutions_.size() <= 1 && probe.modes.size() > 1) {
        collectModes(false, false);
    }

    current_resolution_.clear();
    QFile wf(QString::fromLatin1(finn::kCompositorStateDir) + QStringLiteral("/windows.tsv"));
    if (wf.open(QIODevice::ReadOnly | QIODevice::Text)) {
        const QString first = QString::fromUtf8(wf.readLine()).trimmed();
        if (first.startsWith(QLatin1String("#OUT\t"))) {
            const QStringList parts = first.split(QLatin1Char('\t'));
            if (parts.size() >= 3) {
                current_resolution_ = parts[1] + QLatin1Char('x') + parts[2];
            }
        }
    }
    if (current_resolution_.isEmpty()) {
        if (QScreen* screen = QGuiApplication::primaryScreen()) {
            const QSize size = screen->size();
            if (size.width() > 0 && size.height() > 0) {
                current_resolution_ = QStringLiteral("%1x%2").arg(size.width()).arg(size.height());
            }
        }
    }
    if (current_resolution_.isEmpty() && !available_resolutions_.isEmpty()) {
        current_resolution_ = available_resolutions_.first();
    }
    if (live_hz > 0 && !current_resolution_.isEmpty()) {
        QList<int>& rates = resolution_refresh_rates_[current_resolution_];
        if (!rates.contains(live_hz)) rates.append(live_hz);
        std::sort(rates.begin(), rates.end());
    }

    current_refresh_rate_ = live_hz;
    display_summary_ = current_refresh_rate_ > 0
                           ? QStringLiteral("%1 @ %2 Hz").arg(current_resolution_).arg(current_refresh_rate_)
                           : QStringLiteral("%1 (refresh rate unavailable)").arg(current_resolution_);
    emit displayChanged();
}

QVariantList SettingsController::availableRefreshRates() const {
    QVariantList out;
    const QList<int> rates = resolution_refresh_rates_.value(current_resolution_);
    for (int hz : rates) out.append(hz);
    if (display_modes_available_ && !rates.contains(0)) out.append(0);
    if (out.isEmpty() && current_refresh_rate_ > 0) out.append(current_refresh_rate_);
    return out;
}

double SettingsController::displayScale() const {
    return finn::ui::FinnThemeManager::instance().tokens().scale;
}

void SettingsController::applyDisplayScale(double scale) {
    if (!finn::ui::FinnThemeManager::instance().setScale(scale)) {
        emit toastRequested(
            QCoreApplication::translate("FinnOS", "Display scale must be between 75% and 300%"),
            QStringLiteral("warning"));
        return;
    }
    emit displayChanged();
    emit toastRequested(
        QCoreApplication::translate("FinnOS", "Display scale set to %1%. FinnUI apps updated now; other apps use it when launched again")
            .arg(QLocale().toString(displayScale() * 100.0, 'f', 0)),
        QStringLiteral("success"));
}

void SettingsController::applyCustomDisplayMode(int width, int height, int refreshRate) {
    if (display_switching_ || display_process_.state() != QProcess::NotRunning) return;
    if (width < 640 || width > 7680 || height < 480 || height > 4320 ||
        refreshRate < 24 || refreshRate > 240) {
        emit toastRequested(
            QCoreApplication::translate("FinnOS", "Custom mode must be 640x480 to 7680x4320 at 24-240 Hz"),
            QStringLiteral("warning"));
        return;
    }

    const QString res = QStringLiteral("%1x%2").arg(width).arg(height);
    pending_resolution_ = res;
    pending_refresh_hz_ = refreshRate;
    display_switching_ = true;
    emit displayChanged();
    emit toastRequested(
        QCoreApplication::translate("FinnOS", "Requesting custom mode %1 @ %2 Hz...")
            .arg(res)
            .arg(refreshRate),
        QStringLiteral("info"));

    QString bin = QStandardPaths::findExecutable(QStringLiteral("finn-display"));
    if (bin.isEmpty()) bin = QStringLiteral("/usr/local/bin/finn-display");
    // Async start: blocking the UI thread in waitForStarted froze Settings
    // for up to 5 s on every resolution change.
    display_process_.start(bin, {QStringLiteral("--custom"), QStringLiteral("--set"),
                                 QStringLiteral("%1@%2").arg(res).arg(refreshRate)});
}

void SettingsController::applyResolution(const QString& resolution) {
    const QList<int> rates = resolution_refresh_rates_.value(resolution);
    const int hz = rates.contains(current_refresh_rate_)
                       ? current_refresh_rate_
                       : (rates.isEmpty() ? 0 : rates.first());
    applyDisplayMode(resolution, hz);
}

void SettingsController::applyRefreshRate(int refreshRate) {
    applyDisplayMode(current_resolution_, refreshRate);
}

void SettingsController::applyDisplayMode(const QString& resolution, int refreshRate) {
    const QString res = resolution.trimmed();
    if (display_switching_ || display_process_.state() != QProcess::NotRunning) return;
    if (!available_resolutions_.contains(res)) {
        emit toastRequested(
            QCoreApplication::translate("FinnOS", "This resolution is not supported by the display: %1")
                .arg(res),
            QStringLiteral("warning"));
        return;
    }
    if (refreshRate < 0 || refreshRate > 480 ||
        (refreshRate != 0 && !resolution_refresh_rates_.value(res).contains(refreshRate))) {
        emit toastRequested(
            QCoreApplication::translate("FinnOS", "This refresh rate is not supported at %1").arg(res),
            QStringLiteral("warning"));
        return;
    }

    pending_resolution_ = res;
    pending_refresh_hz_ = refreshRate;
    display_switching_ = true;
    emit displayChanged();

    const QString mode_arg = refreshRate > 0
                                 ? QStringLiteral("%1@%2").arg(res).arg(refreshRate)
                                 : res;
    emit toastRequested(
        QCoreApplication::translate("FinnOS", "Switching display to %1 @ %2 Hz...")
            .arg(res)
            .arg(refreshRate > 0 ? QString::number(refreshRate)
                                 : QCoreApplication::translate("FinnOS", "auto")),
        QStringLiteral("info"));

    QString bin = QStandardPaths::findExecutable(QStringLiteral("finn-display"));
    if (bin.isEmpty()) bin = QStringLiteral("/usr/local/bin/finn-display");
    display_process_.start(bin, {QStringLiteral("--set"), mode_arg});
}

void SettingsController::previewAlertSound() {
    // No system-sound player or sound files exist, so there is nothing to
    // preview on any machine. Say so instead of claiming a preview ran.
    emit toastRequested(
        QCoreApplication::translate("FinnOS",
                                    "System sounds are not available on this system."),
        QStringLiteral("warning"));
}

void SettingsController::applyWallpaper(const QString& path) {
    if (!path.isEmpty()) {
        QImageReader reader(path);
        if (!reader.canRead()) {
            emit toastRequested(QStringLiteral("Could not read image file"), QStringLiteral("error"));
            return;
        }
    }
    const QString canon = path.isEmpty() ? QString() : QFileInfo(path).canonicalFilePath();
    const QString stored = (canon == defaultWallpaperPath()) ? QString() : (canon.isEmpty() ? path : canon);
    finn::ui::FinnThemeManager::instance().setWallpaper(stored);
    emit appearanceChanged();
    emit toastRequested(QStringLiteral("Desktop wallpaper updated"), QStringLiteral("success"));
}

void SettingsController::applyLockWallpaper(const QString& path) {
    if (!path.isEmpty()) {
        QImageReader reader(path);
        if (!reader.canRead()) {
            emit toastRequested(QStringLiteral("Could not read image file"), QStringLiteral("error"));
            return;
        }
    }
    const QString canon = path.isEmpty() ? QString() : QFileInfo(path).canonicalFilePath();
    const QString stored = canon.isEmpty() ? path : canon;
    // Lock Screen Wallpaper persistence via FinnThemeManager::setLockWallpaper
    finn::ui::FinnThemeManager::instance().setLockWallpaper(stored);
    emit appearanceChanged();
    emit toastRequested(QStringLiteral("Lock Screen Wallpaper updated"), QStringLiteral("success"));
}

void SettingsController::applyBothWallpapers(const QString& path) {
    if (!path.isEmpty()) {
        QImageReader reader(path);
        if (!reader.canRead()) {
            emit toastRequested(QStringLiteral("Could not read image file"), QStringLiteral("error"));
            return;
        }
    }
    const QString canon = path.isEmpty() ? QString() : QFileInfo(path).canonicalFilePath();
    const QString stored = (canon == defaultWallpaperPath()) ? QString() : (canon.isEmpty() ? path : canon);
    finn::ui::FinnThemeManager::instance().setWallpaper(stored);
    finn::ui::FinnThemeManager::instance().setLockWallpaper(QString());
    emit appearanceChanged();
    emit toastRequested(QStringLiteral("Desktop & Lock Screen wallpaper updated"), QStringLiteral("success"));
}

void SettingsController::setLockMatchesDesktop(bool sync) {
    if (sync) {
        finn::ui::FinnThemeManager::instance().setLockWallpaper(QString());
        emit appearanceChanged();
        emit toastRequested(QStringLiteral("Lock Screen synced with Desktop wallpaper"), QStringLiteral("info"));
    } else {
        const QString cur = effectiveWallpaperPath();
        finn::ui::FinnThemeManager::instance().setLockWallpaper(cur);
        emit appearanceChanged();
    }
}

void SettingsController::resetWallpaperToDefault() {
    finn::ui::FinnThemeManager::instance().setWallpaper(QString());
    finn::ui::FinnThemeManager::instance().setLockWallpaper(QString());
    emit appearanceChanged();
    emit toastRequested(QStringLiteral("Restored FinnOS default wallpaper"), QStringLiteral("success"));
}

bool SettingsController::importWallpaperFile(const QString& sourcePath, const QString& target) {
    QString clean = sourcePath.trimmed();
    if (clean.startsWith(QStringLiteral("file://"))) {
        clean = QUrl(clean).toLocalFile();
    }
    QFileInfo srcInfo(clean);
    if (!srcInfo.exists() || !srcInfo.isFile()) {
        emit toastRequested(QStringLiteral("Selected photo was not found"), QStringLiteral("error"));
        return false;
    }
    QImageReader reader(srcInfo.absoluteFilePath());
    if (!reader.canRead()) {
        emit toastRequested(QStringLiteral("Unsupported image format"), QStringLiteral("error"));
        return false;
    }

    const QString destDir = userWallpapersDir();
    if (destDir.isEmpty() || !QDir().mkpath(destDir)) {
        emit toastRequested(QStringLiteral("Could not create wallpaper library folder"), QStringLiteral("error"));
        return false;
    }

    const QString srcCanon = srcInfo.canonicalFilePath();
    const QString destDirCanon = QFileInfo(destDir).canonicalFilePath();
    QString destPath;
    if (!destDirCanon.isEmpty() && srcCanon.startsWith(destDirCanon + QLatin1Char('/'))) {
        destPath = srcCanon;
    } else {
        const QString base = srcInfo.completeBaseName().isEmpty()
                                 ? QStringLiteral("wallpaper")
                                 : srcInfo.completeBaseName();
        const QString ext = srcInfo.suffix().isEmpty() ? QStringLiteral("png") : srcInfo.suffix().toLower();
        destPath = QDir(destDir).filePath(base + QLatin1Char('.') + ext);
        int suffix = 2;
        while (QFileInfo::exists(destPath)) {
            if (QFileInfo(destPath).size() == srcInfo.size()) {
                break;
            }
            destPath = QDir(destDir).filePath(
                QStringLiteral("%1-%2.%3").arg(base).arg(suffix++).arg(ext));
        }
        if (!QFileInfo::exists(destPath) && !QFile::copy(srcInfo.absoluteFilePath(), destPath)) {
            emit toastRequested(QStringLiteral("Failed to import photo into wallpaper library"), QStringLiteral("error"));
            return false;
        }
    }

    refreshWallpapers();
    const QString t = target.trimmed().toLower();
    if (t == QLatin1String("lock")) {
        applyLockWallpaper(destPath);
    } else if (t == QLatin1String("desktop")) {
        applyWallpaper(destPath);
    } else {
        applyBothWallpapers(destPath);
    }
    return true;
}

QVariantList SettingsController::photoPickerPlaces() const {
    QVariantList out;
    auto add_place = [&](const QString& label, const QString& icon, const QString& path) {
        if (path.isEmpty() || !QFileInfo::exists(path)) return;
        QVariantMap m;
        m.insert(QStringLiteral("label"), label);
        m.insert(QStringLiteral("icon"), icon);
        m.insert(QStringLiteral("path"), QDir(path).absolutePath());
        out.append(m);
    };
    add_place(QStringLiteral("Downloads"), QStringLiteral("download"),
              QStandardPaths::writableLocation(QStandardPaths::DownloadLocation));
    add_place(QStringLiteral("Pictures"), QStringLiteral("image"),
              QStandardPaths::writableLocation(QStandardPaths::PicturesLocation));
    add_place(QStringLiteral("Desktop"), QStringLiteral("desktop"),
              QStandardPaths::writableLocation(QStandardPaths::DesktopLocation));
    add_place(QStringLiteral("Home"), QStringLiteral("home-09"), QDir::homePath());
    add_place(QStringLiteral("My Wallpapers"), QStringLiteral("folder"), userWallpapersDir());
    return out;
}

QVariantList SettingsController::listPhotoPickerDir(const QString& dirPath) const {
    QString target = dirPath.trimmed();
    if (target.isEmpty() || !QFileInfo::exists(target)) {
        target = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
    }
    if (target.isEmpty() || !QFileInfo::exists(target)) {
        target = QDir::homePath();
    }
    QDir d(target);
    QVariantList out;
    if (!d.exists()) return out;

    const QFileInfoList subdirs =
        d.entryInfoList(QDir::Dirs | QDir::NoDotAndDotDot | QDir::Readable, QDir::Name);
    for (const QFileInfo& fi : subdirs) {
        if (fi.fileName().startsWith(QLatin1Char('.'))) continue;
        QVariantMap m;
        m.insert(QStringLiteral("name"), fi.fileName());
        m.insert(QStringLiteral("path"), fi.absoluteFilePath());
        m.insert(QStringLiteral("url"), QString());
        m.insert(QStringLiteral("isDir"), true);
        out.append(m);
    }

    const QStringList filters = {
        QStringLiteral("*.png"), QStringLiteral("*.jpg"),  QStringLiteral("*.jpeg"),
        QStringLiteral("*.webp"), QStringLiteral("*.bmp"), QStringLiteral("*.avif"),
    };
    const QFileInfoList files =
        d.entryInfoList(filters, QDir::Files | QDir::Readable, QDir::Time);
    for (const QFileInfo& fi : files) {
        QVariantMap m;
        m.insert(QStringLiteral("name"), fi.fileName());
        m.insert(QStringLiteral("path"), fi.absoluteFilePath());
        m.insert(QStringLiteral("url"), QUrl::fromLocalFile(fi.absoluteFilePath()).toString());
        m.insert(QStringLiteral("isDir"), false);
        out.append(m);
    }
    return out;
}

QString SettingsController::parentDirOf(const QString& dirPath) const {
    QDir d(dirPath);
    if (!d.cdUp()) return dirPath;
    return d.absolutePath();
}

void SettingsController::removeCustomWallpaper(const QString& path) {
    const QString destDir = userWallpapersDir();
    if (destDir.isEmpty() || path.isEmpty()) return;
    const QString dirCanon = QFileInfo(destDir).canonicalFilePath();
    const QString fileCanon = QFileInfo(path).canonicalFilePath();
    if (dirCanon.isEmpty() || fileCanon.isEmpty() ||
        !fileCanon.startsWith(dirCanon + QLatin1Char('/'))) {
        return;
    }
    const bool wasDesktop = (effectiveWallpaperPath() == fileCanon);
    const bool wasLock = (effectiveLockWallpaperPath() == fileCanon && !lockMatchesDesktop());
    if (!QFile::remove(fileCanon)) {
        emit toastRequested(QStringLiteral("Could not remove wallpaper"), QStringLiteral("error"));
        return;
    }
    if (wasDesktop) {
        finn::ui::FinnThemeManager::instance().setWallpaper(QString());
    }
    if (wasLock) {
        finn::ui::FinnThemeManager::instance().setLockWallpaper(QString());
    }
    refreshWallpapers();
    emit appearanceChanged();
    emit toastRequested(QStringLiteral("Removed photo from My Wallpapers"), QStringLiteral("info"));
}

namespace {

QString formatBytesHuman(qint64 bytes) {
    if (bytes <= 0) return {};
    constexpr double kKiB = 1024.0;
    constexpr double kMiB = kKiB * 1024.0;
    constexpr double kGiB = kMiB * 1024.0;
    if (bytes >= static_cast<qint64>(kGiB)) {
        return QStringLiteral("%1 GB").arg(bytes / kGiB, 0, 'f', 2);
    }
    if (bytes >= static_cast<qint64>(kMiB)) {
        return QStringLiteral("%1 MB").arg(bytes / kMiB, 0, 'f', 1);
    }
    if (bytes >= static_cast<qint64>(kKiB)) {
        return QStringLiteral("%1 KB").arg(bytes / kKiB, 0, 'f', 0);
    }
    return QStringLiteral("%1 B").arg(bytes);
}

QString formatIsoTimestamp(const QString& iso) {
    if (iso.trimmed().isEmpty()) return {};
    const QDateTime dt = QDateTime::fromString(iso.trimmed(), Qt::ISODate);
    if (!dt.isValid()) return iso.trimmed();
    return dt.toLocalTime().toString(QStringLiteral("MMM d, yyyy · HH:mm"));
}

QString releaseIcon(const QString& heading) {
    // Match whole app names so "profiles" and "restore" stay system changes.
    static const QRegularExpression app(
        QStringLiteral(R"(\b(files|terminal|notes|store|viewer|monitor|calculator|archive|capture|flourish)\b)"),
        QRegularExpression::CaseInsensitiveOption);
    const auto match = app.match(heading);
    return match.hasMatch() ? match.captured(1).toLower() : QStringLiteral("settings-app");
}

QVariantList parseReleaseNoteSections(const QString& notes) {
    QVariantList sections;
    const QString trimmed = notes.trimmed();
    if (trimmed.isEmpty()) return sections;

    QString currentTitle;
    QStringList currentItems;

    auto flushSection = [&]() {
        if (currentItems.isEmpty()) return;
        const QString heading = currentTitle.isEmpty() ? QStringLiteral("What's new") : currentTitle;
        QVariantMap sec;
        sec.insert(QStringLiteral("title"), heading);
        sec.insert(QStringLiteral("icon"), releaseIcon(heading));
        sec.insert(QStringLiteral("items"), currentItems);
        sections.push_back(sec);
        currentItems.clear();
    };

    const QStringList lines = trimmed.split(QLatin1Char('\n'));
    for (const QString& rawLine : lines) {
        const QString line = rawLine.trimmed();
        if (line.isEmpty()) continue;

        if (line.startsWith(QLatin1String("#"))) {
            flushSection();
            QString h = line;
            while (h.startsWith(QLatin1Char('#'))) h.remove(0, 1);
            currentTitle = h.trimmed();
            continue;
        }
        if (line.endsWith(QLatin1Char(':')) && line.size() <= 48 &&
            !line.startsWith(QLatin1String("- ")) && !line.startsWith(QLatin1String("* "))) {
            flushSection();
            currentTitle = line.left(line.size() - 1).trimmed();
            continue;
        }

        QString item = line;
        if (item.startsWith(QLatin1String("- ")) || item.startsWith(QLatin1String("* "))) {
            item = item.mid(2).trimmed();
        } else if (item.startsWith(QStringLiteral("• "))) {
            item = item.mid(2).trimmed();
        }
        if (!item.isEmpty()) {
            static const QRegularExpression prefix(
                QStringLiteral(R"(^\*{0,2}(system|settings|files|terminal|notes|store|viewer|monitor|calculator|archive|capture|flourish)\*{0,2}\s*[:–—]\s*\*{0,2}\s*)"),
                QRegularExpression::CaseInsensitiveOption);
            const auto match = prefix.match(item);
            if (match.hasMatch()) {
                const QString title = match.captured(1);
                const QString body = item.mid(match.capturedLength());
                if (!body.isEmpty()) {
                    flushSection();
                    const QString previous = currentTitle;
                    currentTitle = title;
                    currentItems.push_back(body);
                    flushSection();
                    currentTitle = previous;
                    continue;
                }
            }
            currentItems.push_back(item);
        }
    }
    flushSection();
    return sections;
}

}  // namespace

void SettingsController::probeUpdateStatus() {
    QString updater = QStandardPaths::findExecutable(QStringLiteral("finn-update"));
    if (updater.isEmpty() && QFileInfo::exists(QStringLiteral("/usr/local/bin/finn-update"))) {
        updater = QStringLiteral("/usr/local/bin/finn-update");
    }
    if (updater.isEmpty()) {
        update_status_ = QCoreApplication::translate("FinnOS", "OTA updater not installed");
        update_detail_ = QStringLiteral("finn-update binary was not found on this machine");
        emit updateChanged();
        return;
    }

    if (update_probe_) return;
    auto* proc = new QProcess(this);
    update_probe_ = proc;
    connect(proc, &QProcess::finished, this, [this, proc](int code, QProcess::ExitStatus) {
        const QByteArray raw = proc->readAllStandardOutput().trimmed();
        proc->deleteLater();
        if (update_probe_ == proc) update_probe_ = nullptr;
        const QJsonDocument doc = QJsonDocument::fromJson(raw);
        if (code == 0 && doc.isObject()) {
            const QJsonObject obj = doc.object();
            const QString ch = obj.value(QStringLiteral("channel")).toString();
            if (!ch.isEmpty()) update_channel_ = ch;

            const QString pubkey = obj.value(QStringLiteral("pubkey_path")).toString();
            if (!pubkey.isEmpty()) {
                update_key_provisioned_ = QFileInfo::exists(pubkey);
            } else {
                update_key_provisioned_ =
                    QFileInfo::exists(QStringLiteral("/etc/finn/ota/pubkey.pem")) ||
                    QFileInfo::exists(QStringLiteral("/usr/share/finn/ota/pubkey.pem"));
            }

            const QString layout = obj.value(QStringLiteral("layout")).toString();
            if (layout == QLatin1String("ab")) {
                update_layout_ = QStringLiteral("A/B dual-slot");
            } else if (layout == QLatin1String("single")) {
                update_layout_ = QStringLiteral("Single slot");
            } else {
                update_layout_ = layout;
            }

            const QString booted = obj.value(QStringLiteral("booted_slot")).toString();
            const QString active = obj.value(QStringLiteral("active_slot")).toString();
            const QString slotId = !booted.isEmpty() ? booted : active;
            if (!slotId.isEmpty()) {
                update_active_slot_ = QStringLiteral("Slot %1").arg(slotId.toUpper());
            } else {
                update_active_slot_.clear();
            }

            const QString pending = obj.value(QStringLiteral("pending_slot")).toString();
            update_staged_ = !pending.isEmpty();

            update_last_check_ = formatIsoTimestamp(obj.value(QStringLiteral("last_check")).toString());

            const QJsonValue cachedAvail = obj.value(QStringLiteral("available_update"));
            if (cachedAvail.isObject()) {
                const QJsonObject av = cachedAvail.toObject();
                const QString ver = av.value(QStringLiteral("version")).toString();
                if (!ver.isEmpty() && av.value(QStringLiteral("eligible")).toBool(true)) {
                    update_available_ = true;
                    available_version_ = ver;
                    update_release_notes_ = av.value(QStringLiteral("release_notes")).toString();
                    update_sections_ = parseReleaseNoteSections(update_release_notes_);
                    update_download_size_ = formatBytesHuman(av.value(QStringLiteral("size")).toInteger(0));
                    update_is_delta_ = (av.value(QStringLiteral("kind")).toString() == QLatin1String("delta"));
                }
            }

            if (update_staged_) {
                update_status_ = QCoreApplication::translate("FinnOS", "Update staged to Slot %1 — restart to apply").arg(pending.toUpper());
                update_detail_.clear();
            } else if (update_available_ && !available_version_.isEmpty()) {
                update_status_ = QCoreApplication::translate("FinnOS", "FinnOS %1 is available").arg(available_version_);
                update_detail_.clear();
            } else if (!update_key_provisioned_) {
                update_status_ = QCoreApplication::translate("FinnOS", "Up to date (local build)");
                update_detail_ = QStringLiteral("No OTA signing key provisioned yet (/etc/finn/ota/pubkey.pem)");
            } else {
                update_status_ = QCoreApplication::translate("FinnOS", "Ready to check (%1 channel)").arg(update_channel_);
                update_detail_.clear();
            }
            emit updateChanged();
        }
    });
    proc->start(updater, {QStringLiteral("--json"), QStringLiteral("status")});
}

void SettingsController::checkForUpdates() {
    if (update_checking_ || update_applying_) return;
    QString updater = QStandardPaths::findExecutable(QStringLiteral("finn-update"));
    if (updater.isEmpty() && QFileInfo::exists(QStringLiteral("/usr/local/bin/finn-update"))) {
        updater = QStringLiteral("/usr/local/bin/finn-update");
    }
    if (updater.isEmpty()) {
        update_status_ = QCoreApplication::translate("FinnOS", "OTA updater not installed");
        update_detail_ = QStringLiteral("finn-update binary was not found on this machine");
        emit updateChanged();
        return;
    }
    update_checking_ = true;
    update_available_ = false;
    available_version_.clear();
    update_download_size_.clear();
    update_is_delta_ = false;
    update_release_notes_.clear();
    update_sections_.clear();
    update_status_ = QCoreApplication::translate("FinnOS", "Checking FinnOS %1 channel...").arg(update_channel_);
    update_detail_.clear();
    emit updateChanged();

    auto* proc = new QProcess(this);
    connect(proc, &QProcess::finished, this, [this, proc](int code, QProcess::ExitStatus) {
        update_checking_ = false;
        const QByteArray raw = proc->readAllStandardOutput().trimmed();
        const QString err = QString::fromUtf8(proc->readAllStandardError()).trimmed();
        proc->deleteLater();

        const QJsonDocument doc = QJsonDocument::fromJson(raw);
        if (doc.isObject()) {
            const QJsonObject obj = doc.object();
            const QString ch = obj.value(QStringLiteral("channel")).toString();
            if (!ch.isEmpty()) update_channel_ = ch;

            if (code == 0) {
                const bool avail = obj.contains(QStringLiteral("update_available"))
                                       ? obj.value(QStringLiteral("update_available")).toBool(false)
                                       : obj.value(QStringLiteral("available")).toBool(false);
                const QString target_ver = obj.value(QStringLiteral("target_version")).toString();
                const QString reason = obj.value(QStringLiteral("reason")).toString();
                update_available_ = avail;
                available_version_ = target_ver;
                update_last_check_ = QDateTime::currentDateTime().toString(QStringLiteral("MMM d, yyyy · HH:mm"));

                const QJsonValue notesVal = obj.value(QStringLiteral("release_notes"));
                if (avail && notesVal.isString()) {
                    update_release_notes_ = notesVal.toString().trimmed();
                    update_sections_ = parseReleaseNoteSections(update_release_notes_);
                }

                const QJsonValue artVal = obj.value(QStringLiteral("selected_artifact"));
                if (artVal.isObject()) {
                    const QJsonObject art = artVal.toObject();
                    update_download_size_ = formatBytesHuman(art.value(QStringLiteral("size")).toInteger(0));
                    update_is_delta_ = !art.value(QStringLiteral("delta_from")).isNull() &&
                                       !art.value(QStringLiteral("delta_from")).toString().isEmpty();
                }

                if (avail && !target_ver.isEmpty()) {
                    update_status_ = QCoreApplication::translate("FinnOS", "FinnOS %1 is available").arg(target_ver);
                    update_detail_ = reason;
                } else if (!reason.isEmpty()) {
                    update_status_ = reason;
                    update_detail_.clear();
                } else {
                    update_status_ = QCoreApplication::translate("FinnOS", "FinnOS is up to date");
                    update_detail_ = QStringLiteral("Running %1 on %2 channel").arg(os_version_, update_channel_);
                }
            } else {
                const QString err_code = obj.value(QStringLiteral("code")).toString();
                const QString err_msg = obj.value(QStringLiteral("error")).toString();
                if (err_code == QLatin1String("verification_error") ||
                    err_msg.contains(QLatin1String("pubkey"), Qt::CaseInsensitive) ||
                    err_msg.contains(QLatin1String("public key"), Qt::CaseInsensitive)) {
                    update_status_ = QCoreApplication::translate("FinnOS", "OTA signing key not configured");
                    update_detail_ = err_msg;
                } else if (err_msg.contains(QLatin1String("404"))) {
                    update_status_ = QCoreApplication::translate("FinnOS", "No published release on %1 channel").arg(update_channel_);
                    update_detail_ = err_msg;
                } else if (!err_msg.isEmpty()) {
                    update_status_ = QCoreApplication::translate("FinnOS", "Update check failed");
                    update_detail_ = err_msg;
                } else {
                    update_status_ = QCoreApplication::translate("FinnOS", "Update check failed (exit %1)").arg(code);
                    update_detail_.clear();
                }
            }
        } else if (!err.isEmpty()) {
            update_status_ = QCoreApplication::translate("FinnOS", "Update check failed");
            update_detail_ = err.section(QLatin1Char('\n'), 0, 0);
        } else {
            update_status_ = QCoreApplication::translate("FinnOS", "Unable to reach update channel");
            update_detail_ = QStringLiteral("Check your internet connection and try again");
        }
        emit updateChanged();
    });
    proc->start(updater, {QStringLiteral("--json"), QStringLiteral("check")});
}

void SettingsController::applyUpdate(const QString& adminPassword) {
    if (update_applying_ || update_checking_) return;
    const QString updater = QString::fromLatin1(finn::kFinnUpdateBin);
    const QFileInfo tool(updater);
    if (!tool.isExecutable() || tool.ownerId() != 0) {
        emit toastRequested(QStringLiteral("finn-update is not installed"), QStringLiteral("warning"));
        return;
    }

    // `finn-update apply` decompresses the verified slot image and writes it to
    // /dev/disk/by-partlabel/FINNOS_<inactive>, so it needs root. Running it
    // unprivileged is what made every install fail with exit 1 here, even
    // though the same command succeeds from a root shell.
    QString program = updater;
    QStringList full_args = {QStringLiteral("--json"), QStringLiteral("apply")};
    bool write_sudo_pw = false;
    if (::geteuid() != 0) {
        const QString sudo_bin = QStringLiteral("/usr/bin/sudo");
        if (!QFileInfo(sudo_bin).isExecutable()) {
            emit toastRequested(QStringLiteral("sudo is not available on this system"), QStringLiteral("error"));
            return;
        }
        program = sudo_bin;
        QStringList sudo_args;
        if (adminPassword.isEmpty() && !sudo_password_required_) {
            sudo_args << QStringLiteral("-n");
        } else if (!adminPassword.isEmpty()) {
            sudo_args << QStringLiteral("-S") << QStringLiteral("-p") << QString();
            write_sudo_pw = true;
        } else {
            emit toastRequested(QStringLiteral("Enter your administrator password to install updates"),
                                QStringLiteral("warning"));
            return;
        }
        sudo_args << updater << full_args;
        full_args = sudo_args;
    }

    update_applying_ = true;
    update_status_ = QCoreApplication::translate("FinnOS", "Downloading and staging A/B update...");
    emit updateChanged();

    auto* proc = new QProcess(this);
    connect(proc, &QProcess::finished, this, [this, proc](int code, QProcess::ExitStatus) {
        update_applying_ = false;
        const QByteArray raw = proc->readAllStandardOutput().trimmed();
        const QString err = QString::fromUtf8(proc->readAllStandardError()).trimmed();
        proc->deleteLater();
        if (code == 0) {
            update_available_ = false;
            update_staged_ = true;
            update_status_ = QCoreApplication::translate("FinnOS", "Update staged to inactive slot — restart to apply");
            emit toastRequested(update_status_, QStringLiteral("success"));
        } else {
            // finn-update reports the reason as JSON on stdout and exits
            // non-zero; prefer that over an empty stderr line.
            const QJsonDocument doc = QJsonDocument::fromJson(raw);
            const QString json_err =
                doc.isObject() ? doc.object().value(QStringLiteral("error")).toString() : QString();
            const QString msg = !json_err.isEmpty()
                                    ? json_err
                                    : (err.isEmpty() ? QStringLiteral("Update failed (exit %1)").arg(code)
                                                     : err.section(QLatin1Char('\n'), -1));
            // A cached sudo ticket may have expired since Settings opened.
            if (!sudo_password_required_ && json_err.isEmpty() && ::geteuid() != 0) {
                sudo_password_required_ = true;
                emit usersChanged();
            }
            update_status_ = msg;
            emit toastRequested(msg, QStringLiteral("error"));
        }
        emit updateChanged();
    });
    proc->start(program, full_args);
    if (write_sudo_pw) {
        proc->write((adminPassword + QLatin1Char('\n')).toUtf8());
        proc->closeWriteChannel();
    }
}

void SettingsController::copySystemSummary() {
    const QString summary = QStringLiteral(
        "%1 %2 (%3)\nDevice: %4\nProcessor: %5 (%6)\nGraphics: %7\nMemory: %8\nStorage: %9 (%10)\nDisplay: %11")
        .arg(os_name_, os_version_, kernel_version_, device_name_,
             cpu_primary_, cpu_suffix_, gpu_primary_,
             mem_primary_, disk_primary_, disk_suffix_, display_summary_);
    if (QClipboard* cb = QGuiApplication::clipboard()) {
        cb->setText(summary);
    }
    emit toastRequested(QStringLiteral("System specification copied to clipboard"), QStringLiteral("success"));
}

namespace {

QString sanitizeAvatarColorId(const QString& raw) {
    const QString cleaned = raw.trimmed().toLower();
    for (const auto& preset : finn::ui::FinnThemeManager::avatarPresets()) {
        if (preset.id == cleaned) return preset.id;
    }
    return QStringLiteral("blue");
}

QString readUserAvatarColor(const QString& homeDir, bool isCurrent) {
    if (isCurrent) {
        return sanitizeAvatarColorId(finn::ui::FinnThemeManager::instance().avatarColor());
    }
    if (homeDir.isEmpty()) return QStringLiteral("blue");
    QFile f(homeDir + QStringLiteral("/.config/finn/settings"));
    if (!f.open(QIODevice::ReadOnly | QIODevice::Text)) {
        return QStringLiteral("blue");
    }
    while (!f.atEnd()) {
        const QString line = QString::fromUtf8(f.readLine()).trimmed();
        if (line.startsWith(QLatin1String("avatar_color="))) {
            return sanitizeAvatarColorId(line.mid(13));
        }
    }
    return QStringLiteral("blue");
}

QString csvField(const QString& value) {
    QString escaped = value;
    escaped.replace(QLatin1Char('"'), QStringLiteral("\"\""));
    return QStringLiteral("\"") + escaped + QStringLiteral("\"");
}

QString lastLine(const QString& text) {
    QString last;
    for (const QString& line : text.split(QLatin1Char('\n'))) {
        const QString trimmed = line.trimmed();
        if (!trimmed.isEmpty()) last = trimmed;
    }
    return last;
}

// The helper prefixes its own diagnostics; the toast is for a person, so the
// program name is dropped and the explanation kept.
QString helperErrorMessage(const QByteArray& out, const QByteArray& err) {
    QString message = lastLine(QString::fromUtf8(err));
    if (message.isEmpty()) message = lastLine(QString::fromUtf8(out));
    const QString prefix = QStringLiteral("finn-accounts: ");
    if (message.startsWith(prefix)) message.remove(0, prefix.size());
    return message;
}

struct HelperResults {
    QVariantList rows;
    QString csv;
};

// The helper prints one header line and one row per account:
// username, password, ok (1/0), error. The saved file keeps exactly those
// columns — the helper's own report — quoted so a comma or a quote in a name
// or an error cannot split a record.
HelperResults parseHelperResults(const QByteArray& out) {
    HelperResults parsed;
    QString csv = QStringLiteral("username,password,ok,error\n");
    int username_col = -1;
    int password_col = -1;
    int ok_col = -1;
    int error_col = -1;
    for (const QString& raw : QString::fromUtf8(out).split(QLatin1Char('\n'))) {
        if (raw.isEmpty()) continue;
        const QStringList fields = raw.split(QLatin1Char('\t'));
        if (username_col < 0) {
            const int username = fields.indexOf(QStringLiteral("username"));
            const int password = fields.indexOf(QStringLiteral("password"));
            const int ok = fields.indexOf(QStringLiteral("ok"));
            if (username >= 0 && password >= 0 && ok >= 0) {
                username_col = username;
                password_col = password;
                ok_col = ok;
                error_col = fields.indexOf(QStringLiteral("error"));
            }
            continue;
        }
        if (fields.size() <= ok_col) continue;
        const QString username = fields.value(username_col);
        const QString password = fields.value(password_col);
        const QString ok_text = fields.value(ok_col);
        const QString error = error_col < 0
                                  ? fields.mid(ok_col + 1).join(QLatin1Char('\t'))
                                  : fields.value(error_col);
        const bool ok = ok_text == QLatin1String("1") ||
                        ok_text.compare(QLatin1String("true"), Qt::CaseInsensitive) == 0;
        QVariantMap row;
        row.insert(QStringLiteral("username"), username);
        row.insert(QStringLiteral("password"), password);
        row.insert(QStringLiteral("ok"), ok);
        row.insert(QStringLiteral("error"), error);
        row.insert(QStringLiteral("status"), ok ? QCoreApplication::translate("FinnOS", "Created")
                                                : QCoreApplication::translate("FinnOS", "Failed"));
        parsed.rows.append(row);
        csv += csvField(username) + QLatin1Char(',') + csvField(password) + QLatin1Char(',') +
               csvField(ok_text) + QLatin1Char(',') + csvField(error) + QLatin1Char('\n');
    }
    if (!parsed.rows.isEmpty()) parsed.csv = csv;
    return parsed;
}

} // namespace

void SettingsController::probeAccounts() {
    system_users_.clear();

    const struct passwd* cur_pw = ::getpwuid(::geteuid());
    const QString cur_name = (cur_pw && cur_pw->pw_name)
        ? QString::fromLocal8Bit(cur_pw->pw_name)
        : current_user_;

    const finn::sys::AccountList list = finn::sys::list_accounts(
        account_paths_, account_policy_, cur_name.toStdString());
    if (!list.error.empty()) {
        // An unreadable passwd leaves the page empty; inventing rows would
        // make a missing subsystem look like a working one. The flag lets
        // the page say so instead of fabricating a signed-in card.
        account_list_error_ = true;
        emit toastRequested(QCoreApplication::translate("FinnOS", "Could not read the account list"),
                            QStringLiteral("warning"));
        emit usersChanged();
        return;
    }
    account_list_error_ = false;

    for (const finn::sys::Account& account : list.accounts) {
        const QString username = QString::fromStdString(account.username);
        const QString home_dir = QString::fromStdString(account.home);
        bool enabled = account.enabled;
        bool enabled_known = account.enabled_known;
        bool active_session = account.active_session;
        bool is_admin = account.is_admin;
        // The unprivileged passwd/group read cannot see /etc/sudoers, so a
        // direct rule is only known once the root-only status list is merged.
        bool custom_sudo = false;
        if (status_known_) {
            const auto status = status_map_.constFind(username);
            if (status != status_map_.constEnd()) {
                enabled = status->value(QStringLiteral("enabled"), enabled).toBool();
                enabled_known =
                    status->value(QStringLiteral("enabledKnown"), enabled_known).toBool();
                active_session =
                    status->value(QStringLiteral("activeSession"), active_session).toBool();
                is_admin = status->value(QStringLiteral("isAdmin"), is_admin).toBool();
                custom_sudo =
                    status->value(QStringLiteral("customSudo"), custom_sudo).toBool();
            }
        }
        QVariantMap entry;
        entry.insert(QStringLiteral("username"), username);
        entry.insert(QStringLiteral("displayName"), QString::fromStdString(account.full_name));
        entry.insert(QStringLiteral("uid"), static_cast<int>(account.uid));
        entry.insert(QStringLiteral("homeDir"), home_dir);
        entry.insert(QStringLiteral("isCurrent"), account.is_current);
        entry.insert(QStringLiteral("isPrimary"), account.is_primary);
        entry.insert(QStringLiteral("isAdmin"), is_admin);
        entry.insert(QStringLiteral("customSudo"), custom_sudo);
        entry.insert(QStringLiteral("enabled"), enabled);
        entry.insert(QStringLiteral("enabledKnown"), enabled_known);
        entry.insert(QStringLiteral("activeSession"), active_session);
        entry.insert(QStringLiteral("isManaged"), account.is_managed);
        entry.insert(QStringLiteral("avatarColor"),
                     readUserAvatarColor(home_dir, account.is_current));
        system_users_.append(entry);
    }
    emit usersChanged();
}

bool SettingsController::currentUserIsAdmin() const {
    for (const QVariant& value : system_users_) {
        const QVariantMap account = value.toMap();
        if (account.value(QStringLiteral("isCurrent")).toBool()) {
            return account.value(QStringLiteral("isAdmin")).toBool();
        }
    }
    return false;
}

void SettingsController::refreshUsers() {
    probeAccounts();
    // The sudo probe runs off the UI thread: a stalled PAM stack must not
    // freeze Settings at launch. The flag starts conservative (a password
    // is required) and the probe updates it without blocking.
    if (::geteuid() == 0) {
        sudo_password_required_ = false;
        emit usersChanged();
        return;
    }
    const QString sudo_bin = QStandardPaths::findExecutable(QStringLiteral("sudo"));
    if (sudo_bin.isEmpty() || sudo_probe_) return;
    auto* probe = new QProcess(this);
    sudo_probe_ = probe;
    connect(probe, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this, probe](int code, QProcess::ExitStatus status) {
                probe->deleteLater();
                if (sudo_probe_ == probe) sudo_probe_ = nullptr;
                const bool passwordless = status == QProcess::NormalExit && code == 0;
                // The flag means "a password is required", so it has to move
                // when the probe disagrees with it. Comparing with the
                // negated flag left a passwordless sudo asking for a password
                // on every page that gates a button on the field.
                if (passwordless == sudo_password_required_) {
                    sudo_password_required_ = !passwordless;
                    emit usersChanged();
                }
            });
    connect(probe, &QProcess::errorOccurred, this,
            [this, probe](QProcess::ProcessError error) {
                if (error != QProcess::FailedToStart) return;
                probe->deleteLater();
                if (sudo_probe_ == probe) sudo_probe_ = nullptr;
            });
    probe->start(sudo_bin, {QStringLiteral("-n"), QStringLiteral("true")});
}

void SettingsController::logOut() {
    // The broker records a request for the login service and exits. Every
    // process it launched lives in its cgroup, so the session stops as one
    // unit; this controller is one of those processes.
    finn::SessionClient client;
    std::string error;
    if (!client.logout(&error)) {
        emit toastRequested(
            QCoreApplication::translate("FinnOS", "Could not log out. Try again."),
            QStringLiteral("error"));
    }
}

void SettingsController::unlockAccountStatus(const QString& adminPassword) {
    runHelper(QStringLiteral("list"), {QStringLiteral("--status")}, {}, adminPassword, false);
}

QVariantList SettingsController::parseAccountRows(const QString& text) {
    QVariantList rows;
    for (const finn::sys::AccountRow& row : finn::sys::parse_account_rows(text.toStdString())) {
        QVariantMap entry;
        entry.insert(QStringLiteral("fullName"), QString::fromStdString(row.full_name));
        entry.insert(QStringLiteral("username"), QString::fromStdString(row.username));
        entry.insert(QStringLiteral("isAdmin"), row.is_admin);
        entry.insert(QStringLiteral("error"), QString::fromStdString(row.error));
        rows.append(entry);
    }
    return rows;
}

void SettingsController::runHelper(const QString& verb, const QStringList& args,
                                   const QByteArray& secret, const QString& adminPassword,
                                   bool quiet) {
    if (user_action_busy_) {
        emit toastRequested(
            QCoreApplication::translate("FinnOS", "Another account action is in progress"),
            QStringLiteral("warning"));
        return;
    }

    QString helper = qEnvironmentVariable("FINN_ACCOUNTS_HELPER");
    if (helper.isEmpty()) helper = QStringLiteral("/usr/local/libexec/finn-accounts");

    QString program = helper;
    QStringList full_args;
    bool write_password = false;
    if (::geteuid() == 0) {
        full_args << verb;
    } else {
        const QString sudo_bin = QStandardPaths::findExecutable(QStringLiteral("sudo"));
        if (sudo_bin.isEmpty()) {
            emit toastRequested(
                QCoreApplication::translate("FinnOS", "sudo is not available on this system"),
                QStringLiteral("error"));
            return;
        }
        program = sudo_bin;
        if (!adminPassword.isEmpty()) {
            full_args << QStringLiteral("-S") << QStringLiteral("-p") << QString() << helper
                      << verb;
            write_password = true;
        } else {
            full_args << QStringLiteral("-n") << helper << verb;
        }
    }

    // A secret travels through a file the helper unlinks after reading it; an
    // empty file is how it is told to generate a password, so the file must be
    // created even when the payload is empty.
    QString secret_path;
    QStringList helper_args = args;
    if (!args.isEmpty() &&
        (args.constLast() == QLatin1String("--file") ||
         args.constLast() == QLatin1String("--password-file"))) {
        const QString run_dir = QStandardPaths::writableLocation(QStandardPaths::RuntimeLocation);
        const QString base_dir = (!run_dir.isEmpty() && QFileInfo(run_dir).isDir())
                                     ? run_dir
                                     : QDir::tempPath();
        QTemporaryFile file(base_dir + QStringLiteral("/finn-accounts-XXXXXX"));
        file.setAutoRemove(false);
        if (!file.open()) {
            emit toastRequested(
                QCoreApplication::translate("FinnOS", "Failed to stage credentials"),
                QStringLiteral("error"));
            return;
        }
        const bool written = file.write(secret) == secret.size();
        secret_path = file.fileName();
        file.close();
        if (!written) {
            QFile::remove(secret_path);
            emit toastRequested(
                QCoreApplication::translate("FinnOS", "Failed to stage credentials"),
                QStringLiteral("error"));
            return;
        }
        QFile::setPermissions(secret_path, QFileDevice::ReadOwner | QFileDevice::WriteOwner);
        helper_args << secret_path;
    }
    full_args.append(helper_args);

    user_action_busy_ = true;
    emit usersChanged();

    auto* proc = new QProcess(this);
    connect(proc, &QProcess::errorOccurred, this,
            [this, proc, secret_path](QProcess::ProcessError error) {
                if (error != QProcess::FailedToStart) return;
                if (!secret_path.isEmpty()) QFile::remove(secret_path);
                user_action_busy_ = false;
                emit toastRequested(
                    QCoreApplication::translate("FinnOS", "Could not start finn-accounts"),
                    QStringLiteral("error"));
                emit usersChanged();
                proc->deleteLater();
            });
    connect(proc, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this, proc, verb, secret_path, adminPassword, quiet](
                int code, QProcess::ExitStatus status) {
                if (!secret_path.isEmpty()) QFile::remove(secret_path);
                const QByteArray out = proc->readAllStandardOutput();
                const QByteArray err = proc->readAllStandardError();
                proc->deleteLater();
                user_action_busy_ = false;
                const bool ok = status == QProcess::NormalExit && code == 0;
                handleHelperFinished(verb, ok, out, err);
                if (!ok || quiet) return;
                if (verb == QLatin1String("list")) {
                    emit toastRequested(
                        QCoreApplication::translate("FinnOS", "Account status unlocked"),
                        QStringLiteral("success"));
                    return;
                }
                QString message;
                if (verb == QLatin1String("create")) {
                    message = QCoreApplication::translate("FinnOS", "Account created");
                } else if (verb == QLatin1String("import")) {
                    message = QCoreApplication::translate("FinnOS", "Accounts created");
                } else if (verb == QLatin1String("set-role")) {
                    message = QCoreApplication::translate("FinnOS", "Account role updated");
                } else if (verb == QLatin1String("set-enabled")) {
                    message = QCoreApplication::translate("FinnOS", "Account status updated");
                } else if (verb == QLatin1String("passwd")) {
                    message = QCoreApplication::translate("FinnOS", "Account password updated");
                } else if (verb == QLatin1String("delete")) {
                    message = QCoreApplication::translate("FinnOS", "Account deleted");
                }
                emit toastRequested(message, QStringLiteral("success"));
                refreshStatus(adminPassword);
            });
    proc->start(program, full_args);
    if (write_password) {
        proc->write((adminPassword + QLatin1Char('\n')).toUtf8());
        proc->closeWriteChannel();
    }
}

void SettingsController::handleHelperFinished(const QString& verb, bool ok,
                                              const QByteArray& out, const QByteArray& err) {
    if (verb == QLatin1String("passwd")) {
        const QString target = password_target_;
        password_target_.clear();
        if (ok) emit passwordChanged(target);
    }

    // create and import report their rows on stdout whether the batch succeeds
    // or fails; those rows are the account table the page shows, so a failed
    // batch keeps its per-account reasons instead of only stderr's last line.
    HelperResults results;
    const bool result_verb =
        verb == QLatin1String("create") || verb == QLatin1String("import");
    if (result_verb) {
        results = parseHelperResults(out);
        if (!results.rows.isEmpty()) {
            import_results_ = results.rows;
            import_results_csv_ = results.csv;
        }
    }

    if (ok) {
        sudo_password_required_ = false;
        if (verb == QLatin1String("list")) {
            // The header is the helper's contract; a row is merged only when
            // its column was named, so a format change cannot silently mark
            // every account as enabled.
            QHash<QString, QVariantMap> statuses;
            bool header_found = false;
            int username_col = -1;
            int enabled_col = -1;
            int known_col = -1;
            int active_col = -1;
            int admin_col = -1;
            int custom_col = -1;
            for (const QString& raw : QString::fromUtf8(out).split(QLatin1Char('\n'))) {
                if (raw.isEmpty()) continue;
                const QStringList fields = raw.split(QLatin1Char('\t'));
                if (!header_found) {
                    const int username = fields.indexOf(QStringLiteral("username"));
                    const int enabled = fields.indexOf(QStringLiteral("enabled"));
                    const int known = fields.indexOf(QStringLiteral("enabledKnown"));
                    const int active = fields.indexOf(QStringLiteral("activeSession"));
                    const int admin = fields.indexOf(QStringLiteral("isAdmin"));
                    const int custom = fields.indexOf(QStringLiteral("customSudo"));
                    if (username >= 0 && enabled >= 0 && known >= 0 && active >= 0 &&
                        admin >= 0 && custom >= 0) {
                        username_col = username;
                        enabled_col = enabled;
                        known_col = known;
                        active_col = active;
                        admin_col = admin;
                        custom_col = custom;
                        header_found = true;
                    }
                    continue;
                }
                if (fields.size() <= username_col) continue;
                QVariantMap status;
                status.insert(QStringLiteral("enabled"),
                              fields.value(enabled_col) == QLatin1String("true"));
                status.insert(QStringLiteral("enabledKnown"),
                              fields.value(known_col) == QLatin1String("true"));
                status.insert(QStringLiteral("activeSession"),
                              fields.value(active_col) == QLatin1String("true"));
                status.insert(QStringLiteral("isAdmin"),
                              fields.value(admin_col) == QLatin1String("true"));
                status.insert(QStringLiteral("customSudo"),
                              fields.value(custom_col) == QLatin1String("true"));
                statuses.insert(fields.value(username_col), status);
            }
            if (header_found) {
                status_map_ = statuses;
                status_known_ = true;
                probeAccounts();
            }
        }
        emit usersChanged();
        return;
    }

    if (!results.rows.isEmpty()) {
        // Rows on stdout mean the helper ran as root, so the credentials were
        // accepted even though the batch failed.
        sudo_password_required_ = false;
        QString first_error;
        for (const QVariant& value : results.rows) {
            const QString error = value.toMap().value(QStringLiteral("error")).toString();
            if (!error.isEmpty()) {
                first_error = error;
                break;
            }
        }
        emit toastRequested(first_error.isEmpty()
                                ? QCoreApplication::translate("FinnOS", "Account operation failed")
                                : first_error,
                            QStringLiteral("error"));
        emit usersChanged();
        return;
    }

    const QString combined =
        QString::fromUtf8(err) + QLatin1Char('\n') + QString::fromUtf8(out);
    if (combined.contains(QLatin1String("Sorry, try again"))) {
        sudo_password_required_ = true;
        emit toastRequested(QCoreApplication::translate("FinnOS", "Incorrect admin password"),
                            QStringLiteral("error"));
    } else if (combined.contains(QLatin1String("a password is required"))) {
        sudo_password_required_ = true;
        emit toastRequested(
            QCoreApplication::translate("FinnOS", "Administrator password required"),
            QStringLiteral("warning"));
    } else {
        QString message = helperErrorMessage(out, err);
        if (message.isEmpty()) {
            message = QCoreApplication::translate("FinnOS", "Account operation failed");
        }
        emit toastRequested(message, QStringLiteral("error"));
    }
    emit usersChanged();
}

void SettingsController::refreshStatus(const QString& adminPassword) {
    runHelper(QStringLiteral("list"), {QStringLiteral("--status")}, {}, adminPassword, true);
}

void SettingsController::createAccount(const QString& fullName, const QString& username,
                                       const QString& password, bool isAdmin,
                                       const QString& avatarColor, const QString& adminPassword) {
    const QStringList args{
        QStringLiteral("--full-name"), fullName,
        QStringLiteral("--username"), username,
        QStringLiteral("--role"), isAdmin ? QStringLiteral("admin") : QStringLiteral("standard"),
        QStringLiteral("--avatar-color"), sanitizeAvatarColorId(avatarColor),
        QStringLiteral("--password-file"),
    };
    runHelper(QStringLiteral("create"), args, password.toUtf8(), adminPassword, false);
}

void SettingsController::createAccounts(const QString& text, const QString& adminPassword) {
    const QVariantList rows = parseAccountRows(text);
    if (rows.isEmpty()) {
        emit toastRequested(QCoreApplication::translate("FinnOS", "Enter at least one account"),
                            QStringLiteral("warning"));
        return;
    }

    QString tsv;
    QString first_error;
    for (const QVariant& value : rows) {
        const QVariantMap row = value.toMap();
        const QString error = row.value(QStringLiteral("error")).toString();
        if (!error.isEmpty()) {
            if (first_error.isEmpty()) first_error = error;
            continue;
        }
        tsv += row.value(QStringLiteral("fullName")).toString() + QLatin1Char('\t') +
               row.value(QStringLiteral("username")).toString() + QLatin1Char('\t') +
               (row.value(QStringLiteral("isAdmin")).toBool() ? QStringLiteral("admin")
                                                             : QStringLiteral("standard")) +
               QLatin1Char('\t') + QLatin1Char('\n');
    }
    // The helper re-validates the batch, but refusing here keeps the password
    // prompt and the privileged process out of a request already known to fail.
    if (!first_error.isEmpty()) {
        emit toastRequested(
            QCoreApplication::translate("FinnOS", "Cannot create accounts: %1").arg(first_error),
            QStringLiteral("warning"));
        return;
    }

    runHelper(QStringLiteral("import"), {QStringLiteral("--file")}, tsv.toUtf8(),
              adminPassword, false);
}

void SettingsController::setAccountRole(const QString& username, bool isAdmin,
                                        const QString& adminPassword) {
    const QStringList args{
        QStringLiteral("--username"), username,
        QStringLiteral("--role"), isAdmin ? QStringLiteral("admin") : QStringLiteral("standard"),
    };
    runHelper(QStringLiteral("set-role"), args, {}, adminPassword, false);
}

void SettingsController::setAccountEnabled(const QString& username, bool enabled,
                                           const QString& adminPassword) {
    const QStringList args{
        QStringLiteral("--username"), username,
        QStringLiteral("--enabled"), enabled ? QStringLiteral("true") : QStringLiteral("false"),
    };
    runHelper(QStringLiteral("set-enabled"), args, {}, adminPassword, false);
}

void SettingsController::changeAccountPassword(const QString& username,
                                               const QString& newPassword,
                                               const QString& adminPassword, bool mustChange) {
    QStringList args{QStringLiteral("--username"), username};
    if (mustChange) args << QStringLiteral("--must-change");
    args << QStringLiteral("--password-file");
    // runHelper owns the busy gate; only a job that actually starts may
    // claim the password target, or a refused call would be reported as
    // the previous job's success. runHelper sets it via this lambda-free
    // path: set it only when no action is in flight.
    if (user_action_busy_) {
        runHelper(QStringLiteral("passwd"), args, newPassword.toUtf8(), adminPassword, false);
        return;
    }
    password_target_ = username;
    runHelper(QStringLiteral("passwd"), args, newPassword.toUtf8(), adminPassword, false);
}

void SettingsController::deleteAccount(const QString& username, const QString& adminPassword,
                                       bool removeHome) {
    QStringList args{QStringLiteral("--username"), username};
    if (removeHome) args << QStringLiteral("--remove-home");
    runHelper(QStringLiteral("delete"), args, {}, adminPassword, false);
}

void SettingsController::copyImportResults() {
    if (import_results_csv_.isEmpty()) {
        emit toastRequested(
            QCoreApplication::translate("FinnOS", "There are no account results to copy"),
            QStringLiteral("warning"));
        return;
    }
    QClipboard* clipboard = QGuiApplication::clipboard();
    if (clipboard == nullptr) {
        emit toastRequested(QCoreApplication::translate("FinnOS", "Clipboard is not available"),
                            QStringLiteral("warning"));
        return;
    }
    clipboard->setText(import_results_csv_);
    emit toastRequested(
        QCoreApplication::translate("FinnOS", "Account results copied to the clipboard"),
        QStringLiteral("success"));
}

void SettingsController::saveImportResults() {
    if (import_results_csv_.isEmpty()) {
        emit toastRequested(
            QCoreApplication::translate("FinnOS", "There are no account results to save"),
            QStringLiteral("warning"));
        return;
    }
    QString directory = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
    if (directory.isEmpty()) directory = QDir::homePath();
    QDir().mkpath(directory);
    const QString path = directory + QStringLiteral("/finn-accounts-%1.csv")
                                           .arg(QDateTime::currentDateTime().toString(
                                               QStringLiteral("yyyy-MM-dd-HHmmss")));

    // QSaveFile writes a temporary file and renames it, so the generated
    // passwords are never briefly world-readable in the download folder.
    QSaveFile file(path);
    if (!file.open(QIODevice::WriteOnly)) {
        emit toastRequested(
            QCoreApplication::translate("FinnOS", "Could not write %1").arg(path),
            QStringLiteral("error"));
        return;
    }
    file.write(import_results_csv_.toUtf8());
    file.setPermissions(QFileDevice::ReadOwner | QFileDevice::WriteOwner);
    if (!file.commit()) {
        emit toastRequested(
            QCoreApplication::translate("FinnOS", "Could not write %1").arg(path),
            QStringLiteral("error"));
        return;
    }
    emit toastRequested(
        QCoreApplication::translate("FinnOS", "Account results saved to %1").arg(path),
        QStringLiteral("success"));
}

}  // namespace finn::apps
