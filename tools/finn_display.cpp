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
#include <fstream>
#include <iostream>
#include <string>
#include <thread>
#include <utility>
#include <vector>

extern char** environ;

namespace {

namespace fs = std::filesystem;
using finn::sys::DisplayMode;

constexpr const char* kConfigPath = "/etc/finn/kms.json";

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

bool privileged(std::vector<std::string> args, int stdin_fd = -1) {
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
    const fs::path temp = fs::temp_directory_path() /
                          ("finn-display-kms-" + std::to_string(::getpid()) + ".json");
    std::ofstream out(temp, std::ios::trunc);
    if (!out) return false;
    out << json << '\n';
    out.close();
    if (!out) {
        std::error_code ignored;
        fs::remove(temp, ignored);
        return false;
    }

    const int fd = ::open(temp.c_str(), O_RDONLY);
    std::error_code ignored;
    fs::remove(temp, ignored);
    if (fd < 0) return false;
    // tee truncates kms.json in place; Qt's eglfs_kms backend watches that
    // file and applies the new mode without restarting the compositor.
    if (!privileged({"mkdir", "-p", "/etc/finn"})) {
        ::close(fd);
        return false;
    }
    return privileged({"tee", kConfigPath}, fd);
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

int set_mode(const std::string& requested) {
    DisplayMode wanted;
    if (!finn::sys::parse_mode_string(requested, wanted)) {
        std::cerr << "Invalid mode '" << requested << "'. Use WIDTHxHEIGHT[@HZ].\n";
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
                                                   mode.refresh_mhz == wanted.refresh_mhz);
                                       });
    if (!supported) {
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
    const std::string json = "{\n  \"device\": \"" + json_escape(device) +
                             "\",\n  \"outputs\": [\n    { \"name\": \"" +
                             json_escape(finn::sys::qt_connector_name(connector)) +
                             "\", \"mode\": \"" + json_escape(mode) +
                             "\" }\n  ]\n}\n";
    std::error_code ec;
    const bool first_config = !fs::exists(kConfigPath, ec);
    const std::string settings = settings_path();
    const std::string previous_hz = read_setting(settings, "refresh_rate");
    const std::string previous_mode = read_setting(settings, "resolution") +
                                      (previous_hz.empty() ? "" : "@" + previous_hz);
    const auto before_state = compositor_resolution();
    if (!install_kms_config(json)) {
        std::cerr << "Could not write " << kConfigPath
                  << " (passwordless sudo is required for a user session).\n";
        return 3;
    }
    if (!persist_settings(settings, wanted)) {
        std::cerr << "Display mode was requested, but the user settings file could not be updated.\n";
        return 3;
    }

    const auto wanted_state = std::make_pair(wanted.width, wanted.height);
    const bool live_adopted = before_state != wanted_state &&
                              wait_for_compositor(wanted.width, wanted.height, 1200);
    if (first_config || (previous_mode != mode && !live_adopted)) {
        // Some KMS backends cannot reallocate framebuffers when Qt hot-reloads
        // the config. Restart once so the persisted mode is applied at startup.
        if (!privileged({"systemctl", "restart", "finn-comp"})) {
            std::cerr << "KMS config was installed, but finn-comp could not be restarted.\n";
            return 3;
        }
        if (!wait_for_compositor(wanted.width, wanted.height, 10000)) {
            std::cout << "Requested " << mode << " on " << connector
                      << "; the compositor did not confirm the new geometry.\n";
            return 0;
        }
        std::cout << "Requested " << mode << " on " << connector
                  << " (compositor restarted to apply it).\n";
        return 0;
    }
    std::cout << "Requested " << mode << " on " << connector << ".\n";
    return 0;
}

}  // namespace

int main(int argc, char** argv) {
    if (argc == 1 || std::string(argv[1]) == "--list") return list_modes();
    if (std::string(argv[1]) == "--set") {
        if (argc != 3) {
            std::cerr << "Usage: finn-display --set WIDTHxHEIGHT[@HZ]\n";
            return 2;
        }
        return set_mode(argv[2]);
    }
    if (argc != 2) {
        std::cerr << "Usage: finn-display [--list | --set WIDTHxHEIGHT[@HZ]]\n";
        return 2;
    }
    return set_mode(argv[1]);
}
