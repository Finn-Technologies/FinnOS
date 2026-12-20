// finn-session: FinnOS user-level session broker & application launcher.
// Unifies native FinnOS Qt6 apps, Linux/Flatpak .desktop applications,
// FinnSDK developer apps, and Windows (Wine) executables behind a single
// SO_PEERCRED-protected UNIX socket with posix_spawn process isolation.

#include "common/paths.hpp"
#include "compat/android_runner.hpp"
#include "compat/app_suggest.hpp"
#include "compat/appimage_runner.hpp"
#include "compat/desktop_entry.hpp"
#include "compat/finnapp_installer.hpp"
#include "compat/flatpak_installer.hpp"
#include "compat/linux_app_probe.hpp"
#include "compat/linux_sandbox.hpp"
#include "compat/macos_runner.hpp"
#include "compat/ohos_runner.hpp"
#include "compat/wine_runner.hpp"
#include "compat/xwayland.hpp"
#include "session/app_registry.hpp"
#include "session/client.hpp"
#include "session/screen_reader.hpp"
#include "system/sys_files.hpp"

#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pwd.h>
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
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iterator>
#include <string>
#include <string_view>
#include <vector>

extern char** environ;

namespace fs = std::filesystem;

namespace {

volatile sig_atomic_t g_quit = 0;
finn::compat::Xwayland xwayland;
finn::ScreenReader screen_reader;
finn::ReaderSpeech reader_speech;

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
        // capture_stamp() stats ~15 watched paths (~30 syscalls). Checking it
        // on every request taxed each APP.LIST/launch; re-check at most every
        // 250 ms instead. A just-installed app becomes visible within that
        // window — far below perception for a launch click — while bursts of
        // requests (shell startup, dock refresh) reuse the cached verdict.
        const auto now = std::chrono::steady_clock::now();
        if (!loaded_ || now - last_check_ >= std::chrono::milliseconds(250)) {
            const auto stamp = capture_stamp();
            if (!loaded_ || stamp != stamp_) {
                registry_ = finn::AppRegistry::load_all(finn::kCataloguePath,
                                                        finn::kInstalledPath);
                stamp_ = stamp;
                loaded_ = true;
            }
            last_check_ = now;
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
            // winemenubuilder writes .desktop files into this subdirectory;
            // the parent directory's mtime does not change when a file is
            // added inside it, and the desktop scan is recursive.
            targets.push_back(std::string(home) +
                              "/.local/share/applications/wine");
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
    std::chrono::steady_clock::time_point last_check_{};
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
    int status;
    for (pid_t pid; (pid = waitpid(-1, &status, WNOHANG)) > 0;) {
        xwayland.reaped(pid, status);
        const auto now = finn::ScreenReader::Clock::now();
        if (screen_reader.reaped(pid, status, now)) reader_speech.stop(now);
        reader_speech.reaped(pid);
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
    if (!xwayland.display().empty()) return xwayland.display();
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

std::string current_username() {
    const struct passwd* entry = ::getpwuid(::getuid());
    if (entry == nullptr || entry->pw_name == nullptr) return {};
    return entry->pw_name;
}

bool login_is_active() {
    if (::geteuid() == 0) return false;
    // The provisioning session can outlive first setup. Wait for the
    // login service to identify the user before starting login services.
    std::ifstream marker(finn::kLoginMarkerPath);
    std::string username;
    uid_t uid;
    return std::getline(marker, username) && (marker >> uid) &&
           uid == ::getuid() && username == current_username();
}

void prepare_xwayland() {
    const char* runtime = std::getenv("XDG_RUNTIME_DIR");
    const char* disabled = std::getenv("FINN_DISABLE_XWAYLAND");
    if (!runtime || ::geteuid() == 0 || (disabled && std::string_view(disabled) == "1") ||
        !read_xdisplay().empty()) return;

    if (!finn::compat::executable_exists("Xwayland")) {
        std::fputs("finn-session: Xwayland is not installed\n", stderr);
    } else if (xwayland.prepare(runtime)) {
        ::setenv("DISPLAY", xwayland.display().c_str(), 1);
        ::setenv("XAUTHORITY", xwayland.authority().c_str(), 1);
    } else {
        std::fputs("finn-session: cannot reserve a private X11 display\n", stderr);
    }
}

// finn-login-auth watches the state directory and is the only reader. Write the
// whole file and rename it over the request so the watcher never acts on a
// half-written one; the file owner is what proves the request's author, so it
// is created as the session user, and O_NOFOLLOW refuses a planted symlink.
bool write_logout_request(const std::string& username, uid_t uid) {
    if (username.empty()) return false;
    const std::string temp = std::string(finn::kLogoutRequestPath) + ".tmp";
    const std::string body = username + "\n" + std::to_string(uid) + "\n";
    const int fd = ::open(temp.c_str(),
                          O_WRONLY | O_CREAT | O_TRUNC | O_NOFOLLOW | O_CLOEXEC, 0644);
    if (fd < 0) return false;
    bool ok = write_all(fd, body);
    if (ok && ::fsync(fd) != 0) ok = false;
    if (::close(fd) != 0) ok = false;
    if (!ok) {
        (void)::unlink(temp.c_str());
        return false;
    }
    if (::rename(temp.c_str(), finn::kLogoutRequestPath) == 0) return true;
    (void)::unlink(temp.c_str());
    return false;
}

// Reads in 8 KiB chunks rather than one byte per read() syscall; the broker
// handles exactly one request line per connection, so no cross-call buffer is
// needed. The 4096-byte line cap matches the client.
bool read_line(int fd, std::string* line) {
    line->clear();
    std::string buffer;
    while (true) {
        const std::size_t nl = buffer.find('\n');
        if (nl != std::string::npos) {
            if (nl > 4096) return false;
            line->assign(buffer, 0, nl);
            return true;
        }
        if (buffer.size() > 4096) return false;
        char chunk[8192];
        const ssize_t n = ::read(fd, chunk, sizeof(chunk));
        if (n > 0) {
            buffer.append(chunk, static_cast<std::size_t>(n));
        } else if (n == 0) {
            *line = buffer;
            return !line->empty();
        } else if (errno == EINTR) {
            continue;
        } else {
            return false;
        }
    }
}

double effective_display_scale(const finn::sys::SettingsData& s) {
    double scale = 1.0;
    if (const char* qsf = std::getenv("QT_SCALE_FACTOR"); qsf && *qsf) {
        char* end = nullptr;
        const double v = std::strtod(qsf, &end);
        if (end != qsf && v >= 0.5 && v <= 4.0) scale = v;
    }
    if (s.scale >= 0.5 && s.scale <= 4.0 && std::abs(s.scale - 1.0) > 0.01) {
        scale = s.scale;
    }
    return scale;
}

// Chromium-family apps (Brave/Chrome/Chromium/Edge/Vivaldi) keep their own
// native frame (browser.custom_chrome_frame=true): their tab strip draws
// the real [minimize][maximize][close] buttons, and finn-comp must not
// replace them with a FinnOS titlebar. Merge that one key into every
// existing Chromium-family profile Preferences file (native + Flatpak),
// preserving all other preferences. Atomic via temp file + rename.
void ensure_chromium_native_frame(const fs::path& home) {
    const auto merge_one = [](const fs::path& prefs) {
        std::error_code ec;
        if (!fs::is_regular_file(prefs, ec)) return;
        std::ifstream in(prefs);
        if (!in) return;
        std::string contents((std::istreambuf_iterator<char>(in)),
                             std::istreambuf_iterator<char>());
        in.close();
        const std::string key = "\"custom_chrome_frame\"";
        const std::size_t pos = contents.find(key);
        if (pos != std::string::npos) {
            const std::size_t colon = contents.find(':', pos + key.size());
            if (colon == std::string::npos) return;
            const std::size_t v = contents.find_first_not_of(" \t\r\n", colon + 1);
            if (v == std::string::npos) return;
            if (contents.compare(v, 4, "true") == 0) return;
            if (contents.compare(v, 5, "false") != 0) return;
            contents.replace(v, 5, "true");
        } else {
            const std::string browser_key = "\"browser\"";
            const std::size_t bpos = contents.find(browser_key);
            if (bpos != std::string::npos) {
                const std::size_t brace = contents.find('{', bpos + browser_key.size());
                if (brace == std::string::npos) return;
                contents.insert(brace + 1, "\"custom_chrome_frame\":true,");
            } else {
                if (contents.empty() || contents[0] != '{') return;
                contents.insert(1, "\"browser\":{\"custom_chrome_frame\":true},");
            }
        }
        const fs::path tmp = prefs.string() + ".tmp-finn";
        {
            std::ofstream out(tmp, std::ios::trunc);
            if (!out) return;
            out << contents;
        }
        fs::rename(tmp, prefs, ec);
    };

    const char* kNativeRels[] = {
        ".config/google-chrome/Default/Preferences",
        ".config/chromium/Default/Preferences",
        ".config/BraveSoftware/Brave-Browser/Default/Preferences",
        ".config/microsoft-edge/Default/Preferences",
        ".config/vivaldi/Default/Preferences",
    };
    for (const char* rel : kNativeRels) merge_one(home / rel);

    const char* kFlatpakSubs[] = {
        "config/google-chrome/Default/Preferences",
        "config/chromium/Default/Preferences",
        "config/BraveSoftware/Brave-Browser/Default/Preferences",
        "config/microsoft-edge/Default/Preferences",
        "config/vivaldi/Default/Preferences",
    };
    std::error_code ec;
    const fs::path var_app = home / ".var" / "app";
    if (!fs::is_directory(var_app, ec)) return;
    for (const auto& entry : fs::directory_iterator(var_app, ec)) {
        if (!entry.is_directory(ec)) continue;
        std::string lower = entry.path().filename().string();
        std::transform(lower.begin(), lower.end(), lower.begin(),
                       [](unsigned char c) { return static_cast<char>(std::tolower(c)); });
        if (lower.find("chrome") == std::string::npos &&
            lower.find("chromium") == std::string::npos &&
            lower.find("brave") == std::string::npos &&
            lower.find("edge") == std::string::npos &&
            lower.find("vivaldi") == std::string::npos) {
            continue;
        }
        for (const char* sub : kFlatpakSubs) merge_one(entry.path() / sub);
    }
}

// Chromium-family (Brave/Electron) and GDK clients take their native
// frame's button layout from org.gnome.desktop.wm.preferences/button-layout
// via GSettings/dconf. With no value written there they draw only the
// close button in their own frames. Write it once per broker process;
// dconf persists it and sandboxed apps read it through the session bus.
void ensure_button_layout() {
    static bool done = false;
    if (done) return;
    done = true;

    std::string bus;
    if (const char* b = std::getenv("DBUS_SESSION_BUS_ADDRESS")) bus = b;
    std::string runtime;
    if (const char* r = std::getenv("XDG_RUNTIME_DIR")) runtime = r;
    if (bus.empty() && !runtime.empty()) bus = "unix:path=" + runtime + "/bus";
    if (bus.empty()) return;

    std::vector<std::string> env_strings;
    for (char** ep = environ; ep && *ep; ++ep) {
        std::string entry(*ep);
        if (entry.rfind("DBUS_SESSION_BUS_ADDRESS=", 0) == 0 ||
            entry.rfind("XDG_RUNTIME_DIR=", 0) == 0) {
            continue;
        }
        env_strings.push_back(entry);
    }
    env_strings.push_back("DBUS_SESSION_BUS_ADDRESS=" + bus);
    if (!runtime.empty()) env_strings.push_back("XDG_RUNTIME_DIR=" + runtime);
    std::vector<char*> envp;
    envp.reserve(env_strings.size() + 1);
    for (auto& s : env_strings) envp.push_back(s.data());
    envp.push_back(nullptr);

    char arg0[] = "dconf";
    char arg1[] = "write";
    char arg2[] = "/org/gnome/desktop/wm/preferences/button-layout";
    char arg3[] = "':maximize,minimize,close'";
    char* argv[] = {arg0, arg1, arg2, arg3, nullptr};
    pid_t pid = 0;
    // Reaped by the broker main loop's waitpid(-1) sweep.
    (void)::posix_spawnp(&pid, "dconf", nullptr, nullptr, argv, envp.data());
}

void sync_gtk_theme_config(bool dark, double scale) {
    const char* home = std::getenv("HOME");
    if (!home || !*home) return;

    // On Wayland, GTK3/GTK4/Firefox scale via GDK_DPI_SCALE & gtk-xft-dpi.
    const int xft_dpi = static_cast<int>(std::lround(96.0 * 1024.0 * scale));

    // Chromium-family apps keep their native frame (see helper).
    ensure_chromium_native_frame(home);
    ensure_button_layout();

    // Everything written below depends only on (dark, scale, HOME). Rewriting
    // ~10 config files plus two CSS copies on every launch wasted milliseconds
    // (and SSD writes) in the single-threaded broker loop. Skip when the
    // inputs are unchanged and the synced files are still present; Settings
    // changes dark/scale, which changes the key and re-syncs on next launch.
    static std::string last_home;
    static bool last_dark = false;
    static int last_xft_dpi = -1;
    {
        std::error_code ec;
        if (home == last_home && dark == last_dark && xft_dpi == last_xft_dpi &&
            fs::exists(fs::path(home) / ".config" / "gtk-3.0" / "settings.ini", ec) &&
            fs::exists(fs::path(home) / ".config" / "finn" / "qt-finn.qss", ec)) {
            return;
        }
    }

    auto write_gtk_dir = [&](const char* ver) {
        std::error_code ec;
        const fs::path dir = fs::path(home) / ".config" / ver;
        fs::create_directories(dir, ec);

        // settings.ini: enforce FinnOS theme, font, cursor, and exact
        // [maximize][minimize][close] window control button order.
        const fs::path ini = dir / "settings.ini";
        std::ofstream out(ini, std::ios::trunc);
        if (out) {
            out << "[Settings]\n"
                << "gtk-theme-name=FinnOS\n"
                << "gtk-application-prefer-dark-theme=" << (dark ? 1 : 0) << "\n"
                << "gtk-decoration-layout=:maximize,minimize,close\n"
                << "gtk-font-name=Fixel Display 10.5\n"
                << "gtk-cursor-theme-name=" << (dark ? "finn-dark" : "finn-light") << "\n"
                << "gtk-cursor-theme-size=28\n"
                << "gtk-xft-antialias=1\n"
                << "gtk-xft-hinting=1\n"
                << "gtk-xft-hintstyle=hintslight\n"
                << "gtk-xft-dpi=" << xft_dpi << "\n"
                << "gtk-enable-animations=1\n";
        }

        // Copy active light/dark FinnOS CSS directly into ~/.config/gtk-{3,4}.0/gtk.css
        // so sandboxed Flatpak GTK3/GTK4/libadwaita apps (Firefox, GNOME apps)
        // receive the exact FinnOS theme without needing /usr/share/themes mounts.
        const fs::path src_css = fs::path("/usr/share/themes/FinnOS") / ver /
                                 (dark ? "gtk-dark.css" : "gtk.css");
        if (fs::exists(src_css, ec)) {
            fs::copy_file(src_css, dir / "gtk.css",
                          fs::copy_options::overwrite_existing, ec);
        }
    };

    write_gtk_dir("gtk-3.0");
    write_gtk_dir("gtk-4.0");

    // GSettings keyfile backend: ensures Firefox and all GTK3/GTK4/Flatpak apps
    // see button-layout=':maximize,minimize,close', FinnOS theme, and Fixel Display
    // without requiring a running dconf daemon.
    {
        std::error_code ec;
        const fs::path gdir = fs::path(home) / ".config" / "glib-2.0" / "settings";
        fs::create_directories(gdir, ec);
        std::ofstream gout(gdir / "keyfile", std::ios::trunc);
        if (gout) {
            gout << "[org/gnome/desktop/wm/preferences]\n"
                 << "button-layout=':maximize,minimize,close'\n\n"
                 << "[org/gnome/desktop/interface]\n"
                 << "gtk-theme='" << (dark ? "FinnOS:dark" : "FinnOS") << "'\n"
                 << "font-name='Fixel Display 10.5'\n"
                 << "cursor-theme='" << (dark ? "finn-dark" : "finn-light") << "'\n"
                 << "cursor-size=28\n"
                 << "color-scheme='" << (dark ? "prefer-dark" : "prefer-light") << "'\n";
        }
    }

    // KDE/Qt6 Flatpak palette (~/.config/kdeglobals): styles sandboxed Qt6/KDE
    // Flatpak apps (like Prism Launcher) with exact FinnOS colors & Fixel Display.
    {
        std::error_code ec;
        const fs::path kcfg = fs::path(home) / ".config" / "kdeglobals";
        fs::create_directories(kcfg.parent_path(), ec);
        std::ofstream kout(kcfg, std::ios::trunc);
        if (kout) {
            if (!dark) {
                kout << "[General]\n"
                     << "ColorScheme=FinnOSLight\n"
                     << "Name=FinnOS Light\n"
                     << "font=Fixel Display,10.5,-1,5,400,0,0,0,0,0\n"
                     << "menuFont=Fixel Display,10,-1,5,500,0,0,0,0,0\n"
                     << "smallestReadableFont=Fixel Display,9,-1,5,400,0,0,0,0,0\n"
                     << "toolBarFont=Fixel Display,10,-1,5,400,0,0,0,0,0\n"
                     << "[KDE]\n"
                     << "widgetStyle=Breeze\n"
                     << "[Colors:Window]\n"
                     << "BackgroundNormal=251,251,253\n"
                     << "BackgroundAlternate=242,244,248\n"
                     << "ForegroundNormal=15,20,26\n"
                     << "ForegroundInactive=75,82,96\n"
                     << "DecorationFocus=0,102,219\n"
                     << "DecorationHover=0,102,219\n"
                     << "[Colors:View]\n"
                     << "BackgroundNormal=255,255,255\n"
                     << "BackgroundAlternate=244,246,250\n"
                     << "ForegroundNormal=15,20,26\n"
                     << "ForegroundInactive=75,82,96\n"
                     << "DecorationFocus=0,102,219\n"
                     << "DecorationHover=0,102,219\n"
                     << "[Colors:Button]\n"
                     << "BackgroundNormal=255,255,255\n"
                     << "BackgroundAlternate=244,246,250\n"
                     << "ForegroundNormal=15,20,26\n"
                     << "ForegroundInactive=100,109,122\n"
                     << "DecorationFocus=0,102,219\n"
                     << "DecorationHover=0,102,219\n"
                     << "[Colors:Selection]\n"
                     << "BackgroundNormal=0,102,219\n"
                     << "ForegroundNormal=255,255,255\n"
                     << "[Colors:Header]\n"
                     << "BackgroundNormal=251,251,253\n"
                     << "ForegroundNormal=15,20,26\n"
                     << "[WM]\n"
                     << "activeBackground=251,251,253\n"
                     << "activeForeground=15,20,26\n";
            } else {
                kout << "[General]\n"
                     << "ColorScheme=FinnOSDark\n"
                     << "Name=FinnOS Dark\n"
                     << "font=Fixel Display,10.5,-1,5,400,0,0,0,0,0\n"
                     << "menuFont=Fixel Display,10,-1,5,500,0,0,0,0,0\n"
                     << "smallestReadableFont=Fixel Display,9,-1,5,400,0,0,0,0,0\n"
                     << "toolBarFont=Fixel Display,10,-1,5,400,0,0,0,0,0\n"
                     << "[KDE]\n"
                     << "widgetStyle=Breeze\n"
                     << "[Colors:Window]\n"
                     << "BackgroundNormal=11,13,18\n"
                     << "BackgroundAlternate=14,17,23\n"
                     << "ForegroundNormal=245,247,250\n"
                     << "ForegroundInactive=180,188,203\n"
                     << "DecorationFocus=0,102,219\n"
                     << "DecorationHover=0,102,219\n"
                     << "[Colors:View]\n"
                     << "BackgroundNormal=23,27,36\n"
                     << "BackgroundAlternate=28,33,45\n"
                     << "ForegroundNormal=245,247,250\n"
                     << "ForegroundInactive=180,188,203\n"
                     << "DecorationFocus=0,102,219\n"
                     << "DecorationHover=0,102,219\n"
                     << "[Colors:Button]\n"
                     << "BackgroundNormal=23,27,36\n"
                     << "BackgroundAlternate=28,33,45\n"
                     << "ForegroundNormal=245,247,250\n"
                     << "ForegroundInactive=148,157,174\n"
                     << "DecorationFocus=0,102,219\n"
                     << "DecorationHover=0,102,219\n"
                     << "[Colors:Selection]\n"
                     << "BackgroundNormal=0,102,219\n"
                     << "ForegroundNormal=255,255,255\n"
                     << "[Colors:Header]\n"
                     << "BackgroundNormal=11,13,18\n"
                     << "ForegroundNormal=245,247,250\n"
                     << "[WM]\n"
                     << "activeBackground=11,13,18\n"
                     << "activeForeground=245,247,250\n";
            }
        }
    }

    // Universal FinnOS Qt QSS stylesheet (~/.config/finn/qt-finn.qss):
    // Applied to Qt/KDE Flatpak apps (like Prism Launcher) so buttons, inputs,
    // lists, tabs, scrollbars, toolbars, and dialogs match FinnUI tokens.
    {
        std::error_code ec;
        const fs::path qss_path = fs::path(home) / ".config" / "finn" / "qt-finn.qss";
        fs::create_directories(qss_path.parent_path(), ec);
        std::ofstream qout(qss_path, std::ios::trunc);
        if (qout) {
            const char* bone    = dark ? "#0B0D12" : "#FBFBFD";
            const char* tile    = dark ? "#171B24" : "#FFFFFF";
            const char* canvas  = dark ? "#0E1117" : "#F2F4F8";
            const char* input   = dark ? "#1C212D" : "#F4F6FA";
            const char* ink     = dark ? "#F5F7FA" : "#0F141A";
            const char* dim     = dark ? "#B4BCCB" : "#4B5260";
            const char* mute    = dark ? "#949DAE" : "#646D7A";
            const char* accent  = "#0066DB";
            const char* accentH = dark ? "#1A7AE8" : "#0057BD";
            const char* hair    = dark ? "rgba(255, 255, 255, 0.13)" : "rgba(0, 0, 0, 0.09)";
            const char* hairS   = dark ? "rgba(255, 255, 255, 0.08)" : "rgba(0, 0, 0, 0.06)";
            const char* hover   = dark ? "rgba(255, 255, 255, 0.08)" : "rgba(0, 0, 0, 0.05)";
            const char* selBg   = dark ? "rgba(0, 102, 219, 0.24)"   : "rgba(0, 102, 219, 0.12)";
            const char* scroll  = dark ? "rgba(245, 247, 250, 0.24)" : "rgba(15, 20, 26, 0.22)";
            qout << "/* FinnOS Unified Qt Stylesheet — synced with ui/_tokens.fui */\n"
                 << "QWidget {\n"
                 << "    font-family: \"Fixel Display\", \"DejaVu Sans\", sans-serif;\n"
                 << "    color: " << ink << ";\n"
                 << "}\n"
                 << "QMainWindow, QDialog, QWizard, QWizardPage {\n"
                 << "    background-color: " << bone << ";\n"
                 << "}\n"
                 << "QFrame, QStackedWidget, QSplitter {\n"
                 << "    background-color: transparent;\n"
                 << "}\n"
                 << "QGroupBox {\n"
                 << "    background-color: " << tile << ";\n"
                 << "    border: 1px solid " << hairS << ";\n"
                 << "    border-radius: 10px;\n"
                 << "    margin-top: 14px;\n"
                 << "    padding: 12px 10px 10px 10px;\n"
                 << "    font-weight: 600;\n"
                 << "}\n"
                 << "QGroupBox::title {\n"
                 << "    subcontrol-origin: margin;\n"
                 << "    left: 12px;\n"
                 << "    padding: 0 4px;\n"
                 << "    color: " << dim << ";\n"
                 << "}\n"
                 << "QPushButton {\n"
                 << "    background-color: " << tile << ";\n"
                 << "    color: " << ink << ";\n"
                 << "    border: 1px solid " << hair << ";\n"
                 << "    border-radius: 7px;\n"
                 << "    padding: 6px 14px;\n"
                 << "    min-height: 20px;\n"
                 << "    font-weight: 500;\n"
                 << "}\n"
                 << "QPushButton:hover {\n"
                 << "    background-color: " << input << ";\n"
                 << "    border-color: " << accent << ";\n"
                 << "}\n"
                 << "QPushButton:pressed {\n"
                 << "    background-color: " << selBg << ";\n"
                 << "}\n"
                 << "QPushButton:default {\n"
                 << "    background-color: " << accent << ";\n"
                 << "    color: #FFFFFF;\n"
                 << "    border: 1px solid " << accent << ";\n"
                 << "}\n"
                 << "QPushButton:default:hover {\n"
                 << "    background-color: " << accentH << ";\n"
                 << "    border-color: " << accentH << ";\n"
                 << "}\n"
                 << "QPushButton:disabled {\n"
                 << "    background-color: " << canvas << ";\n"
                 << "    color: " << mute << ";\n"
                 << "    border-color: " << hairS << ";\n"
                 << "}\n"
                 << "QToolButton {\n"
                 << "    background-color: transparent;\n"
                 << "    color: " << ink << ";\n"
                 << "    border: 1px solid transparent;\n"
                 << "    border-radius: 6px;\n"
                 << "    padding: 5px 8px;\n"
                 << "}\n"
                 << "QToolButton:hover {\n"
                 << "    background-color: " << hover << ";\n"
                 << "}\n"
                 << "QToolButton:checked, QToolButton:pressed {\n"
                 << "    background-color: " << selBg << ";\n"
                 << "    color: " << accent << ";\n"
                 << "}\n"
                 << "QToolBar {\n"
                 << "    background-color: " << bone << ";\n"
                 << "    border: none;\n"
                 << "    border-bottom: 1px solid " << hairS << ";\n"
                 << "    spacing: 4px;\n"
                 << "    padding: 4px 8px;\n"
                 << "}\n"
                 << "QLineEdit, QTextEdit, QPlainTextEdit, QSpinBox, QDoubleSpinBox, QComboBox {\n"
                 << "    background-color: " << input << ";\n"
                 << "    color: " << ink << ";\n"
                 << "    border: 1px solid " << hair << ";\n"
                 << "    border-radius: 7px;\n"
                 << "    padding: 5px 10px;\n"
                 << "    selection-background-color: " << accent << ";\n"
                 << "    selection-color: #FFFFFF;\n"
                 << "}\n"
                 << "QLineEdit:focus, QTextEdit:focus, QPlainTextEdit:focus, QSpinBox:focus, QComboBox:focus {\n"
                 << "    background-color: " << tile << ";\n"
                 << "    border: 1.5px solid " << accent << ";\n"
                 << "}\n"
                 << "QListView, QTreeView, QTableView {\n"
                 << "    background-color: " << tile << ";\n"
                 << "    border: 1px solid " << hairS << ";\n"
                 << "    border-radius: 10px;\n"
                 << "    padding: 4px;\n"
                 << "    outline: 0;\n"
                 << "}\n"
                 << "QListView::item, QTreeView::item, QTableView::item {\n"
                 << "    border-radius: 6px;\n"
                 << "    padding: 5px 8px;\n"
                 << "}\n"
                 << "QListView::item:hover, QTreeView::item:hover {\n"
                 << "    background-color: " << hover << ";\n"
                 << "}\n"
                 << "QListView::item:selected, QTreeView::item:selected, QTableView::item:selected {\n"
                 << "    background-color: " << selBg << ";\n"
                 << "    color: " << ink << ";\n"
                 << "}\n"
                 << "QTabWidget::pane {\n"
                 << "    background-color: " << tile << ";\n"
                 << "    border: 1px solid " << hairS << ";\n"
                 << "    border-radius: 10px;\n"
                 << "}\n"
                 << "QTabBar::tab {\n"
                 << "    background-color: transparent;\n"
                 << "    color: " << dim << ";\n"
                 << "    padding: 6px 14px;\n"
                 << "    border-radius: 6px;\n"
                 << "    margin: 2px;\n"
                 << "}\n"
                 << "QTabBar::tab:selected {\n"
                 << "    background-color: " << tile << ";\n"
                 << "    color: " << ink << ";\n"
                 << "    border: 1px solid " << hairS << ";\n"
                 << "}\n"
                 << "QMenu {\n"
                 << "    background-color: " << tile << ";\n"
                 << "    border: 1px solid " << hair << ";\n"
                 << "    border-radius: 10px;\n"
                 << "    padding: 4px;\n"
                 << "}\n"
                 << "QMenu::item {\n"
                 << "    padding: 6px 14px;\n"
                 << "    border-radius: 6px;\n"
                 << "}\n"
                 << "QMenu::item:selected {\n"
                 << "    background-color: " << selBg << ";\n"
                 << "}\n"
                 << "QProgressBar {\n"
                 << "    background-color: " << canvas << ";\n"
                 << "    border: none;\n"
                 << "    border-radius: 3px;\n"
                 << "    max-height: 6px;\n"
                 << "    text-align: center;\n"
                 << "}\n"
                 << "QProgressBar::chunk {\n"
                 << "    background-color: " << accent << ";\n"
                 << "    border-radius: 3px;\n"
                 << "}\n"
                 << "QScrollBar:vertical, QScrollBar:horizontal {\n"
                 << "    background: transparent;\n"
                 << "    width: 8px; height: 8px;\n"
                 << "    margin: 2px;\n"
                 << "}\n"
                 << "QScrollBar::handle:vertical, QScrollBar::handle:horizontal {\n"
                 << "    background: " << scroll << ";\n"
                 << "    border-radius: 3px;\n"
                 << "    min-height: 24px; min-width: 24px;\n"
                 << "}\n"
                 << "QScrollBar::add-line, QScrollBar::sub-line { width: 0; height: 0; }\n";
        }
    }

    // Chromium / Google Chrome / Electron Wayland flags:
    // Ensures com.google.Chrome (which defaults to X11 and fails without Xwayland)
    // and Chromium/Electron apps launch natively on Wayland. Deliberately no
    // --force-device-scale-factor: finn-comp advertises wl_output.scale=1, and
    // forcing a different device scale makes Chromium lay its frame out at
    // the forced scale into a buffer sized for the output scale, cropping
    // the right/bottom of the window inside its own buffer. Chromium follows
    // the advertised output scale like every other Wayland client.
    {
        std::string flags =
            "--ozone-platform=wayland\n"
            "--ozone-platform-hint=auto\n"
            "--enable-features=UseOzonePlatform,WaylandWindowDecorations\n"
            "--no-first-run\n";
        const std::vector<fs::path> flag_paths = {
            fs::path(home) / ".var" / "app" / "com.google.Chrome" / "config" / "chrome-flags.conf",
            fs::path(home) / ".config" / "chrome-flags.conf",
            fs::path(home) / ".config" / "chromium-flags.conf",
            fs::path(home) / ".config" / "electron-flags.conf",
        };
        for (const auto& fp : flag_paths) {
            std::error_code ec;
            fs::create_directories(fp.parent_path(), ec);
            std::ofstream fout(fp, std::ios::trunc);
            if (fout) fout << flags;
        }
    }

    last_home = home;
    last_dark = dark;
    last_xft_dpi = xft_dpi;
}

// Create standard Freedesktop XDG user directories (~/Desktop, ~/Documents,
// ~/Downloads, ~/Music, ~/Pictures, ~/Videos, ~/Public, ~/Templates), write
// ~/.config/user-dirs.dirs when absent, and symlink Wine profile folders to
// them so Linux, Flatpak, and Windows apps share the same user folders.
void ensure_user_directories() {
    const char* home = std::getenv("HOME");
    if (!home || !*home) return;
    const fs::path h(home);
    std::error_code ec;

    static constexpr const char* kDirs[] = {
        "Desktop", "Documents", "Downloads", "Music",
        "Pictures", "Videos", "Public", "Templates",
    };
    for (const char* d : kDirs) {
        fs::create_directories(h / d, ec);
    }

    const fs::path cfg = h / ".config";
    fs::create_directories(cfg, ec);
    const fs::path ud = cfg / "user-dirs.dirs";
    if (!fs::exists(ud, ec)) {
        std::ofstream out(ud, std::ios::trunc);
        if (out) {
            out << "XDG_DESKTOP_DIR=\"$HOME/Desktop\"\n"
                << "XDG_DOWNLOAD_DIR=\"$HOME/Downloads\"\n"
                << "XDG_TEMPLATES_DIR=\"$HOME/Templates\"\n"
                << "XDG_PUBLICSHARE_DIR=\"$HOME/Public\"\n"
                << "XDG_DOCUMENTS_DIR=\"$HOME/Documents\"\n"
                << "XDG_MUSIC_DIR=\"$HOME/Music\"\n"
                << "XDG_PICTURES_DIR=\"$HOME/Pictures\"\n"
                << "XDG_VIDEOS_DIR=\"$HOME/Videos\"\n";
        }
    }
    const fs::path ul = cfg / "user-dirs.locale";
    if (!fs::exists(ul, ec)) {
        std::ofstream out(ul, std::ios::trunc);
        if (out) out << "en_US\n";
    }

    // Link existing Wine prefix user folders to $HOME XDG folders so Windows
    // browsers and apps save downloads directly into ~/Downloads, ~/Desktop, etc.
    static constexpr const char* kWineFolders[] = {
        "Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos",
    };
    const std::vector<fs::path> prefixes = {
        h / ".local" / "share" / "finn" / "wine",
        h / ".wine",
    };
    for (const fs::path& pfx : prefixes) {
        const fs::path users_dir = pfx / "drive_c" / "users";
        if (!fs::is_directory(users_dir, ec)) continue;
        for (const auto& entry : fs::directory_iterator(users_dir, ec)) {
            if (!entry.is_directory(ec) || entry.is_symlink(ec)) continue;
            const std::string uname = entry.path().filename().string();
            if (uname == "Public" || uname == "public") continue;
            for (const char* folder : kWineFolders) {
                const fs::path host_dir = h / folder;
                const fs::path wine_dir = entry.path() / folder;
                if (fs::is_symlink(wine_dir, ec)) {
                    if (fs::read_symlink(wine_dir, ec) == host_dir) continue;
                    fs::remove(wine_dir, ec);
                } else if (fs::is_directory(wine_dir, ec)) {
                    for (const auto& item : fs::directory_iterator(wine_dir, ec)) {
                        const fs::path dst = host_dir / item.path().filename();
                        if (!fs::exists(dst, ec)) {
                            fs::rename(item.path(), dst, ec);
                        }
                    }
                    if (!fs::is_empty(wine_dir, ec)) continue;
                    fs::remove(wine_dir, ec);
                } else if (fs::exists(wine_dir, ec)) {
                    continue;
                }
                fs::create_directory_symlink(host_dir, wine_dir, ec);
            }
        }
    }
}

// Export Wayland, desktop, theme, and scale variables into systemd --user and
// the session D-Bus activation environment so xdg-desktop-portal (and its GTK
// backend for OpenURI / FileChooser) can connect to finn-comp and launch apps.
void sync_dbus_activation_env(bool dark_theme, double display_scale) {
    if (!finn::compat::executable_exists("dbus-update-activation-environment")) return;
    char sbuf[32];
    std::snprintf(sbuf, sizeof(sbuf), "%.4g", display_scale);
    std::vector<std::string> argv = {
        "dbus-update-activation-environment",
        "--systemd",
        std::string("WAYLAND_DISPLAY=") + finn::kWaylandPath,
        "XDG_CURRENT_DESKTOP=FinnOS",
        "XDG_SESSION_TYPE=wayland",
        "QT_QPA_PLATFORM=wayland;xcb",
        "QT_QPA_PLATFORMTHEME=finn",
        "QT_STYLE_OVERRIDE=finn",
        std::string("QT_SCALE_FACTOR=") + sbuf,
        "QT_AUTO_SCREEN_SCALE_FACTOR=0",
        "GDK_BACKEND=wayland,x11",
        "GDK_SCALE=1",
        std::string("GDK_DPI_SCALE=") + sbuf,
        std::string("GTK_THEME=") + (dark_theme ? "FinnOS:dark" : "FinnOS"),
    };
    // D-Bus merges activation variables. Clear any previous login's
    // values explicitly when the display is no longer available.
    for (const char* key : {"DISPLAY", "XAUTHORITY"}) {
        const char* value = std::getenv(key);
        argv.emplace_back(std::string(key) + "=" + (value ? value : ""));
    }
    std::vector<char*> argv_ptrs;
    argv_ptrs.reserve(argv.size() + 1);
    for (std::string& a : argv) argv_ptrs.push_back(a.data());
    argv_ptrs.push_back(nullptr);

    std::vector<std::string> env_storage;
    bool has_dbus = false;
    if (environ != nullptr) {
        for (char** ep = environ; *ep != nullptr; ++ep) {
            std::string entry(*ep);
            if (entry.rfind("DBUS_SESSION_BUS_ADDRESS=", 0) == 0) has_dbus = true;
            env_storage.push_back(std::move(entry));
        }
    }
    if (!has_dbus) {
        if (const char* xdg_rt = std::getenv("XDG_RUNTIME_DIR"); xdg_rt && *xdg_rt) {
            std::error_code ec;
            const fs::path bus = fs::path(xdg_rt) / "bus";
            if (fs::exists(bus, ec)) {
                env_storage.push_back("DBUS_SESSION_BUS_ADDRESS=unix:path=" + bus.string());
            }
        }
    }
    std::vector<char*> env_ptrs;
    env_ptrs.reserve(env_storage.size() + 1);
    for (std::string& e : env_storage) env_ptrs.push_back(e.data());
    env_ptrs.push_back(nullptr);

    pid_t pid = 0;
    (void)::posix_spawnp(&pid, argv[0].c_str(), nullptr, nullptr,
                         argv_ptrs.data(), env_ptrs.data());
}

bool spawn_argv(const std::vector<std::string>& argv,
                const std::vector<std::pair<std::string, std::string>>& extra_env,
                std::string* error, bool qt_uses_wayland_scale = false, pid_t* child = nullptr) {
    if (argv.empty()) {
        if (error) *error = "empty launch command";
        return false;
    }
    if (!finn::compat::executable_exists(argv[0])) {
        if (error) *error = "executable not found: " + argv[0];
        return false;
    }

    const auto settings = finn::sys::load_merged_settings();
    const double display_scale = effective_display_scale(settings);
    sync_gtk_theme_config(settings.dark, display_scale);

    // Build the child environment through the shared, headless-testable
    // builder: third-party apps get the FinnOS theme and display variables,
    // while loader/plugin hijack variables are stripped.
    finn::compat::LinuxSandboxOptions sandbox;
    sandbox.third_party = true;
    sandbox.set_theme = true;
    sandbox.dark_theme = settings.dark;
    sandbox.display_scale = display_scale;
    sandbox.qt_uses_wayland_scale = qt_uses_wayland_scale;
    sandbox.wayland_display = finn::kWaylandPath;
    sandbox.xdisplay = read_xdisplay();
    auto launch_env = finn::compat::build_linux_launch_env(sandbox);
    if (settings.screen_reader) {
        launch_env.overrides.emplace_back("QT_LINUX_ACCESSIBILITY_ALWAYS_ON", "1");
        launch_env.overrides.emplace_back("GTK_A11Y", "atspi");
    }
    const auto locale = finn::sys::configured_locale();
    if (!locale.empty()) {
        launch_env.overrides.emplace_back("LANG", locale);
        launch_env.overrides.emplace_back("LC_ALL", locale);
    }
    // Ensure Flatpak/GTK/Qt portal apps (e.g. Google Chrome) always have a valid
    // user session D-Bus address when finn-session runs as a systemd service.
    if (!std::getenv("DBUS_SESSION_BUS_ADDRESS")) {
        if (const char* xdg_rt = std::getenv("XDG_RUNTIME_DIR"); xdg_rt && *xdg_rt) {
            std::error_code bus_ec;
            const fs::path bus = fs::path(xdg_rt) / "bus";
            if (fs::exists(bus, bus_ec)) {
                launch_env.overrides.emplace_back("DBUS_SESSION_BUS_ADDRESS",
                                                  "unix:path=" + bus.string());
            }
        }
    }
    for (const auto& kv : extra_env) launch_env.overrides.push_back(kv);

    // Forward FinnOS GTK/Qt theming and uniform scaling into Flatpak sandboxes.
    std::vector<std::string> effective_argv = argv;
    const bool is_flatpak_run =
        effective_argv.size() >= 2 &&
        (effective_argv[0] == "flatpak" ||
         (effective_argv[0].size() >= 8 &&
          effective_argv[0].compare(effective_argv[0].size() - 8, 8, "/flatpak") == 0)) &&
        effective_argv[1] == "run";
    if (is_flatpak_run) {
        char sbuf[32];
        std::snprintf(sbuf, sizeof(sbuf), "%.4g", display_scale);
        std::vector<std::string> fp_flags = {
            std::string("--env=WAYLAND_DISPLAY=") + finn::kWaylandPath,
            "--filesystem=/run/finn:ro",
            std::string("--env=GTK_THEME=") + (settings.dark ? "FinnOS:dark" : "FinnOS"),
            "--env=GSETTINGS_BACKEND=keyfile",
            "--env=GDK_SCALE=1",
            std::string("--env=GDK_DPI_SCALE=") + sbuf,
            std::string("--env=QT_SCALE_FACTOR=") + sbuf,
            "--env=QT_AUTO_SCREEN_SCALE_FACTOR=0",
            "--env=QT_QPA_PLATFORMTHEME=kde",
            "--env=QT_STYLE_OVERRIDE=Breeze",
            "--env=MOZ_ENABLE_WAYLAND=1",
            "--env=ELECTRON_OZONE_PLATFORM_HINT=auto",
            "--env=NIXOS_OZONE_WL=1",
            "--filesystem=xdg-config/gtk-3.0:ro",
            "--filesystem=xdg-config/gtk-4.0:ro",
            "--filesystem=xdg-config/glib-2.0:ro",
            "--filesystem=xdg-config/kdeglobals:ro",
            "--filesystem=xdg-config/finn:ro",
            "--filesystem=xdg-data/themes:ro",
        };
        if (!locale.empty()) {
            fp_flags.push_back("--env=LANG=" + locale);
            fp_flags.push_back("--env=LC_ALL=" + locale);
        }
        // Detect Qt/KDE and Chromium/Electron Flatpak runtimes generically via
        // Flatpak metadata so all Qt Flatpaks get FinnOS's QSS stylesheet and
        // all Chromium/Chrome/Electron Flatpaks launch natively on Wayland at
        // the exact FinnOS display scale.
        std::string flatpak_app_id;
        std::size_t app_id_idx = effective_argv.size();
        for (std::size_t i = 2; i < effective_argv.size(); ++i) {
            if (!effective_argv[i].empty() && effective_argv[i][0] != '-') {
                flatpak_app_id = effective_argv[i];
                app_id_idx = i;
                break;
            }
        }
        bool is_qt_kde_flatpak = false;
        bool is_chromium_flatpak = false;
        if (!flatpak_app_id.empty()) {
            std::string lower_id = flatpak_app_id;
            std::transform(lower_id.begin(), lower_id.end(), lower_id.begin(),
                           [](unsigned char c) { return static_cast<char>(std::tolower(c)); });
            if (lower_id.find("chrome") != std::string::npos ||
                lower_id.find("chromium") != std::string::npos ||
                lower_id.find("brave") != std::string::npos ||
                lower_id.find("vivaldi") != std::string::npos ||
                lower_id.find("edge") != std::string::npos ||
                lower_id.find("code") != std::string::npos ||
                lower_id.find("discord") != std::string::npos) {
                is_chromium_flatpak = true;
            }
            const char* home = std::getenv("HOME");
            std::vector<fs::path> meta_paths;
            if (home && *home) {
                meta_paths.push_back(fs::path(home) / ".local/share/flatpak/app" /
                                     flatpak_app_id / "current/active/metadata");
            }
            meta_paths.push_back(fs::path("/var/lib/flatpak/app") /
                                 flatpak_app_id / "current/active/metadata");
            for (const auto& mp : meta_paths) {
                std::ifstream mf(mp);
                if (!mf) continue;
                std::string line;
                while (std::getline(mf, line)) {
                    if (line.find("org.kde.Platform") != std::string::npos) {
                        is_qt_kde_flatpak = true;
                    }
                    if (line.find("chromium") != std::string::npos ||
                        line.find("chrome") != std::string::npos ||
                        line.find("cobalt") != std::string::npos ||
                        line.find("electron") != std::string::npos) {
                        is_chromium_flatpak = true;
                    }
                }
            }
        }
        // Build app-level flags to insert immediately after flatpak_app_id
        // (before any --file-forwarding @@u ... @@ tokens).
        std::vector<std::string> app_flags;
        if (is_qt_kde_flatpak) {
            if (const char* home = std::getenv("HOME"); home && *home) {
                app_flags.push_back("-stylesheet");
                app_flags.push_back(std::string(home) + "/.config/finn/qt-finn.qss");
            }
        }
        if (is_chromium_flatpak) {
            // Launch Chromium/Chrome natively on Wayland at the advertised
            // output scale (wl_output.scale stays 1; forcing a device scale
            // factor crops the window inside Chromium's own buffer).
            app_flags.push_back("--ozone-platform=wayland");
            app_flags.push_back("--ozone-platform-hint=auto");
            app_flags.push_back("--enable-features=UseOzonePlatform,WaylandWindowDecorations");
            app_flags.push_back("--no-first-run");
            app_flags.push_back("--window-size=1100,720");
            fp_flags.push_back("--filesystem=xdg-download");
            fp_flags.push_back("--filesystem=xdg-desktop");
            fp_flags.push_back("--filesystem=xdg-documents");
            fp_flags.push_back("--filesystem=xdg-pictures");
            fp_flags.push_back("--filesystem=xdg-music");
            fp_flags.push_back("--filesystem=xdg-videos");
        }
        if (!app_flags.empty() && app_id_idx < effective_argv.size()) {
            effective_argv.insert(effective_argv.begin() + static_cast<std::ptrdiff_t>(app_id_idx + 1),
                                  app_flags.begin(), app_flags.end());
        }
        effective_argv.insert(effective_argv.begin() + 2, fp_flags.begin(), fp_flags.end());
    } else if (!effective_argv.empty()) {
        // Also ensure native (non-Flatpak) Chrome/Chromium/Brave/Edge/Vivaldi
        // launches natively on Wayland.
        std::string bin_name = fs::path(effective_argv[0]).filename().string();
        std::transform(bin_name.begin(), bin_name.end(), bin_name.begin(),
                       [](unsigned char c) { return static_cast<char>(std::tolower(c)); });
        const bool is_native_chromium =
            bin_name == "google-chrome" || bin_name == "google-chrome-stable" ||
            bin_name == "google-chrome-beta" || bin_name == "google-chrome-unstable" ||
            bin_name == "chromium" || bin_name == "chromium-browser" ||
            bin_name == "brave" || bin_name == "brave-browser" ||
            bin_name == "vivaldi" || bin_name == "vivaldi-stable" ||
            bin_name == "microsoft-edge" || bin_name == "microsoft-edge-stable";
        if (is_native_chromium) {
            auto has_flag_prefix = [&](std::string_view prefix) {
                return std::any_of(effective_argv.begin(), effective_argv.end(),
                                   [&](const std::string& a) { return a.rfind(prefix, 0) == 0; });
            };
            if (!has_flag_prefix("--ozone-platform")) {
                effective_argv.push_back("--ozone-platform=wayland");
            }
            if (!has_flag_prefix("--enable-features")) {
                effective_argv.push_back("--enable-features=UseOzonePlatform,WaylandWindowDecorations");
            }
            if (has_flag_prefix("--force-device-scale-factor=")) {
                // A forced device scale that disagrees with the advertised
                // output scale crops the window inside Chromium's buffer;
                // strip it so the client follows the output scale.
                effective_argv.erase(std::remove_if(effective_argv.begin(), effective_argv.end(),
                                                    [](const std::string& a) {
                                                        return a.rfind("--force-device-scale-factor=", 0) == 0;
                                                    }),
                                     effective_argv.end());
            }
        }
    }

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
    if (!xwayland.display().empty() && fs::path(argv.front()).filename() == "orca") {
        // Orca probes X11 even on Wayland, keeping an empty X window open
        // for the whole login. AT-SPI and speech both work on Wayland.
        std::erase_if(env_storage, [](const std::string& entry) {
            return entry.starts_with("DISPLAY=") || entry.starts_with("XAUTHORITY=") ||
                   entry.starts_with("GDK_BACKEND=");
        });
        env_storage.emplace_back("GDK_BACKEND=wayland");
    }

    std::vector<char*> argv_ptrs;
    argv_ptrs.reserve(effective_argv.size() + 1);
    for (const std::string& a : effective_argv) argv_ptrs.push_back(const_cast<char*>(a.c_str()));
    argv_ptrs.push_back(nullptr);

    std::vector<char*> env_ptrs;
    env_ptrs.reserve(env_storage.size() + 1);
    for (std::string& e : env_storage) env_ptrs.push_back(const_cast<char*>(e.c_str()));
    env_ptrs.push_back(nullptr);

    posix_spawnattr_t attr;
    posix_spawnattr_init(&attr);
    posix_spawnattr_setflags(&attr, POSIX_SPAWN_SETSID);

    pid_t pid = 0;
    const int rc = ::posix_spawnp(&pid, effective_argv[0].c_str(), nullptr, &attr,
                                  argv_ptrs.data(), env_ptrs.data());
    posix_spawnattr_destroy(&attr);
    if (rc != 0) {
        if (error) *error = std::string("spawn failed: ") + std::strerror(rc);
        return false;
    }
    if (child) *child = pid;
    return true;
}

void refresh_screen_reader(bool signed_in) {
    using Clock = finn::ScreenReader::Clock;
    const auto now = Clock::now();
    static Clock::time_point next_check;
    static fs::file_time_type previous_user, previous_system;
    static bool enabled = false;
    if (!signed_in) {
        enabled = false;
        next_check = {};
    } else if (now >= next_check) {
        // Check both locations because saving per-user settings can also
        // replace the file atomically or switch away from system defaults.
        std::error_code ec;
        auto user = fs::last_write_time(finn::sys::user_settings_path(), ec);
        auto system = fs::last_write_time(finn::kSettingsPath, ec);
        if (next_check == Clock::time_point{} || user != previous_user || system != previous_system) {
            enabled = finn::sys::load_merged_settings().screen_reader;
            previous_user = user;
            previous_system = system;
        }
        next_check = now + std::chrono::seconds(1);
    }
    reader_speech.tick(now);
    if (!enabled && !screen_reader.running()) reader_speech.stop(now);
    screen_reader.update(enabled, now, [now] {
        std::vector<std::pair<std::string, std::string>> speech_env;
        const char* runtime = std::getenv("XDG_RUNTIME_DIR");
        if (runtime && !std::getenv("SPEECHD_ADDRESS") && !std::getenv("SPEECHD_SOCKET") &&
            finn::compat::executable_exists("orca") && finn::compat::executable_exists("speech-dispatcher")) {
            const bool ready = reader_speech.prepare(runtime, now, [](const std::string& dir) {
                pid_t pid = -1;
                std::string error;
                if (!spawn_argv({"speech-dispatcher", "-s", "-c", "unix_socket",
                                 "-S", dir + "/speech.sock", "-P", dir + "/pid",
                                 "-L", dir, "-t", "10"}, {}, &error, false, &pid))
                    std::fprintf(stderr, "finn-session: speech service unavailable: %s\n", error.c_str());
                return pid;
            });
            if (!ready) return pid_t{0};
            if (auto address = reader_speech.address(); !address.empty())
                speech_env.emplace_back("SPEECHD_ADDRESS", address);
        }
        pid_t child = -1;
        std::string error;
        if (!spawn_argv({"orca"}, speech_env, &error, false, &child)) {
            reader_speech.stop(now);
            std::fprintf(stderr, "finn-session: screen reader unavailable: %s\n", error.c_str());
        }
        return child;
    });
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
        if (!spawn_argv(argv, {}, error, plan.qt_uses_wayland_scale)) return false;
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
        if (!arg.empty() && app.command.find('%') == std::string::npos) {
            argv.push_back(std::string(arg));
        }
    }

    if (!spawn_argv(argv, {}, error)) return false;
    finn::sys::record_recent_app(app.id);
    return true;
}

std::string decode_file_uri(std::string_view target) {
    if (target.rfind("file://", 0) != 0) return std::string(target);
    std::string_view rest = target.substr(7);
    if (rest.rfind("localhost/", 0) == 0) rest = rest.substr(9);
    std::string out;
    out.reserve(rest.size());
    auto hex_val = [](char c) -> int {
        if (c >= '0' && c <= '9') return c - '0';
        if (c >= 'a' && c <= 'f') return 10 + (c - 'a');
        if (c >= 'A' && c <= 'F') return 10 + (c - 'A');
        return -1;
    };
    for (std::size_t i = 0; i < rest.size(); ++i) {
        if (rest[i] == '%' && i + 2 < rest.size()) {
            const int hi = hex_val(rest[i + 1]);
            const int lo = hex_val(rest[i + 2]);
            if (hi >= 0 && lo >= 0) {
                out.push_back(static_cast<char>((hi << 4) | lo));
                i += 2;
                continue;
            }
        }
        out.push_back(rest[i]);
    }
    return out;
}

bool open_path_or_url(const finn::AppRegistry& reg, std::string_view target,
                      std::string* error) {
    const std::string t = decode_file_uri(target);
    if (t.empty()) {
        if (error) *error = "empty target";
        return false;
    }
    if (t.rfind("http://", 0) == 0 || t.rfind("https://", 0) == 0) {
        // Launch first installed Linux browser (.desktop Internet app) or xdg-open.
        if (const finn::App* browser = reg.browser()) return spawn_app(*browser, t, error);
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
    // Some Windows packages ship as .msix/.appx or as a .zip/.7z archive.
    // A known installer opens the standalone suggestion dialog too; an
    // unknown archive keeps its normal archive handling below.
    if (ends_with_ci(t, ".msix") || ends_with_ci(t, ".appx") ||
        ends_with_ci(t, ".zip") || ends_with_ci(t, ".7z")) {
        const auto suggestion = finn::compat::suggest_for_path(t);
        if (suggestion.matched()) {
            if (const finn::App* store = reg.find("store")) {
                return spawn_argv({store->command, "--install", t}, {}, error);
            }
        }
    }
    if (ends_with_ci(t, ".dmg") || ends_with_ci(t, ".pkg") || ends_with_ci(t, ".mpkg") ||
        ends_with_ci(t, ".msix") || ends_with_ci(t, ".apk") || ends_with_ci(t, ".xapk") ||
        ends_with_ci(t, ".apkm") || ends_with_ci(t, ".apks") ||
        finn::compat::is_ohos_package_path(t) || finn::compat::is_apk_package_path(t)) {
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
        // A known Windows installer opens a standalone suggestion dialog so the
        // user can choose the native Linux replacement. Unknown installers
        // keep the old behaviour and run directly in finn-win / Wine.
        const auto suggestion = finn::compat::suggest_for_path(t);
        if (suggestion.matched()) {
            if (const finn::App* store = reg.find("store")) {
                return spawn_argv({store->command, "--install", t}, {}, error);
            }
        }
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
    if (ends_with_ci(t, ".zip") || ends_with_ci(t, ".tar") || ends_with_ci(t, ".tar.gz") ||
        ends_with_ci(t, ".tgz") || ends_with_ci(t, ".tar.xz") || ends_with_ci(t, ".txz") ||
        ends_with_ci(t, ".tar.bz2") || ends_with_ci(t, ".tbz2") || ends_with_ci(t, ".tar.zst") ||
        ends_with_ci(t, ".gz") || ends_with_ci(t, ".bz2") || ends_with_ci(t, ".xz") ||
        ends_with_ci(t, ".7z") || ends_with_ci(t, ".zst")) {
        if (const finn::App* archive = reg.find("archive")) return spawn_app(*archive, t, error);
    }
    if (ends_with_ci(t, ".pdf")) {
        if (const finn::App* reader = reg.pdf_reader()) return spawn_app(*reader, t, error);
        // The PDF desktop entry calls this broker, so xdg-open would return here.
        if (error) *error = "no PDF reader is installed";
        return false;
    }
    if (ends_with_ci(t, ".html") || ends_with_ci(t, ".htm")) {
        if (const finn::App* browser = reg.browser()) return spawn_app(*browser, t, error);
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
    const bool has_flatpak = finn::compat::executable_exists("flatpak");
    const bool has_fuse = finn::compat::appimage_fuse_runtime_available();
    const auto launch_env = finn::compat::build_linux_launch_env({});
    const auto android = finn::compat::probe_android_runtime();
    // Report prefix state explicitly. A Wine engine being installed is not the
    // same as a prefix being initialised, and callers disable launch controls on
    // the honest answer rather than on an assumed default.
    return "OK arch=" + wine.host_arch + "|wayland=" + finn::kWaylandPath +
           "|display=" + xdisp + "|xwayland=" + (xwayland.ready() ? "1" : "0") +
           "|xwayland_activation=" + (xwayland.display().empty() ? "0" : "1") +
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

    if (line == "LOGOUT") {
        // The broker is the app-facing door; the root login service reads the
        // logout-request. Write it whole and rename it so the watcher never
        // sees a half-written file. The reply goes out before the broker exits.
        if (!write_logout_request(current_username(), ::getuid())) {
            (void)write_all(fd, "ERR could not record the logout\n");
            return;
        }
        (void)write_all(fd, "OK logging out\n");
        g_quit = 1;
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

    bool checked_login = login_is_active();
    if (checked_login) prepare_xwayland();
    bool activated = !xwayland.display().empty();
    // Ensure default XDG user directories, GTK3/GTK4 theme, DPI config, and
    // D-Bus/systemd portal activation environment exist at session startup.
    {
        ensure_user_directories();
        const auto init_settings = finn::sys::load_merged_settings();
        const double init_scale = effective_display_scale(init_settings);
        sync_gtk_theme_config(init_settings.dark, init_scale);
        sync_dbus_activation_env(init_settings.dark, init_scale);
    }

    while (!g_quit) {
        reap_children();
        if (!checked_login && login_is_active()) {
            prepare_xwayland();
            checked_login = true;
            activated = !xwayland.display().empty();
            const auto settings = finn::sys::load_merged_settings();
            sync_dbus_activation_env(settings.dark, effective_display_scale(settings));
        }
        refresh_screen_reader(checked_login);
        // Blocking accept() only reaped children when the next client
        // connected, so an exited app stayed a zombie until another launch.
        // Poll with a short timeout instead; a SIGCHLD handler would also
        // interrupt socket I/O inside handle_client().
        pollfd fds[3]{{server_fd, POLLIN, 0}, {}, {}};
        xwayland.watch(fds[1], fds[2]);
        const int ready = ::poll(fds, 3, 500);
        if (ready < 0) {
            if (errno == EINTR) continue;
            break;
        }
        xwayland.dispatch(fds[1].revents, fds[2].revents);
        if (activated && xwayland.display().empty()) {
            activated = false;
            ::unsetenv("DISPLAY");
            ::unsetenv("XAUTHORITY");
            const auto settings = finn::sys::load_merged_settings();
            sync_dbus_activation_env(settings.dark, effective_display_scale(settings));
        }
        if (!(fds[0].revents & POLLIN)) continue;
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
    // A broker restart can leave the user's runtime directory in place.
    // Reap the private backend so its sockets and logs are removed too.
    using Clock = finn::ScreenReader::Clock;
    refresh_screen_reader(false);
    reader_speech.stop(Clock::now());
    const auto grace = Clock::now() + std::chrono::seconds(1);
    bool forced = false;
    while (screen_reader.running() || reader_speech.running()) {
        const auto now = Clock::now();
        if (now >= grace + std::chrono::seconds(1)) break;
        if (!forced && now >= grace) {
            screen_reader.force_stop();
            reader_speech.force_stop();
            forced = true;
        }
        ::poll(nullptr, 0, 20);
        reap_children();
    }
    return 0;
}
