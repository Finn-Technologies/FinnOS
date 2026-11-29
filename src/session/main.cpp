// finn-session: FinnOS user-level session broker & application launcher.
// Unifies native FinnOS Qt6 apps, Linux/Flatpak .desktop applications,
// FinnSDK developer apps, and Windows (Wine) executables behind a single
// SO_PEERCRED-protected UNIX socket with posix_spawn process isolation.

#include "common/paths.hpp"
#include "compat/android_runner.hpp"
#include "compat/appimage_runner.hpp"
#include "compat/desktop_entry.hpp"
#include "compat/finnapp_installer.hpp"
#include "compat/flatpak_installer.hpp"
#include "compat/linux_app_probe.hpp"
#include "compat/linux_sandbox.hpp"
#include "compat/macos_runner.hpp"
#include "compat/ohos_runner.hpp"
#include "compat/wine_runner.hpp"
#include "session/app_registry.hpp"
#include "session/client.hpp"
#include "system/sys_files.hpp"

#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <spawn.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

#include <algorithm>
#include <cctype>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <string>
#include <string_view>
#include <vector>

extern char** environ;

namespace fs = std::filesystem;

namespace {

volatile sig_atomic_t g_quit = 0;

void handle_signal(int) { g_quit = 1; }

void set_cloexec(int fd) {
    if (fd < 0) return;
    const int flags = ::fcntl(fd, F_GETFD);
    if (flags >= 0) (void)::fcntl(fd, F_SETFD, flags | FD_CLOEXEC);
}

void set_socket_timeouts(int fd, int seconds) {
    if (fd < 0) return;
    struct timeval tv{};
    tv.tv_sec = seconds;
    tv.tv_usec = 0;
    (void)::setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof(tv));
    (void)::setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof(tv));
}

struct WatchedStamp {
    std::string path;
    bool exists = false;
    long long mtime = 0;
    bool operator==(const WatchedStamp& o) const = default;
};

class RegistryCache {
public:
    const finn::AppRegistry& get() {
        const auto stamp = capture_stamp();
        if (!loaded_ || stamp != stamp_) {
            registry_ = finn::AppRegistry::load_all(finn::kCataloguePath,
                                                    finn::kInstalledPath);
            stamp_ = stamp;
            loaded_ = true;
        }
        return registry_;
    }

private:
    static std::vector<WatchedStamp> capture_stamp() {
        std::vector<std::string> targets = {
            finn::kCataloguePath,
            finn::kInstalledPath,
        };
        if (const char* home = std::getenv("HOME"); home && *home) {
            targets.push_back(std::string(home) + "/" + finn::kUserAppsRel);
            targets.push_back(std::string(home) + "/" + finn::kUserWindowsConfRel);
            // macOS .app bundles and OpenHarmony packs are discovered by
            // load_all(), so their directories must be part of the cache key.
            // Without this, an app installed while the session is running is
            // invisible until some unrelated watched file happens to change.
            targets.push_back(std::string(home) + "/" + finn::kUserMacosAppsRel);
            targets.push_back(std::string(home) + "/" + finn::kUserOhosRegistryRel);
            // APK installs change the Android registry; watch it so an app
            // installed while the session is running appears without restart.
            targets.push_back(std::string(home) + "/" + finn::kUserAndroidRegistryRel);
            // A Windows app installed into the default prefix creates Uninstall
            // keys and executables that load_all() discovers. Watching the
            // prefix + system.reg/user.reg makes them appear without restart.
            const std::string wprefix = std::string(home) + "/" + finn::kWinePrefixRel;
            targets.push_back(wprefix);
            targets.push_back(wprefix + "/system.reg");
            targets.push_back(wprefix + "/user.reg");
        }
        for (const auto& [dir, _] : finn::compat::default_desktop_dirs()) {
            targets.push_back(dir);
        }
        // AppImages are discovered by load_all(); an image dropped into one of
        // these directories must appear without a session restart.
        for (const auto& dir : finn::default_appimage_dirs()) {
            targets.push_back(dir);
        }

        std::vector<WatchedStamp> out;
        out.reserve(targets.size());
        std::error_code ec;
        for (const std::string& p : targets) {
            WatchedStamp ws;
            ws.path = p;
            ws.exists = fs::exists(p, ec);
            if (ws.exists) {
                const auto ft = fs::last_write_time(p, ec);
                if (!ec) ws.mtime = ft.time_since_epoch().count();
            }
            out.push_back(std::move(ws));
        }
        return out;
    }

    bool loaded_ = false;
    std::vector<WatchedStamp> stamp_;
    finn::AppRegistry registry_;
};

RegistryCache& registry_cache() {
    static RegistryCache cache;
    return cache;
}

std::vector<std::string> wrap_terminal_if_needed(bool terminal,
                                                 std::vector<std::string> argv) {
    if (!terminal || argv.empty()) return argv;
    std::vector<std::string> wrapped = {finn::kFinnTerminalBin, "-e"};
    wrapped.insert(wrapped.end(), argv.begin(), argv.end());
    return wrapped;
}

void reap_children() {
    while (waitpid(-1, nullptr, WNOHANG) > 0) {
    }
}

std::string sanitize(std::string_view text) {
    std::string out;
    out.reserve(text.size());
    for (char c : text) {
        out.push_back((c == '|' || c == '\n' || c == '\r') ? ' ' : c);
    }
    return out;
}

std::string ascii_lower(std::string_view s) {
    std::string out(s);
    for (char& c : out) {
        c = static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
    }
    return out;
}

bool ends_with_ci(std::string_view s, std::string_view ext) {
    if (s.size() < ext.size()) return false;
    return ascii_lower(s.substr(s.size() - ext.size())) == ext;
}

// windows.conf keeps arguments in one field. Split them without a shell so a
// quoted Windows path stays one argv element and nothing is re-interpreted.
std::vector<std::string> split_command_line(std::string_view text) {
    std::vector<std::string> out;
    std::string token;
    bool in_quotes = false;
    bool started = false;
    for (char c : text) {
        if (c == '"') {
            in_quotes = !in_quotes;
            started = true;
            continue;
        }
        if (!in_quotes && (c == ' ' || c == '\t')) {
            if (started) {
                out.push_back(token);
                token.clear();
                started = false;
            }
            continue;
        }
        token.push_back(c);
        started = true;
    }
    if (started) out.push_back(token);
    return out;
}

std::string read_xdisplay() {
    std::ifstream in(finn::kXwaylandDisplayFile);
    std::string line;
    if (std::getline(in, line)) {
        while (!line.empty() && (line.back() == '\n' || line.back() == '\r')) {
            line.pop_back();
        }
        return line;
    }
    const char* env_disp = std::getenv("DISPLAY");
    return env_disp ? std::string(env_disp) : std::string{};
}

bool write_all(int fd, std::string_view text) {
    std::size_t off = 0;
    while (off < text.size()) {
        const ssize_t n = ::write(fd, text.data() + off, text.size() - off);
        if (n > 0) {
            off += static_cast<std::size_t>(n);
        } else if (n < 0 && errno == EINTR) {
            continue;
        } else {
            return false;
        }
    }
    return true;
}

bool read_line(int fd, std::string* line) {
    line->clear();
    char ch = 0;
    while (true) {
        const ssize_t n = ::read(fd, &ch, 1);
        if (n == 1) {
            if (ch == '\n') return true;
            if (line->size() >= 4096) return false;
            line->push_back(ch);
        } else if (n == 0) {
            return !line->empty();
        } else if (errno == EINTR) {
            continue;
        } else {
            return false;
        }
    }
}

bool spawn_argv(const std::vector<std::string>& argv,
                const std::vector<std::pair<std::string, std::string>>& extra_env,
                std::string* error) {
    if (argv.empty()) {
        if (error) *error = "empty launch command";
        return false;
    }
    if (!finn::compat::executable_exists(argv[0])) {
        if (error) *error = "executable not found: " + argv[0];
        return false;
    }

    // Build the child environment through the shared, headless-testable
    // builder: third-party apps get the FinnOS theme and display variables,
    // while loader/plugin hijack variables are stripped.
    finn::compat::LinuxSandboxOptions sandbox;
    sandbox.third_party = true;
    sandbox.set_theme = true;
    sandbox.wayland_display = finn::kWaylandPath;
    sandbox.xdisplay = read_xdisplay();
    auto launch_env = finn::compat::build_linux_launch_env(sandbox);
    for (const auto& kv : extra_env) launch_env.overrides.push_back(kv);

    std::vector<std::pair<std::string, std::string>> inherited;
    if (environ != nullptr) {
        for (char** ep = environ; *ep != nullptr; ++ep) {
            const std::string entry(*ep);
            const std::size_t eq = entry.find('=');
            if (eq == std::string::npos) continue;
            inherited.emplace_back(entry.substr(0, eq), entry.substr(eq + 1));
        }
    }
    std::vector<std::string> env_storage =
        finn::compat::apply_linux_launch_env(inherited, launch_env);

    std::vector<char*> argv_ptrs;
    argv_ptrs.reserve(argv.size() + 1);
    for (const std::string& a : argv) argv_ptrs.push_back(const_cast<char*>(a.c_str()));
    argv_ptrs.push_back(nullptr);

    std::vector<char*> env_ptrs;
    env_ptrs.reserve(env_storage.size() + 1);
    for (std::string& e : env_storage) env_ptrs.push_back(const_cast<char*>(e.c_str()));
    env_ptrs.push_back(nullptr);

    posix_spawnattr_t attr;
    posix_spawnattr_init(&attr);
    posix_spawnattr_setflags(&attr, POSIX_SPAWN_SETSID);

    pid_t pid = 0;
    const int rc = ::posix_spawnp(&pid, argv[0].c_str(), nullptr, &attr,
                                  argv_ptrs.data(), env_ptrs.data());
    posix_spawnattr_destroy(&attr);
    if (rc != 0) {
        if (error) *error = std::string("spawn failed: ") + std::strerror(rc);
        return false;
    }
    return true;
}

bool spawn_app(const finn::App& app, std::string_view arg, std::string* error) {
    if (!app.installed || !app.launchable()) {
        if (error) *error = "app is not installed or launchable: " + app.id;
        return false;
    }

    if (app.source == finn::AppSource::kWindows) {
        // The registered app's own arguments are part of its identity; an
        // argument passed to APP.LAUNCH is added after them.
        std::vector<std::string> extra = split_command_line(app.launch_args);
        if (!arg.empty()) extra.emplace_back(arg);
        const auto plan = finn::compat::build_wine_launch(
            app.command, extra, app.desktop_file, read_xdisplay());
        if (!plan.ok) {
            if (error) *error = plan.error;
            return false;
        }
        if (!spawn_argv(plan.argv, plan.env, error)) return false;
        finn::sys::record_recent_app(app.id);
        return true;
    }

    if (app.source == finn::AppSource::kMacos) {
        const auto plan = finn::compat::build_macos_launch_plan(app.command);
        if (!plan.ok) {
            if (error) *error = plan.error;
            return false;
        }
        auto argv = plan.argv;
        if (!arg.empty()) argv.emplace_back(arg);
        if (!spawn_argv(argv, {}, error)) return false;
        finn::sys::record_recent_app(app.id);
        return true;
    }

    if (app.source == finn::AppSource::kOhos) {
        const auto plan = finn::compat::build_ohos_launch_plan(app.command);
        if (!plan.ok) {
            if (error) *error = plan.error;
            return false;
        }
        auto argv = plan.argv;
        if (!arg.empty()) argv.emplace_back(arg);
        if (!spawn_argv(argv, {}, error)) return false;
        finn::sys::record_recent_app(app.id);
        return true;
    }

    if (app.source == finn::AppSource::kAndroid) {
        const auto plan = finn::compat::build_android_launch_plan(app.command);
        if (!plan.ok) {
            if (error) *error = plan.error;
            return false;
        }
        auto argv = plan.argv;
        if (!arg.empty()) argv.emplace_back(arg);
        if (!spawn_argv(argv, {}, error)) return false;
        finn::sys::record_recent_app(app.id);
        return true;
    }

    if (!app.appimage_path.empty()) {
        const auto plan = finn::compat::build_appimage_launch_plan(app.appimage_path);
        if (!plan.ok) {
            if (error) *error = plan.error;
            return false;
        }
        if (!spawn_argv(plan.argv, plan.env, error)) return false;
        finn::sys::record_recent_app(app.id);
        return true;
    }

    std::vector<std::string> argv;
    if (app.source == finn::AppSource::kDesktop ||
        app.source == finn::AppSource::kFlatpak) {
        argv = finn::compat::expand_desktop_exec(app.command, app.icon, app.name,
                                                 app.desktop_file, arg);
        argv = wrap_terminal_if_needed(app.terminal, std::move(argv));
    } else {
        argv = finn::compat::expand_desktop_exec(app.command, {}, {}, {}, arg);
    }

    if (!spawn_argv(argv, {}, error)) return false;
    finn::sys::record_recent_app(app.id);
    return true;
}

bool open_path_or_url(const finn::AppRegistry& reg, std::string_view target,
                      std::string* error) {
    const std::string t(target);
    if (t.empty()) {
        if (error) *error = "empty target";
        return false;
    }
    if (t.rfind("http://", 0) == 0 || t.rfind("https://", 0) == 0) {
        // Launch first installed Linux browser (.desktop Internet app) or xdg-open.
        for (const auto& app : reg.apps()) {
            if (app.installed && app.source != finn::AppSource::kNative &&
                app.category == "Internet") {
                return spawn_app(app, t, error);
            }
        }
        return spawn_argv({"xdg-open", t}, {}, error);
    }

    std::error_code ec;
    if (fs::is_directory(t, ec)) {
        if ((ends_with_ci(t, ".app") &&
             fs::is_regular_file(fs::path(t) / "Contents" / "Info.plist", ec)) ||
            finn::compat::is_finnapp_bundle(t)) {
            if (const finn::App* store = reg.find("store")) {
                return spawn_argv({store->command, "--install", t}, {}, error);
            }
            if (finn::compat::is_finnapp_bundle(t)) {
                const auto res = finn::compat::install_finnapp(t);
                if (!res.ok) {
                    if (error) *error = res.error;
                    return false;
                }
                return true;
            }
        }
        if (const finn::App* files = reg.find("files")) return spawn_app(*files, t, error);
    }
    if (finn::compat::detect_flatpak_file_kind(t) != finn::compat::FlatpakFileKind::Unknown) {
        if (const finn::App* store = reg.find("store")) {
            return spawn_argv({store->command, "--install", t}, {}, error);
        }
        const auto plan = finn::compat::build_flatpak_install_plan(t);
        if (!plan.ok) {
            if (error) *error = plan.error;
            return false;
        }
        return spawn_argv(plan.argv, {}, error);
    }
    if (ends_with_ci(t, ".appimage")) {
        finn::compat::ensure_appimage_executable(t);
        const auto plan = finn::compat::build_appimage_launch_plan(t);
        if (!plan.ok) {
            if (error) *error = plan.error;
            return false;
        }
        return spawn_argv(plan.argv, plan.env, error);
    }
    if (ends_with_ci(t, ".dmg") || ends_with_ci(t, ".pkg") || ends_with_ci(t, ".mpkg") ||
        ends_with_ci(t, ".msix") || ends_with_ci(t, ".xapk") || ends_with_ci(t, ".apkm") ||
        ends_with_ci(t, ".apks") || finn::compat::is_ohos_package_path(t) ||
        finn::compat::is_apk_package_path(t)) {
        if (const finn::App* store = reg.find("store")) {
            return spawn_argv({store->command, "--install", t}, {}, error);
        }
        if (finn::compat::is_apk_package_path(t)) {
            const auto plan = finn::compat::build_android_install_plan(t);
            if (!plan.ok) {
                if (error) *error = plan.error;
                return false;
            }
            return spawn_argv(plan.argv, {}, error);
        }
    }
    if (ends_with_ci(t, ".exe") || ends_with_ci(t, ".msi")) {
        const auto plan =
            finn::compat::build_wine_launch(t, {}, {}, read_xdisplay());
        if (!plan.ok) {
            if (error) *error = plan.error;
            return false;
        }
        return spawn_argv(plan.argv, plan.env, error);
    }
    if (ends_with_ci(t, ".png") || ends_with_ci(t, ".jpg") || ends_with_ci(t, ".jpeg") ||
        ends_with_ci(t, ".webp") || ends_with_ci(t, ".svg") || ends_with_ci(t, ".bmp") ||
        ends_with_ci(t, ".gif")) {
        if (const finn::App* viewer = reg.find("viewer")) return spawn_app(*viewer, t, error);
    }
    if (ends_with_ci(t, ".txt") || ends_with_ci(t, ".md") || ends_with_ci(t, ".cpp") ||
        ends_with_ci(t, ".hpp") || ends_with_ci(t, ".c") || ends_with_ci(t, ".h") ||
        ends_with_ci(t, ".py") || ends_with_ci(t, ".sh") || ends_with_ci(t, ".json") ||
        ends_with_ci(t, ".conf") || ends_with_ci(t, ".ini") || ends_with_ci(t, ".log")) {
        if (const finn::App* notes = reg.find("notes")) return spawn_app(*notes, t, error);
    }
    if (ends_with_ci(t, ".desktop")) {
        const auto entry = finn::compat::parse_desktop_file(t, "desktop", false);
        if (entry.has_value()) {
            auto argv = finn::compat::expand_desktop_exec(
                entry->exec, entry->icon, entry->name, entry->desktop_file, {});
            argv = wrap_terminal_if_needed(entry->terminal, std::move(argv));
            return spawn_argv(argv, {}, error);
        }
    }
    return spawn_argv({"xdg-open", t}, {}, error);
}

bool check_peer_cred(int client_fd) {
#ifdef SO_PEERCRED
    struct ucred cred{};
    socklen_t len = sizeof cred;
    if (::getsockopt(client_fd, SOL_SOCKET, SO_PEERCRED, &cred, &len) != 0) {
        return false;
    }
    return cred.uid == ::getuid() || cred.uid == 0;
#else
    (void)client_fd;
    return true;
#endif
}

std::string build_compat_reply() {
    const auto wine = finn::compat::probe_wine_runtime();
    const std::string xdisp = read_xdisplay();
    const bool has_xwayland = wine.xwayland_available || !xdisp.empty();
    const bool has_flatpak = finn::compat::executable_exists("flatpak");
    const bool has_fuse = finn::compat::appimage_fuse_runtime_available();
    const auto launch_env = finn::compat::build_linux_launch_env({});
    const auto android = finn::compat::probe_android_runtime();
    // Report prefix state explicitly. A Wine engine being installed is not the
    // same as a prefix being initialised, and callers disable launch controls on
    // the honest answer rather than on an assumed default.
    return "OK arch=" + wine.host_arch + "|wayland=" + finn::kWaylandPath +
           "|display=" + xdisp + "|xwayland=" + (has_xwayland ? "1" : "0") +
           "|wine=" + (wine.ready ? "1" : "0") +
           "|flatpak=" + (has_flatpak ? "1" : "0") +
           "|finn_win=" + (wine.finn_win_installed ? "1" : "0") +
           "|prefix_ready=" + (wine.prefix_initialized ? "1" : "0") +
           "|prefix=" + sanitize(wine.default_prefix) +
           "|appimage=1|appimage_fuse=" + (has_fuse ? "1" : "0") +
           "|linux_sandbox=env-only|linux_theme=finn" +
           "|android=" + (android.ready ? "1" : "0") +
           "|android_api=" + std::to_string(android.target_api_level) +
           "|launch_env=" + sanitize(launch_env.diagnostics) +
           "|wine_summary=" + sanitize(wine.summary) +
           "|android_summary=" + sanitize(android.summary) + "\n";
}

void handle_client(int fd) {
    if (!check_peer_cred(fd)) {
        (void)write_all(fd, "ERR permission denied\n");
        return;
    }
    std::string line;
    if (!read_line(fd, &line)) return;

    if (line == "PING") {
        (void)write_all(fd, "OK pong\n");
        return;
    }
    if (line == "QUIT") {
        (void)write_all(fd, "OK bye\n");
        g_quit = 1;
        return;
    }
    if (line == "COMPAT.STATUS") {
        (void)write_all(fd, build_compat_reply());
        return;
    }
    if (line.rfind("COMPAT.PROBE ", 0) == 0) {
        // Reporting verb only: reads the binary and answers with honest
        // architecture, interpreter and missing-library diagnostics.
        const std::string path = line.substr(13);
        const auto probe = finn::compat::probe_linux_binary(path);
        std::string reply = "OK arch=" + probe.elf.arch_name +
                            "|host=" + probe.host_arch +
                            "|compatible=" + (probe.arch_compatible ? "1" : "0") +
                            "|interp=" + sanitize(probe.elf.interpreter) +
                            "|needed=" + std::to_string(probe.elf.needed.size()) +
                            "|missing=" + std::to_string(probe.missing_libraries.size()) +
                            "|summary=" + sanitize(probe.summary) + "\n";
        (void)write_all(fd, reply);
        return;
    }

    if (line.rfind("WIN.RUN ", 0) == 0) {
        const std::string payload = line.substr(8);
        const std::size_t bar = payload.find('|');
        const std::string exe = bar == std::string::npos ? payload : payload.substr(0, bar);
        const std::string prefix = bar == std::string::npos ? "" : payload.substr(bar + 1);
        const auto plan = finn::compat::build_wine_launch(exe, {}, prefix, read_xdisplay());
        if (!plan.ok) {
            (void)write_all(fd, "ERR " + sanitize(plan.error) + "\n");
            return;
        }
        std::string err;
        if (!spawn_argv(plan.argv, plan.env, &err)) {
            (void)write_all(fd, "ERR " + sanitize(err) + "\n");
            return;
        }
        (void)write_all(fd, "OK launched\n");
        return;
    }

    if (line.rfind("POWER.ACTION ", 0) == 0) {
        const std::string action = line.substr(13);
        if (action != "reboot" && action != "poweroff" && action != "suspend") {
            (void)write_all(fd, "ERR unsupported power action: " + sanitize(action) + "\n");
            return;
        }
        // Run synchronously with --no-ask-password so a polkit denial or missing
        // logind permission is reported honestly instead of returning OK done.
        auto run_sync = [](const std::vector<std::string>& argv, std::string* err_out) -> bool {
            std::vector<char*> ptrs;
            ptrs.reserve(argv.size() + 1);
            for (const std::string& a : argv) ptrs.push_back(const_cast<char*>(a.c_str()));
            ptrs.push_back(nullptr);
            pid_t pid = 0;
            const int rc = ::posix_spawnp(&pid, argv[0].c_str(), nullptr, nullptr,
                                          ptrs.data(), environ);
            if (rc != 0) {
                if (err_out) *err_out = std::string("spawn failed: ") + std::strerror(rc);
                return false;
            }
            int status = 0;
            while (::waitpid(pid, &status, 0) < 0) {
                if (errno != EINTR) break;
            }
            if (WIFEXITED(status) && WEXITSTATUS(status) == 0) return true;
            if (err_out) {
                *err_out = argv[0] + " exited with code " +
                           std::to_string(WIFEXITED(status) ? WEXITSTATUS(status) : -1);
            }
            return false;
        };

        std::string err;
        bool ok = run_sync({"systemctl", "--no-ask-password", action}, &err);
        if (!ok) {
            std::string err2;
            ok = run_sync({"loginctl", "--no-ask-password", action}, &err2);
            if (!ok && !err2.empty()) err += "; " + err2;
        }
        if (!ok) {
            (void)write_all(fd, "ERR " + sanitize(err) + "\n");
            return;
        }
        (void)write_all(fd, "OK done\n");
        return;
    }

    const finn::AppRegistry& reg = registry_cache().get();

    if (line == "APP.LIST") {
        std::string reply = "OK count=" + std::to_string(reg.size()) + "\n";
        for (const finn::App& app : reg.apps()) {
            reply += sanitize(app.id) + "|" + (app.installed ? "1" : "0") + "|" +
                     sanitize(app.name) + "|" + sanitize(app.icon) + "|" +
                     finn::app_source_name(app.source) + "|" +
                     sanitize(app.category) + "|" + sanitize(app.note) + "\n";
        }
        (void)write_all(fd, reply);
        return;
    }

    if (line.rfind("APP.LAUNCH ", 0) == 0) {
        std::string payload = line.substr(11);
        std::string id = payload;
        std::string arg;
        const std::size_t tab = payload.find('\t');
        if (tab != std::string::npos) {
            id = payload.substr(0, tab);
            arg = payload.substr(tab + 1);
        }
        const finn::App* app = reg.find(id);
        if (!app) {
            (void)write_all(fd, "ERR unknown app: " + sanitize(id) + "\n");
            return;
        }
        std::string err;
        if (!spawn_app(*app, arg, &err)) {
            (void)write_all(fd, "ERR " + sanitize(err) + "\n");
            return;
        }
        (void)write_all(fd, "OK launched\n");
        return;
    }

    if (line.rfind("APP.OPEN ", 0) == 0) {
        std::string err;
        if (!open_path_or_url(reg, line.substr(9), &err)) {
            (void)write_all(fd, "ERR " + sanitize(err) + "\n");
            return;
        }
        (void)write_all(fd, "OK opened\n");
        return;
    }

    if (line.rfind("APP.UNINSTALL ", 0) == 0) {
        const std::string id = line.substr(14);
        const finn::App* app = reg.find(id);
        if (!app) {
            (void)write_all(fd, "ERR unknown app: " + sanitize(id) + "\n");
            return;
        }
        std::string err;
        bool ok = false;
        if (app->source == finn::AppSource::kAndroid) {
            const auto rt = finn::compat::probe_android_runtime();
            ok = rt.finn_android_installed &&
                 spawn_argv({rt.finn_android_bin, "uninstall", app->command}, {}, &err);
        } else if (app->source == finn::AppSource::kMacos) {
            const auto rt = finn::compat::probe_macos_runtime();
            ok = rt.finn_darwin_installed &&
                 spawn_argv({rt.finn_darwin_bin, "uninstall", app->command}, {}, &err);
        } else if (app->source == finn::AppSource::kOhos) {
            const auto rt = finn::compat::probe_ohos_runtime();
            ok = rt.finn_ohos_installed &&
                 spawn_argv({rt.finn_ohos_bin, "uninstall", app->command}, {}, &err);
        } else if (app->source == finn::AppSource::kFlatpak) {
            std::string fpid = app->id;
            if (fpid.rfind("flatpak:", 0) == 0) fpid = fpid.substr(8);
            ok = spawn_argv({"flatpak", "uninstall", "-y", "--user", fpid}, {}, &err);
        } else if (app->source == finn::AppSource::kWindows) {
            if (const char* home = std::getenv("HOME"); home && *home) {
                ok = finn::compat::remove_windows_app(
                    std::string(home) + "/" + finn::kUserWindowsConfRel, app->id, &err);
            }
        } else if (!app->appimage_path.empty()) {
            std::error_code ec;
            ok = fs::remove(app->appimage_path, ec);
            if (!ok) err = "failed to remove AppImage: " + ec.message();
        } else if (app->source == finn::AppSource::kNative) {
            ok = finn::compat::uninstall_finnapp(app->id, {}, {}, &err);
        } else {
            err = "uninstall is not supported for this app source";
        }
        if (!ok) {
            (void)write_all(fd, "ERR " + sanitize(err.empty() ? "uninstall failed" : err) + "\n");
            return;
        }
        (void)write_all(fd, "OK uninstalled\n");
        return;
    }

    (void)write_all(fd, "ERR unknown command\n");
}

}  // namespace

int main(int argc, char** argv) {
    for (int i = 1; i < argc; ++i) {
        if (std::strcmp(argv[i], "--version") == 0) {
            std::puts("finn-session");
            return 0;
        }
        if (std::strcmp(argv[i], "--help") == 0) {
            std::puts("usage: finn-session [--list | --launch <id>]\n"
                      "  no argument: run the session broker\n"
                      "  --list:      ask the running broker for the catalogue\n"
                      "  --launch:    ask the running broker to launch an app");
            return 0;
        }
        if (std::strcmp(argv[i], "--list") == 0 ||
            std::strcmp(argv[i], "--launch") == 0) {
            // A client of the running broker, not a second broker.
            const bool launch = std::strcmp(argv[i], "--launch") == 0;
            if (launch && i + 1 >= argc) {
                std::fputs("finn-session: --launch needs an app id\n", stderr);
                return 2;
            }
            finn::SessionClient client;
            std::string err;
            if (!client.connect(&err)) {
                std::fprintf(stderr, "finn-session: %s\n", err.c_str());
                return 1;
            }
            if (launch) {
                if (!client.launch(argv[i + 1], &err)) {
                    std::fprintf(stderr, "finn-session: %s\n", err.c_str());
                    return 1;
                }
                std::puts("OK");
                return 0;
            }
            std::vector<finn::SessionApp> apps;
            if (!client.list(&apps, &err)) {
                std::fprintf(stderr, "finn-session: %s\n", err.c_str());
                return 1;
            }
            for (const auto& a : apps)
                std::printf("%s\t%s\t%s\t%s\n", a.id.c_str(),
                            a.installed ? "installed" : "not-installed",
                            a.source.c_str(), a.name.c_str());
            return 0;
        }
        std::fprintf(stderr, "finn-session: unknown argument: %s\n", argv[i]);
        return 2;
    }

    struct sigaction sa{};
    sa.sa_handler = handle_signal;
    sigemptyset(&sa.sa_mask);
    sa.sa_flags = 0;  // No SA_RESTART so accept() wakes immediately on SIGTERM
    sigaction(SIGINT, &sa, nullptr);
    sigaction(SIGTERM, &sa, nullptr);
    signal(SIGPIPE, SIG_IGN);

    const std::string sock_path = finn::session_socket_path();
    std::error_code ec;
    fs::create_directories(fs::path(sock_path).parent_path(), ec);
    ::unlink(sock_path.c_str());

    const int server_fd = ::socket(AF_UNIX, SOCK_STREAM
#ifdef SOCK_CLOEXEC
                                              | SOCK_CLOEXEC
#endif
                                   , 0);
    if (server_fd < 0) {
        std::perror("finn-session: socket");
        return 1;
    }
    set_cloexec(server_fd);
    sockaddr_un addr{};
    addr.sun_family = AF_UNIX;
    if (sock_path.size() >= sizeof(addr.sun_path)) {
        std::fprintf(stderr, "finn-session: socket path too long: %s\n",
                     sock_path.c_str());
        ::close(server_fd);
        return 1;
    }
    std::memcpy(addr.sun_path, sock_path.c_str(), sock_path.size());
    if (::bind(server_fd, reinterpret_cast<sockaddr*>(&addr), sizeof addr) != 0) {
        std::perror("finn-session: bind");
        ::close(server_fd);
        return 1;
    }
    ::chmod(sock_path.c_str(), 0600);
    if (::listen(server_fd, 32) != 0) {
        std::perror("finn-session: listen");
        ::close(server_fd);
        return 1;
    }
    std::fprintf(stderr, "finn-session: listening on %s\n", sock_path.c_str());

    while (!g_quit) {
        reap_children();
        const int client_fd = ::accept(server_fd, nullptr, nullptr);
        if (client_fd < 0) {
            if (errno == EINTR) continue;
            break;
        }
        set_cloexec(client_fd);
        set_socket_timeouts(client_fd, 2);
        handle_client(client_fd);
        ::close(client_fd);
    }

    ::close(server_fd);
    ::unlink(sock_path.c_str());
    return 0;
}
