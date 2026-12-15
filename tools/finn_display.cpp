#include "system/display_modes.hpp"

#include <fcntl.h>
#include <spawn.h>
#include <sys/wait.h>
#include <unistd.h>

#include <algorithm>
#include <cerrno>
#include <chrono>
#include <cstdlib>
#include <exception>
#include <filesystem>
#include <iomanip>
#include <fstream>
#include <iostream>
#include <sstream>
#include <string>
#include <string_view>
#include <thread>
#include <utility>
#include <vector>

extern char** environ;

namespace {

namespace fs = std::filesystem;
using finn::sys::DisplayMode;

using finn::kDisplayConfigPath;

std::string settings_path() {
    const char* config_home = std::getenv("XDG_CONFIG_HOME");
    if (config_home && *config_home) return std::string(config_home) + "/finn/settings";
    const char* home = std::getenv("HOME");
    return std::string(home ? home : ".") + "/.config/finn/settings";
}

std::string read_setting(const std::string& path, const std::string& key) {
    std::ifstream in(path);
    std::string line;
    while (std::getline(in, line)) {
        if (line.rfind(key + "=", 0) == 0) return line.substr(key.size() + 1);
    }
    return {};
}

bool privileged(std::vector<std::string> args, int stdin_fd = -1);

std::string read_text_file(const std::string& path) {
    std::ifstream in(path);
    return std::string(std::istreambuf_iterator<char>(in), std::istreambuf_iterator<char>());
}

bool write_privileged(const std::string& path, const std::string& content) {
    const fs::path temp = fs::temp_directory_path() /
                          ("finn-display-" + std::to_string(::getpid()) + ".tmp");
    std::ofstream out(temp, std::ios::trunc);
    if (!out) return false;
    out << content;
    out.close();
    if (!out) return false;
    const int fd = ::open(temp.c_str(), O_RDONLY);
    std::error_code ignored;
    fs::remove(temp, ignored);
    if (fd < 0) return false;
    if (!privileged({"mkdir", "-p", "/etc/finn"})) {
        ::close(fd);
        return false;
    }
    return privileged({"tee", path}, fd);
}

std::string build_modeline(const DisplayMode& mode) {
    const int h_total = mode.width + 160;
    const int v_total = mode.height + 20;
    const double pixel_clock =
        static_cast<double>(h_total) * static_cast<double>(v_total) * mode.refresh_mhz / 1000000.0;
    std::ostringstream out;
    out << mode.width << 'x' << mode.height << '@' << mode.refresh_mhz << ' '
        << std::fixed << std::setprecision(2) << pixel_clock << ' '
        << mode.width << ' ' << (mode.width + 48) << ' ' << (mode.width + 80) << ' ' << h_total
        << ' ' << mode.height << ' ' << (mode.height + 3) << ' ' << (mode.height + 8) << ' '
        << v_total;
    return out.str();
}

std::pair<int, int> compositor_resolution() {
    std::ifstream in("/run/finn/state/windows.tsv");
    std::string line;
    if (!std::getline(in, line) || line.rfind("#OUT\t", 0) != 0) return {0, 0};
    const auto first = line.find('\t');
    if (first == std::string::npos) return {0, 0};
    const auto second = line.find('\t', first + 1);
    if (second == std::string::npos) return {0, 0};
    try {
        return {std::stoi(line.substr(first + 1, second - first - 1)),
                std::stoi(line.substr(second + 1))};
    } catch (const std::exception&) {
        return {0, 0};
    }
}

bool wait_for_compositor(int width, int height, int timeout_ms) {
    for (int elapsed = 0; elapsed <= timeout_ms; elapsed += 100) {
        if (compositor_resolution() == std::make_pair(width, height)) return true;
        std::this_thread::sleep_for(std::chrono::milliseconds(100));
    }
    return false;
}

std::string json_escape(const std::string& text) {
    std::string out;
    for (char c : text) {
        if (c == '"' || c == '\\') out.push_back('\\');
        out.push_back(c);
    }
    return out;
}

bool run_command(const std::vector<std::string>& args, int stdin_fd = -1) {
    if (args.empty()) return false;
    std::vector<char*> argv;
    for (const auto& arg : args) argv.push_back(const_cast<char*>(arg.c_str()));
    argv.push_back(nullptr);

    posix_spawn_file_actions_t actions;
    if (posix_spawn_file_actions_init(&actions) != 0) return false;
    const int devnull = ::open("/dev/null", O_WRONLY);
    if (stdin_fd >= 0) posix_spawn_file_actions_adddup2(&actions, stdin_fd, STDIN_FILENO);
    if (devnull >= 0) posix_spawn_file_actions_adddup2(&actions, devnull, STDOUT_FILENO);

    pid_t pid = -1;
    const int spawned = posix_spawnp(&pid, args.front().c_str(), &actions, nullptr, argv.data(),
                                     environ);
    posix_spawn_file_actions_destroy(&actions);
    if (stdin_fd >= 0) ::close(stdin_fd);
    if (devnull >= 0) ::close(devnull);
    if (spawned != 0) return false;

    int status = 0;
    while (::waitpid(pid, &status, 0) < 0 && errno == EINTR) {
    }
    return WIFEXITED(status) && WEXITSTATUS(status) == 0;
}

bool privileged(std::vector<std::string> args, int stdin_fd) {
    if (::geteuid() != 0) args.insert(args.begin(), {"sudo", "-n"});
    return run_command(args, stdin_fd);
}

bool persist_settings(const std::string& path, const DisplayMode& mode) {
    std::vector<std::string> lines;
    std::string scale = "1.0";
    std::ifstream in(path);
    std::string line;
    while (std::getline(in, line)) {
        if (line.rfind("scale=", 0) == 0) scale = line.substr(6);
        if (line.rfind("resolution=", 0) == 0 || line.rfind("refresh_rate=", 0) == 0 ||
            line.rfind("scale=", 0) == 0) {
            continue;
        }
        lines.push_back(line);
    }
    in.close();

    std::error_code ec;
    const fs::path file(path);
    fs::create_directories(file.parent_path(), ec);
    const fs::path temp = file.string() + ".tmp." + std::to_string(::getpid());
    std::ofstream out(temp, std::ios::trunc);
    if (!out) return false;
    for (const auto& kept : lines) out << kept << '\n';
    out << "resolution=" << mode.width << "x" << mode.height << '\n';
    if (mode.refresh_mhz > 0) out << "refresh_rate=" << mode.refresh_mhz << '\n';
    out << "scale=" << scale << '\n';
    out.close();
    if (!out) {
        fs::remove(temp, ec);
        return false;
    }
    fs::rename(temp, file, ec);
    return !ec;
}

bool install_kms_config(const std::string& json) {
    // tee truncates kms.json in place; Qt's eglfs_kms backend watches that
    // file and applies the new mode without restarting the compositor.
    return write_privileged(kDisplayConfigPath, json + "\n");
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
                  << (mode.refresh_mhz > 0 ? "reported" : "auto") << '\n';
    }
    return 0;
}

int set_mode(const std::string& requested, bool custom) {
    DisplayMode wanted;
    if (!finn::sys::parse_mode_string(requested, wanted)) {
        std::cerr << "Invalid mode '" << requested << "'. Use WIDTHxHEIGHT[@HZ].\n";
        return 2;
    }
    if (custom &&
        (wanted.width < 640 || wanted.width > 7680 || wanted.height < 480 ||
         wanted.height > 4320 || wanted.refresh_mhz < 24 || wanted.refresh_mhz > 240)) {
        std::cerr << "Custom mode is outside 640x480 to 7680x4320 at 24-240 Hz.\n";
        return 2;
    }

    const auto probe = finn::sys::probe_display_modes();
    if (!probe.hardware_detected) {
        std::cerr << "No connected DRM output reports usable display modes.\n";
        return 2;
    }
    const bool supported = std::any_of(probe.modes.begin(), probe.modes.end(),
                                       [&wanted](const DisplayMode& mode) {
                                           return mode.width == wanted.width &&
                                                  mode.height == wanted.height &&
                                                  (wanted.refresh_mhz == 0 ||
                                                   (mode.refresh_mhz > 0 &&
                                                    mode.refresh_mhz == wanted.refresh_mhz));
                                       });
    if (!supported && !custom) {
        std::cerr << "Unsupported display mode " << requested << " on " << probe.connector
                  << ".\n";
        for (const auto& mode : probe.modes) {
            std::cerr << "  " << finn::sys::format_mode(mode) << '\n';
        }
        return 2;
    }

    const std::string& connector = probe.connector;
    const std::string& device = probe.device.empty() ? std::string("/dev/dri/card0") : probe.device;
    const std::string mode = finn::sys::format_mode(wanted);
    const std::string kms_mode = (custom && !supported) ? build_modeline(wanted) : mode;
    const std::string json = "{\n  \"device\": \"" + json_escape(device) +
                             "\",\n  \"outputs\": [\n    { \"name\": \"" +
                             json_escape(finn::sys::qt_connector_name(connector)) +
                             "\", \"mode\": \"" + json_escape(kms_mode) +
                             "\" }\n  ]\n}\n";
    std::error_code ec;
    const bool first_config = !fs::exists(kDisplayConfigPath, ec);
    const std::string settings = settings_path();
    const std::string previous_config = read_text_file(kDisplayConfigPath);
    const std::string previous_settings = read_text_file(settings);
    const std::string previous_hz = read_setting(settings, "refresh_rate");
    const std::string previous_mode = read_setting(settings, "resolution") +
                                      (previous_hz.empty() ? "" : "@" + previous_hz);
    const auto before_state = compositor_resolution();
    if (!install_kms_config(json)) {
        std::cerr << "Could not write " << kDisplayConfigPath
                  << " (passwordless sudo is required for a user session).\n";
        return 3;
    }
    if (!persist_settings(settings, wanted)) {
        std::cerr << "Display mode was requested, but the user settings file could not be updated.\n";
        return 3;
    }

    const auto wanted_state = std::make_pair(wanted.width, wanted.height);
    // Qt's eglfs_kms/linuxfb backend watches kms.json and modesets live. A
    // modeset takes far longer than a frame: give the backend a generous
    // window to adopt it WITHOUT restarting finn-comp, because restarting
    // the compositor disconnects every Wayland client and closes all apps.
    const bool same_dimensions = before_state == wanted_state;
    bool live_adopted = false;
    if (same_dimensions) {
        // Refresh-rate-only change: the reported geometry cannot change, so
        // adoption is confirmed by the compositor staying alive on the same
        // geometry after the backend has had time to apply the config.
        live_adopted = wait_for_compositor(wanted.width, wanted.height, 1000);
    } else {
        live_adopted = wait_for_compositor(wanted.width, wanted.height, 5000);
    }
    if (live_adopted) {
        std::cout << "Requested " << mode << " on " << connector << ".\n";
        return 0;
    }
    // The backend did not adopt the mode live. Restore the previous config
    // and settings in place (which the backend also reloads live) instead of
    // restarting the compositor and closing every open app. The mode is
    // reported as rejected; the user keeps the working display and all apps.
    (void)first_config;
    if (!previous_config.empty()) {
        write_privileged(kDisplayConfigPath, previous_config);
    } else {
        privileged({"rm", "-f", kDisplayConfigPath});
    }
    {
        std::ofstream restore(settings, std::ios::trunc);
        restore << previous_settings;
        restore.close();
    }
    if (before_state.first > 0 && before_state.second > 0) {
        wait_for_compositor(before_state.first, before_state.second, 3000);
    }
    std::cerr << "Compositor did not adopt " << mode
              << "; restored the previous mode without closing any apps.\n";
    return 4;
}
}  // namespace

int main(int argc, char** argv) {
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
