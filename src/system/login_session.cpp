#include "system/login_session.hpp"

#include <algorithm>
#include <cctype>
#include <cerrno>
#include <charconv>
#include <cstdint>
#include <limits>
#include <optional>
#include <string>
#include <string_view>
#include <system_error>
#include <utility>
#include <vector>

#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

namespace finn::sys {
namespace {

constexpr std::size_t kMaxLengthDigits = 3;
constexpr std::size_t kMaxUsernameBytes = 255;

// Five failures lock the account; each further failure doubles the wait.
constexpr int kFailureLimit = 5;
constexpr int kLockSeconds = 30;
constexpr int kMaxLockSeconds = 300;
// An entry stays after its lock ends so the next failure escalates; this is
// how long "the next failure" can be and still count as the same series.
constexpr auto kFailureMemory = std::chrono::hours(1);

std::string_view trimmed(std::string_view text) {
    const std::size_t first = text.find_first_not_of(" \t\r\n");
    if (first == std::string_view::npos) return {};
    const std::size_t last = text.find_last_not_of(" \t\r\n");
    return text.substr(first, last - first + 1);
}

bool all_digits(std::string_view text) {
    if (text.empty()) return false;
    for (const char c : text) {
        if (c < '0' || c > '9') return false;
    }
    return true;
}

// A header token: non-empty, bounded, and free of spaces and control bytes so
// a value cannot end the line early or split the frame.
bool valid_token(std::string_view text, std::size_t max_bytes) {
    if (text.empty() || text.size() > max_bytes) return false;
    for (const char c : text) {
        const auto byte = static_cast<unsigned char>(c);
        if (byte <= 0x20 || byte == 0x7F) return false;
    }
    return true;
}

std::optional<std::size_t> parse_length(std::string_view text) {
    if (text.size() > kMaxLengthDigits || !all_digits(text)) return std::nullopt;
    std::size_t value = 0;
    for (const char c : text) value = value * 10 + static_cast<std::size_t>(c - '0');
    if (value > kMaxPasswordBytes) return std::nullopt;
    return value;
}

std::optional<uid_t> parse_uid(std::string_view text) {
    // uid_t is 32 bits; bound the digit count so the accumulator cannot wrap.
    if (text.empty() || text.size() > 10 || !all_digits(text)) return std::nullopt;
    std::uint64_t value = 0;
    for (const char c : text) value = value * 10 + static_cast<std::uint64_t>(c - '0');
    if (value > std::numeric_limits<uid_t>::max()) return std::nullopt;
    return static_cast<uid_t>(value);
}

std::vector<std::string_view> split_spaces(std::string_view line) {
    std::vector<std::string_view> tokens;
    std::size_t pos = 0;
    for (;;) {
        const std::size_t at = line.find(' ', pos);
        const std::size_t end = at == std::string_view::npos ? line.size() : at;
        tokens.push_back(line.substr(pos, end - pos));
        if (at == std::string_view::npos) break;
        pos = at + 1;
    }
    return tokens;
}

// Splits on a separator and keeps empty fields: a tab-separated row with an
// empty display name is still four fields, not three.
std::vector<std::string_view> split_keeping_empty(std::string_view line, char separator) {
    std::vector<std::string_view> fields;
    std::size_t pos = 0;
    for (;;) {
        const std::size_t at = line.find(separator, pos);
        const std::size_t end = at == std::string_view::npos ? line.size() : at;
        fields.push_back(line.substr(pos, end - pos));
        if (at == std::string_view::npos) break;
        pos = at + 1;
    }
    return fields;
}

bool mentions(std::string_view text, std::string_view word) {
    return text.find(word) != std::string_view::npos;
}

// std::from_chars instead of std::stoull: a group line from /proc is
// attacker-adjacent text and a throw here would end the root service.
bool parse_unsigned(std::string_view text, unsigned long long& value) {
    if (text.empty()) return false;
    const auto result =
        std::from_chars(text.data(), text.data() + text.size(), value);
    return result.ec == std::errc{} && result.ptr == text.data() + text.size();
}

}  // namespace

std::string dropin_body(const LoginUser& user) {
    const std::string uid = std::to_string(user.uid);
    std::string body;
    body.reserve(384);
    // The same shape finn-oobe-apply writes, plus LOGNAME: one generator for
    // OOBE and every login. After=/Wants= are additive on purpose, which is
    // why 10-oobe-user.conf is deleted wherever this file is written.
    body += "[Unit]\n";
    body += "After=user-runtime-dir@" + uid + ".service\n";
    body += "Wants=user-runtime-dir@" + uid + ".service\n";
    body += "\n[Service]\n";
    body += "User=" + user.username + "\n";
    // The numeric gid: a group named after the user may not exist, and the
    // service must run with the account's own primary group.
    body += "Group=" + std::to_string(user.gid) + "\n";
    body += "SupplementaryGroups=finn\n";
    body += "WorkingDirectory=" + user.home + "\n";
    body += "Environment=HOME=" + user.home + "\n";
    body += "Environment=USER=" + user.username + "\n";
    body += "Environment=LOGNAME=" + user.username + "\n";
    body += "Environment=XDG_RUNTIME_DIR=/run/user/" + uid + "\n";
    return body;
}

std::string marker_body(const LoginUser& user) {
    return user.username + "\n" + std::to_string(user.uid) + "\n";
}

std::optional<LoginUser> parse_marker(std::string_view text) {
    // Exactly two non-empty lines and a final newline. A missing newline or a
    // third line is a different file, not a user.
    if (text.empty() || text.back() != '\n') return std::nullopt;
    const std::string_view body = text.substr(0, text.size() - 1);
    const std::size_t newline = body.find('\n');
    if (newline == std::string_view::npos) return std::nullopt;
    const std::string_view name = body.substr(0, newline);
    const std::string_view uid_text = body.substr(newline + 1);
    if (name.empty() || uid_text.empty() || uid_text.find('\n') != std::string_view::npos) {
        return std::nullopt;
    }
    const auto uid = parse_uid(uid_text);
    if (!uid) return std::nullopt;
    LoginUser user;
    user.username = std::string(name);
    user.uid = *uid;
    return user;
}

MarkerAction reconcile_marker(const SessionFacts& facts) {
    // A marker with nothing behind it is a crash. Keeping it would answer
    // ERR session-active to every login forever.
    if (facts.marker && !facts.session_unit_active && !facts.logind_session) {
        return MarkerAction::Clear;
    }
    return MarkerAction::Keep;
}

bool logind_state_is_active(std::string_view text) {
    // Exact after trimming: `State=online` and an empty answer both mean the
    // user manager has no session that could own the display.
    return trimmed(text) == "State=active";
}

bool session_runtime_ready(const AccountPaths& paths, uid_t uid) {
    const auto dir = paths.run_dir + "/user/" + std::to_string(uid);
    const int fd = ::open(dir.c_str(), O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC);
    if (fd < 0) return false;
    struct stat st{};
    const bool ok = ::fstat(fd, &st) == 0 && st.st_uid == uid && (st.st_mode & 0777) == 0700 &&
                    ::fstatat(fd, "bus", &st, AT_SYMLINK_NOFOLLOW) == 0 &&
                    S_ISSOCK(st.st_mode) && st.st_uid == uid;
    ::close(fd);
    return ok;
}

bool may_start_session(bool oobe_complete, bool login_active) {
    return !oobe_complete || login_active;
}

bool may_start_greeter(bool oobe_complete, bool installed, bool login_active,
                       std::string_view cmdline) {
    return oobe_complete && installed && !login_active &&
           !finn::is_live_or_recovery_cmdline(cmdline);
}

bool peer_is_greeter(uid_t uid, gid_t gid, std::string_view proc_status, gid_t greeter_gid) {
    // Root is the VM client and the tooling, never another user's app.
    if (uid == 0) return true;
    if (gid == greeter_gid) return true;

    // Supplementary groups are only visible in /proc/<pid>/status, so the
    // primary gid alone would miss a greeter that swapped its effective group.
    std::size_t pos = 0;
    while (pos < proc_status.size()) {
        const std::size_t end = proc_status.find('\n', pos);
        const std::string_view line =
            proc_status.substr(pos, end == std::string_view::npos ? std::string_view::npos
                                                                 : end - pos);
        if (line.rfind("Groups:", 0) == 0) {
            const std::string_view groups = line.substr(7);
            std::size_t at = 0;
            while (at < groups.size()) {
                while (at < groups.size() &&
                       (groups[at] == ' ' || groups[at] == '\t')) {
                    ++at;
                }
                const std::size_t start = at;
                while (at < groups.size() && groups[at] != ' ' && groups[at] != '\t') ++at;
                const std::string_view token = groups.substr(start, at - start);
                if (token.empty()) continue;
                // A malformed entry is not evidence of membership.
                unsigned long long gid_value = 0;
                if (!parse_unsigned(token, gid_value)) return false;
                if (gid_value == static_cast<unsigned long long>(greeter_gid)) return true;
            }
            return false;
        }
        if (end == std::string_view::npos) break;
        pos = end + 1;
    }
    return false;
}

bool logout_request_matches(std::string_view content, uid_t file_owner, const LoginUser& active) {
    // The state directory is group-writable, so the owner is what stops one
    // account from writing a request that ends another's session.
    return file_owner == active.uid && content == marker_body(active);
}

std::string format_request(const RequestHeader& header, std::string_view first,
                           std::string_view second) {
    // The lengths come from the payload bytes, not the struct: a caller cannot
    // build a frame whose header disagrees with what follows it.
    std::string out;
    switch (header.verb) {
        case Verb::List:
            out = "LIST";
            break;
        case Verb::Auth:
            out = "AUTH " + header.username + " " + std::to_string(first.size());
            break;
        case Verb::Chpass:
            out = "CHPASS " + header.username + " " + std::to_string(first.size()) + " " +
                  std::to_string(second.size());
            break;
        case Verb::Power:
            out = "POWER " + header.power;
            break;
    }
    out.push_back('\n');
    if (header.verb == Verb::Auth || header.verb == Verb::Chpass) out.append(first);
    if (header.verb == Verb::Chpass) out.append(second);
    return out;
}

bool parse_request_header(std::string_view line, RequestHeader* header, std::string* error) {
    if (error) error->clear();
    const auto fail = [error](std::string_view why) {
        if (error) *error = std::string(why);
        return false;
    };
    if (header == nullptr) return fail("no header");
    // The socket line ends with one newline; it is not part of the header.
    while (!line.empty() && (line.back() == '\n' || line.back() == '\r')) line.remove_suffix(1);
    if (line.empty()) return fail("empty header");
    if (line.size() > kMaxHeaderBytes) return fail("header too long");
    for (const char c : line) {
        const auto byte = static_cast<unsigned char>(c);
        if (byte < 0x20 || byte == 0x7F) return fail("control byte in header");
    }

    const auto tokens = split_spaces(line);
    RequestHeader parsed;
    if (tokens[0] == "LIST") {
        if (tokens.size() != 1) return fail("trailing token");
        parsed.verb = Verb::List;
    } else if (tokens[0] == "AUTH") {
        if (tokens.size() != 3) return fail("AUTH needs a user and a length");
        if (!valid_token(tokens[1], kMaxUsernameBytes)) return fail("invalid username");
        const auto bytes = parse_length(tokens[2]);
        if (!bytes) return fail("invalid password length");
        parsed.verb = Verb::Auth;
        parsed.username = std::string(tokens[1]);
        parsed.first_bytes = *bytes;
    } else if (tokens[0] == "CHPASS") {
        if (tokens.size() != 4) return fail("CHPASS needs a user and two lengths");
        if (!valid_token(tokens[1], kMaxUsernameBytes)) return fail("invalid username");
        const auto old_bytes = parse_length(tokens[2]);
        const auto new_bytes = parse_length(tokens[3]);
        if (!old_bytes || !new_bytes) return fail("invalid password length");
        parsed.verb = Verb::Chpass;
        parsed.username = std::string(tokens[1]);
        parsed.first_bytes = *old_bytes;
        parsed.second_bytes = *new_bytes;
    } else if (tokens[0] == "POWER") {
        if (tokens.size() != 2) return fail("POWER needs one action");
        if (tokens[1] != "reboot" && tokens[1] != "poweroff" && tokens[1] != "suspend") {
            return fail("unknown power action");
        }
        parsed.verb = Verb::Power;
        parsed.power = std::string(tokens[1]);
    } else {
        return fail("unknown verb");
    }
    *header = std::move(parsed);
    return true;
}

ReadResult read_header_line(int fd, std::string* out) {
    out->clear();
    char byte = 0;
    while (out->size() < kMaxHeaderBytes) {
        const ssize_t n = ::read(fd, &byte, 1);
        if (n == 1) {
            out->push_back(byte);
            if (byte == '\n') return ReadResult::Ok;
            continue;
        }
        if (n == 0) return ReadResult::Closed;
        if (errno == EINTR) continue;
        if (errno == EAGAIN || errno == EWOULDBLOCK) return ReadResult::TimedOut;
        return ReadResult::Closed;
    }
    return ReadResult::TooLong;
}

ReadResult read_exactly(int fd, std::size_t bytes, std::string* out) {
    out->clear();
    out->reserve(bytes);
    char buffer[512];
    while (out->size() < bytes) {
        const std::size_t want = std::min(sizeof buffer, bytes - out->size());
        const ssize_t n = ::read(fd, buffer, want);
        if (n > 0) {
            out->append(buffer, static_cast<std::size_t>(n));
            continue;
        }
        if (n == 0) return ReadResult::Closed;
        if (errno == EINTR) continue;
        if (errno == EAGAIN || errno == EWOULDBLOCK) return ReadResult::TimedOut;
        return ReadResult::Closed;
    }
    return ReadResult::Ok;
}

std::string reply_line(Reply reply, int seconds) {
    const int count = seconds < 0 ? 0 : seconds;
    switch (reply) {
        case Reply::Ok:
            return "OK\n";
        case Reply::LoggedIn:
            return "OK logged-in\n";
        case Reply::LoggedOut:
            return "OK logged-out\n";
        case Reply::PasswordChanged:
            return "OK password-changed\n";
        case Reply::Count:
            return "OK count=" + std::to_string(count) + "\n";
        case Reply::AuthFailed:
            return "ERR auth-failed\n";
        case Reply::PasswordChangeRequired:
            return "ERR password-change-required\n";
        case Reply::PasswordChangeNotRequired:
            return "ERR password-change-not-required\n";
        case Reply::PasswordTooShort:
            return "ERR password-too-short\n";
        case Reply::Locked:
            return "ERR locked " + std::to_string(count) + "\n";
        case Reply::AccountStatusUnknown:
            return "ERR account-status-unknown\n";
        case Reply::SessionStartFailed:
            return "ERR session-start-failed\n";
        case Reply::Unavailable:
            return "ERR unavailable\n";
        case Reply::ProtocolError:
            return "ERR protocol-error\n";
        case Reply::SessionActive:
            return "ERR session-active\n";
        case Reply::PermissionDenied:
            return "ERR permission-denied\n";
    }
    return "ERR protocol-error\n";
}

Reply parse_reply(std::string_view line, int* seconds) {
    if (seconds) *seconds = 0;
    const std::string_view text = trimmed(line);
    if (text == "OK") return Reply::Ok;
    if (text == "OK logged-in") return Reply::LoggedIn;
    if (text == "OK logged-out") return Reply::LoggedOut;
    if (text == "OK password-changed") return Reply::PasswordChanged;
    if (text == "ERR auth-failed") return Reply::AuthFailed;
    if (text == "ERR password-change-required") return Reply::PasswordChangeRequired;
    if (text == "ERR password-change-not-required") return Reply::PasswordChangeNotRequired;
    if (text == "ERR password-too-short") return Reply::PasswordTooShort;
    if (text == "ERR account-status-unknown") return Reply::AccountStatusUnknown;
    if (text == "ERR session-start-failed") return Reply::SessionStartFailed;
    if (text == "ERR session-active") return Reply::SessionActive;
    if (text == "ERR permission-denied") return Reply::PermissionDenied;
    if (text == "ERR unavailable") return Reply::Unavailable;
    if (text == "ERR protocol-error") return Reply::ProtocolError;

    const auto number_after = [&](std::string_view prefix) -> std::optional<int> {
        if (text.rfind(prefix, 0) != 0) return std::nullopt;
        const std::string_view digits = trimmed(text.substr(prefix.size()));
        unsigned long long value = 0;
        if (!parse_unsigned(digits, value) || value > 999999999) return std::nullopt;
        return static_cast<int>(value);
    };
    if (const auto count = number_after("OK count=")) {
        if (seconds) *seconds = *count;
        return Reply::Count;
    }
    if (const auto wait = number_after("ERR locked ")) {
        if (seconds) *seconds = *wait;
        return Reply::Locked;
    }
    return Reply::ProtocolError;
}

std::string account_line(const Account& account, std::string_view avatar) {
    // sanitize_full_name drops the tab that would split the row, and every
    // other control byte that could end it early.
    return sanitize_full_name(account.username) + "\t" + sanitize_full_name(account.full_name) +
           "\t" + std::to_string(account.uid) + "\t" + sanitize_full_name(avatar) + "\n";
}

bool account_offered_to_greeter(const Account& account) {
    return account.enabled_known && account.enabled && !account.passwordless;
}

std::optional<AccountLine> parse_account_line(std::string_view line) {
    while (!line.empty() && (line.back() == '\n' || line.back() == '\r')) line.remove_suffix(1);
    if (line.empty()) return std::nullopt;
    const auto fields = split_keeping_empty(line, '\t');
    if (fields.size() != 4) return std::nullopt;
    if (!valid_token(fields[0], kMaxUsernameBytes)) return std::nullopt;
    const auto uid = parse_uid(fields[2]);
    if (!uid) return std::nullopt;
    AccountLine row;
    row.username = std::string(fields[0]);
    row.display_name = std::string(fields[1]);
    row.uid = *uid;
    row.avatar = std::string(fields[3]);
    return row;
}

std::optional<std::string> answer_prompt(PromptPhase phase, std::string_view prompt,
                                        const Credentials& credentials) {
    std::string text;
    text.reserve(prompt.size());
    for (const char c : prompt) {
        text.push_back(static_cast<char>(
            std::tolower(static_cast<unsigned char>(c))));
    }
    const std::string_view lower = trimmed(text);
    if (lower.empty()) return std::nullopt;

    if (phase == PromptPhase::Auth) {
        // Anything that does not name a password fails the conversation
        // rather than handing the secret to an unexpected prompt.
        if (mentions(lower, "password")) return credentials.old_password;
        return std::nullopt;
    }

    // "new" first: a prompt that mentions the new password must never receive
    // the old secret, and "retype new password" mentions only "new".
    if (mentions(lower, "new")) return credentials.new_password;
    if (mentions(lower, "current") || mentions(lower, "old") || mentions(lower, "existing") ||
        mentions(lower, "password")) {
        return credentials.old_password;
    }
    return std::nullopt;
}

int FailureLimiter::retry_after(std::string_view key,
                                std::chrono::steady_clock::time_point now) const {
    const auto it = entries_.find(std::string(key));
    if (it == entries_.end()) return 0;
    const auto remaining = it->second.until - now;
    if (remaining <= std::chrono::steady_clock::duration::zero()) return 0;
    // Whole seconds, rounded up: a client counting down shows 1 until the lock
    // is actually over.
    auto whole = std::chrono::duration_cast<std::chrono::seconds>(remaining);
    if (whole < remaining) whole += std::chrono::seconds(1);
    const auto count = whole.count();
    if (count > std::numeric_limits<int>::max()) return std::numeric_limits<int>::max();
    return static_cast<int>(count);
}

void FailureLimiter::note_failure(std::string_view key,
                                  std::chrono::steady_clock::time_point now) {
    Entry& entry = entries_[std::string(key)];
    entry.last = now;
    ++entry.failures;
    if (entry.failures < kFailureLimit) {
        entry.until = now;
        return;
    }
    int wait = kLockSeconds;
    for (int failure = kFailureLimit; failure < entry.failures && wait < kMaxLockSeconds;
         ++failure) {
        wait *= 2;
    }
    if (wait > kMaxLockSeconds) wait = kMaxLockSeconds;
    entry.until = now + std::chrono::seconds(wait);
}

void FailureLimiter::note_success(std::string_view key) {
    entries_.erase(std::string(key));
}

void FailureLimiter::clear() {
    entries_.clear();
}

void FailureLimiter::prune(std::chrono::steady_clock::time_point now) {
    for (auto it = entries_.begin(); it != entries_.end();) {
        // Never while a lock is live: retry_after reads the entry, and the
        // count is what makes the next failure wait longer.
        const bool unlocked = it->second.until <= now;
        const bool stale = now - it->second.last >= kFailureMemory;
        if (unlocked && stale) {
            it = entries_.erase(it);
        } else {
            ++it;
        }
    }
}

std::vector<std::vector<std::string>> session_start_plan(const LoginUser& user) {
    const std::string uid = std::to_string(user.uid);
    // Starting user@ directly can race the previous login's pending stop.
    // The background PAM session tells logind this is a new login first.
    return {
        {finn::kLoginAuthBinPath, "--clear-lock-state"},
        {"systemctl", "daemon-reload"},
        {"systemctl", "restart", "finn-user-runtime", "finn-session"},
        {"systemctl", "is-active", "--quiet", "user@" + uid + ".service"},
        {"systemctl", "restart", "finn-shell", "finn-wallpaper"},
    };
}

std::vector<std::vector<std::string>> session_stop_plan(std::string_view username, uid_t uid) {
    // loginctl takes the name; the uid is accepted so callers can pass the
    // pair they already hold, and the plans stay symmetrical.
    (void)uid;
    return {
        // The shell goes first: it is what would otherwise repaint over a
        // session that is being torn down.
        {"systemctl", "stop", "finn-shell", "finn-wallpaper"},
        // finn-session's cgroup holds every app it launched.
        {"systemctl", "stop", "finn-session"},
        {"loginctl", "terminate-user", std::string(username)},
        {finn::kLoginAuthBinPath, "--clear-lock-state"},
    };
}

std::vector<std::string> power_argv(std::string_view action) {
    if (action == "reboot") return {"systemctl", "reboot"};
    if (action == "poweroff") return {"systemctl", "poweroff"};
    if (action == "suspend") return {"systemctl", "suspend"};
    return {};
}

}  // namespace finn::sys
