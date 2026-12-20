// finn-login-auth: the root service behind the login screen.
//
// It is the only program in the tree with PAM authority. The greeter runs as
// its own user and speaks a line-oriented socket; root owns the password, the
// account state and the session drop-ins. The greeter never sees a
// password beyond the one the user typed, and this program never prints one.
//
// Layout:
//   LIST   the accounts the policy offers, plus the avatar id from settings
//   AUTH   PAM authenticate + account management, then the session handoff
//   CHPASS the one password change the login screen may perform (expired)
//   POWER  reboot / poweroff / suspend, always allowed
//
// The same binary is the small root tool the argv plans call:
//   --may-start-session / --may-start-greeter  ExecCondition predicates
//   --clear-lock-state                          asked by both plans
//   --login-user / --logout                     OOBE and the console
//
// Everything is argv, never a shell. A password arrives on the socket payload,
// lives in one reserved string, and is wiped with explicit_bzero before the
// request returns. It is never an argument, an environment variable, or a file.

#include "common/paths.hpp"
#include "system/accounts.hpp"
#include "system/directory_login.hpp"
#include "system/login_session.hpp"

#include <fcntl.h>
#include <grp.h>
#include <poll.h>
#include <pwd.h>
#include <security/pam_appl.h>
#include <signal.h>
#include <sys/inotify.h>
#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/un.h>
#include <sys/wait.h>
#include <unistd.h>

#include <algorithm>
#include <cerrno>
#include <chrono>
#include <clocale>
#include <cstddef>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <map>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include <strings.h>

namespace {

using finn::sys::Account;
using finn::sys::AccountList;
using finn::sys::AccountPaths;
using finn::sys::AccountPolicy;
using finn::sys::Credentials;
using finn::sys::LoginPaths;
using finn::sys::LoginUser;
using finn::sys::MarkerAction;
using finn::sys::PromptPhase;
using finn::sys::ReadResult;
using finn::sys::Reply;
using finn::sys::RequestHeader;
using finn::sys::SessionFacts;
using finn::sys::Verb;
using steady = std::chrono::steady_clock;

constexpr int kOk = 0;
constexpr int kFailure = 1;
constexpr int kUsage = 2;
constexpr int kPermission = 77;

constexpr std::size_t kMaxMarkerBytes = 64;
constexpr std::size_t kMaxSettingsBytes = 64 * 1024;
constexpr std::size_t kMaxLogoutRequestBytes = 256;
constexpr std::size_t kMaxProcStatusBytes = 64 * 1024;
constexpr std::size_t kMaxProcessOutput = 8192;
constexpr std::size_t kMaxLogField = 64;
constexpr int kSocketBacklog = 8;
constexpr int kTickMilliseconds = 1000;
constexpr int kPeerTimeoutSeconds = 10;
constexpr int kLockWaitMilliseconds = 2000;
constexpr int kMinPasswordBytes = 8;
constexpr auto kPasswordChangeTtl = std::chrono::minutes(10);

// The one rate-limit key shared by every name that is not an account. An
// unknown name never enters the map, so the map is bounded by the machine's
// accounts; repeated guesses at non-existent names still cost a wait.
constexpr const char* kUnknownAccountKey = "\x1unknown";

constexpr const char* kLoginServiceName = "finn-login-auth";
constexpr const char* kDirectoryServiceName = "finn-login-directory";
constexpr const char* kSessionUnit = "finn-session.service";
constexpr const char* kGreeterUnit = "finn-greeter.service";
constexpr const char* kSessionBaseUnit = "finn-session";
constexpr const char* kUserRuntimeBaseUnit = "finn-user-runtime";
constexpr const char* kShellBaseUnit = "finn-shell";
constexpr const char* kWallpaperBaseUnit = "finn-wallpaper";
constexpr const char* kGreeterGroup = "greeter";
constexpr const char* kSysusersPath = "/usr/lib/sysusers.d/finn.conf";

// ---------------------------------------------------------------- logging ---

// One field, bounded and free of control bytes. A username reaches this from
// the network, so it must not be able to end a log line early.
std::string log_field(std::string_view text) {
    std::string out;
    const std::size_t bytes = std::min(text.size(), kMaxLogField);
    out.reserve(bytes);
    for (std::size_t i = 0; i < bytes; ++i) {
        const auto byte = static_cast<unsigned char>(text[i]);
        out.push_back(byte < 0x20 || byte == 0x7F ? '?' : text[i]);
    }
    return out;
}

void log_note(std::string_view text) {
    std::fprintf(stderr, "finn-login-auth: %s\n", std::string(text).c_str());
}

// The one request log. It takes no credential: the verb names the request and
// the reply names the outcome.
void log_line(std::string_view username, std::string_view verb, std::string_view reply) {
    std::fprintf(stderr, "finn-login-auth: user=%s verb=%s reply=%s\n",
                 log_field(username).c_str(), log_field(verb).c_str(),
                 log_field(reply).c_str());
}

std::string_view reply_kind(Reply reply) {
    switch (reply) {
        case Reply::Ok: return "ok";
        case Reply::LoggedIn: return "logged-in";
        case Reply::LoggedOut: return "logged-out";
        case Reply::PasswordChanged: return "password-changed";
        case Reply::Count: return "count";
        case Reply::AuthFailed: return "auth-failed";
        case Reply::PasswordChangeRequired: return "password-change-required";
        case Reply::PasswordChangeNotRequired: return "password-change-not-required";
        case Reply::PasswordTooShort: return "password-too-short";
        case Reply::Locked: return "locked";
        case Reply::AccountStatusUnknown: return "account-status-unknown";
        case Reply::SessionStartFailed: return "session-start-failed";
        case Reply::Unavailable: return "unavailable";
        case Reply::ProtocolError: return "protocol-error";
        case Reply::SessionActive: return "session-active";
        case Reply::PermissionDenied: return "permission-denied";
    }
    return "protocol-error";
}

// -------------------------------------------------------------- processes ---

struct ProcessResult {
    bool started = false;
    bool reaped = false;
    int status = 0;
    std::string out;
    std::string err;

    bool ok() const {
        return started && reaped && WIFEXITED(status) && WEXITSTATUS(status) == 0;
    }

    std::string describe() const {
        if (!started) return "could not start the process";
        if (!reaped) return "could not wait for the process";
        if (WIFEXITED(status)) return "exited with status " + std::to_string(WEXITSTATUS(status));
        if (WIFSIGNALED(status)) return "killed by signal " + std::to_string(WTERMSIG(status));
        return "did not exit normally";
    }
};

void set_nonblocking(int fd) {
    const int flags = ::fcntl(fd, F_GETFL, 0);
    if (flags >= 0) ::fcntl(fd, F_SETFL, flags | O_NONBLOCK);
}

// Read until EOF or EAGAIN. The output is capped, but the pipe keeps being
// drained so a chatty child cannot deadlock on a full stderr.
void drain_fd(int fd, std::string& out, bool& open) {
    char buffer[4096];
    while (true) {
        const ssize_t n = ::read(fd, buffer, sizeof buffer);
        if (n > 0) {
            const std::size_t room =
                out.size() < kMaxProcessOutput ? kMaxProcessOutput - out.size() : 0;
            if (room > 0) {
                out.append(buffer, std::min(room, static_cast<std::size_t>(n)));
            }
            continue;
        }
        if (n == 0) {
            open = false;
            return;
        }
        if (errno == EINTR) continue;
        if (errno == EAGAIN || errno == EWOULDBLOCK) return;
        open = false;
        return;
    }
}

// One argv, no shell. Both output pipes are polled so the parent can never
// block on a child that filled the other pipe.
ProcessResult run_process(const std::vector<std::string>& argv) {
    ProcessResult result;
    int out_pipe[2] = {-1, -1};
    int err_pipe[2] = {-1, -1};
    const auto close_all = [&]() {
        for (int fd : {out_pipe[0], out_pipe[1], err_pipe[0], err_pipe[1]}) {
            if (fd >= 0) ::close(fd);
        }
    };
    if (argv.empty()) {
        result.err = "empty argv";
        return result;
    }
    if (::pipe(out_pipe) != 0 || ::pipe(err_pipe) != 0) {
        result.err = std::string("pipe: ") + std::strerror(errno);
        close_all();
        return result;
    }

    const pid_t pid = ::fork();
    if (pid < 0) {
        result.err = std::string("fork: ") + std::strerror(errno);
        close_all();
        return result;
    }
    if (pid == 0) {
        // The child must not inherit the listener, the watch, or a client.
        ::dup2(out_pipe[1], STDOUT_FILENO);
        ::dup2(err_pipe[1], STDERR_FILENO);
        close_all();
        std::vector<char*> child_argv;
        child_argv.reserve(argv.size() + 1);
        for (const std::string& arg : argv) {
            child_argv.push_back(const_cast<char*>(arg.c_str()));
        }
        child_argv.push_back(nullptr);
        ::execvp(child_argv[0], child_argv.data());
        std::fprintf(stderr, "%s: %s\n", argv[0].c_str(), std::strerror(errno));
        _exit(127);
    }

    result.started = true;
    ::close(out_pipe[1]);
    ::close(err_pipe[1]);
    out_pipe[1] = -1;
    err_pipe[1] = -1;

    set_nonblocking(out_pipe[0]);
    set_nonblocking(err_pipe[0]);
    bool out_open = true;
    bool err_open = true;
    while (out_open || err_open) {
        pollfd fds[2];
        fds[0] = {out_open ? out_pipe[0] : -1, POLLIN, 0};
        fds[1] = {err_open ? err_pipe[0] : -1, POLLIN, 0};
        const int polled = ::poll(fds, 2, -1);
        if (polled < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if (out_open && (fds[0].revents & (POLLIN | POLLHUP | POLLERR))) {
            drain_fd(out_pipe[0], result.out, out_open);
        }
        if (err_open && (fds[1].revents & (POLLIN | POLLHUP | POLLERR))) {
            drain_fd(err_pipe[0], result.err, err_open);
        }
    }
    ::close(out_pipe[0]);
    ::close(err_pipe[0]);

    int status = 0;
    while (true) {
        if (::waitpid(pid, &status, 0) >= 0) {
            result.reaped = true;
            break;
        }
        if (errno != EINTR) break;
    }
    result.status = status;
    return result;
}

std::string join_command(const std::vector<std::string>& argv) {
    std::string out;
    for (const std::string& arg : argv) {
        if (!out.empty()) out.push_back(' ');
        out += arg;
    }
    return out;
}

bool run_quiet(const std::vector<std::string>& argv) { return run_process(argv).ok(); }

bool unit_is_active(std::string_view unit) {
    return run_quiet({"systemctl", "is-active", "--quiet", std::string(unit)});
}

bool logind_active(const std::string& username) {
    const ProcessResult result =
        run_process({"loginctl", "show-user", username, "-p", "State"});
    return result.ok() && finn::sys::logind_state_is_active(result.out);
}

// ------------------------------------------------------------------ files ---

std::optional<std::string> read_file(const std::string& path, std::size_t cap) {
    const int fd = ::open(path.c_str(), O_RDONLY | O_NOFOLLOW | O_CLOEXEC);
    if (fd < 0) return std::nullopt;
    struct stat st{};
    if (::fstat(fd, &st) != 0 || !S_ISREG(st.st_mode)) {
        ::close(fd);
        return std::nullopt;
    }
    std::string out;
    out.reserve(std::min<std::size_t>(static_cast<std::size_t>(st.st_size) + 1, cap));
    char buffer[4096];
    while (out.size() <= cap) {
        const ssize_t n = ::read(fd, buffer, sizeof buffer);
        if (n > 0) {
            out.append(buffer, static_cast<std::size_t>(n));
            continue;
        }
        if (n == 0) break;
        if (errno == EINTR) continue;
        ::close(fd);
        return std::nullopt;
    }
    ::close(fd);
    // A file over the cap is a different file, not a truncated one.
    if (out.size() > cap) return std::nullopt;
    return out;
}

bool path_present(const std::string& path) { return ::access(path.c_str(), F_OK) == 0; }

bool remove_file(const std::string& path) {
    if (::unlink(path.c_str()) == 0) return true;
    return errno == ENOENT;
}

bool ensure_directory(const std::string& path, mode_t mode, std::string* error) {
    struct stat st{};
    if (::lstat(path.c_str(), &st) == 0) {
        if (!S_ISDIR(st.st_mode)) {
            if (error) *error = path + " is not a directory";
            return false;
        }
        return true;
    }
    if (errno != ENOENT) {
        if (error) *error = "cannot inspect " + path + ": " + std::strerror(errno);
        return false;
    }
    const std::size_t slash = path.find_last_of('/');
    if (slash != std::string::npos && slash != 0) {
        if (!ensure_directory(path.substr(0, slash), mode, error)) return false;
    }
    if (::mkdir(path.c_str(), mode) != 0 && errno != EEXIST) {
        if (error) *error = "cannot create " + path + ": " + std::strerror(errno);
        return false;
    }
    return true;
}

// Write a complete file beside its destination and rename it into place. The
// temporary is opened O_NOFOLLOW, so a planted symlink cannot redirect a root
// write, and the final name is only ever replaced atomically.
bool write_atomic(const std::string& path, std::string_view content, mode_t mode, uid_t uid,
                  gid_t gid, std::string* error) {
    const std::string temporary = path + ".tmp";
    const int fd = ::open(temporary.c_str(),
                          O_WRONLY | O_CREAT | O_TRUNC | O_NOFOLLOW | O_CLOEXEC, 0600);
    if (fd < 0) {
        if (error) *error = "cannot write " + temporary + ": " + std::strerror(errno);
        return false;
    }
    if (::fchmod(fd, mode) != 0) {
        if (error) *error = "cannot set mode on " + temporary + ": " + std::strerror(errno);
        ::close(fd);
        ::unlink(temporary.c_str());
        return false;
    }
    if (::fchown(fd, uid, gid) != 0) {
        if (error) *error = "cannot chown " + temporary + ": " + std::strerror(errno);
        ::close(fd);
        ::unlink(temporary.c_str());
        return false;
    }
    std::size_t written = 0;
    while (written < content.size()) {
        const ssize_t n = ::write(fd, content.data() + written, content.size() - written);
        if (n > 0) {
            written += static_cast<std::size_t>(n);
            continue;
        }
        if (n < 0 && errno == EINTR) continue;
        break;
    }
    bool complete = written == content.size();
    if (complete && ::fsync(fd) != 0) complete = false;
    if (!complete && error) *error = "cannot write " + path;
    ::close(fd);
    if (!complete) {
        ::unlink(temporary.c_str());
        return false;
    }
    if (::rename(temporary.c_str(), path.c_str()) != 0) {
        if (error) *error = "cannot rename " + temporary + ": " + std::strerror(errno);
        ::unlink(temporary.c_str());
        return false;
    }
    return true;
}

// ------------------------------------------------------------ login files ---

const char* const kDropinServices[] = {
    kSessionBaseUnit, kUserRuntimeBaseUnit, kShellBaseUnit, kWallpaperBaseUnit};

std::string login_dropin_path(const LoginPaths& paths, std::string_view service) {
    return paths.systemd_dir + "/" + std::string(service) + ".service.d/" +
           finn::sys::kLoginDropinName;
}

// The marker is the only "a user is logged in" fact. A truncated, longer, or
// unparsable file is not a login.
//
// The returned LoginUser is only a name and a uid: gid is 0 and home and shell
// are empty. It is enough for session_stop_plan and logout_request_matches and
// must never be handed to dropin_body. A drop-in is written only from a user
// re-resolved through list_accounts/getpwnam below.
std::optional<LoginUser> read_marker(const LoginPaths& paths) {
    const auto text = read_file(paths.marker, kMaxMarkerBytes);
    if (!text) return std::nullopt;
    return finn::sys::parse_marker(*text);
}

// `user` must be resolved from list_accounts and getpwnam in this process.
// dropin_body interpolates gid, home and shell into a root-owned unit file, and
// parse_marker supplies none of them; feeding a marker here would write
// Group=0 and an empty WorkingDirectory.
bool write_login_files(const LoginPaths& paths, const LoginUser& user, std::string* error,
                       const std::string& session_cache = {}) {
    for (const char* service : kDropinServices) {
        std::string body = finn::sys::dropin_body(user);
        if (!session_cache.empty() && std::string_view(service) == kSessionBaseUnit) {
            // ExecStopPost runs under the account's own UID, including when
            // login and logout are handled by different broker processes.
            body += "ExecStopPost=-/usr/bin/kdestroy -c " + session_cache + "\n";
        }
        const std::string directory =
            paths.systemd_dir + "/" + std::string(service) + ".service.d";
        if (!ensure_directory(directory, 0755, error)) return false;
        if (!write_atomic(directory + "/" + finn::sys::kLoginDropinName, body, 0644, 0, 0,
                          error)) {
            return false;
        }
        // A file that names the same units additively would keep the old user
        // in the unit; the login value replaces it.
        remove_file(directory + "/" + finn::sys::kOobeDropinName);
    }
    return write_atomic(paths.marker, finn::sys::marker_body(user), 0644, 0, 0, error);
}

void remove_login_files(const LoginPaths& paths) {
    for (const char* service : kDropinServices) {
        remove_file(login_dropin_path(paths, service));
    }
    remove_file(paths.marker);
}

bool daemon_reload() {
    if (run_quiet({"systemctl", "daemon-reload"})) return true;
    log_note("systemctl daemon-reload failed");
    return false;
}

void start_greeter() {
    if (!run_quiet({"systemctl", "start", kGreeterUnit})) {
        log_note(std::string("systemctl start ") + kGreeterUnit + " failed");
    }
}

void stop_greeter() {
    // A no-op when the greeter is already gone; every failure is logged, never
    // allowed to undo a login that already succeeded.
    if (!run_quiet({"systemctl", "stop", kGreeterUnit})) {
        log_note(std::string("systemctl stop ") + kGreeterUnit + " failed");
    }
}

// Stop the three units before the marker disappears. Called during a rollback,
// so a unit that is not running is fine and a failure must not abort the rest.
void stop_login_units() {
    const std::vector<std::string> argv = {"systemctl", "stop", kShellBaseUnit,
                                           kWallpaperBaseUnit, kSessionBaseUnit};
    if (!run_process(argv).ok()) {
        log_note("systemctl stop " + std::string(kShellBaseUnit) + " " + kWallpaperBaseUnit +
                 " " + kSessionBaseUnit + " failed");
    }
}

bool run_start_plan(const LoginUser& user) {
    for (const std::vector<std::string>& argv : finn::sys::session_start_plan(user)) {
        const ProcessResult result = run_process(argv);
        if (!result.ok()) {
            log_note("session start step '" + join_command(argv) + "' " + result.describe());
            return false;
        }
    }
    // Only the user manager may provision the runtime. A root-created
    // directory can hide a failed launch and has no session bus.
    if (!finn::sys::session_runtime_ready(AccountPaths{}, user.uid)) {
        log_note("session runtime unavailable for " + log_field(user.username));
        return false;
    }
    return true;
}

// Stop the session named by the marker, drop the login files, reload systemd
// and show the greeter again. Every stop failure is logged and the recovery
// still happens: a black screen with a console is worse than a greeter. It
// reports whether every step that can fail did, so the caller logs a logout
// only once it actually happened.
bool logout_session(const LoginPaths& paths, const LoginUser& active) {
    bool complete = true;
    for (const std::vector<std::string>& argv :
         finn::sys::session_stop_plan(active.username, active.uid)) {
        const ProcessResult result = run_process(argv);
        if (!result.ok()) {
            log_note("logout step '" + join_command(argv) + "' " + result.describe());
            complete = false;
        }
    }
    remove_login_files(paths);
    if (!daemon_reload()) complete = false;
    start_greeter();
    return complete;
}

// --------------------------------------------------------------- accounts ---

AccountList load_accounts() {
    // list_accounts applies login.defs itself; the default policy is the
    // ceiling it may not widen past.
    return finn::sys::list_accounts(AccountPaths{}, AccountPolicy{}, std::string_view{});
}

const Account* find_account(const AccountList& list, std::string_view username) {
    for (const Account& account : list.accounts) {
        if (account.username == username) return &account;
    }
    return nullptr;
}

std::vector<finn::sys::DirectoryUser> directory_users(const AccountList& local) {
    // LIST must still work when the school network or SSSD is offline.
    // Only the selected identity is looked up when authenticating.
    const char* roster = std::getenv("FINN_DIRECTORY_ACCOUNTS");
    if (!roster || !local.admin_known) return {};
    auto entries = finn::sys::directory_roster(roster);
    const AccountPaths paths;
    const auto passwd = read_file(paths.passwd, 4 * 1024 * 1024);
    const auto groups = read_file(paths.group, 4 * 1024 * 1024);
    if (!passwd || !groups) return {};
    std::erase_if(entries, [&](const auto& user) {
        const auto name = user.name + ":";
        const auto gid = ":" + std::to_string(user.gid) + ":";
        return local.used_uids.contains(user.uid) || passwd->starts_with(name) ||
               passwd->find("\n" + name) != std::string::npos || groups->find(gid) != std::string::npos;
    });
    return entries;
}

std::optional<Account> directory_account(const finn::sys::DirectoryUser& user) {
    const auto* entry = ::getpwnam(user.name.c_str());
    if (!entry || !entry->pw_name || !entry->pw_dir || !entry->pw_shell) return std::nullopt;
    Account result;
    result.username = entry->pw_name;
    result.uid = entry->pw_uid;
    result.gid = entry->pw_gid;
    result.home = entry->pw_dir;
    result.shell = entry->pw_shell;
    if (!finn::sys::directory_identity_matches(user, result)) return std::nullopt;
    const auto* reverse = ::getpwuid(user.uid);
    if (!reverse || !reverse->pw_name || user.name != reverse->pw_name) return std::nullopt;
    struct stat st{};
    if (::lstat(result.home.c_str(), &st) != 0 || !S_ISDIR(st.st_mode) ||
        st.st_uid != user.uid || (st.st_mode & 0777) != 0700) return std::nullopt;
    return result;
}

// KCM is per-user and can outlive a desktop. Never destroy a credential
// collection or a cache that was already present before this PAM login.
class LoginTicket {
public:
    explicit LoginTicket(const Account& user) : user_(user) {}

    void before_authentication() {
        const char* enabled = std::getenv("FINN_DIRECTORY_KCM");
        if (!enabled || std::string_view(enabled) != "1") return;
        const auto before = command({"/usr/bin/klist", "-l"});
        empty_ = before.reaped && WIFEXITED(before.status) && WEXITSTATUS(before.status) == 1 &&
                 before.err.empty() && before.out == finn::sys::kKcmHeadings;
    }

    void after_authentication(pam_handle_t* pam) {
        if (!empty_) return;
        const char* cache = pam_getenv(pam, "KRB5CCNAME");
        if (!cache || std::string_view(cache) != "KCM:") return;
        const auto after = command({"/usr/bin/klist", "-l"});
        if (after.ok() && after.err.empty() && after.out.size() < kMaxProcessOutput)
            name_ = finn::sys::session_cache(after.out, user_);
    }

    const std::string& name() const { return name_; }
    void handed_off() { name_.clear(); }

    ~LoginTicket() {
        // Authentication may have issued a ticket before the access
        // policy refused login or the desktop failed to start.
        if (!name_.empty()) command({"/usr/bin/kdestroy", "-c", name_});
    }

private:
    ProcessResult command(const std::vector<std::string>& tool) const {
        std::vector<std::string> args = {
            "/usr/bin/timeout", "2s", "/usr/bin/setpriv",
            "--reuid=" + std::to_string(user_.uid), "--regid=" + std::to_string(user_.gid),
            "--clear-groups", "--no-new-privs", "/usr/bin/env", "-i", "LC_ALL=C", "KRB5CCNAME=KCM:"};
        args.insert(args.end(), tool.begin(), tool.end());
        return run_process(args);
    }

    const Account& user_;
    bool empty_ = false;
    std::string name_;
};

bool avatar_value_valid(std::string_view value) {
    if (value.empty() || value.size() > 24) return false;
    for (const char c : value) {
        const bool lower = c >= 'a' && c <= 'z';
        const bool digit = c >= '0' && c <= '9';
        if (!lower && !digit && c != '_' && c != '-') return false;
    }
    return true;
}

// The avatar is a name, not a colour: the greeter resolves it through
// FinnThemeManager::avatarPresets(), which stays the one list of presets.
std::string avatar_for(const Account& account) {
    const std::string path = account.home + "/" + finn::kUserSettingsRel;
    const auto text = read_file(path, kMaxSettingsBytes);
    if (!text) return "blue";
    std::size_t pos = 0;
    while (pos <= text->size()) {
        std::size_t end = text->find('\n', pos);
        if (end == std::string::npos) end = text->size();
        std::string line = text->substr(pos, end - pos);
        if (!line.empty() && line.back() == '\r') line.pop_back();
        constexpr std::string_view prefix = "avatar_color=";
        if (line.rfind(prefix, 0) == 0) {
            const std::string_view value(line.data() + prefix.size(),
                                         line.size() - prefix.size());
            return avatar_value_valid(value) ? std::string(value) : "blue";
        }
        if (end == text->size()) break;
        pos = end + 1;
    }
    return "blue";
}

// -------------------------------------------------------------- pam glue ----

void wipe_secret(std::string& text) {
    if (text.capacity() > 0) explicit_bzero(text.data(), text.capacity());
    text.clear();
}

// A std::string with a reserved buffer cannot reallocate while it holds a
// secret, and its destructor wipes the whole buffer whether the secret was
// used or not.
struct SecretBuffer {
    SecretBuffer() = default;
    SecretBuffer(const SecretBuffer&) = delete;
    SecretBuffer& operator=(const SecretBuffer&) = delete;
    ~SecretBuffer() { wipe_secret(value); }
    std::string value;
};

struct CredentialPair {
    CredentialPair() {
        // The reserved buffer must hold the largest payload the framing admits,
        // or assign() would reallocate a buffer that already held a secret.
        static_assert(finn::sys::kMaxPasswordBytes <= 512);
        value.old_password.reserve(512);
        value.new_password.reserve(512);
    }
    CredentialPair(const CredentialPair&) = delete;
    CredentialPair& operator=(const CredentialPair&) = delete;
    ~CredentialPair() {
        wipe_secret(value.old_password);
        wipe_secret(value.new_password);
    }
    Credentials value;
};

struct ConversationState {
    PromptPhase phase = PromptPhase::Auth;
    const Credentials* credentials = nullptr;
};

bool debug_prompts() {
    const char* value = std::getenv("FINN_LOGIN_AUTH_DEBUG_PROMPTS");
    return value != nullptr && std::strcmp(value, "1") == 0;
}

void note_prompt(std::string_view prompt, const Credentials& credentials,
                 const std::string* answer) {
    if (!debug_prompts()) return;
    std::string_view which = "none";
    if (answer != nullptr) {
        if (*answer == credentials.old_password) {
            which = "old";
        } else if (*answer == credentials.new_password) {
            which = "new";
        }
    }
    log_note("prompt '" + log_field(prompt) + "' answered with " + std::string(which));
}

void free_responses(pam_response* responses, int count) {
    if (responses == nullptr) return;
    for (int i = 0; i < count; ++i) {
        if (responses[i].resp != nullptr) {
            explicit_bzero(responses[i].resp, std::strlen(responses[i].resp));
            std::free(responses[i].resp);
        }
    }
    std::free(responses);
}

// Answer by the prompt text, never by position. ECHO_OFF is the only style
// that carries a secret; ECHO_ON and the informational styles get an empty or
// absent response so the conversation never blocks waiting for input that no
// one is there to type.
int pam_conversation(int count, const struct pam_message** messages,
                     struct pam_response** responses, void* data) {
    if (responses == nullptr || count <= 0) return PAM_CONV_ERR;
    auto* state = static_cast<ConversationState*>(data);
    if (state == nullptr || state->credentials == nullptr) return PAM_CONV_ERR;

    auto* replies =
        static_cast<pam_response*>(std::calloc(static_cast<std::size_t>(count),
                                               sizeof(pam_response)));
    if (replies == nullptr) return PAM_BUF_ERR;

    for (int i = 0; i < count; ++i) {
        const pam_message* message = messages != nullptr ? messages[i] : nullptr;
        if (message == nullptr) {
            free_responses(replies, count);
            return PAM_CONV_ERR;
        }
        switch (message->msg_style) {
            case PAM_PROMPT_ECHO_OFF: {
                const std::string_view text = message->msg != nullptr ? message->msg : "";
                const auto answer =
                    finn::sys::answer_prompt(state->phase, text, *state->credentials);
                note_prompt(text, *state->credentials, answer ? &*answer : nullptr);
                if (!answer) {
                    free_responses(replies, count);
                    return PAM_CONV_ERR;
                }
                replies[i].resp = ::strdup(answer->c_str());
                if (replies[i].resp == nullptr) {
                    free_responses(replies, count);
                    return PAM_BUF_ERR;
                }
                replies[i].resp_retcode = 0;
                break;
            }
            case PAM_PROMPT_ECHO_ON:
                // The login service never asks for a name; an empty answer
                // keeps a stack that does from reading a default.
                replies[i].resp = ::strdup("");
                if (replies[i].resp == nullptr) {
                    free_responses(replies, count);
                    return PAM_BUF_ERR;
                }
                break;
            case PAM_ERROR_MSG:
            case PAM_TEXT_INFO:
                break;
            default:
                free_responses(replies, count);
                return PAM_CONV_ERR;
        }
    }
    *responses = replies;
    return PAM_SUCCESS;
}

// One PAM handle, ended exactly once even on an early return.
class PamSession {
public:
    PamSession() = default;
    PamSession(const PamSession&) = delete;
    PamSession& operator=(const PamSession&) = delete;
    ~PamSession() { close(PAM_SUCCESS); }

    bool begin(const char* service, const std::string& username, Credentials* credentials) {
        conversation_.conversation.phase = PromptPhase::Auth;
        conversation_.conversation.credentials = credentials;
        conversation_.conv.conv = &pam_conversation;
        conversation_.conv.appdata_ptr = &conversation_.conversation;
        return pam_start(service, username.c_str(), &conversation_.conv, &handle_) ==
               PAM_SUCCESS;
    }

    pam_handle_t* handle() const { return handle_; }
    bool authenticates(const std::string& requested) const {
        const void* name = nullptr;
        return pam_get_item(handle_, PAM_USER, &name) == PAM_SUCCESS && name &&
               requested == static_cast<const char*>(name);
    }
    void set_phase(PromptPhase phase) { conversation_.conversation.phase = phase; }

    int authenticate() { return pam_authenticate(handle_, 0); }
    int account() { return pam_acct_mgmt(handle_, 0); }
    int change_expired() { return pam_chauthtok(handle_, PAM_CHANGE_EXPIRED_AUTHTOK); }

    void close(int status) {
        if (handle_ != nullptr) {
            pam_end(handle_, status);
            handle_ = nullptr;
        }
    }

private:
    struct State {
        ConversationState conversation;
        struct pam_conv conv {};
    };
    State conversation_;
    pam_handle_t* handle_ = nullptr;
};

bool set_old_authtok(PamSession& session, const std::string& old_password) {
    // PAM_OLDAUTHTOK is what stops pam_unix from treating the first prompt of
    // PAM_CHANGE_EXPIRED_AUTHTOK as the new password.
    return pam_set_item(session.handle(), PAM_OLDAUTHTOK, old_password.c_str()) == PAM_SUCCESS;
}

// -------------------------------------------------------------- transport ---

bool send_all(int fd, std::string_view text) {
    std::size_t sent = 0;
    while (sent < text.size()) {
        const ssize_t n = ::send(fd, text.data() + sent, text.size() - sent, MSG_NOSIGNAL);
        if (n > 0) {
            sent += static_cast<std::size_t>(n);
            continue;
        }
        if (n < 0 && errno == EINTR) continue;
        return false;
    }
    return true;
}

// Best effort by design: the client may already be gone because this service
// stopped the unit that owned it.
void send_reply(int fd, Reply reply, int seconds = 0) {
    send_all(fd, finn::sys::reply_line(reply, seconds));
}

// ----------------------------------------------------------------- server ---

volatile sig_atomic_t g_stop = 0;
char g_socket_path[108] = {};

void on_signal(int) {
    // unlink() and a flag are async-signal-safe; std::string is not.
    if (g_socket_path[0] != '\0') ::unlink(g_socket_path);
    g_stop = 1;
}

std::string proc_status(pid_t pid) {
    char path[64];
    std::snprintf(path, sizeof path, "/proc/%ld/status", static_cast<long>(pid));
    return read_file(path, kMaxProcStatusBytes).value_or(std::string());
}

std::string base_name(std::string_view path) {
    const std::size_t slash = path.find_last_of('/');
    return std::string(slash == std::string_view::npos ? path : path.substr(slash + 1));
}

void wait_milliseconds(int milliseconds) {
    timespec delay{};
    delay.tv_sec = milliseconds / 1000;
    delay.tv_nsec = static_cast<long>(milliseconds % 1000) * 1000 * 1000;
    while (::nanosleep(&delay, &delay) != 0 && errno == EINTR) {
    }
}

// Both plans call this before the shell or the greeter appears: a compositor
// that still thinks the session is locked would swallow every click.
int clear_lock_state() {
    for (const char* path : {finn::kLockRequestPath, finn::kSessionLockPath}) {
        if (::unlink(path) != 0 && errno != ENOENT) {
            log_note(std::string("cannot remove ") + path + ": " + std::strerror(errno));
        }
    }

    const int fd = ::open(finn::kUnlockRequestPath,
                          O_WRONLY | O_CREAT | O_TRUNC | O_NOFOLLOW | O_CLOEXEC, 0600);
    if (fd < 0) {
        log_note(std::string("cannot create ") + finn::kUnlockRequestPath + ": " +
                 std::strerror(errno));
        return kOk;
    }
    if (::fchmod(fd, 0644) != 0) {
        log_note(std::string("cannot set mode on ") + finn::kUnlockRequestPath);
    }
    const char byte = '1';
    if (::write(fd, &byte, 1) != 1) {
        log_note(std::string("cannot write ") + finn::kUnlockRequestPath);
    }
    ::close(fd);

    for (int waited = 0; waited < kLockWaitMilliseconds; waited += 50) {
        struct stat st{};
        if (::lstat(finn::kUnlockRequestPath, &st) != 0) return kOk;
        wait_milliseconds(50);
    }
    log_note("finn-comp did not consume the unlock request; continuing");
    return kOk;
}

class Server {
public:
    Server(LoginPaths paths, gid_t greeter_gid)
        : paths_(std::move(paths)), greeter_gid_(greeter_gid) {}

    int run() {
        reconcile_at_startup();
        if (!open_socket()) return kFailure;
        install_signal_handlers();
        if (!open_watch()) {
            cleanup();
            return kFailure;
        }
        log_note("listening on " + paths_.socket);
        const bool served = serve();
        cleanup();
        // A dead poll must not look like a clean exit: Restart=on-failure is
        // what brings the login socket back, and a 0 would leave the machine
        // with no service at all.
        return served ? kOk : kFailure;
    }

private:
    void reconcile_at_startup() {
        const auto active = read_marker(paths_);
        if (!active) return;
        const SessionFacts facts{true, unit_is_active(kSessionUnit),
                                 logind_active(active->username)};
        if (finn::sys::reconcile_marker(facts) == MarkerAction::Keep) return;
        log_line(active->username, "RECONCILE", "cleared");
        remove_login_files(paths_);
        daemon_reload();
        start_greeter();
    }

    bool open_socket() {
        struct stat st{};
        if (::lstat(paths_.socket.c_str(), &st) == 0) {
            if (!S_ISSOCK(st.st_mode)) {
                log_note("refusing to use " + paths_.socket +
                         ": it exists and is not a socket");
                return false;
            }
            // The previous instance died without cleaning up; the socket it
            // left cannot accept anything.
            if (::unlink(paths_.socket.c_str()) != 0) {
                log_note("cannot unlink stale " + paths_.socket + ": " +
                         std::strerror(errno));
                return false;
            }
        } else if (errno != ENOENT) {
            log_note("cannot inspect " + paths_.socket + ": " + std::strerror(errno));
            return false;
        }

        sockaddr_un address{};
        address.sun_family = AF_UNIX;
        if (paths_.socket.size() >= sizeof address.sun_path) {
            log_note("socket path is too long: " + paths_.socket);
            return false;
        }
        std::memcpy(address.sun_path, paths_.socket.c_str(), paths_.socket.size() + 1);

        listener_ = ::socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
        if (listener_ < 0) {
            log_note("cannot create the socket: " + std::string(std::strerror(errno)));
            return false;
        }
        if (::bind(listener_, reinterpret_cast<sockaddr*>(&address), sizeof address) != 0) {
            log_note("cannot bind " + paths_.socket + ": " + std::strerror(errno));
            cleanup_socket();
            return false;
        }
        // AF_UNIX permissions live on the path inode, not on the socket fd:
        // fchmod/fchown on the fd return 0 on Linux without changing it. The
        // path was just created by bind() under the root-owned /run/finn.
        if (::chmod(paths_.socket.c_str(), 0660) != 0) {
            log_note("cannot set the socket mode: " + std::string(std::strerror(errno)));
            cleanup_socket();
            return false;
        }
        if (::lchown(paths_.socket.c_str(), ::getuid(), greeter_gid_) != 0) {
            log_note("cannot set the socket owner: " + std::string(std::strerror(errno)));
            cleanup_socket();
            return false;
        }
        // A bound socket that is not listening refuses connections, so the
        // greeter can never see a window where the path exists but the service
        // is not ready.
        if (::listen(listener_, kSocketBacklog) != 0) {
            log_note("cannot listen: " + std::string(std::strerror(errno)));
            cleanup_socket();
            return false;
        }
        std::memcpy(g_socket_path, paths_.socket.c_str(), paths_.socket.size() + 1);
        return true;
    }

    void install_signal_handlers() {
        struct sigaction action{};
        action.sa_handler = &on_signal;
        ::sigemptyset(&action.sa_mask);
        action.sa_flags = 0;  // poll() must see the signal
        ::sigaction(SIGTERM, &action, nullptr);
        ::sigaction(SIGINT, &action, nullptr);
    }

    bool open_watch() {
        inotify_fd_ = ::inotify_init1(IN_CLOEXEC | IN_NONBLOCK);
        if (inotify_fd_ < 0) {
            log_note("cannot create the state watch: " + std::string(std::strerror(errno)));
            return false;
        }
        watch_ = ::inotify_add_watch(inotify_fd_, finn::kCompositorStateDir,
                                     IN_MOVED_TO | IN_CLOSE_WRITE);
        if (watch_ < 0) {
            log_note("cannot watch " + std::string(finn::kCompositorStateDir) + ": " +
                     std::strerror(errno));
            return false;
        }
        return true;
    }

    bool serve() {
        const std::string logout_name = base_name(paths_.logout_request);
        while (g_stop == 0) {
            pollfd fds[2];
            fds[0] = {listener_, POLLIN, 0};
            fds[1] = {inotify_fd_, POLLIN, 0};
            const int ready = ::poll(fds, 2, kTickMilliseconds);
            if (ready < 0) {
                if (errno == EINTR) continue;
                log_note("poll failed: " + std::string(std::strerror(errno)));
                return false;
            }
            if (ready == 0) {
                tick();
                continue;
            }
            if (fds[1].revents & POLLIN) drain_watch(logout_name);
            if (fds[0].revents & POLLIN) accept_one();
        }
        return true;
    }

    void tick() {
        const steady::time_point now = steady::now();
        limiter_.prune(now);
        for (auto it = pending_change_.begin(); it != pending_change_.end();) {
            if (now - it->second >= kPasswordChangeTtl) {
                it = pending_change_.erase(it);
            } else {
                ++it;
            }
        }
    }

    void accept_one() {
        const int fd = ::accept4(listener_, nullptr, nullptr, SOCK_CLOEXEC);
        if (fd < 0) {
            if (errno == EINTR || errno == EAGAIN || errno == EWOULDBLOCK) return;
            log_note("accept failed: " + std::string(std::strerror(errno)));
            return;
        }
        struct ucred peer {};
        socklen_t length = sizeof peer;
        if (::getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &peer, &length) != 0) {
            log_note("cannot read the peer credentials: " + std::string(std::strerror(errno)));
            ::close(fd);
            return;
        }
        handle_connection(fd, peer);
        ::close(fd);
    }

    void drain_watch(const std::string& logout_name) {
        char buffer[4096];
        for (;;) {
            const ssize_t bytes = ::read(inotify_fd_, buffer, sizeof buffer);
            if (bytes <= 0) break;
            for (ssize_t offset = 0; offset < bytes;) {
                const auto* event =
                    reinterpret_cast<const inotify_event*>(buffer + offset);
                // The kernel dropped events, so a queued logout would otherwise
                // be lost. The request file is still there to be consumed, and
                // handle_logout_request is a no-op when it is not: one call per
                // overflow event keeps the drain bounded.
                if ((event->mask & IN_Q_OVERFLOW) != 0) {
                    handle_logout_request();
                } else if (event->len > 0 && logout_name == event->name) {
                    handle_logout_request();
                }
                offset += static_cast<ssize_t>(sizeof(inotify_event) + event->len);
            }
        }
    }

    void handle_logout_request() {
        // Consume the request before deciding, exactly like lock-request: a
        // second event, or a request that does not match, must not fire twice.
        std::optional<std::string> content;
        uid_t owner = 0;
        const int fd = ::open(paths_.logout_request.c_str(),
                              O_RDONLY | O_NOFOLLOW | O_CLOEXEC);
        if (fd < 0) return;  // already consumed or gone
        struct stat st{};
        if (::fstat(fd, &st) == 0 && S_ISREG(st.st_mode)) {
            std::string text;
            char buffer[128];
            while (text.size() <= kMaxLogoutRequestBytes) {
                const ssize_t n = ::read(fd, buffer, sizeof buffer);
                if (n > 0) {
                    text.append(buffer, static_cast<std::size_t>(n));
                    continue;
                }
                if (n < 0 && errno == EINTR) continue;
                break;
            }
            if (text.size() <= kMaxLogoutRequestBytes) content = std::move(text);
            owner = st.st_uid;
        }
        ::close(fd);
        ::unlink(paths_.logout_request.c_str());

        if (!content) return;
        const auto active = read_marker(paths_);
        if (!active) {
            log_note("logout request with no login marker; ignored");
            return;
        }
        if (!finn::sys::logout_request_matches(*content, owner, *active)) {
            log_line(active->username, "LOGOUT", "mismatch");
            return;
        }
        if (!logout_session(paths_, *active)) {
            log_line(active->username, "LOGOUT", "failed");
            return;
        }
        log_line(active->username, "LOGOUT", "logged-out");
    }

    void handle_connection(int fd, const struct ucred& peer) {
        const std::string status = proc_status(peer.pid);
        if (!finn::sys::peer_is_greeter(peer.uid, peer.gid, status, greeter_gid_)) {
            log_line({}, "-", "permission-denied");
            send_reply(fd, Reply::PermissionDenied);
            return;
        }

        timeval timeout{};
        timeout.tv_sec = kPeerTimeoutSeconds;
        ::setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, sizeof timeout);
        // A client that stopped reading must not wedge the serial service; the
        // same 10 s bounds the write.
        ::setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &timeout, sizeof timeout);

        std::string line;
        switch (finn::sys::read_header_line(fd, &line)) {
            case ReadResult::Ok:
                break;
            case ReadResult::Closed:
                return;
            case ReadResult::TimedOut:
            case ReadResult::TooLong:
                log_line({}, "-", "protocol-error");
                send_reply(fd, Reply::ProtocolError);
                return;
        }

        RequestHeader header;
        std::string error;
        if (!finn::sys::parse_request_header(line, &header, &error)) {
            log_line({}, "-", "protocol-error");
            send_reply(fd, Reply::ProtocolError);
            return;
        }

        SecretBuffer first;
        SecretBuffer second;
        if (header.verb == Verb::Auth || header.verb == Verb::Chpass) {
            if (finn::sys::read_exactly(fd, header.first_bytes, &first.value) !=
                ReadResult::Ok) {
                return;
            }
            if (header.verb == Verb::Chpass &&
                finn::sys::read_exactly(fd, header.second_bytes, &second.value) !=
                    ReadResult::Ok) {
                return;
            }
        }

        switch (header.verb) {
            case Verb::List:
                handle_list(fd);
                break;
            case Verb::Auth:
                handle_auth(fd, header.username, first.value);
                break;
            case Verb::Chpass:
                handle_chpass(fd, header.username, first.value, second.value);
                break;
            case Verb::Power:
                handle_power(fd, header.power);
                break;
        }
    }

    void handle_list(int fd) {
        const AccountList list = load_accounts();
        if (!list.error.empty() || !list.admin_known) {
            log_line({}, "LIST", reply_kind(Reply::AccountStatusUnknown));
            send_reply(fd, Reply::AccountStatusUnknown);
            return;
        }
        for (const Account& account : list.accounts) {
            if (!account.enabled_known) {
                // A greeter must not offer an account whose state it cannot
                // prove; it would either admit a disabled account or hide one.
                log_line({}, "LIST", reply_kind(Reply::AccountStatusUnknown));
                send_reply(fd, Reply::AccountStatusUnknown);
                return;
            }
        }
        // Disabled, expired and passwordless accounts cannot sign in on this
        // screen, so they are not offered at all. The list is the only account
        // surface the greeter has and it must not promise a form that fails.
        std::vector<const Account*> offered;
        offered.reserve(list.accounts.size());
        for (const Account& account : list.accounts) {
            if (finn::sys::account_offered_to_greeter(account)) offered.push_back(&account);
        }
        const auto directory = directory_users(list);
        std::string body = finn::sys::reply_line(
            Reply::Count, static_cast<int>(offered.size() + directory.size()));
        for (const Account* account : offered) {
            body += finn::sys::account_line(*account, avatar_for(*account));
        }
        for (const auto& user : directory) {
            Account row;
            row.username = user.name;
            row.full_name = user.name;
            row.uid = user.uid;
            body += finn::sys::account_line(row, "blue");
        }
        send_all(fd, body);
        log_line({}, "LIST", reply_kind(Reply::Count));
    }

    // A name that is not a resolved account never enters the limiter map. Its
    // attempts share one bucket, so guessing names still costs a wait but
    // cannot grow memory without bound.
    void reject_unresolved(int fd, const std::string& username, std::string_view verb,
                           bool status_unknown) {
        const steady::time_point now = steady::now();
        const int wait = limiter_.retry_after(kUnknownAccountKey, now);
        if (wait > 0) {
            log_line(username, verb, reply_kind(Reply::Locked));
            send_reply(fd, Reply::Locked, wait);
            return;
        }
        limiter_.note_failure(kUnknownAccountKey, now);
        const Reply reply = status_unknown ? Reply::AccountStatusUnknown : Reply::AuthFailed;
        log_line(username, verb, reply_kind(reply));
        send_reply(fd, reply);
    }

    void note_failure(const std::string& username) {
        limiter_.note_failure(username, steady::now());
    }

    // Resolve the request against the account policy. Returns false when the
    // caller must stop: the reply has already gone out. The account is copied
    // out because the list that produced it does not outlive this call.
    bool resolve_for_login(int fd, const std::string& username, std::string_view verb,
                           Account* account, bool* directory = nullptr) {
        const AccountList list = load_accounts();
        if (!list.error.empty()) {
            reject_unresolved(fd, username, verb, true);
            return false;
        }
        const Account* found = find_account(list, username);
        if (found == nullptr) {
            if (directory) {
                for (const auto& user : directory_users(list)) {
                    if (user.name != username) continue;
                    if (auto identity = directory_account(user)) {
                        *account = std::move(*identity);
                        *directory = true;
                        return true;
                    }
                    break;
                }
            }
            reject_unresolved(fd, username, verb, false);
            return false;
        }
        if (!found->enabled_known) {
            note_failure(username);
            log_line(username, verb, reply_kind(Reply::AccountStatusUnknown));
            send_reply(fd, Reply::AccountStatusUnknown);
            return false;
        }
        // A disabled or expired account answers exactly like a wrong password:
        // the login screen must not be an oracle for account state.
        if (!found->enabled) {
            note_failure(username);
            log_line(username, verb, reply_kind(Reply::AuthFailed));
            send_reply(fd, Reply::AuthFailed);
            return false;
        }
        *account = *found;
        return true;
    }

    void handle_auth(int fd, const std::string& username, std::string& password) {
        const steady::time_point now = steady::now();
        if (const int wait = limiter_.retry_after(username, now); wait > 0) {
            log_line(username, "AUTH", reply_kind(Reply::Locked));
            send_reply(fd, Reply::Locked, wait);
            return;
        }

        // Reconcile in memory before PAM: a marker is a claim, and a claim
        // with nothing behind it is a crash, not a live login.
        const auto active = read_marker(paths_);
        if (active) {
            const SessionFacts facts{true, unit_is_active(kSessionUnit),
                                     logind_active(active->username)};
            if (finn::sys::reconcile_marker(facts) == MarkerAction::Keep) {
                log_line(username, "AUTH", reply_kind(Reply::SessionActive));
                send_reply(fd, Reply::SessionActive);
                return;
            }
            log_note("stale login marker for " + log_field(active->username) + " cleared");
            remove_login_files(paths_);
            daemon_reload();
            start_greeter();
        }

        Account account;
        bool directory = false;
        if (!resolve_for_login(fd, username, "AUTH", &account, &directory)) return;

        if (password.empty()) {
            note_failure(username);
            log_line(username, "AUTH", reply_kind(Reply::AuthFailed));
            send_reply(fd, Reply::AuthFailed);
            return;
        }

        CredentialPair credentials;
        credentials.value.old_password.assign(password.data(), password.size());
        // The payload copy has done its job; the reserved copy owns the secret
        // from here and is wiped at the end of this function.
        wipe_secret(password);

        PamSession pam;
        if (!pam.begin(directory ? kDirectoryServiceName : kLoginServiceName, username,
                       &credentials.value)) {
            pam.close(PAM_SYSTEM_ERR);
            log_line(username, "AUTH", reply_kind(Reply::Unavailable));
            send_reply(fd, Reply::Unavailable);
            return;
        }
        LoginTicket ticket(account);
        if (directory) ticket.before_authentication();
        const int authenticated = pam.authenticate();
        if (directory) ticket.after_authentication(pam.handle());
        if (authenticated != PAM_SUCCESS) {
            pam.close(authenticated);
            note_failure(username);
            log_line(username, "AUTH", reply_kind(Reply::AuthFailed));
            send_reply(fd, Reply::AuthFailed);
            return;
        }
        const int accounted = pam.account();
        if (accounted == PAM_NEW_AUTHTOK_REQD && !directory) {
            pam.close(accounted);
            pending_change_[username] = steady::now();
            // The password was right; the account needs a new one. Counting a
            // failure here would lock a user who did nothing wrong.
            log_line(username, "AUTH", reply_kind(Reply::PasswordChangeRequired));
            send_reply(fd, Reply::PasswordChangeRequired);
            return;
        }
        if (accounted != PAM_SUCCESS || !pam.authenticates(username)) {
            pam.close(accounted);
            note_failure(username);
            log_line(username, "AUTH", reply_kind(Reply::AuthFailed));
            send_reply(fd, Reply::AuthFailed);
            return;
        }
        pam.close(accounted);

        if (directory) {
            // NSS and the local account database can change while a remote
            // provider is authenticating. Recheck before writing root units.
            Account confirmed;
            bool still_directory = false;
            if (!resolve_for_login(fd, username, "AUTH", &confirmed, &still_directory)) return;
            if (!still_directory || confirmed.uid != account.uid || confirmed.gid != account.gid ||
                confirmed.home != account.home || confirmed.shell != account.shell) {
                send_reply(fd, Reply::AuthFailed);
                return;
            }
        }
        const struct passwd* entry = ::getpwnam(username.c_str());
        if (entry == nullptr || entry->pw_uid != account.uid ||
            (directory && (entry->pw_gid != account.gid || !entry->pw_dir ||
                           account.home != entry->pw_dir || !entry->pw_shell ||
                           account.shell != entry->pw_shell))) {
            log_note("no passwd entry for " + log_field(username) + " after PAM succeeded");
            log_line(username, "AUTH", reply_kind(Reply::SessionStartFailed));
            send_reply(fd, Reply::SessionStartFailed);
            return;
        }
        LoginUser user;
        user.username = username;
        user.uid = entry->pw_uid;
        user.gid = entry->pw_gid;
        user.home = entry->pw_dir != nullptr ? entry->pw_dir : "";
        user.shell = entry->pw_shell != nullptr ? entry->pw_shell : "";

        std::string error;
        if (!write_login_files(paths_, user, &error, ticket.name())) {
            log_note(error);
            fail_login(fd, username);
            return;
        }
        if (!run_start_plan(user)) {
            fail_login(fd, username);
            return;
        }

        ticket.handed_off();
        // The reply goes first: stopping the greeter closes the socket this
        // reply is written to.
        log_line(username, "AUTH", reply_kind(Reply::LoggedIn));
        send_reply(fd, Reply::LoggedIn);
        stop_greeter();
        limiter_.note_success(username);
        pending_change_.erase(username);
    }

    // Roll back before saying anything: no half-session under a login screen.
    // The rollback restores the greeter only after the reply has gone out.
    void fail_login(int fd, const std::string& username) {
        stop_login_units();
        remove_login_files(paths_);
        daemon_reload();
        log_line(username, "AUTH", reply_kind(Reply::SessionStartFailed));
        send_reply(fd, Reply::SessionStartFailed);
        start_greeter();
    }

    void handle_chpass(int fd, const std::string& username, std::string& old_password,
                       std::string& new_password) {
        const steady::time_point now = steady::now();
        if (const int wait = limiter_.retry_after(username, now); wait > 0) {
            log_line(username, "CHPASS", reply_kind(Reply::Locked));
            send_reply(fd, Reply::Locked, wait);
            return;
        }

        Account account;
        if (!resolve_for_login(fd, username, "CHPASS", &account)) return;
        // The resolved account is the sid that a password change may touch;
        // it travels no further because the change re-authenticates on PAM.
        (void)account;

        // Only the change PAM itself demanded is allowed here. A voluntary
        // change belongs to Settings, which has its own helper; accepting one
        // on this socket would let the greeter rewrite any password.
        const auto pending = pending_change_.find(username);
        if (pending == pending_change_.end() ||
            steady::now() - pending->second >= kPasswordChangeTtl) {
            if (pending != pending_change_.end()) pending_change_.erase(pending);
            log_line(username, "CHPASS", reply_kind(Reply::PasswordChangeNotRequired));
            send_reply(fd, Reply::PasswordChangeNotRequired);
            return;
        }

        if (new_password.size() < kMinPasswordBytes) {
            log_line(username, "CHPASS", reply_kind(Reply::PasswordTooShort));
            send_reply(fd, Reply::PasswordTooShort);
            return;
        }

        CredentialPair credentials;
        credentials.value.old_password.assign(old_password.data(), old_password.size());
        credentials.value.new_password.assign(new_password.data(), new_password.size());
        wipe_secret(old_password);
        wipe_secret(new_password);

        PamSession pam;
        if (!pam.begin(kLoginServiceName, username, &credentials.value)) {
            pam.close(PAM_SYSTEM_ERR);
            log_line(username, "CHPASS", reply_kind(Reply::Unavailable));
            send_reply(fd, Reply::Unavailable);
            return;
        }
        int status = pam.authenticate();
        // The expired account re-authenticates with the old password, and PAM
        // marks the token change as required instead of returning plain
        // success. That is the expected answer here; anything else is a real
        // authentication failure.
        if (status != PAM_SUCCESS && status != PAM_NEW_AUTHTOK_REQD) {
            log_note("CHPASS pam_authenticate returned " + std::to_string(status));
            pam.close(status);
            note_failure(username);
            log_line(username, "CHPASS", reply_kind(Reply::AuthFailed));
            send_reply(fd, Reply::AuthFailed);
            return;
        }
        if (!set_old_authtok(pam, credentials.value.old_password)) {
            // pam_unix still prompts for the current password in the change
            // phase; the conversation answers that prompt from the same pair.
            log_note("CHPASS could not set PAM_OLDAUTHTOK; answering the change prompts");
        }
        // pam_chauthtok prompts for the new secret; only now may the
        // conversation see the change phase.
        pam.set_phase(PromptPhase::Change);
        status = pam.change_expired();
        pam.close(status);

        if (status != PAM_SUCCESS) {
            log_note("CHPASS pam_chauthtok returned " + std::to_string(status));
            note_failure(username);
            log_line(username, "CHPASS", reply_kind(Reply::AuthFailed));
            send_reply(fd, Reply::AuthFailed);
            return;
        }
        pending_change_.erase(username);
        log_line(username, "CHPASS", reply_kind(Reply::PasswordChanged));
        send_reply(fd, Reply::PasswordChanged);
    }

    void handle_power(int fd, const std::string& action) {
        const std::vector<std::string> argv = finn::sys::power_argv(action);
        if (argv.empty() || !run_process(argv).ok()) {
            log_line({}, "POWER", reply_kind(Reply::Unavailable));
            send_reply(fd, Reply::Unavailable);
            return;
        }
        log_line({}, "POWER", reply_kind(Reply::Ok));
        send_reply(fd, Reply::Ok);
    }

    void cleanup_socket() {
        if (listener_ >= 0) {
            ::close(listener_);
            listener_ = -1;
        }
        ::unlink(paths_.socket.c_str());
        g_socket_path[0] = '\0';
    }

    void cleanup() {
        if (watch_ >= 0 && inotify_fd_ >= 0) ::inotify_rm_watch(inotify_fd_, watch_);
        if (inotify_fd_ >= 0) {
            ::close(inotify_fd_);
            inotify_fd_ = -1;
        }
        cleanup_socket();
    }

    LoginPaths paths_;
    gid_t greeter_gid_ = 0;
    int listener_ = -1;
    int inotify_fd_ = -1;
    int watch_ = -1;
    finn::sys::FailureLimiter limiter_;
    std::map<std::string, steady::time_point> pending_change_;
};

// ---------------------------------------------------------------- commands ---

int cmd_may_start(const LoginPaths& paths, bool greeter) {
    // These run as finn and greeter inside ExecCondition, so they only read.
    const std::string cmdline = read_file(paths.cmdline, 4096).value_or(std::string());
    const bool oobe_complete = path_present(paths.oobe_complete);
    const bool installed = path_present(paths.installed);
    const bool login_active = read_marker(paths).has_value();
    const bool may = greeter ? finn::sys::may_start_greeter(oobe_complete, installed,
                                                            login_active, cmdline)
                             : finn::sys::may_start_session(oobe_complete, login_active);
    return may ? kOk : kFailure;
}

int cmd_login_user(const LoginPaths& paths, const std::string& username, bool linger,
                   bool restart) {
    if (::geteuid() != 0) {
        std::fprintf(stderr, "finn-login-auth: --login-user must run as root\n");
        return kPermission;
    }

    const AccountList list = load_accounts();
    if (!list.error.empty()) {
        std::fprintf(stderr, "finn-login-auth: %s\n", list.error.c_str());
        return kFailure;
    }
    const Account* account = find_account(list, username);
    if (account == nullptr) {
        std::fprintf(stderr, "finn-login-auth: '%s' is not a local account\n",
                     log_field(username).c_str());
        return kFailure;
    }
    if (!account->enabled_known) {
        std::fprintf(stderr, "finn-login-auth: cannot prove that '%s' is enabled\n",
                     log_field(username).c_str());
        return kFailure;
    }
    if (!account->enabled) {
        std::fprintf(stderr, "finn-login-auth: '%s' is disabled or expired\n",
                     log_field(username).c_str());
        return kFailure;
    }

    const struct passwd* entry = ::getpwnam(username.c_str());
    if (entry == nullptr || entry->pw_uid != account->uid) {
        std::fprintf(stderr, "finn-login-auth: '%s' has no usable passwd entry\n",
                     log_field(username).c_str());
        return kFailure;
    }
    LoginUser user;
    user.username = username;
    user.uid = entry->pw_uid;
    user.gid = entry->pw_gid;
    user.home = entry->pw_dir != nullptr ? entry->pw_dir : "";
    user.shell = entry->pw_shell != nullptr ? entry->pw_shell : "";

    std::string error;
    if (!write_login_files(paths, user, &error)) {
        std::fprintf(stderr, "finn-login-auth: %s\n", error.c_str());
        remove_login_files(paths);
        daemon_reload();
        return kFailure;
    }

    // Linger is what OOBE may have turned on to hand the live session over;
    // a normal login does not keep a user manager running behind the greeter.
    if (!linger && !run_quiet({"loginctl", "disable-linger", username})) {
        log_note("loginctl disable-linger " + log_field(username) + " failed");
    }

    if (!restart) return kOk;  // the caller owns the handoff

    if (!run_start_plan(user)) {
        // finn-oobe-apply keeps OOBE open on this code; the machine must be
        // left exactly as it was, with a usable greeter.
        stop_login_units();
        remove_login_files(paths);
        daemon_reload();
        start_greeter();
        return kFailure;
    }
    stop_greeter();
    return kOk;
}

int cmd_logout(const LoginPaths& paths) {
    if (::geteuid() != 0) {
        std::fprintf(stderr, "finn-login-auth: --logout must run as root\n");
        return kPermission;
    }
    const auto active = read_marker(paths);
    if (!active) {
        std::fprintf(stderr, "finn-login-auth: no login marker; nothing to log out\n");
        return kFailure;
    }
    if (!logout_session(paths, *active)) {
        log_line(active->username, "LOGOUT", "failed");
        return kOk;
    }
    log_line(active->username, "LOGOUT", "logged-out");
    return kOk;
}

// answer_prompt matches the prompt text pam_unix prints. Those strings are
// translated by gettext, so the process must stay in the C locale or a
// localized stack answers "Mot de passe :" and every login fails. This runs
// before the first pam_start; the greeter is a different process with its own
// locale.
void force_c_locale() {
    ::setenv("LC_ALL", "C", 1);
    ::setenv("LANG", "C", 1);
    ::setlocale(LC_ALL, "C");
}

void print_usage(std::FILE* out) {
    std::fprintf(out,
                 "finn-login-auth: the FinnOS login service\n"
                 "\n"
                 "usage:\n"
                 "  finn-login-auth                       listen on the login socket (root)\n"
                 "  finn-login-auth --may-start-greeter   exit 0 when the greeter may run\n"
                 "  finn-login-auth --may-start-session   exit 0 when a session may run\n"
                 "  finn-login-auth --clear-lock-state    ask finn-comp to unlock\n"
                 "  finn-login-auth --login-user NAME [--linger] [--no-restart]  (root)\n"
                 "  finn-login-auth --logout              stop the marked session (root)\n");
}

std::string trim(std::string_view text) {
    const std::size_t first = text.find_first_not_of(" \t\r\n");
    if (first == std::string_view::npos) return {};
    const std::size_t last = text.find_last_not_of(" \t\r\n");
    return std::string(text.substr(first, last - first + 1));
}

}  // namespace

int main(int argc, char** argv) {
    // A greeter that vanished must not kill the service with a write error.
    ::signal(SIGPIPE, SIG_IGN);

    std::vector<std::string> args;
    for (int i = 1; i < argc; ++i) args.emplace_back(argv[i]);
    const LoginPaths paths;

    if (args.empty()) {
        if (::geteuid() != 0) {
            std::fprintf(stderr, "finn-login-auth: listen mode must run as root\n");
            return kPermission;
        }
        // The greeter group is a requirement, not a fallback: a socket owned
        // by a group that does not exist is a socket nobody can use.
        const struct group* greeter = ::getgrnam(kGreeterGroup);
        if (greeter == nullptr) {
            std::fprintf(stderr,
                         "finn-login-auth: group '%s' is missing; %s must create it\n",
                         kGreeterGroup, kSysusersPath);
            return kFailure;
        }
        ::umask(0077);
        force_c_locale();
        Server server(paths, greeter->gr_gid);
        return server.run();
    }

    if (args.size() == 1 && args[0] == "--may-start-greeter") {
        return cmd_may_start(paths, true);
    }
    if (args.size() == 1 && args[0] == "--may-start-session") {
        return cmd_may_start(paths, false);
    }
    if (args.size() == 1 && args[0] == "--clear-lock-state") {
        return clear_lock_state();
    }
    if (args.size() == 1 && args[0] == "--logout") {
        return cmd_logout(paths);
    }
    if (args[0] == "--login-user") {
        std::string username;
        bool linger = false;
        bool restart = true;
        for (std::size_t i = 1; i < args.size(); ++i) {
            const std::string& arg = args[i];
            if (arg == "--linger") {
                linger = true;
            } else if (arg == "--no-restart") {
                restart = false;
            } else if (arg.rfind("--", 0) == 0) {
                std::fprintf(stderr, "finn-login-auth: unknown argument '%s'\n",
                             log_field(arg).c_str());
                return kUsage;
            } else if (!username.empty()) {
                std::fprintf(stderr, "finn-login-auth: --login-user takes one name\n");
                return kUsage;
            } else {
                username = arg;
            }
        }
        if (username.empty()) {
            std::fprintf(stderr, "finn-login-auth: --login-user requires a name\n");
            return kUsage;
        }
        return cmd_login_user(paths, trim(username), linger, restart);
    }
    if (args[0] == "--help" || args[0] == "-h" || args[0] == "help") {
        print_usage(stdout);
        return kOk;
    }

    std::fprintf(stderr, "finn-login-auth: unknown argument '%s'\n",
                 log_field(args[0]).c_str());
    print_usage(stderr);
    return kUsage;
}
