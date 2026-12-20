#include "system/login_session.hpp"

#include <sys/socket.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <sys/un.h>
#include <unistd.h>

#include <cerrno>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <string>
#include <string_view>
#include <vector>

namespace {

using finn::sys::LoginUser;
using finn::sys::Reply;

#define CHECK(condition)                                                        \
    do {                                                                        \
        if (!(condition)) {                                                     \
            std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__,         \
                         __LINE__, #condition);                                  \
            return false;                                                       \
        }                                                                       \
    } while (false)

bool test_dropin_names_exactly_one_user() {
    LoginUser user{"anna", 1001, 1001, "/home/anna", "/bin/bash"};
    const std::string body = finn::sys::dropin_body(user);
    CHECK(body.find("User=anna\n") != std::string::npos);
    CHECK(body.find("Group=1001\n") != std::string::npos);
    CHECK(body.find("Wants=user-runtime-dir@1001.service\n") != std::string::npos);
    CHECK(body.find("Environment=XDG_RUNTIME_DIR=/run/user/1001\n") != std::string::npos);
    CHECK(body.find("Environment=LOGNAME=anna\n") != std::string::npos);
    CHECK(body.find("SupplementaryGroups=finn\n") != std::string::npos);
    CHECK(body.find("User=finn") == std::string::npos);   // the group, never the user
    return true;
}

bool test_marker_is_two_lines_or_nothing() {
    LoginUser user{"anna", 1001, 1001, "/home/anna", "/bin/bash"};
    const auto parsed = finn::sys::parse_marker(finn::sys::marker_body(user));
    CHECK(parsed && parsed->username == "anna" && parsed->uid == 1001);
    CHECK(!finn::sys::parse_marker("anna\n1001\nroot\n").has_value());
    CHECK(!finn::sys::parse_marker("anna\n1001").has_value());     // no trailing newline
    CHECK(!finn::sys::parse_marker("anna 1001\n").has_value());
    CHECK(!finn::sys::parse_marker("").has_value());
    return true;
}

bool test_marker_rejects_anything_but_a_uid() {
    CHECK(!finn::sys::parse_marker("\n1001\n").has_value());
    CHECK(!finn::sys::parse_marker("anna\n\n").has_value());
    CHECK(!finn::sys::parse_marker("anna\n-1\n").has_value());
    CHECK(!finn::sys::parse_marker("anna\n10x1\n").has_value());
    CHECK(!finn::sys::parse_marker("anna\n99999999999999999999\n").has_value());
    CHECK(!finn::sys::parse_marker("\n").has_value());
    return true;
}

bool test_boot_predicates() {
    CHECK(finn::sys::may_start_session(false, false));            // OOBE pending
    CHECK(!finn::sys::may_start_greeter(false, true, false, "BOOT_IMAGE=/vmlinuz"));
    CHECK(!finn::sys::may_start_session(true, false));           // OOBE done, no login
    CHECK(finn::sys::may_start_greeter(true, true, false, "BOOT_IMAGE=/vmlinuz"));
    CHECK(finn::sys::may_start_session(true, true));             // logged in
    CHECK(!finn::sys::may_start_greeter(true, true, true, "BOOT_IMAGE=/vmlinuz"));
    CHECK(!finn::sys::may_start_greeter(true, true, false, "archisobasedir=arch"));
    CHECK(!finn::sys::may_start_greeter(true, false, false, "BOOT_IMAGE=/vmlinuz"));
    // Recovery and an unreadable marker (installed=false) are not a greeter.
    CHECK(!finn::sys::may_start_greeter(true, true, false, "finn.recovery"));
    return true;
}

bool test_peer_check_covers_supplementary_groups() {
    const gid_t greeter_gid = 968;
    CHECK(finn::sys::peer_is_greeter(970, greeter_gid, "Groups:\t968 100\n", greeter_gid));
    CHECK(finn::sys::peer_is_greeter(970, 970, "Groups:\t970 968\n", greeter_gid));
    CHECK(!finn::sys::peer_is_greeter(1000, 1000, "Groups:\t1000 10\n", greeter_gid));
    CHECK(finn::sys::peer_is_greeter(0, 0, "", greeter_gid));     // root: VM client, tooling
    // A malformed or missing group line never grants access.
    CHECK(!finn::sys::peer_is_greeter(1000, 1000, "", greeter_gid));
    CHECK(!finn::sys::peer_is_greeter(1000, 1000, "Groups:\n", greeter_gid));
    CHECK(!finn::sys::peer_is_greeter(1000, 1000, "Groups:\tabc 968\n", greeter_gid));
    CHECK(!finn::sys::peer_is_greeter(1000, 1000, "GroupsOther:\t968\n", greeter_gid));
    // A group id too large for the parse is not a match, and must not throw.
    CHECK(!finn::sys::peer_is_greeter(1000, 1000, "Groups:\t99999999999999999999\n", greeter_gid));
    return true;
}

bool test_framing_rows_and_prompts() {
    finn::sys::RequestHeader header;
    CHECK(finn::sys::format_request({finn::sys::Verb::Auth, "anna", 9, 0, ""},
                                    "pa\nssword", "") == "AUTH anna 9\npa\nssword");
    CHECK(finn::sys::parse_request_header("AUTH anna 9", &header, nullptr));
    CHECK(header.verb == finn::sys::Verb::Auth && header.first_bytes == 9);
    CHECK(!finn::sys::parse_request_header("AUTH anna", &header, nullptr));
    CHECK(!finn::sys::parse_request_header("AUTH anna 99999", &header, nullptr));
    CHECK(!finn::sys::parse_request_header("HELLO", &header, nullptr));
    finn::sys::Account account;
    account.username = "anna"; account.full_name = "Anna\tRoot"; account.uid = 1001;
    CHECK(finn::sys::account_line(account, "blue") == "anna\tAnnaRoot\t1001\tblue\n");
    CHECK(!finn::sys::parse_account_line("anna\tAnna\tnotauid\tblue").has_value());
    int seconds = 0;
    CHECK(finn::sys::parse_reply("ERR locked 30\n", &seconds) == Reply::Locked);
    CHECK(seconds == 30);
    // The PAM plan answers the prompt text a stack actually prints, and fails
    // the conversation on anything it does not recognise.
    finn::sys::Credentials cred{"old-secret", "new-secret"};
    CHECK(finn::sys::answer_prompt(finn::sys::PromptPhase::Auth, "Password: ", cred) == "old-secret");
    CHECK(!finn::sys::answer_prompt(finn::sys::PromptPhase::Auth, "Login: ", cred).has_value());
    CHECK(finn::sys::answer_prompt(finn::sys::PromptPhase::Change, "New password: ", cred) == "new-secret");
    CHECK(finn::sys::answer_prompt(finn::sys::PromptPhase::Change, "Retype new password: ", cred) == "new-secret");
    CHECK(finn::sys::answer_prompt(finn::sys::PromptPhase::Change, "(current) UNIX password: ", cred) == "old-secret");
    CHECK(!finn::sys::answer_prompt(finn::sys::PromptPhase::Change, "Verification code: ", cred).has_value());
    return true;
}

bool test_plans_clear_the_lock_and_leave_the_greeter_to_the_handler() {
    const std::string helper = finn::kLoginAuthBinPath;
    const auto start = finn::sys::session_start_plan(
        LoginUser{"anna", 1001, 1001, "/home/anna", "/bin/bash"});
    CHECK((start.front() == std::vector<std::string>{helper, "--clear-lock-state"}));
    CHECK(start.size() == 5);
    CHECK((start[1] == std::vector<std::string>{"systemctl", "daemon-reload"}));
    CHECK((start[2] == std::vector<std::string>{"systemctl", "restart",
                                                "finn-user-runtime", "finn-session"}));
    CHECK((start[3] == std::vector<std::string>{"systemctl", "is-active", "--quiet",
                                                "user@1001.service"}));
    // The handler replies before it stops the greeter, so the stop is not in the plan.
    CHECK((start.back() == std::vector<std::string>{"systemctl", "restart",
                                                   "finn-shell", "finn-wallpaper"}));
    const auto stop = finn::sys::session_stop_plan("anna", 1001);
    CHECK((stop[2] == std::vector<std::string>{"loginctl", "terminate-user", "anna"}));
    CHECK((stop.back() == std::vector<std::string>{helper, "--clear-lock-state"}));
    return true;
}

bool test_runtime_requires_private_directory_and_owned_bus() {
    using finn::sys::session_runtime_ready;
    char name[] = "/tmp/finn-login-XXXXXX";
    CHECK(::mkdtemp(name));
    struct Cleanup {
        std::filesystem::path path;
        ~Cleanup() { std::filesystem::remove_all(path); }
    } cleanup{name};
    finn::sys::AccountPaths paths;
    paths.run_dir = name;
    const uid_t uid = ::getuid();
    const auto dir = paths.run_dir + "/user/" + std::to_string(uid);
    const auto bus = dir + "/bus";
    CHECK(!session_runtime_ready(paths, uid));
    CHECK(std::filesystem::create_directories(dir));
    CHECK(::chmod(dir.c_str(), 0700) == 0);
    CHECK(!session_runtime_ready(paths, uid));
    sockaddr_un address{};
    address.sun_family = AF_UNIX;
    CHECK(bus.size() < sizeof(address.sun_path));
    std::snprintf(address.sun_path, sizeof(address.sun_path), "%s", bus.c_str());
    const int fd = ::socket(AF_UNIX, SOCK_STREAM, 0);
    CHECK(fd >= 0 && ::bind(fd, reinterpret_cast<sockaddr*>(&address), sizeof(address)) == 0);
    CHECK(session_runtime_ready(paths, uid));
    CHECK(::chmod(dir.c_str(), 0755) == 0);
    CHECK(!session_runtime_ready(paths, uid));
    CHECK(::chmod(dir.c_str(), 0700) == 0);
    std::filesystem::rename(bus, dir + "/other");
    std::filesystem::create_symlink("other", bus);
    CHECK(!session_runtime_ready(paths, uid));
    std::filesystem::rename(dir, dir + "-old");
    std::filesystem::rename(dir + "-old/other", dir + "-old/bus");
    std::filesystem::create_directory_symlink(dir + "-old", dir);
    CHECK(!session_runtime_ready(paths, uid));
    ::close(fd);
    return true;
}

bool test_reconcile_marker() {
    using finn::sys::MarkerAction;
    CHECK(finn::sys::reconcile_marker({true, false, false}) == MarkerAction::Clear);
    CHECK(finn::sys::reconcile_marker({true, true, false}) == MarkerAction::Keep);
    CHECK(finn::sys::reconcile_marker({true, false, true}) == MarkerAction::Keep);
    CHECK(finn::sys::reconcile_marker({false, false, false}) == MarkerAction::Keep);
    return true;
}

bool test_reconcile_sees_a_live_session() {
    // `loginctl show-user anna -p State` prints State=active once the user
    // manager is up; anything else is not a session.
    CHECK(finn::sys::logind_state_is_active("State=active\n"));
    CHECK(finn::sys::logind_state_is_active("  State=active  "));
    CHECK(!finn::sys::logind_state_is_active("State=online\n"));
    CHECK(!finn::sys::logind_state_is_active("State=active\nState=online\n"));
    CHECK(!finn::sys::logind_state_is_active("state=active\n"));
    CHECK(!finn::sys::logind_state_is_active(""));
    return true;
}

bool test_failure_limiter() {
    using clock = std::chrono::steady_clock;
    finn::sys::FailureLimiter limiter;
    const clock::time_point t0 = clock::time_point{} + std::chrono::seconds(1000);
    // Four failures are allowed; the fifth locks for 30 s.
    for (int i = 0; i < 4; ++i) {
        limiter.note_failure("anna", t0);
        CHECK(limiter.retry_after("anna", t0) == 0);
    }
    limiter.note_failure("anna", t0);
    CHECK(limiter.retry_after("anna", t0) == 30);
    CHECK(limiter.retry_after("anna", t0 + std::chrono::seconds(29)) == 1);
    CHECK(limiter.retry_after("anna", t0 + std::chrono::seconds(30)) == 0);
    // The lock expired, but the next failure doubles the wait.
    limiter.note_failure("anna", t0 + std::chrono::seconds(30));
    CHECK(limiter.retry_after("anna", t0 + std::chrono::seconds(30)) == 60);
    // Repeated failures cap at 300 s.
    for (int i = 0; i < 10; ++i) limiter.note_failure("anna", t0 + std::chrono::seconds(30));
    CHECK(limiter.retry_after("anna", t0 + std::chrono::seconds(30)) == 300);
    // Another account is unaffected and a success clears only its own entry.
    CHECK(limiter.retry_after("bob", t0) == 0);
    limiter.note_failure("bob", t0);
    CHECK(limiter.retry_after("bob", t0) == 0);
    limiter.note_success("bob");
    limiter.note_failure("bob", t0);
    CHECK(limiter.retry_after("bob", t0) == 0);
    limiter.clear();
    CHECK(limiter.retry_after("anna", t0) == 0);
    return true;
}

bool test_failure_limiter_forgets_only_stale_entries() {
    using clock = std::chrono::steady_clock;
    finn::sys::FailureLimiter limiter;
    const clock::time_point t0 = clock::time_point{} + std::chrono::seconds(1000);
    for (int i = 0; i < 5; ++i) limiter.note_failure("anna", t0);
    CHECK(limiter.retry_after("anna", t0) == 30);
    // The lock ends after 30 s, but the count stays so the next failure
    // escalates. Pruning during that hour must not reset a live series.
    limiter.prune(t0 + std::chrono::minutes(10));
    limiter.note_failure("anna", t0 + std::chrono::minutes(10));
    CHECK(limiter.retry_after("anna", t0 + std::chrono::minutes(10)) == 60);
    // An hour after the last failure the entry is gone, so the next failure
    // starts a fresh series and the map cannot grow forever.
    limiter.prune(t0 + std::chrono::minutes(70));
    for (int i = 0; i < 4; ++i) limiter.note_failure("anna", t0 + std::chrono::minutes(70));
    CHECK(limiter.retry_after("anna", t0 + std::chrono::minutes(70)) == 0);
    return true;
}

bool test_logout_request_is_owner_checked() {
    LoginUser user{"anna", 1001, 1001, "/home/anna", "/bin/bash"};
    CHECK(finn::sys::logout_request_matches(finn::sys::marker_body(user), user.uid, user));
    // The state directory is group-writable: the owner is what stops another
    // account from writing a request that ends someone else's session.
    CHECK(!finn::sys::logout_request_matches(finn::sys::marker_body(user), 1002, user));
    CHECK(!finn::sys::logout_request_matches("bob\n1002\n", 1002, user));
    CHECK(!finn::sys::logout_request_matches("", 0, LoginUser{}));
    return true;
}

bool test_framing_round_trips() {
    // LIST carries no argument, CHPASS carries two payloads, POWER one action.
    const auto list = finn::sys::format_request({finn::sys::Verb::List, "", 0, 0, ""}, "", "");
    CHECK(list == "LIST\n");
    finn::sys::RequestHeader header;
    CHECK(finn::sys::parse_request_header("LIST", &header, nullptr));
    CHECK(header.verb == finn::sys::Verb::List);

    const std::string chpass = finn::sys::format_request(
        {finn::sys::Verb::Chpass, "anna", 10, 10, ""}, "old-secret", "new-secret");
    CHECK(chpass == "CHPASS anna 10 10\nold-secretnew-secret");
    const std::string chpass_header = chpass.substr(0, chpass.find('\n'));
    CHECK(finn::sys::parse_request_header(chpass_header, &header, nullptr));
    CHECK(header.verb == finn::sys::Verb::Chpass);
    CHECK(header.first_bytes == 10 && header.second_bytes == 10);

    CHECK(finn::sys::format_request({finn::sys::Verb::Power, "", 0, 0, "reboot"}, "", "") ==
          "POWER reboot\n");
    CHECK(finn::sys::parse_request_header("POWER poweroff", &header, nullptr));
    CHECK(header.verb == finn::sys::Verb::Power && header.power == "poweroff");

    std::string error;
    CHECK(!finn::sys::parse_request_header("POWER format", &header, &error));
    CHECK(!error.empty());
    CHECK(!finn::sys::parse_request_header("AUTH anna 9 extra", &header, &error));
    CHECK(!finn::sys::parse_request_header("AUTH anna 513", &header, &error));
    CHECK(!finn::sys::parse_request_header("AUTH anna 1234", &header, &error));
    CHECK(!finn::sys::parse_request_header("AUTH  anna 9", &header, &error));
    CHECK(!finn::sys::parse_request_header("AUTH anna -9", &header, &error));
    CHECK(!finn::sys::parse_request_header("AUTH anna\n9", &header, &error));
    CHECK(!finn::sys::parse_request_header("LIST extra", &header, &error));
    CHECK(!finn::sys::parse_request_header(std::string(1025, 'x'), &header, &error));
    return true;
}

// A pair of connected stream sockets: the readers take an fd, so the tests
// need a real transport rather than a buffer, and closing the writer end is
// how a client disappearing is simulated.
class SocketPair {
public:
    SocketPair() {
        int type = SOCK_STREAM;
#ifdef SOCK_CLOEXEC
        type |= SOCK_CLOEXEC;
#endif
        if (::socketpair(AF_UNIX, type, 0, fds_) != 0) {
            fds_[0] = -1;
            fds_[1] = -1;
        }
    }
    ~SocketPair() {
        for (const int fd : fds_) {
            if (fd >= 0) ::close(fd);
        }
    }
    SocketPair(const SocketPair&) = delete;
    SocketPair& operator=(const SocketPair&) = delete;

    int writer() const { return fds_[0]; }
    int reader() const { return fds_[1]; }
    bool valid() const { return fds_[0] >= 0 && fds_[1] >= 0; }
    void close_writer() {
        if (fds_[0] >= 0) ::close(fds_[0]);
        fds_[0] = -1;
    }

private:
    int fds_[2] = {-1, -1};
};

bool write_all(int fd, std::string_view text) {
    std::size_t sent = 0;
    while (sent < text.size()) {
        const ssize_t n = ::write(fd, text.data() + sent, text.size() - sent);
        if (n > 0) {
            sent += static_cast<std::size_t>(n);
            continue;
        }
        if (n < 0 && errno == EINTR) continue;
        return false;
    }
    return true;
}

bool test_header_reader_caps_a_line_without_a_newline() {
    SocketPair pair;
    CHECK(pair.valid());
    const std::string flood(2048, 'x');  // no newline anywhere
    CHECK(write_all(pair.writer(), flood));
    std::string line;
    CHECK(finn::sys::read_header_line(pair.reader(), &line) ==
          finn::sys::ReadResult::TooLong);
    // The reader stops buffering at the wire limit instead of taking the flood.
    CHECK(line.size() == finn::sys::kMaxHeaderBytes);
    // Everything past the cap is still in the socket.
    std::string rest;
    CHECK(finn::sys::read_exactly(pair.reader(),
                                  flood.size() - finn::sys::kMaxHeaderBytes, &rest) ==
          finn::sys::ReadResult::Ok);
    CHECK(rest == flood.substr(finn::sys::kMaxHeaderBytes));
    return true;
}

bool test_exactly_reader_stops_at_the_declared_length() {
    SocketPair pair;
    CHECK(pair.valid());
    CHECK(write_all(pair.writer(), "AUTH anna 6\nsecretEXTRA"));
    std::string header;
    CHECK(finn::sys::read_header_line(pair.reader(), &header) ==
          finn::sys::ReadResult::Ok);
    CHECK(header == "AUTH anna 6\n");
    std::string payload;
    CHECK(finn::sys::read_exactly(pair.reader(), 6, &payload) ==
          finn::sys::ReadResult::Ok);
    CHECK(payload == "secret");
    // A declared length shorter than the bytes sent must leave the remainder in
    // the socket for the next frame, not consume it.
    std::string rest;
    CHECK(finn::sys::read_exactly(pair.reader(), 5, &rest) ==
          finn::sys::ReadResult::Ok);
    CHECK(rest == "EXTRA");
    return true;
}

bool test_exactly_reader_keeps_a_newline_in_the_payload() {
    SocketPair pair;
    CHECK(pair.valid());
    CHECK(write_all(pair.writer(), "pa\nssword"));
    std::string payload;
    CHECK(finn::sys::read_exactly(pair.reader(), 9, &payload) ==
          finn::sys::ReadResult::Ok);
    // The newline is payload; only the header's count delimits a password.
    CHECK(payload == "pa\nssword");
    return true;
}

bool test_readers_report_a_closed_peer() {
    SocketPair pair;
    CHECK(pair.valid());
    pair.close_writer();
    std::string line;
    CHECK(finn::sys::read_header_line(pair.reader(), &line) ==
          finn::sys::ReadResult::Closed);
    CHECK(line.empty());
    std::string payload;
    CHECK(finn::sys::read_exactly(pair.reader(), 4, &payload) ==
          finn::sys::ReadResult::Closed);
    CHECK(payload.empty());
    return true;
}

bool test_readers_report_an_expired_read() {
    SocketPair pair;
    CHECK(pair.valid());
    // The service bounds every client with SO_RCVTIMEO; a read past it must be
    // TimedOut, not Closed, so the handler answers a protocol error.
    timeval timeout{};
    timeout.tv_usec = 200 * 1000;
    CHECK(::setsockopt(pair.reader(), SOL_SOCKET, SO_RCVTIMEO, &timeout,
                       sizeof timeout) == 0);
    std::string line;
    CHECK(finn::sys::read_header_line(pair.reader(), &line) ==
          finn::sys::ReadResult::TimedOut);
    std::string payload;
    CHECK(finn::sys::read_exactly(pair.reader(), 4, &payload) ==
          finn::sys::ReadResult::TimedOut);
    return true;
}

bool test_account_rows() {
    finn::sys::AccountLine row{"anna", "Anna Root", "blue", 1001};
    finn::sys::Account account;
    account.username = "anna"; account.full_name = "Anna Root"; account.uid = 1001;
    CHECK(finn::sys::account_line(account, "blue") == "anna\tAnna Root\t1001\tblue\n");
    const auto parsed = finn::sys::parse_account_line("anna\tAnna Root\t1001\tblue\n");
    CHECK(parsed && parsed->username == row.username);
    CHECK(parsed && parsed->display_name == row.display_name);
    CHECK(parsed && parsed->uid == row.uid);
    CHECK(parsed && parsed->avatar == row.avatar);
    // Three fields and five fields are different files, not accounts.
    CHECK(!finn::sys::parse_account_line("anna\tAnna\t1001").has_value());
    CHECK(!finn::sys::parse_account_line("anna\tAnna\t1001\tblue\textra").has_value());
    CHECK(!finn::sys::parse_account_line("").has_value());
    // A blank line is not a row either.
    CHECK(!finn::sys::parse_account_line("\t\t\t\n").has_value());
    return true;
}

bool test_account_offer_policy() {
    finn::sys::Account account;
    account.username = "anna";
    account.enabled_known = true;
    account.enabled = true;
    CHECK(finn::sys::account_offered_to_greeter(account));

    finn::sys::Account disabled = account;
    disabled.enabled = false;                       // disabled or expired
    CHECK(!finn::sys::account_offered_to_greeter(disabled));

    finn::sys::Account passwordless = account;
    passwordless.passwordless = true;
    CHECK(!finn::sys::account_offered_to_greeter(passwordless));

    finn::sys::Account unknown = account;
    unknown.enabled_known = false;
    CHECK(!finn::sys::account_offered_to_greeter(unknown));
    return true;
}

bool test_replies_round_trip() {
    const Reply all[] = {
        Reply::Ok,           Reply::LoggedIn,        Reply::LoggedOut,
        Reply::PasswordChanged, Reply::Count,       Reply::AuthFailed,
        Reply::PasswordChangeRequired, Reply::PasswordChangeNotRequired,
        Reply::PasswordTooShort, Reply::Locked,     Reply::AccountStatusUnknown,
        Reply::SessionStartFailed, Reply::Unavailable, Reply::ProtocolError,
        Reply::SessionActive, Reply::PermissionDenied};
    for (const Reply reply : all) {
        const int seconds = reply == Reply::Locked || reply == Reply::Count ? 7 : 0;
        const std::string line = finn::sys::reply_line(reply, seconds);
        int parsed_seconds = 0;
        CHECK(finn::sys::parse_reply(line, &parsed_seconds) == reply);
        CHECK(parsed_seconds == seconds);
        CHECK(!line.empty() && line.back() == '\n');
    }
    CHECK(finn::sys::reply_line(Reply::Locked, 30) == "ERR locked 30\n");
    CHECK(finn::sys::reply_line(Reply::Count, 3) == "OK count=3\n");
    // An unknown line is a protocol error, never a silent success.
    CHECK(finn::sys::parse_reply("OK maybe") == Reply::ProtocolError);
    CHECK(finn::sys::parse_reply("ERR") == Reply::ProtocolError);
    CHECK(finn::sys::parse_reply("ERR locked\n") == Reply::ProtocolError);
    return true;
}

bool test_power_argv_is_argv_only() {
    CHECK((finn::sys::power_argv("reboot") ==
           std::vector<std::string>{"systemctl", "reboot"}));
    CHECK((finn::sys::power_argv("poweroff") ==
           std::vector<std::string>{"systemctl", "poweroff"}));
    CHECK((finn::sys::power_argv("suspend") ==
           std::vector<std::string>{"systemctl", "suspend"}));
    CHECK(finn::sys::power_argv("reboot; rm -rf /").empty());
    CHECK(finn::sys::power_argv("").empty());
    return true;
}

}  // namespace

int main() {
    if (!test_dropin_names_exactly_one_user()) return 1;
    if (!test_marker_is_two_lines_or_nothing()) return 1;
    if (!test_marker_rejects_anything_but_a_uid()) return 1;
    if (!test_boot_predicates()) return 1;
    if (!test_peer_check_covers_supplementary_groups()) return 1;
    if (!test_framing_rows_and_prompts()) return 1;
    if (!test_plans_clear_the_lock_and_leave_the_greeter_to_the_handler()) return 1;
    if (!test_runtime_requires_private_directory_and_owned_bus()) return 1;
    if (!test_reconcile_marker()) return 1;
    if (!test_reconcile_sees_a_live_session()) return 1;
    if (!test_failure_limiter()) return 1;
    if (!test_failure_limiter_forgets_only_stale_entries()) return 1;
    if (!test_logout_request_is_owner_checked()) return 1;
    if (!test_framing_round_trips()) return 1;
    if (!test_header_reader_caps_a_line_without_a_newline()) return 1;
    if (!test_exactly_reader_stops_at_the_declared_length()) return 1;
    if (!test_exactly_reader_keeps_a_newline_in_the_payload()) return 1;
    if (!test_readers_report_a_closed_peer()) return 1;
    if (!test_readers_report_an_expired_read()) return 1;
    if (!test_account_rows()) return 1;
    if (!test_account_offer_policy()) return 1;
    if (!test_replies_round_trip()) return 1;
    if (!test_power_argv_is_argv_only()) return 1;
    std::puts("login_session: all tests passed");
    return 0;
}
