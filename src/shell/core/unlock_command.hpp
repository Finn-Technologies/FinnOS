// The shape of the lock-screen check, kept pure so it can be tested without a
// display or a running PAM helper.
//
// unix_chkpwd reads the password from stdin for the user it is invoked with.
// The password must never be an argument, an environment variable, or a log
// line, so the caller writes `payload` to the child's stdin and closes it.

#ifndef FINN_SHELL_CORE_UNLOCK_COMMAND_HPP
#define FINN_SHELL_CORE_UNLOCK_COMMAND_HPP

#include <string>
#include <string_view>
#include <vector>

namespace finn::shell {

struct UnlockCommand {
    std::vector<std::string> argv;
    std::string payload;
};

// `chkpwd_path` is resolved by the caller: unix_chkpwd lives in /usr/bin on
// some distributions and /sbin on others. `user` is the session owner, not a
// selected account. attemptUnlock refuses an empty password before calling
// this, so the password reaches unix_chkpwd as a NUL-terminated pipe payload.
inline UnlockCommand unlock_command(std::string_view user, std::string_view password,
                                    std::string_view chkpwd_path) {
    UnlockCommand command;
    command.argv = {std::string(chkpwd_path), std::string(user), "nullok"};
    command.payload.assign(password);
    command.payload.push_back('\0');
    return command;
}

}  // namespace finn::shell

#endif  // FINN_SHELL_CORE_UNLOCK_COMMAND_HPP
