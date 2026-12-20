// Login policy, socket framing, and boot predicates shared by
// finn-login-auth, the greeter, finn-session, and the settings logout path.
// Pure C++20: no Qt, no PAM headers, and no file or system access, so
// tests/unit builds on a host without either and every rule has one copy.
//
// The greeter and finn-session speak the framing in this file; no other module
// re-implements a header line, a reply line, or an argv plan.

#ifndef FINN_SYSTEM_LOGIN_SESSION_HPP
#define FINN_SYSTEM_LOGIN_SESSION_HPP

#include "common/paths.hpp"
#include "system/accounts.hpp"

#include <sys/types.h>

#include <chrono>
#include <cstddef>
#include <map>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace finn::sys {

struct LoginPaths {
    std::string socket = finn::kLoginSocketPath;
    std::string marker = finn::kLoginMarkerPath;
    std::string logout_request = finn::kLogoutRequestPath;
    std::string oobe_complete = finn::kSystemOobeCompletePath;
    std::string installed = finn::kInstalledPath;
    std::string systemd_dir = finn::kSystemdUnitDir;
    std::string cmdline = "/proc/cmdline";
};
inline constexpr const char* kLoginDropinName = "10-login-user.conf";
inline constexpr const char* kOobeDropinName = "10-oobe-user.conf";

struct LoginUser {
    std::string username;
    uid_t uid = 0;
    gid_t gid = 0;
    std::string home;
    std::string shell;
};

// What the marker claims, and what the system says. A marker with no session
// behind it is a crash, not a login.
struct SessionFacts {
    bool marker = false;
    bool session_unit_active = false;
    bool logind_session = false;
};
enum class MarkerAction { Keep, Clear };
MarkerAction reconcile_marker(const SessionFacts&);
// `loginctl show-user <name> -p State` prints exactly `State=active` once the
// user manager is up; every other answer, including an empty one, means no
// session to keep.
bool logind_state_is_active(std::string_view);
bool session_runtime_ready(const AccountPaths&, uid_t);

std::string dropin_body(const LoginUser&);
std::string marker_body(const LoginUser&);
std::optional<LoginUser> parse_marker(std::string_view);
bool may_start_session(bool oobe_complete, bool login_active);
bool may_start_greeter(bool oobe_complete, bool installed, bool login_active,
                       std::string_view cmdline);
bool peer_is_greeter(uid_t uid, gid_t gid, std::string_view proc_status, gid_t greeter_gid);
bool logout_request_matches(std::string_view content, uid_t file_owner, const LoginUser&);

enum class Verb { List, Auth, Chpass, Power };
struct RequestHeader {
    Verb verb = Verb::List;
    std::string username;
    std::size_t first_bytes = 0, second_bytes = 0;
    std::string power;
};
std::string format_request(const RequestHeader&, std::string_view first, std::string_view second);
bool parse_request_header(std::string_view line, RequestHeader*, std::string* error);

// The wire limits are part of the protocol, not a tuning knob: a header over
// 1024 bytes and a payload over 512 bytes are errors, so a client cannot make
// the service allocate without bound.
inline constexpr std::size_t kMaxHeaderBytes = 1024;
inline constexpr std::size_t kMaxPasswordBytes = 512;

enum class ReadResult { Ok, Closed, TimedOut, TooLong };

// Read the request line one byte at a time so the payload that follows it
// stays in the socket for the exact-length read. The header limit is enforced
// here, while buffering; parse_request_header's own cap only helps a caller
// that already holds an unbounded line.
ReadResult read_header_line(int fd, std::string* out);

// Payload bytes come from the declared length, never from a newline: a
// password may contain one, and only the header's count can delimit it.
ReadResult read_exactly(int fd, std::size_t bytes, std::string* out);

enum class Reply {
    Ok,
    LoggedIn,
    LoggedOut,
    PasswordChanged,
    Count,
    AuthFailed,
    PasswordChangeRequired,
    PasswordChangeNotRequired,
    PasswordTooShort,
    Locked,
    AccountStatusUnknown,
    SessionStartFailed,
    Unavailable,
    ProtocolError,
    // A second AUTH while a login is live. The wire reply is `ERR
    // session-active`; the value lives here so the greeter and the service
    // parse it through the same table.
    SessionActive,
    // The peer is not the greeter. This is a transport refusal, not a login
    // outcome, but it still travels on the reply line.
    PermissionDenied
};
std::string reply_line(Reply, int seconds = 0);
Reply parse_reply(std::string_view line, int* seconds = nullptr);

struct AccountLine {
    std::string username, display_name, avatar;
    uid_t uid = 0;
};
std::string account_line(const Account&, std::string_view avatar);
// What LIST may offer: a human account whose enabled state is known, that is
// enabled, and that has a password to check. An unknown state is a refusal, not
// an entry, and a passwordless account cannot authenticate on this screen.
bool account_offered_to_greeter(const Account&);
std::optional<AccountLine> parse_account_line(std::string_view);

enum class PromptPhase { Auth, Change };
struct Credentials {
    std::string old_password, new_password;
};
// Answers by the prompt text PAM printed, never by its position in a guessed
// sequence; std::nullopt means the conversation must fail.
std::optional<std::string> answer_prompt(PromptPhase, std::string_view prompt,
                                         const Credentials&);

class FailureLimiter {
public:
    int retry_after(std::string_view, std::chrono::steady_clock::time_point) const;
    void note_failure(std::string_view, std::chrono::steady_clock::time_point);
    void note_success(std::string_view);
    void clear();
    // Forgets an entry whose lock has ended and whose last failure is old
    // enough that its escalation no longer means anything. The resident
    // service calls this on its tick; without it a map keyed by a name from
    // the network would grow until the machine is rebooted.
    void prune(std::chrono::steady_clock::time_point now);

private:
    struct Entry {
        int failures = 0;
        std::chrono::steady_clock::time_point until;
        std::chrono::steady_clock::time_point last;
    };
    std::map<std::string, Entry> entries_;
};

// One process per entry, argv only, no shell. The order is the contract:
// both plans clear the compositor's lock state, and the handler replies to the
// greeter before it stops or restarts that unit.
std::vector<std::vector<std::string>> session_start_plan(const LoginUser&);
std::vector<std::vector<std::string>> session_stop_plan(std::string_view username, uid_t uid);
std::vector<std::string> power_argv(std::string_view action);

}  // namespace finn::sys

#endif  // FINN_SYSTEM_LOGIN_SESSION_HPP
