#include "system/display_modes.hpp"
#include "system/login_session.hpp"

#include <QDir>
#include <QFile>
#include <QFileInfo>
#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QProcess>
#include <QSaveFile>

#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

#include <algorithm>
#include <cerrno>
#include <cstdlib>
#include <iomanip>
#include <iostream>
#include <sstream>
#include <string>
#include <string_view>

namespace {

using finn::sys::DisplayMode;
using finn::sys::DisplayModeProbe;

std::string build_modeline(const DisplayMode& mode) {
    const int h_total = mode.width + 160;
    const int v_total = mode.height + 20;
    const double pixel_clock =
        static_cast<double>(h_total) * static_cast<double>(v_total) * mode.refresh_mhz / 1000000.0;
    // Qt parses a leading WIDTHxHEIGHT as a named mode and ignores the timings.
    std::ostringstream out;
    out << std::fixed << std::setprecision(3) << pixel_clock << ' '
        << mode.width << ' ' << (mode.width + 48) << ' ' << (mode.width + 80) << ' ' << h_total
        << ' ' << mode.height << ' ' << (mode.height + 3) << ' ' << (mode.height + 8) << ' '
        << v_total << " +hsync -vsync";
    return out.str();
}

std::string kms_mode(const DisplayModeProbe& probe, const DisplayMode& requested) {
    for (const auto& mode : probe.modes) {
        if (mode.verified_virtual && mode.width == requested.width && mode.height == requested.height)
            return build_modeline(mode);
    }
    return finn::sys::format_mode(requested);
}

bool active_caller() {
    const char* uid = std::getenv("SUDO_UID");
    if (!uid || ::geteuid() != 0) return false;
    const int fd = ::open(finn::kLoginMarkerPath, O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK);
    if (fd == -1) return false;
    struct stat info {};
    char marker[512];
    const bool trusted = ::fstat(fd, &info) == 0 && S_ISREG(info.st_mode) &&
                         info.st_uid == 0 && !(info.st_mode & 0022);
    const auto size = trusted ? ::read(fd, marker, sizeof(marker)) : -1;
    ::close(fd);
    if (size <= 0 || size >= static_cast<ssize_t>(sizeof(marker)) || size != info.st_size) {
        return false;
    }
    const auto user = finn::sys::parse_marker(std::string_view(marker, size));
    return user && user->uid != 0 && std::to_string(user->uid) == uid &&
           ::access(finn::kLogoutRequestPath, F_OK) != 0 && errno == ENOENT;
}

bool save_config(const DisplayModeProbe& probe, const std::string& mode) {
    const auto path = QString::fromLatin1(finn::kDisplayConfigPath);
    const auto dir = QFileInfo(path).absolutePath();
    struct stat st {};
    if (!QDir().mkpath(dir) || ::lstat(QFile::encodeName(dir).constData(), &st) != 0 ||
        !S_ISDIR(st.st_mode) || st.st_uid != 0 || (st.st_mode & 0022)) return false;

    QJsonObject config;
    if (::lstat(finn::kDisplayConfigPath, &st) == 0) {
        if (!S_ISREG(st.st_mode) || st.st_uid != 0 || (st.st_mode & 0022)) return false;
        QFile current(path);
        if (!current.open(QIODevice::ReadOnly)) return false;
        const auto doc = QJsonDocument::fromJson(current.readAll());
        if (!doc.isObject()) return false;
        config = doc.object();
    } else if (errno != ENOENT) {
        return false;
    }

    // Keep cursor policy, layout and the configuration of other connectors.
    const auto connector = QString::fromStdString(finn::sys::qt_connector_name(probe.connector));
    auto outputs = config.value("outputs").toArray();
    qsizetype index = 0;
    while (index < outputs.size() && outputs.at(index).toObject().value("name") != connector) {
        ++index;
    }
    if (index == outputs.size()) outputs.append(QJsonObject{});
    auto output = outputs.at(index).toObject();
    output["name"] = connector;
    output["mode"] = QString::fromStdString(mode);
    outputs[index] = output;
    config["device"] = QString::fromStdString(probe.device);
    config["outputs"] = outputs;
    if (probe.apple_display && !config.contains("hwcursor")) config["hwcursor"] = false;

    const auto bytes = QJsonDocument(config).toJson();
    QSaveFile file(path);
    return file.open(QIODevice::WriteOnly) && file.write(bytes) == bytes.size() && file.commit();
}

// The only passwordless invocation accepts one bounded line. The privileged
// process discovers the GPU itself. It never accepts JSON, paths or timings.
int commit_reported() {
    if (!active_caller()) {
        std::cerr << "Only the signed-in desktop user can save a display mode.\n";
        return 77;
    }
    char request[64];
    std::cin.read(request, sizeof(request));
    const auto n = std::cin.gcount();
    if (!std::cin.eof() || n < 2 || request[n - 1] != '\n') return 2;
    const std::string text(request, n - 1);
    DisplayMode mode;
    if (!finn::sys::parse_mode_string(text, mode) || finn::sys::format_mode(mode) != text) return 2;
    const auto probe = finn::sys::probe_display_modes();
    if (!finn::sys::supports_mode(probe, mode)) {
        std::cerr << "The connected display does not report that mode.\n";
        return 2;
    }
    if (!active_caller()) return 77;
    return save_config(probe, kms_mode(probe, mode)) ? 0 : 3;
}

bool request_mode(const std::string& mode) {
    QProcess helper;
    helper.setProcessChannelMode(QProcess::ForwardedErrorChannel);
    helper.start(QStringLiteral("/usr/bin/sudo"), {QStringLiteral("-n"), QStringLiteral("--"),
                 QStringLiteral("/usr/local/bin/finn-display"), QStringLiteral("--commit-reported")});
    if (!helper.waitForStarted(3000)) return false;
    const auto line = QByteArray::fromStdString(mode) + '\n';
    if (helper.write(line) != line.size()) return false;
    helper.closeWriteChannel();
    return helper.waitForFinished(10000) && helper.exitStatus() == QProcess::NormalExit &&
           helper.exitCode() == 0;
}

bool persist_settings(const DisplayMode& mode) {
    const auto home = qEnvironmentVariable("XDG_CONFIG_HOME", QDir::homePath() + "/.config");
    const QString dir = home + "/finn";
    if (!QDir().mkpath(dir)) return false;
    const QString path = dir + "/settings";
    QFile in(path);
    QByteArray data;
    if (in.exists()) {
        if (!in.open(QIODevice::ReadOnly)) return false;
        while (!in.atEnd()) {
            const auto line = in.readLine();
            if (!line.startsWith("resolution=") && !line.startsWith("refresh_rate=")) data += line;
        }
        if (in.error() != QFileDevice::NoError) return false;
        if (!data.isEmpty() && !data.endsWith('\n')) data += '\n';
    }
    data += "resolution=" + QByteArray::number(mode.width) + 'x' + QByteArray::number(mode.height) + '\n';
    if (mode.refresh_mhz) data += "refresh_rate=" + QByteArray::number(mode.refresh_mhz) + '\n';
    QSaveFile out(path);
    return out.open(QIODevice::WriteOnly) && out.write(data) == data.size() && out.commit();
}

int list_modes() {
    const auto probe = finn::sys::probe_display_modes();
    std::cout << "connector\t" << (probe.connector.empty() ? "none" : probe.connector) << '\n';
    std::cout << "device\t" << (probe.device.empty() ? "none" : probe.device) << '\n';
    if (!probe.hardware_detected) {
        std::cout << "modes\tno DRM modes reported by the graphics device\n";
        return 0;
    }
    const auto native = std::find_if(probe.modes.begin(), probe.modes.end(),
                                     [](const DisplayMode& m) { return m.native; });
    if (native != probe.modes.end()) {
        std::cout << "native\t" << finn::sys::format_mode(*native) << '\n';
    }
    for (const auto& mode : probe.modes) {
        std::cout << "mode\t" << finn::sys::format_mode(mode) << '\t'
                  << (mode.verified_virtual ? "verified-virtual" : mode.refresh_mhz > 0 ? "reported" : "auto") << '\n';
    }
    return 0;
}

int set_mode(const std::string& requested, bool custom) {
    DisplayMode wanted;
    if (!finn::sys::parse_mode_string(requested, wanted)) {
        std::cerr << "Invalid mode. Use WIDTHxHEIGHT[@HZ].\n";
        return 2;
    }
    if (custom && (wanted.width < 640 || wanted.width > 7680 || wanted.height < 480 ||
                   wanted.height > 4320 || wanted.refresh_mhz < 24 || wanted.refresh_mhz > 240)) {
        std::cerr << "Custom mode is outside 640x480 to 7680x4320 at 24-240 Hz.\n";
        return 2;
    }
    const auto probe = finn::sys::probe_display_modes();
    if (!probe.hardware_detected || probe.device.empty() || probe.connector.empty()) {
        std::cerr << "No connected DRM output reports usable display modes.\n";
        return 2;
    }
    const bool supported = finn::sys::supports_mode(probe, wanted);
    if (!supported && !custom) {
        std::cerr << "Unsupported display mode " << requested << " on " << probe.connector << ".\n";
        return 2;
    }
    if (!supported && ::geteuid() != 0) {
        std::cerr << "Custom timings require an administrator. Choose a reported mode.\n";
        return 77;
    }

    const auto mode = finn::sys::format_mode(wanted);
    const bool saved = ::geteuid() == 0
        ? save_config(probe, supported ? kms_mode(probe, wanted) : build_modeline(wanted))
        : request_mode(mode);
    if (!saved) {
        std::cerr << "Could not save the display configuration.\n";
        return 3;
    }
    if (::geteuid() != 0 && !persist_settings(wanted)) {
        std::cerr << "Mode saved for startup. Could not update the user settings copy.\n";
    }
    if (probe.connector.starts_with("Virtual-")) {
        std::cout << "Requested " << mode << " on " << probe.connector << ".\n";
        return 0;
    }
    std::cout << "Saved " << mode << " on " << probe.connector << ". Restart FinnOS to apply it.\n";
    return 0;
}
}  // namespace

int main(int argc, char** argv) {
    if (argc == 2 && std::string_view(argv[1]) == "--commit-reported") {
        return commit_reported();
    }
    bool custom = false;
    int index = 1;
    if (argc > 1 && std::string(argv[1]) == "--custom") {
        custom = true;
        ++index;
    }
    if (index >= argc || std::string(argv[index]) == "--list") return list_modes();
    if (std::string(argv[index]) == "--set") {
        if (argc != index + 2) {
            std::cerr << "Usage: finn-display [--custom] --set WIDTHxHEIGHT[@HZ]\n";
            return 2;
        }
        return set_mode(argv[index + 1], custom);
    }
    if (argc != index + 1) {
        std::cerr << "Usage: finn-display [--custom] [--list | --set WIDTHxHEIGHT[@HZ]]\n";
        return 2;
    }
    return set_mode(argv[index], custom);
}
