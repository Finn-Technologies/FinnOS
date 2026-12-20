// finn-accounts: the root helper that owns every local-account mutation.
//
// Settings runs it through sudo; the GUI keeps its own in-process list for
// display and calls this program for anything that changes /etc/passwd.
// Every command below is an argv array handed to execvp. There is no shell, so
// a full name or username carrying ';', '$(...)' or a newline is an argument,
// never syntax. Passwords travel on a pipe to chpasswd and are never an
// argument, an environment variable, or a file we keep.
//
// Exit codes:
//   0  success
//   1  validation or runtime failure
//   2  usage error
//   77 permission denied (not root, or the sudo caller is not an enabled admin)
//   78 unsafe state (the account list is incomplete, so a guard cannot prove
//      that a delete, demotion, or disable is safe)

#include "system/accounts.hpp"

#include <fcntl.h>
#include <poll.h>
#include <pwd.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

#include <algorithm>
#include <cerrno>
#include <csignal>
#include <cstdint>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <map>
#include <optional>
#include <random>
#include <set>
#include <sstream>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace {

namespace fs = std::filesystem;
using finn::sys::Account;
using finn::sys::AccountList;
using finn::sys::AccountPaths;
using finn::sys::AccountPolicy;
using finn::sys::CreateRequest;

constexpr int kOk = 0;
constexpr int kFailure = 1;
constexpr int kUsage = 2;
constexpr int kPermission = 77;
constexpr int kUnsafeState = 78;

constexpr const char* kResultHeader = "username\tpassword\tok\terror";

// ---------------------------------------------------------------- text ------

std::string trim(std::string_view text) {
    const std::size_t first = text.find_first_not_of(" \t\r\n");
    if (first == std::string_view::npos) return {};
    const std::size_t last = text.find_last_not_of(" \t\r\n");
    return std::string(text.substr(first, last - first + 1));
}

std::string lowercase(std::string_view text) {
    std::string result(text);
    for (char& c : result) {
        if (c >= 'A' && c <= 'Z') c = static_cast<char>(c - 'A' + 'a');
    }
    return result;
}

std::string capitalized(std::string_view text) {
    std::string result(text);
    if (!result.empty() && result[0] >= 'a' && result[0] <= 'z') {
        result[0] = static_cast<char>(result[0] - 'a' + 'A');
    }
    return result;
}

// A TSV field may not carry a separator or a line break; replacing them keeps
// the header-based parser in Settings from splitting a value in two.
std::string tsv(std::string_view value) {
    std::string result;
    result.reserve(value.size());
    for (const char c : value) {
        result.push_back(c == '\t' || c == '\n' || c == '\r' ? ' ' : c);
    }
    return result;
}

std::vector<std::string> split_tabs(std::string_view line) {
    std::vector<std::string> fields;
    std::size_t start = 0;
    while (true) {
        const std::size_t end = line.find('\t', start);
        fields.push_back(std::string(line.substr(
            start, end == std::string_view::npos ? std::string_view::npos : end - start)));
        if (end == std::string_view::npos) break;
        start = end + 1;
    }
    return fields;
}

std::string join_argv(const std::vector<std::string>& argv) {
    std::string result;
    for (const std::string& arg : argv) {
        if (!result.empty()) result.push_back(' ');
        result += arg;
    }
    return result;
}

std::string bool_text(bool value) { return value ? "true" : "false"; }

// ------------------------------------------------------------- processes ----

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
        if (WIFEXITED(status)) {
            return "exited with status " + std::to_string(WEXITSTATUS(status));
        }
        if (WIFSIGNALED(status)) {
            return "killed by signal " + std::to_string(WTERMSIG(status));
        }
        return "did not exit normally";
    }
};

void set_nonblocking(int fd) {
    const int flags = ::fcntl(fd, F_GETFL, 0);
    if (flags >= 0) ::fcntl(fd, F_SETFL, flags | O_NONBLOCK);
}

void drain_fd(int fd, std::string& out, bool& open) {
    char buffer[4096];
    while (true) {
        const ssize_t n = ::read(fd, buffer, sizeof buffer);
        if (n > 0) {
            out.append(buffer, static_cast<std::size_t>(n));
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

// Run one argv with an optional stdin payload and capture stdout and stderr.
// Both output pipes are polled so a chatty child cannot deadlock by filling
// stderr while the parent reads stdout.
ProcessResult run_process(const std::vector<std::string>& argv, std::string_view input) {
    ProcessResult result;
    int in_pipe[2] = {-1, -1};
    int out_pipe[2] = {-1, -1};
    int err_pipe[2] = {-1, -1};
    const auto close_all = [&]() {
        for (int fd : {in_pipe[0], in_pipe[1], out_pipe[0], out_pipe[1], err_pipe[0],
                       err_pipe[1]}) {
            if (fd >= 0) ::close(fd);
        }
    };
    if (argv.empty()) {
        result.err = "empty argv";
        return result;
    }
    if (::pipe(in_pipe) != 0 || ::pipe(out_pipe) != 0 || ::pipe(err_pipe) != 0) {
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
        ::dup2(in_pipe[0], STDIN_FILENO);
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
    ::close(in_pipe[0]);
    ::close(out_pipe[1]);
    ::close(err_pipe[1]);
    in_pipe[0] = -1;
    out_pipe[1] = -1;
    err_pipe[1] = -1;

    std::size_t written = 0;
    while (written < input.size()) {
        const ssize_t n =
            ::write(in_pipe[1], input.data() + written, input.size() - written);
        if (n > 0) {
            written += static_cast<std::size_t>(n);
            continue;
        }
        if (n < 0 && errno == EINTR) continue;
        break;
    }
    ::close(in_pipe[1]);
    in_pipe[1] = -1;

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

std::string process_error(const std::vector<std::string>& argv,
                          const ProcessResult& result) {
    std::string message = argv.front() + " " + result.describe();
    const std::string detail = trim(result.err);
    if (!detail.empty()) message += ": " + detail;
    return message;
}

// ------------------------------------------------------------------ files ---

std::optional<std::string> read_text(const std::string& path) {
    std::ifstream in(path, std::ios::binary);
    if (!in) return std::nullopt;
    std::ostringstream buffer;
    buffer << in.rdbuf();
    if (in.bad()) return std::nullopt;
    return buffer.str();
}

// Read the first line, then remove the file even when the read failed: the
// caller handed us a secret and the file must not outlive this process.
std::optional<std::string> take_password_file(const std::string& path, std::string& error) {
    std::ifstream in(path, std::ios::binary);
    std::string line;
    const bool opened = static_cast<bool>(in);
    if (opened) std::getline(in, line);
    in.close();
    std::error_code ignored;
    fs::remove(path, ignored);
    if (!opened) {
        error = "cannot read password file " + path;
        return std::nullopt;
    }
    if (!line.empty() && line.back() == '\r') line.pop_back();
    return line;
}

bool seed_rng(std::mt19937_64& rng, std::string& error) {
    // /dev/urandom is the source; time and PID are never a seed because they
    // are guessable and two helpers started together would agree.
    const int fd = ::open("/dev/urandom", O_RDONLY | O_CLOEXEC);
    if (fd < 0) {
        error = std::string("cannot open /dev/urandom: ") + std::strerror(errno);
        return false;
    }
    std::uint64_t seed = 0;
    std::size_t done = 0;
    auto* bytes = reinterpret_cast<unsigned char*>(&seed);
    while (done < sizeof seed) {
        const ssize_t n = ::read(fd, bytes + done, sizeof seed - done);
        if (n > 0) {
            done += static_cast<std::size_t>(n);
            continue;
        }
        if (n < 0 && errno == EINTR) continue;
        break;
    }
    ::close(fd);
    if (done != sizeof seed) {
        error = "cannot read /dev/urandom";
        return false;
    }
    rng.seed(seed);
    return true;
}

bool valid_password(const std::string& password, std::string& error) {
    if (password.empty()) {
        error = "password is empty";
        return false;
    }
    for (const char c : password) {
        const auto byte = static_cast<unsigned char>(c);
        // chpasswd reads lines; a control byte would change the record shape
        // or corrupt the TSV the caller parses.
        if (byte < 0x20 || byte == 0x7F) {
            error = "password contains a control character";
            return false;
        }
    }
    return true;
}

bool valid_avatar_color(std::string_view color) {
    if (color.empty() || color.size() > 32) return false;
    return std::all_of(color.begin(), color.end(), [](char c) {
        return (c >= 'a' && c <= 'z') || (c >= '0' && c <= '9') || c == '_' || c == '-';
    });
}

bool ensure_wheel_sudoers(const AccountPaths& paths, std::string& warning,
                          std::string& error) {
    warning.clear();
    error.clear();
    const std::string canonical = finn::sys::canonical_wheel_sudoers();
    const fs::path path = fs::path(paths.sudoers_dir) / "10-wheel";

    std::error_code ec;
    const bool exists = fs::exists(path, ec);
    if (ec) {
        error = "cannot inspect " + path.string() + ": " + ec.message();
        return false;
    }
    if (exists) {
        const auto current = read_text(path.string());
        if (!current) {
            error = "cannot read " + path.string();
            return false;
        }
        if (*current != canonical) {
            // A hand-written rule may grant something the canonical line does
            // not; overwriting it would silently widen or narrow access.
            warning = path.string() + " differs from the canonical wheel rule; left unchanged";
        }
        return true;
    }

    fs::create_directories(paths.sudoers_dir, ec);
    if (ec) {
        error = "cannot create " + paths.sudoers_dir + ": " + ec.message();
        return false;
    }
    const int fd = ::open(path.c_str(), O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0440);
    if (fd < 0 && errno == EEXIST) {
        // Another process created it between the check and the open; treat it
        // exactly like the exists branch instead of recursing.
        const auto current = read_text(path.string());
        if (!current) {
            error = "cannot read " + path.string();
            return false;
        }
        if (*current != canonical) {
            warning = path.string() + " differs from the canonical wheel rule; left unchanged";
        }
        return true;
    }
    if (fd < 0) {
        error = "cannot create " + path.string() + ": " + std::strerror(errno);
        return false;
    }
    std::size_t written = 0;
    while (written < canonical.size()) {
        const ssize_t n = ::write(fd, canonical.data() + written, canonical.size() - written);
        if (n > 0) {
            written += static_cast<std::size_t>(n);
            continue;
        }
        if (n < 0 && errno == EINTR) continue;
        break;
    }
    const bool complete = written == canonical.size();
    if (!complete) error = "cannot write " + path.string();
    if (::fchmod(fd, 0440) != 0 && complete) {
        error = "cannot set mode on " + path.string();
    }
    ::close(fd);
    return error.empty();
}

bool write_at(int dir_fd, const std::string& name, const fs::path& display_path,
              std::string content, uid_t uid, gid_t gid, std::string& error) {
    constexpr int flags = O_WRONLY | O_NOFOLLOW | O_CLOEXEC | O_NONBLOCK | O_NOCTTY;
    int fd = ::openat(dir_fd, name.c_str(), flags | O_CREAT | O_EXCL, 0600);
    const bool created = fd >= 0;
    if (!created && errno == EEXIST) {
        fd = ::openat(dir_fd, name.c_str(), flags | O_APPEND);
    }
    if (fd < 0) {
        error = "cannot write " + display_path.string() + ": " + std::strerror(errno);
        return false;
    }
    if (created && ::fchown(fd, uid, gid) != 0) {
        error = "cannot chown " + display_path.string() + ": " + std::strerror(errno);
        ::close(fd);
        return false;
    }
    if (!created) {
        // A pre-existing home can contain links or special files. Check the
        // open inode before a privileged write and never change its owner.
        struct stat st {};
        if (::fstat(fd, &st) != 0 || !S_ISREG(st.st_mode) || st.st_uid != uid || st.st_nlink != 1) {
            error = "unsafe account file " + display_path.string();
            ::close(fd);
            return false;
        }
        if (name == "settings") {
            // useradd -m may have copied a managed profile. The final avatar
            // wins even if the last line of a custom template lacked a newline.
            if (st.st_size > 0) content.insert(0, 1, '\n');
        } else if (::ftruncate(fd, 0) != 0) {
            error = "cannot reset " + display_path.string() + ": " + std::strerror(errno);
            ::close(fd);
            return false;
        }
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
    const bool complete = written == content.size();
    if (!complete) error = "cannot write " + display_path.string();
    ::close(fd);
    return complete;
}

// Open (or create) a component below an already-open directory without
// following a symlink. A user owns their home, so a pre-existing
// ~/.config/finn symlink must never redirect a root write.
int open_child_dir(int parent_fd, const char* name, const fs::path& display_path,
                   std::string& error) {
    int fd = ::openat(parent_fd, name, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (fd >= 0) return fd;
    if (errno != ENOENT) {
        error = "cannot open " + display_path.string() + ": " + std::strerror(errno);
        return -1;
    }
    if (::mkdirat(parent_fd, name, 0755) != 0 && errno != EEXIST) {
        error = "cannot create " + display_path.string() + ": " + std::strerror(errno);
        return -1;
    }
    fd = ::openat(parent_fd, name, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (fd < 0) {
        error = "cannot open " + display_path.string() + ": " + std::strerror(errno);
    }
    return fd;
}

// useradd -m reuses /home/<user> when it already exists. Record that before the
// account is made, so a failed create never deletes a directory it did not
// create. An unreadable path counts as pre-existing: leaving a home behind is
// recoverable, deleting the wrong one is not.
bool default_home_preexisted(const std::string& username) {
    std::error_code ec;
    const bool exists = fs::exists(fs::path("/home") / username, ec);
    return ec || exists;
}

bool write_home_markers(const std::string& username, const std::string& avatar_color,
                        std::string& error) {
    const struct passwd* pw = ::getpwnam(username.c_str());
    if (pw == nullptr) {
        error = "cannot find " + username + " after useradd";
        return false;
    }
    const fs::path home(pw->pw_dir);
    const fs::path config = home / ".config";
    const fs::path dir = config / "finn";

    const int home_fd = ::open(home.c_str(), O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (home_fd < 0) {
        error = "cannot open " + home.string() + ": " + std::strerror(errno);
        return false;
    }
    const int config_fd = open_child_dir(home_fd, ".config", config, error);
    if (config_fd < 0) {
        ::close(home_fd);
        return false;
    }
    const int dir_fd = open_child_dir(config_fd, "finn", dir, error);
    if (dir_fd < 0) {
        ::close(config_fd);
        ::close(home_fd);
        return false;
    }

    bool ok = true;
    for (const auto& [fd, path] : {std::pair{config_fd, config}, std::pair{dir_fd, dir}}) {
        if (::fchown(fd, pw->pw_uid, pw->pw_gid) != 0) {
            error = "cannot chown " + path.string() + ": " + std::strerror(errno);
            ok = false;
            break;
        }
    }
    if (ok) {
        ok = write_at(dir_fd, "oobe_complete", dir / "oobe_complete", "done\n", pw->pw_uid,
                      pw->pw_gid, error);
    }
    if (ok) {
        ok = write_at(dir_fd, "settings", dir / "settings",
                      "avatar_color=" + avatar_color + "\n", pw->pw_uid, pw->pw_gid, error);
    }
    ::close(dir_fd);
    ::close(config_fd);
    ::close(home_fd);
    return ok;
}

// --------------------------------------------------------------- accounts ---

std::string caller_name() {
    if (const char* sudo_user = std::getenv("SUDO_USER"); sudo_user && *sudo_user) {
        return sudo_user;
    }
    if (const struct passwd* pw = ::getpwuid(::geteuid()); pw != nullptr && pw->pw_name) {
        return pw->pw_name;
    }
    return {};
}

AccountPolicy load_policy() {
    AccountPolicy policy;
    // login.defs is advisory, as in list_accounts: an older host cannot widen
    // the FinnOS local range past the managed range.
    std::string ignored;
    finn::sys::load_login_defs(AccountPaths{}.login_defs, policy, &ignored);
    return policy;
}

AccountList load_accounts(const AccountPolicy& policy) {
    return finn::sys::list_accounts(AccountPaths{}, policy, caller_name());
}

const Account* find_account(const AccountList& list, std::string_view username) {
    for (const Account& account : list.accounts) {
        if (account.username == username) return &account;
    }
    return nullptr;
}

std::string caller_sudo_user() {
    const char* value = std::getenv("SUDO_USER");
    return value ? std::string(value) : std::string();
}

// Check the privileged preconditions for a mutation. Dry runs construct argv
// but change nothing, so they may run unprivileged; they still refuse an
// unreadable account list because UID allocation would be a guess.
int gate_mutation(const AccountList& list, bool dry_run) {
    if (dry_run) {
        if (!list.error.empty()) {
            std::cerr << "finn-accounts: " << list.error << '\n';
            return kUnsafeState;
        }
        return kOk;
    }
    if (::geteuid() != 0) {
        std::cerr << "finn-accounts: account changes must run as root (through sudo)\n";
        return kPermission;
    }
    if (!list.error.empty()) {
        std::cerr << "finn-accounts: " << list.error << '\n';
        return kUnsafeState;
    }
    if (!list.admin_known) {
        std::cerr << "finn-accounts: cannot read group membership; refusing to change "
                     "accounts without a trustworthy admin list\n";
        return kUnsafeState;
    }
    if (!finn::sys::is_admin_caller(::geteuid(), caller_sudo_user(), list)) {
        std::cerr << "finn-accounts: only an enabled administrator may change accounts\n";
        return kPermission;
    }
    return kOk;
}

// Refuse root and any name that is not a human account in the current list.
// Being able to run sudo is not the same as being allowed to touch a service
// account such as git or a system daemon.
bool find_human_target(const AccountList& list, const std::string& username,
                       const Account*& target, std::string& error) {
    if (username.empty()) {
        error = "missing username";
        return false;
    }
    if (username == "root") {
        error = "refusing to change root";
        return false;
    }
    target = find_account(list, username);
    if (target == nullptr) {
        error = "'" + username + "' is not a human account on this machine";
        return false;
    }
    return true;
}

bool guard_current_and_primary(const Account& target, std::string& error) {
    if (target.is_current) {
        error = "refusing to change the account running this command";
        return false;
    }
    if (target.is_primary) {
        error = "refusing to change the primary account";
        return false;
    }
    return true;
}

bool guard_last_admin(const AccountList& list, const Account& target, std::string& error) {
    if (finn::sys::is_last_enabled_admin(list, target.username)) {
        error = "refusing to remove the last enabled administrator";
        return false;
    }
    return true;
}

ProcessResult set_password(const std::string& username, const std::string& password) {
    return run_process({"chpasswd"}, username + ":" + password + "\n");
}

void report_warning(const std::string& warning) {
    if (!warning.empty()) std::cerr << "finn-accounts: warning: " << warning << '\n';
}

// ----------------------------------------------------------------- output ---

void emit_result_row(const std::string& username, const std::string& password, bool ok,
                     const std::string& error) {
    std::cout << tsv(username) << '\t' << tsv(password) << '\t' << (ok ? '1' : '0') << '\t'
              << tsv(error) << '\n';
}

void emit_result_header() { std::cout << kResultHeader << '\n'; }

void emit_dry_run(const std::vector<std::string>& argv) {
    std::cout << "DRY-RUN " << join_argv(argv) << '\n';
}

void emit_list_header() {
    std::cout << "username\tdisplayName\tuid\thomeDir\tisCurrent\tisPrimary\tisAdmin"
                 "\tcustomSudo\tenabled\tenabledKnown\tactiveSession\tisManaged\n";
}

void emit_list_row(const Account& account, bool status_known) {
    const bool enabled_known = status_known && account.enabled_known;
    std::cout << tsv(account.username) << '\t' << tsv(account.full_name) << '\t' << account.uid
              << '\t' << tsv(account.home) << '\t' << bool_text(account.is_current) << '\t'
              << bool_text(account.is_primary) << '\t' << bool_text(account.is_admin) << '\t'
              << bool_text(account.custom_sudo) << '\t' << bool_text(account.enabled) << '\t'
              << bool_text(enabled_known) << '\t' << bool_text(account.active_session) << '\t'
              << bool_text(account.is_managed) << '\n';
}

// ------------------------------------------------------------ arg parsing ---

struct ParsedArgs {
    std::map<std::string, std::string> values;
    std::set<std::string> flags;
    std::string error;
};

bool parse_args(const std::vector<std::string>& args, const std::set<std::string>& value_flags,
                const std::set<std::string>& flag_flags, ParsedArgs& parsed) {
    for (std::size_t i = 1; i < args.size(); ++i) {
        const std::string& arg = args[i];
        if (value_flags.count(arg) != 0) {
            if (i + 1 >= args.size()) {
                parsed.error = arg + " requires a value";
                return false;
            }
            if (parsed.values.count(arg) != 0) {
                parsed.error = "duplicate " + arg;
                return false;
            }
            parsed.values[arg] = args[++i];
            continue;
        }
        if (flag_flags.count(arg) != 0) {
            if (!parsed.flags.insert(arg).second) {
                parsed.error = "duplicate " + arg;
                return false;
            }
            continue;
        }
        parsed.error = "unknown argument '" + arg + "'";
        return false;
    }
    return true;
}

bool require_value(const ParsedArgs& parsed, const std::string& key, std::string& out) {
    const auto it = parsed.values.find(key);
    if (it == parsed.values.end()) return false;
    out = it->second;
    return true;
}

int usage_error(const std::string& message) {
    std::cerr << "finn-accounts: " << message << "\n"
              << "Run 'finn-accounts --help' for the verbs.\n";
    return kUsage;
}

// ------------------------------------------------------------- the verbs ----

int cmd_list(const std::vector<std::string>& args) {
    ParsedArgs parsed;
    if (!parse_args(args, {}, {"--status"}, parsed)) return usage_error(parsed.error);

    const AccountPolicy policy = load_policy();
    const AccountList list = load_accounts(policy);
    if (!list.error.empty()) {
        std::cerr << "finn-accounts: " << list.error << '\n';
        return kFailure;
    }
    // Shadow is readable by root alone. An unprivileged list reports that the
    // status is unknown instead of inventing "enabled".
    const bool status_known =
        parsed.flags.count("--status") != 0 && ::geteuid() == 0;
    emit_list_header();
    for (const Account& account : list.accounts) {
        emit_list_row(account, status_known);
    }
    return kOk;
}

struct PlannedCreate {
    CreateRequest request;
    uid_t uid = 0;
    std::string password;
};

int cmd_create(const std::vector<std::string>& args) {
    ParsedArgs parsed;
    if (!parse_args(args,
                    {"--full-name", "--username", "--password-file", "--role",
                     "--avatar-color"},
                    {"--dry-run"}, parsed)) {
        return usage_error(parsed.error);
    }
    const bool dry_run = parsed.flags.count("--dry-run") != 0;

    std::string full_name;
    std::string username;
    std::string password_file;
    std::string role;
    std::string avatar_color;
    if (!require_value(parsed, "--full-name", full_name) ||
        !require_value(parsed, "--username", username) ||
        !require_value(parsed, "--password-file", password_file) ||
        !require_value(parsed, "--role", role) ||
        !require_value(parsed, "--avatar-color", avatar_color)) {
        return usage_error("create requires --full-name, --username, --password-file, "
                           "--role and --avatar-color");
    }

    const AccountPolicy policy = load_policy();
    const AccountList list = load_accounts(policy);
    const int gate = gate_mutation(list, dry_run);
    if (gate != kOk) return gate;

    // Consume the secret before any field can fail validation, so a rejected
    // request never leaves the password on disk.
    std::string error;
    const auto input_password = take_password_file(password_file, error);
    if (!input_password) {
        std::cerr << "finn-accounts: " << error << '\n';
        return kFailure;
    }

    if (!finn::sys::is_valid_username(username)) {
        std::cerr << "finn-accounts: '" << username
                  << "' is not a valid username (lowercase a-z, 0-9, _ and -, not root)\n";
        return kFailure;
    }
    if (::getpwnam(username.c_str()) != nullptr) {
        std::cerr << "finn-accounts: user '" << username << "' already exists\n";
        return kFailure;
    }
    const std::string normalized_role = lowercase(trim(role));
    if (normalized_role != "admin" && normalized_role != "standard") {
        std::cerr << "finn-accounts: role must be admin or standard\n";
        return kFailure;
    }
    avatar_color = lowercase(trim(avatar_color));
    if (avatar_color.empty()) avatar_color = "blue";
    if (!valid_avatar_color(avatar_color)) {
        std::cerr << "finn-accounts: avatar color must be 1-32 characters of a-z, 0-9, "
                     "_ or -\n";
        return kFailure;
    }

    PlannedCreate planned;
    planned.request.username = username;
    planned.request.full_name = finn::sys::sanitize_full_name(full_name);
    if (planned.request.full_name.empty()) {
        planned.request.full_name = capitalized(username);
    }
    planned.request.is_admin = normalized_role == "admin";
    planned.request.avatar_color = avatar_color;

    const auto uid = finn::sys::next_local_uid(list, policy);
    if (!uid) {
        std::cerr << "finn-accounts: no free local UID in the configured range\n";
        return kFailure;
    }
    planned.uid = *uid;

    std::mt19937_64 rng;
    if (input_password->empty()) {
        if (!seed_rng(rng, error)) {
            std::cerr << "finn-accounts: " << error << '\n';
            return kFailure;
        }
        planned.password = finn::sys::generate_password(rng);
    } else {
        planned.password = *input_password;
    }
    if (!valid_password(planned.password, error)) {
        std::cerr << "finn-accounts: " << error << '\n';
        return kFailure;
    }

    const std::vector<std::string> useradd =
        finn::sys::useradd_argv(planned.request, planned.uid, policy);
    if (dry_run) {
        emit_dry_run(useradd);
        emit_result_header();
        emit_result_row(planned.request.username, planned.password, true, {});
        return kOk;
    }

    if (planned.request.is_admin) {
        std::string warning;
        if (!ensure_wheel_sudoers(AccountPaths{}, warning, error)) {
            std::cerr << "finn-accounts: " << error << '\n';
            return kFailure;
        }
        report_warning(warning);
    }

    const bool home_preexisted = default_home_preexisted(username);
    const ProcessResult added = run_process(useradd, {});
    if (!added.ok()) {
        emit_result_header();
        emit_result_row(planned.request.username, {}, false, process_error(useradd, added));
        return kFailure;
    }

    // Leave the password locked until the home is safe and ready for sign-in.
    if (!write_home_markers(username, avatar_color, error)) {
        run_process(finn::sys::rollback_delete_argv(username, home_preexisted), {});
        emit_result_header();
        emit_result_row(username, {}, false, error);
        return kFailure;
    }
    const ProcessResult password_set = set_password(username, planned.password);
    if (!password_set.ok()) {
        // An account created without its password is unusable; remove it
        // rather than leave a half-made identity behind. Its home goes only
        // when this create made it.
        run_process(finn::sys::rollback_delete_argv(username, home_preexisted), {});
        emit_result_header();
        emit_result_row(username, {}, false,
                        process_error({"chpasswd"}, password_set));
        return kFailure;
    }

    emit_result_header();
    emit_result_row(username, planned.password, true, {});
    return kOk;
}

struct ImportRow {
    std::string full_name;
    std::string username;
    std::string password;
    bool is_admin = false;
    uid_t uid = 0;
    std::string error;
};

std::vector<ImportRow> read_import_rows(std::string_view text) {
    std::vector<ImportRow> rows;
    std::set<std::string> seen;
    std::size_t start = 0;
    while (start <= text.size()) {
        std::size_t end = text.find('\n', start);
        if (end == std::string_view::npos) end = text.size();
        std::string line(text.substr(start, end - start));
        if (!line.empty() && line.back() == '\r') line.pop_back();

        if (line.find_first_not_of(" \t") != std::string::npos) {
            const std::vector<std::string> fields = split_tabs(line);
            ImportRow row;
            if (fields.size() < 3 || fields.size() > 4) {
                row.error =
                    "expected full_name, username, role and optional password separated by tabs";
                if (fields.size() >= 2) row.username = trim(fields[1]);
            } else {
                row.full_name = finn::sys::sanitize_full_name(fields[0]);
                row.username = trim(fields[1]);
                const std::string role = lowercase(trim(fields[2]));
                if (fields.size() == 4) row.password = fields[3];
                if (row.full_name.empty()) row.full_name = capitalized(row.username);
                if (role == "admin") {
                    row.is_admin = true;
                } else if (role != "standard") {
                    row.error = "invalid role '" + fields[2] + "' (use admin or standard)";
                }
                if (row.error.empty() && !finn::sys::is_valid_username(row.username)) {
                    row.error = "invalid username '" + row.username + "'";
                } else if (row.error.empty() && !seen.insert(row.username).second) {
                    row.error = "duplicate username '" + row.username + "' in batch";
                } else if (row.error.empty() &&
                           ::getpwnam(row.username.c_str()) != nullptr) {
                    row.error = "user '" + row.username + "' already exists";
                }
            }
            rows.push_back(std::move(row));
        }

        if (end == text.size()) break;
        start = end + 1;
    }
    return rows;
}

bool import_has_error(const std::vector<ImportRow>& rows) {
    return std::any_of(rows.begin(), rows.end(),
                       [](const ImportRow& row) { return !row.error.empty(); });
}

void emit_import_rows(const std::vector<ImportRow>& rows, bool ok, const std::string& note) {
    emit_result_header();
    for (const ImportRow& row : rows) {
        const std::string error = row.error.empty() ? note : row.error;
        emit_result_row(row.username, ok ? row.password : std::string(), ok && error.empty(),
                        error);
    }
}

int cmd_import(const std::vector<std::string>& args) {
    ParsedArgs parsed;
    if (!parse_args(args, {"--file"}, {"--dry-run"}, parsed)) {
        return usage_error(parsed.error);
    }
    const bool dry_run = parsed.flags.count("--dry-run") != 0;
    std::string file;
    if (!require_value(parsed, "--file", file)) {
        return usage_error("import requires --file");
    }

    const AccountPolicy policy = load_policy();
    const AccountList list = load_accounts(policy);
    const int gate = gate_mutation(list, dry_run);
    if (gate != kOk) return gate;

    const auto text = read_text(file);
    if (!text) {
        std::cerr << "finn-accounts: cannot read " << file << '\n';
        return kFailure;
    }
    std::vector<ImportRow> rows = read_import_rows(*text);
    if (rows.empty()) {
        std::cerr << "finn-accounts: " << file << " contains no account rows\n";
        return kFailure;
    }

    // All-or-nothing validation: no account is created until every row is
    // valid, so a typo in row 7 cannot leave rows 1-6 behind.
    if (import_has_error(rows)) {
        emit_import_rows(rows, false, "not created: batch validation failed");
        return kFailure;
    }

    std::mt19937_64 rng;
    std::string error;
    if (!seed_rng(rng, error)) {
        std::cerr << "finn-accounts: " << error << '\n';
        return kFailure;
    }
    for (ImportRow& row : rows) {
        if (row.password.empty()) row.password = finn::sys::generate_password(rng);
        if (!valid_password(row.password, error)) {
            row.error = error + " for '" + row.username + "'";
        }
    }
    if (import_has_error(rows)) {
        emit_import_rows(rows, false, "not created: batch validation failed");
        return kFailure;
    }

    // Pre-allocate from a copy that is advanced row by row, so two rows in one
    // batch can never receive the same UID.
    std::set<uid_t> used = list.used_uids;
    AccountList planner;
    for (ImportRow& row : rows) {
        planner.used_uids = used;
        const auto uid = finn::sys::next_local_uid(planner, policy);
        if (!uid) {
            row.error = "no free local UID in the configured range";
            continue;
        }
        row.uid = *uid;
        used.insert(*uid);
    }
    if (import_has_error(rows)) {
        emit_import_rows(rows, false, "not created: batch validation failed");
        return kFailure;
    }

    std::vector<std::vector<std::string>> useradd;
    useradd.reserve(rows.size());
    bool any_admin = false;
    for (const ImportRow& row : rows) {
        CreateRequest request;
        request.full_name = row.full_name;
        request.username = row.username;
        request.avatar_color = "blue";
        request.is_admin = row.is_admin;
        useradd.push_back(finn::sys::useradd_argv(request, row.uid, policy));
        any_admin = any_admin || row.is_admin;
    }

    // A dry run changes nothing, so it must not touch sudoers either; it is
    // allowed to run unprivileged.
    if (dry_run) {
        for (const std::vector<std::string>& argv : useradd) emit_dry_run(argv);
        emit_result_header();
        for (const ImportRow& row : rows) emit_result_row(row.username, row.password, true, {});
        return kOk;
    }

    if (any_admin) {
        std::string warning;
        if (!ensure_wheel_sudoers(AccountPaths{}, warning, error)) {
            std::cerr << "finn-accounts: " << error << '\n';
            return kFailure;
        }
        report_warning(warning);
    }

    struct CreatedAccount {
        std::string username;
        bool home_preexisted = false;
    };
    std::vector<CreatedAccount> created;
    std::size_t failed_index = rows.size();
    std::string failure;

    for (std::size_t i = 0; i < rows.size(); ++i) {
        const bool home_preexisted = default_home_preexisted(rows[i].username);
        const ProcessResult added = run_process(useradd[i], {});
        if (!added.ok()) {
            failed_index = i;
            failure = process_error(useradd[i], added);
            break;
        }
        created.push_back({rows[i].username, home_preexisted});
        if (!write_home_markers(rows[i].username, "blue", error)) {
            failed_index = i;
            failure = error;
            break;
        }
        const ProcessResult password_set = set_password(rows[i].username, rows[i].password);
        if (!password_set.ok()) {
            failed_index = i;
            failure = process_error({"chpasswd"}, password_set);
            break;
        }
    }

    if (failed_index != rows.size()) {
        // Remove exactly what this import created, newest first; existing
        // accounts and their homes were never touched.
        std::string rollback_error;
        for (auto it = created.rbegin(); it != created.rend(); ++it) {
            const std::vector<std::string> argv = finn::sys::rollback_delete_argv(
                it->username, it->home_preexisted);
            const ProcessResult removed = run_process(argv, {});
            if (!removed.ok()) {
                rollback_error = process_error(argv, removed);
            }
        }
        emit_result_header();
        for (std::size_t i = 0; i < rows.size(); ++i) {
            if (i < failed_index) {
                emit_result_row(rows[i].username, {}, false,
                                "rolled back after row " +
                                    std::to_string(failed_index + 1) + " failed");
            } else if (i == failed_index) {
                emit_result_row(rows[i].username, {}, false, failure);
            } else {
                emit_result_row(rows[i].username, {}, false, "not attempted");
            }
        }
        if (!rollback_error.empty()) {
            std::cerr << "finn-accounts: rollback failed: " << rollback_error << '\n';
        }
        return kFailure;
    }

    emit_result_header();
    for (const ImportRow& row : rows) emit_result_row(row.username, row.password, true, {});
    return kOk;
}

int cmd_set_role(const std::vector<std::string>& args) {
    ParsedArgs parsed;
    if (!parse_args(args, {"--username", "--role"}, {}, parsed)) {
        return usage_error(parsed.error);
    }
    std::string username;
    std::string role;
    if (!require_value(parsed, "--username", username) ||
        !require_value(parsed, "--role", role)) {
        return usage_error("set-role requires --username and --role");
    }

    const AccountPolicy policy = load_policy();
    const AccountList list = load_accounts(policy);
    const int gate = gate_mutation(list, false);
    if (gate != kOk) return gate;

    const std::string normalized_role = lowercase(trim(role));
    if (normalized_role != "admin" && normalized_role != "standard") {
        return usage_error("role must be admin or standard");
    }
    const bool admin = normalized_role == "admin";

    const Account* target = nullptr;
    std::string error;
    if (!find_human_target(list, username, target, error)) {
        std::cerr << "finn-accounts: " << error << '\n';
        return kFailure;
    }
    if (!guard_current_and_primary(*target, error) ||
        !guard_last_admin(list, *target, error)) {
        std::cerr << "finn-accounts: " << error << '\n';
        return kFailure;
    }
    if (target->custom_sudo) {
        std::cerr << "finn-accounts: " << username
                  << " has a direct sudoers rule; remove it before changing the role\n";
        return kFailure;
    }

    if (admin) {
        std::string warning;
        if (!ensure_wheel_sudoers(AccountPaths{}, warning, error)) {
            std::cerr << "finn-accounts: " << error << '\n';
            return kFailure;
        }
        report_warning(warning);
    }

    const std::vector<std::string> argv =
        finn::sys::usermod_role_argv(username, admin, policy);
    const ProcessResult result = run_process(argv, {});
    if (!result.ok()) {
        std::cerr << "finn-accounts: " << process_error(argv, result) << '\n';
        return kFailure;
    }
    return kOk;
}

int cmd_set_enabled(const std::vector<std::string>& args) {
    ParsedArgs parsed;
    if (!parse_args(args, {"--username", "--enabled"}, {}, parsed)) {
        return usage_error(parsed.error);
    }
    std::string username;
    std::string enabled_text;
    if (!require_value(parsed, "--username", username) ||
        !require_value(parsed, "--enabled", enabled_text)) {
        return usage_error("set-enabled requires --username and --enabled");
    }
    const std::string normalized = lowercase(trim(enabled_text));
    if (normalized != "true" && normalized != "false") {
        return usage_error("--enabled must be true or false");
    }
    const bool enabled = normalized == "true";

    const AccountPolicy policy = load_policy();
    const AccountList list = load_accounts(policy);
    const int gate = gate_mutation(list, false);
    if (gate != kOk) return gate;

    const Account* target = nullptr;
    std::string error;
    if (!find_human_target(list, username, target, error)) {
        std::cerr << "finn-accounts: " << error << '\n';
        return kFailure;
    }
    if (!guard_current_and_primary(*target, error) ||
        !guard_last_admin(list, *target, error)) {
        std::cerr << "finn-accounts: " << error << '\n';
        return kFailure;
    }

    const auto argv = finn::sys::set_enabled_argv(username, enabled);
    const ProcessResult first = run_process(argv.first, {});
    if (!first.ok()) {
        std::cerr << "finn-accounts: " << process_error(argv.first, first) << '\n';
        return kFailure;
    }
    const ProcessResult second = run_process(argv.second, {});
    if (!second.ok()) {
        std::cerr << "finn-accounts: " << process_error(argv.second, second) << '\n';
        return kFailure;
    }
    return kOk;
}

int cmd_passwd(const std::vector<std::string>& args) {
    ParsedArgs parsed;
    if (!parse_args(args, {"--username", "--password-file"}, {"--must-change"}, parsed)) {
        return usage_error(parsed.error);
    }
    std::string username;
    std::string password_file;
    if (!require_value(parsed, "--username", username) ||
        !require_value(parsed, "--password-file", password_file)) {
        return usage_error("passwd requires --username and --password-file");
    }

    const AccountPolicy policy = load_policy();
    const AccountList list = load_accounts(policy);
    const int gate = gate_mutation(list, false);
    if (gate != kOk) return gate;

    // Consume the secret before any target check can refuse, so a rejected
    // reset never leaves the plaintext password on disk.
    std::string error;
    const auto password = take_password_file(password_file, error);
    if (!password) {
        std::cerr << "finn-accounts: " << error << '\n';
        return kFailure;
    }

    const Account* target = nullptr;
    if (!find_human_target(list, username, target, error)) {
        std::cerr << "finn-accounts: " << error << '\n';
        return kFailure;
    }
    if (!finn::sys::may_reset_password(list, username, caller_sudo_user())) {
        std::cerr << "finn-accounts: refusing to reset the primary account's password "
                     "from another login\n";
        return kFailure;
    }
    if (!valid_password(*password, error)) {
        std::cerr << "finn-accounts: " << error << '\n';
        return kFailure;
    }

    const ProcessResult password_set = set_password(username, *password);
    if (!password_set.ok()) {
        std::cerr << "finn-accounts: " << process_error({"chpasswd"}, password_set) << '\n';
        return kFailure;
    }
    if (parsed.flags.count("--must-change") != 0) {
        const ProcessResult forced = run_process({"chage", "-d", "0", username}, {});
        if (!forced.ok()) {
            std::cerr << "finn-accounts: "
                      << process_error({"chage", "-d", "0", username}, forced) << '\n';
            return kFailure;
        }
    }
    return kOk;
}

int cmd_delete(const std::vector<std::string>& args) {
    ParsedArgs parsed;
    if (!parse_args(args, {"--username"}, {"--remove-home", "--force"}, parsed)) {
        return usage_error(parsed.error);
    }
    std::string username;
    if (!require_value(parsed, "--username", username)) {
        return usage_error("delete requires --username");
    }

    const AccountPolicy policy = load_policy();
    const AccountList list = load_accounts(policy);
    const int gate = gate_mutation(list, false);
    if (gate != kOk) return gate;

    const Account* target = nullptr;
    std::string error;
    if (!find_human_target(list, username, target, error)) {
        std::cerr << "finn-accounts: " << error << '\n';
        return kFailure;
    }
    if (!guard_current_and_primary(*target, error) ||
        !guard_last_admin(list, *target, error)) {
        std::cerr << "finn-accounts: " << error << '\n';
        return kFailure;
    }

    const fs::path runtime = fs::path(AccountPaths{}.run_dir) / "user" /
                             std::to_string(target->uid);
    std::error_code ec;
    const bool runtime_exists = fs::exists(runtime, ec);
    if (ec) {
        // A failed check is not proof that no session exists.
        std::cerr << "finn-accounts: cannot inspect " << runtime.string() << ": "
                  << ec.message() << '\n';
        return kFailure;
    }
    if (parsed.flags.count("--force") == 0 && runtime_exists) {
        std::cerr << "finn-accounts: " << username
                  << " has an active session; sign out first or pass --force\n";
        return kFailure;
    }

    const bool remove_home = parsed.flags.count("--remove-home") != 0;
    const std::vector<std::string> argv = finn::sys::delete_argv(username, remove_home);
    const ProcessResult result = run_process(argv, {});
    if (!result.ok()) {
        std::cerr << "finn-accounts: " << process_error(argv, result) << '\n';
        return kFailure;
    }
    return kOk;
}

void print_usage(std::ostream& out) {
    out << "finn-accounts: manage local FinnOS accounts\n"
           "\n"
           "usage:\n"
           "  finn-accounts list [--status]\n"
           "  finn-accounts create --full-name NAME --username USER --password-file PATH\n"
           "                       --role admin|standard --avatar-color COLOR [--dry-run]\n"
           "  finn-accounts import --file PATH [--dry-run]\n"
           "  finn-accounts set-role --username USER --role admin|standard\n"
           "  finn-accounts set-enabled --username USER --enabled true|false\n"
           "  finn-accounts passwd --username USER --password-file PATH [--must-change]\n"
           "  finn-accounts delete --username USER [--remove-home] [--force]\n"
           "\n"
           "list may run unprivileged. --status reports enabled only when run as root;\n"
           "otherwise every account reports enabledKnown=false. Every mutating verb\n"
           "needs root (the controller runs it through sudo) and an enabled admin as\n"
           "the sudo caller. An empty password file makes create and import generate a\n"
           "password. Results are TSV with a header line.\n";
}

}  // namespace

int main(int argc, char** argv) {
    // A child that exits before reading its stdin must not kill the helper.
    std::signal(SIGPIPE, SIG_IGN);
    std::vector<std::string> args;
    for (int i = 1; i < argc; ++i) args.emplace_back(argv[i]);

    if (args.empty()) {
        print_usage(std::cerr);
        return kUsage;
    }
    if (args[0] == "--help" || args[0] == "-h" || args[0] == "help") {
        print_usage(std::cout);
        return kOk;
    }

    int status = kUsage;
    const std::string& verb = args[0];
    if (verb == "list") {
        status = cmd_list(args);
    } else if (verb == "create") {
        status = cmd_create(args);
    } else if (verb == "import") {
        status = cmd_import(args);
    } else if (verb == "set-role") {
        status = cmd_set_role(args);
    } else if (verb == "set-enabled") {
        status = cmd_set_enabled(args);
    } else if (verb == "passwd") {
        status = cmd_passwd(args);
    } else if (verb == "delete") {
        status = cmd_delete(args);
    } else {
        std::cerr << "finn-accounts: unknown verb '" << verb << "'\n";
        print_usage(std::cerr);
        return kUsage;
    }
    std::cout.flush();
    return status;
}
