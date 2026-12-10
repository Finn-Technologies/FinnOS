// C++20 System Settings backend implementation for finn-settings.

#include "settings_controller.hpp"

#include <FinnSDK/FinnSDK.hpp>
#include "common/paths.hpp"
#include "common/pointer_tuning.hpp"
#include "compat/android_runner.hpp"
#include "compat/wine_runner.hpp"
#include "system/display_modes.hpp"
#include "system/sys_files.hpp"

#include <QClipboard>
#include <QCoreApplication>
#include <QDateTime>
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
#include <QThread>
#include <QTimer>
#include <QUrl>
#include <algorithm>
#include <cmath>
#include <grp.h>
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

}  // namespace

SettingsController::SettingsController(QObject* parent)
    : QObject(parent), services_(this), display_process_(this), wallpaper_watcher_(this) {
    probeHardwareStatic();
    probeDisplayModes();
    probeWallpapers();
    setupWallpaperWatchers();
    probeCompatRuntimes();
    loadPersistedSettings();
    probeSystemUsers();

    // Check once whether passwordless sudo is available so the Users UI knows
    // whether to prompt for an administrator password.
    if (::geteuid() == 0) {
        sudo_password_required_ = false;
    } else {
        const QString sudo_bin = QStandardPaths::findExecutable(QStringLiteral("sudo"));
        if (!sudo_bin.isEmpty()) {
            sudo_password_required_ = (QProcess::execute(sudo_bin, {QStringLiteral("-n"), QStringLiteral("true")}) != 0);
        }
    }

    connect(&services_, &finn::sys::FinnDesktopServices::stateUpdated,
            this, &SettingsController::hardwareChanged);
    connect(&services_, &finn::sys::FinnDesktopServices::wifiConnectFinished,
            this, [this](bool, const QString&, const QString& message) {
                wifi_message_ = message;
                emit hardwareChanged();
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
    os_version_ = ver.isEmpty() ? QStringLiteral("1.0.0") : ver;
    kernel_version_ = QSysInfo::kernelType() + QLatin1Char(' ') + QSysInfo::kernelVersion();
    arch_ = QSysInfo::currentCpuArchitecture();

    // Device name
    QString product = read_first_line(QStringLiteral("/sys/class/dmi/id/product_name"));
    if (product.isEmpty() || product.contains(QStringLiteral("Standard PC"), Qt::CaseInsensitive)) {
        product = QStringLiteral("FinnOS Workstation");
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
    } else {
        cpu_primary_ = cpu_raw.isEmpty() ? arch_ : cpu_raw;
        const int cores = qMax(1, QThread::idealThreadCount());
        cpu_suffix_ = QCoreApplication::translate("FinnOS", "%1 cores").arg(cores);
    }

    // Graphics probe
#ifdef __APPLE__
    gpu_primary_ = cpu_primary_.contains(QStringLiteral("Apple"), Qt::CaseInsensitive)
                       ? QCoreApplication::translate("FinnOS", "Apple Integrated GPU")
                       : QCoreApplication::translate("FinnOS", "Metal Graphics");
    gpu_suffix_ = QStringLiteral("Qt 6 RHI");
#else
    gpu_primary_ = QStringLiteral("Wayland DRM / KMS");
    gpu_suffix_ = QCoreApplication::translate("FinnOS", "Qt 6 Scene Graph");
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
    mem_primary_ = format_bytes_gb(mem_bytes);
    mem_suffix_ = QCoreApplication::translate("FinnOS", "Unified Memory");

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

    // Display probe
    if (QScreen* s = QGuiApplication::primaryScreen()) {
        const QSize sz = s->size();
        const int hz = qRound(s->refreshRate());
        display_summary_ = QStringLiteral("%1 x %2 @ %3 Hz")
                               .arg(sz.width())
                               .arg(sz.height())
                               .arg(hz > 0 ? hz : 60);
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

QString SettingsController::dnsSummary() const {
    QStringList servers;
    QFile f(QStringLiteral("/etc/resolv.conf"));
    if (f.open(QIODevice::ReadOnly | QIODevice::Text)) {
        while (!f.atEnd()) {
            const QString line = QString::fromUtf8(f.readLine()).trimmed();
            if (line.startsWith(QLatin1String("nameserver "))) {
                const QString ip = line.mid(11).trimmed().section(QLatin1Char(' '), 0, 0);
                if (!ip.isEmpty() && !servers.contains(ip)) servers.append(ip);
            }
        }
    }
    return servers.isEmpty() ? QStringLiteral("Automatic") : servers.join(QStringLiteral(", "));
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
            } else if (addr.protocol() == QAbstractSocket::IPv6Protocol &&
                       !addr.isLinkLocal() && ipv6.isEmpty()) {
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

        QVariantMap m;
        m.insert(QStringLiteral("name"), name);
        m.insert(QStringLiteral("type"), kind);
        m.insert(QStringLiteral("connected"), up && running && (!ipv4.isEmpty() || !ipv6.isEmpty()));
        m.insert(QStringLiteral("up"), up && running);
        m.insert(QStringLiteral("ipv4"), ipv4);
        m.insert(QStringLiteral("ipv6"), ipv6);
        m.insert(QStringLiteral("mac"), iface.hardwareAddress());
        m.insert(QStringLiteral("speed"), speed);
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

QString SettingsController::audioDeviceName() const {
    const auto& a = services_.audio();
    if (!a.available) {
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
    finn::ui::FinnThemeManager::instance().setPointerSpeed(clamped);
    emit pointerSettingsChanged();
}

void SettingsController::setScrollSpeed(double v) {
    const double clamped = finn::input::clamp_scroll_speed(v);
    if (std::abs(clamped - scroll_speed_) < 0.005) return;
    scroll_speed_ = clamped;
    finn::ui::FinnThemeManager::instance().setScrollSpeed(clamped);
    emit pointerSettingsChanged();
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
    emit hardwareChanged();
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
    if (!services_.audio().available) return;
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
    if (!services_.audio().available) {
        emit toastRequested(
            QStringLiteral("Audio output unavailable — cannot preview \"%1\"").arg(alert_sound_),
            QStringLiteral("warning"));
        return;
    }
    emit toastRequested(
        QStringLiteral("Previewing alert sound: %1").arg(alert_sound_),
        QStringLiteral("info"));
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

QPair<QString, QString> iconAndTintForSection(const QString& title) {
    const QString lower = title.toLower();
    if (lower.contains(QLatin1String("secur")) || lower.contains(QLatin1String("privac")) ||
        lower.contains(QLatin1String("crypto")) || lower.contains(QLatin1String("trust"))) {
        return {QStringLiteral("shield"), QStringLiteral("#22C55E")};
    }
    if (lower.contains(QLatin1String("perform")) || lower.contains(QLatin1String("speed")) ||
        lower.contains(QLatin1String("kernel")) || lower.contains(QLatin1String("core"))) {
        return {QStringLiteral("cpu"), QStringLiteral("#007BFF")};
    }
    if (lower.contains(QLatin1String("ui")) || lower.contains(QLatin1String("design")) ||
        lower.contains(QLatin1String("appear")) || lower.contains(QLatin1String("theme")) ||
        lower.contains(QLatin1String("interface")) || lower.contains(QLatin1String("visual"))) {
        return {QStringLiteral("swatch-book"), QStringLiteral("#8B5CF6")};
    }
    if (lower.contains(QLatin1String("display")) || lower.contains(QLatin1String("graphic")) ||
        lower.contains(QLatin1String("compositor")) || lower.contains(QLatin1String("window"))) {
        return {QStringLiteral("display"), QStringLiteral("#06B6D4")};
    }
    if (lower.contains(QLatin1String("network")) || lower.contains(QLatin1String("wi-fi")) ||
        lower.contains(QLatin1String("wifi")) || lower.contains(QLatin1String("connect"))) {
        return {QStringLiteral("wifi"), QStringLiteral("#007BFF")};
    }
    if (lower.contains(QLatin1String("app")) || lower.contains(QLatin1String("store")) ||
        lower.contains(QLatin1String("compat")) || lower.contains(QLatin1String("package"))) {
        return {QStringLiteral("package"), QStringLiteral("#6366F1")};
    }
    if (lower.contains(QLatin1String("fix")) || lower.contains(QLatin1String("stabil")) ||
        lower.contains(QLatin1String("bug")) || lower.contains(QLatin1String("improv"))) {
        return {QStringLiteral("sliders"), QStringLiteral("#F59E0B")};
    }
    if (lower.contains(QLatin1String("power")) || lower.contains(QLatin1String("battery"))) {
        return {QStringLiteral("battery-charging"), QStringLiteral("#22C55E")};
    }
    return {QStringLiteral("update"), QStringLiteral("#007BFF")};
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
        const auto [icon, tint] = iconAndTintForSection(heading);
        QVariantMap sec;
        sec.insert(QStringLiteral("title"), heading);
        sec.insert(QStringLiteral("icon"), icon);
        sec.insert(QStringLiteral("tint"), tint);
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

    auto* proc = new QProcess(this);
    connect(proc, &QProcess::finished, this, [this, proc](int code, QProcess::ExitStatus) {
        const QByteArray raw = proc->readAllStandardOutput().trimmed();
        proc->deleteLater();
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
                if (notesVal.isString()) {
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
    QString updater = QStandardPaths::findExecutable(QStringLiteral("finn-update"));
    if (updater.isEmpty() && QFileInfo::exists(QStringLiteral("/usr/local/bin/finn-update"))) {
        updater = QStringLiteral("/usr/local/bin/finn-update");
    }
    if (updater.isEmpty()) {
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
        const QString sudo_bin = QStandardPaths::findExecutable(QStringLiteral("sudo"));
        if (sudo_bin.isEmpty()) {
            emit toastRequested(QStringLiteral("sudo is not available on this system"), QStringLiteral("error"));
            return;
        }
        program = sudo_bin;
        QStringList sudo_args;
        if (!sudo_password_required_) {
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

} // namespace

void SettingsController::probeSystemUsers() {
    system_users_.clear();

    QSet<QString> admin_members;
    for (const char* grp_name : {"wheel", "sudo"}) {
        if (const struct group* gr = ::getgrnam(grp_name)) {
            if (gr->gr_mem) {
                for (char** m = gr->gr_mem; *m; ++m) {
                    admin_members.insert(QString::fromLocal8Bit(*m));
                }
            }
        }
    }

    const struct passwd* cur_pw = ::getpwuid(::getuid());
    const QString cur_name = (cur_pw && cur_pw->pw_name)
        ? QString::fromLocal8Bit(cur_pw->pw_name)
        : current_user_;

    QVariantList others;
    ::setpwent();
    while (const struct passwd* pw = ::getpwent()) {
        if (!pw->pw_name || !pw->pw_shell) continue;
        if (pw->pw_uid < 500 || pw->pw_uid >= 65534) continue;
        const QString sh = QString::fromLocal8Bit(pw->pw_shell);
        if (sh.isEmpty() || sh.endsWith(QLatin1String("/nologin")) ||
            sh.endsWith(QLatin1String("/false")) || sh.endsWith(QLatin1String("/sync"))) {
            continue;
        }
        const QString uname = QString::fromLocal8Bit(pw->pw_name);
        QString display = pw->pw_gecos
            ? QString::fromLocal8Bit(pw->pw_gecos).section(QLatin1Char(','), 0, 0).trimmed()
            : QString();
        if (display.isEmpty()) {
            display = uname;
            if (!display.isEmpty()) display[0] = display[0].toUpper();
        }
        const QString home_dir = pw->pw_dir ? QString::fromLocal8Bit(pw->pw_dir) : QString();
        const bool is_cur = (uname == cur_name);
        QVariantMap u;
        u.insert(QStringLiteral("username"), uname);
        u.insert(QStringLiteral("displayName"), display);
        u.insert(QStringLiteral("uid"), static_cast<int>(pw->pw_uid));
        u.insert(QStringLiteral("homeDir"), home_dir);
        u.insert(QStringLiteral("isCurrent"), is_cur);
        u.insert(QStringLiteral("isAdmin"), admin_members.contains(uname));
        u.insert(QStringLiteral("avatarColor"), readUserAvatarColor(home_dir, is_cur));
        if (is_cur) {
            system_users_.prepend(u);
        } else {
            others.append(u);
        }
    }
    ::endpwent();
    for (const QVariant& v : others) system_users_.append(v);
    emit usersChanged();
}

void SettingsController::refreshUsers() {
    probeSystemUsers();
}

void SettingsController::runPrivilegedUserScript(const QString& script,
                                                 const QStringList& args,
                                                 const QString& secretPayload,
                                                 const QString& adminPassword,
                                                 const QString& successMsg) {
    if (user_action_busy_) return;

    QString secret_path;
    if (!secretPayload.isEmpty()) {
        const QString run_dir = QStandardPaths::writableLocation(QStandardPaths::RuntimeLocation);
        const QString base_dir = !run_dir.isEmpty() ? run_dir : QDir::tempPath();
        secret_path = base_dir + QStringLiteral("/finn-user-secret-%1.tmp").arg(::getpid());
        QFile sf(secret_path);
        if (!sf.open(QIODevice::WriteOnly | QIODevice::Truncate)) {
            emit toastRequested(QStringLiteral("Failed to stage credentials"), QStringLiteral("error"));
            return;
        }
        ::chmod(secret_path.toLocal8Bit().constData(), 0600);
        sf.write(secretPayload.toUtf8());
        sf.close();
    }

    QString program;
    QStringList full_args;
    bool write_sudo_pw = false;

    if (::geteuid() == 0) {
        program = QStringLiteral("/bin/bash");
        full_args << QStringLiteral("-c") << script << QStringLiteral("finn-user-mgmt");
    } else {
        const QString sudo_bin = QStandardPaths::findExecutable(QStringLiteral("sudo"));
        if (sudo_bin.isEmpty()) {
            if (!secret_path.isEmpty()) QFile::remove(secret_path);
            emit toastRequested(QStringLiteral("sudo is not available on this system"), QStringLiteral("error"));
            return;
        }
        program = sudo_bin;
        if (!sudo_password_required_) {
            full_args << QStringLiteral("-n");
        } else if (!adminPassword.isEmpty()) {
            full_args << QStringLiteral("-S") << QStringLiteral("-p") << QString();
            write_sudo_pw = true;
        } else {
            if (!secret_path.isEmpty()) QFile::remove(secret_path);
            emit toastRequested(QStringLiteral("Enter your administrator password to apply user changes"),
                                QStringLiteral("warning"));
            return;
        }
        full_args << QStringLiteral("/bin/bash") << QStringLiteral("-c") << script
                  << QStringLiteral("finn-user-mgmt");
    }
    full_args.append(args);
    if (!secret_path.isEmpty()) full_args.append(secret_path);

    user_action_busy_ = true;
    emit usersChanged();

    auto* proc = new QProcess(this);
    proc->setProcessChannelMode(QProcess::MergedChannels);
    connect(proc, qOverload<int, QProcess::ExitStatus>(&QProcess::finished), this,
            [this, proc, secret_path, successMsg](int code, QProcess::ExitStatus st) {
                if (!secret_path.isEmpty()) QFile::remove(secret_path);
                const QString out = QString::fromUtf8(proc->readAllStandardOutput()).trimmed();
                proc->deleteLater();
                user_action_busy_ = false;
                probeSystemUsers();
                if (st == QProcess::NormalExit && code == 0) {
                    emit toastRequested(successMsg, QStringLiteral("success"));
                } else {
                    const QString last = out.section(QLatin1Char('\n'), -1).trimmed();
                    emit toastRequested(last.isEmpty()
                                            ? QStringLiteral("User operation failed (exit %1)").arg(code)
                                            : last,
                                        QStringLiteral("error"));
                }
            });
    proc->start(program, full_args);
    if (write_sudo_pw) {
        proc->write((adminPassword + QLatin1Char('\n')).toUtf8());
        proc->closeWriteChannel();
    }
}

void SettingsController::createUser(const QString& fullName,
                                    const QString& username,
                                    const QString& password,
                                    bool isAdmin,
                                    const QString& adminPassword,
                                    const QString& avatarColor) {
    const QString uname = username.trimmed().toLower();
    static const QRegularExpression kUserRe(QStringLiteral("^[a-z_][a-z0-9_-]{0,31}$"));
    if (!kUserRe.match(uname).hasMatch() || uname == QLatin1String("root")) {
        emit toastRequested(QStringLiteral("Username must start with a lowercase letter and use only a-z, 0-9, _, -"),
                            QStringLiteral("warning"));
        return;
    }
    if (::getpwnam(uname.toLocal8Bit().constData()) != nullptr) {
        emit toastRequested(QStringLiteral("User '%1' already exists").arg(uname), QStringLiteral("warning"));
        return;
    }
    if (isAdmin && password.isEmpty()) {
        emit toastRequested(QStringLiteral("Administrator accounts require a password"), QStringLiteral("warning"));
        return;
    }
    QString safe_name = fullName.trimmed();
    safe_name.remove(QRegularExpression(QStringLiteral("[:,;\\r\\n\\t]")));
    if (safe_name.isEmpty()) {
        safe_name = uname;
        safe_name[0] = safe_name[0].toUpper();
    }
    const QString safe_avatar = sanitizeAvatarColorId(avatarColor);

    const QString script = QStringLiteral(
        "set -e\n"
        "UNAME=\"$1\"; FNAME=\"$2\"; ADMIN=\"$3\"; AVATAR=\"$4\"; PWFILE=\"$5\"\n"
        "GROUPS_LIST=\"\"\n"
        "if [ \"$ADMIN\" = \"1\" ]; then GROUPS_LIST=\"wheel\"; fi\n"
        "for g in input video render seat finn; do\n"
        "  if getent group \"$g\" >/dev/null 2>&1; then\n"
        "    GROUPS_LIST=\"${GROUPS_LIST:+${GROUPS_LIST},}${g}\"\n"
        "  fi\n"
        "done\n"
        "if [ -n \"$GROUPS_LIST\" ]; then\n"
        "  useradd -m -c \"$FNAME\" -G \"$GROUPS_LIST\" -s /bin/bash \"$UNAME\"\n"
        "else\n"
        "  useradd -m -c \"$FNAME\" -s /bin/bash \"$UNAME\"\n"
        "fi\n"
        "if [ \"$ADMIN\" = \"1\" ]; then\n"
        "  mkdir -p /etc/sudoers.d\n"
        "  if [ ! -f /etc/sudoers.d/10-wheel ]; then\n"
        "    printf '%%wheel ALL=(ALL:ALL) ALL\\n' > /etc/sudoers.d/10-wheel\n"
        "    chmod 0440 /etc/sudoers.d/10-wheel\n"
        "  fi\n"
        "fi\n"
        "if [ -n \"$PWFILE\" ] && [ -f \"$PWFILE\" ]; then\n"
        "  PW=$(cat \"$PWFILE\")\n"
        "  rm -f \"$PWFILE\"\n"
        "  printf '%s:%s\\n' \"$UNAME\" \"$PW\" | chpasswd\n"
        "else\n"
        "  passwd -d \"$UNAME\" >/dev/null 2>&1 || true\n"
        "fi\n"
        "UHOME=$(getent passwd \"$UNAME\" | cut -d: -f6)\n"
        "UGRP=$(id -gn \"$UNAME\" 2>/dev/null || echo \"$UNAME\")\n"
        "if [ -n \"$UHOME\" ] && [ -d \"$UHOME\" ]; then\n"
        "  install -d -m 0755 -o \"$UNAME\" -g \"$UGRP\" \"$UHOME/.config/finn\"\n"
        "  printf 'done\\n' > \"$UHOME/.config/finn/oobe_complete\"\n"
        "  printf 'avatar_color=%s\\n' \"$AVATAR\" > \"$UHOME/.config/finn/settings\"\n"
        "  chown -R \"$UNAME:$UGRP\" \"$UHOME/.config/finn\"\n"
        "fi\n"
    );

    runPrivilegedUserScript(script,
                            {uname, safe_name, isAdmin ? QStringLiteral("1") : QStringLiteral("0"), safe_avatar},
                            password,
                            adminPassword,
                            QStringLiteral("Created user %1 (@%2)").arg(safe_name, uname));
}

void SettingsController::changeUserPassword(const QString& username,
                                            const QString& newPassword,
                                            const QString& adminPassword) {
    const QString uname = username.trimmed();
    if (uname.isEmpty() || uname == QLatin1String("root") ||
        ::getpwnam(uname.toLocal8Bit().constData()) == nullptr) {
        emit toastRequested(QStringLiteral("Invalid user account"), QStringLiteral("error"));
        return;
    }
    if (newPassword.isEmpty()) {
        emit toastRequested(QStringLiteral("New password cannot be empty"), QStringLiteral("warning"));
        return;
    }
    const QString script = QStringLiteral(
        "set -e\n"
        "UNAME=\"$1\"; PWFILE=\"$2\"\n"
        "PW=$(cat \"$PWFILE\")\n"
        "rm -f \"$PWFILE\"\n"
        "printf '%s:%s\\n' \"$UNAME\" \"$PW\" | chpasswd\n"
    );
    runPrivilegedUserScript(script, {uname}, newPassword, adminPassword,
                            QStringLiteral("Updated password for %1").arg(uname));
}

void SettingsController::deleteUser(const QString& username, const QString& adminPassword) {
    const QString uname = username.trimmed();
    const struct passwd* cur_pw = ::getpwuid(::getuid());
    const QString cur_name = (cur_pw && cur_pw->pw_name)
        ? QString::fromLocal8Bit(cur_pw->pw_name)
        : current_user_;
    if (uname.isEmpty() || uname == QLatin1String("root") || uname == cur_name) {
        emit toastRequested(QStringLiteral("Cannot remove the active user or root"), QStringLiteral("warning"));
        return;
    }
    const QString script = QStringLiteral(
        "set -e\n"
        "userdel -r \"$1\"\n"
    );
    runPrivilegedUserScript(script, {uname}, QString(), adminPassword,
                            QStringLiteral("Removed user %1").arg(uname));
}

}  // namespace finn::apps
