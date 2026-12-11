// Host-only tests for the lock-screen command shape
// (src/shell/core/unlock_command.hpp). No Qt, no display, no PAM helper.

#include "shell/core/unlock_command.hpp"

#include <cstdio>
#include <string>
#include <vector>

namespace {

#define CHECK(cond)                                                        \
    do {                                                                   \
        if (!(cond)) {                                                     \
            std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__,    \
                         __LINE__, #cond);                                 \
            return false;                                                  \
        }                                                                  \
    } while (false)

using finn::shell::unlock_command;

bool test_argv_names_the_session_user_and_helper() {
    const auto command = unlock_command("anna", "correct horse", "/usr/bin/unix_chkpwd");
    CHECK(command.argv ==
          (std::vector<std::string>{"/usr/bin/unix_chkpwd", "anna", "nullok"}));
    return true;
}

bool test_password_is_a_nul_terminated_payload_not_an_argument() {
    const std::string password = "correct horse";
    const auto command = unlock_command("anna", password, "/usr/bin/unix_chkpwd");
    CHECK(command.payload == std::string("correct horse\0", password.size() + 1));
    for (const std::string& argument : command.argv) {
        CHECK(argument.find(password) == std::string::npos);
        CHECK(argument.find("correct") == std::string::npos);
    }
    return true;
}

bool test_helper_path_is_whatever_the_caller_resolved() {
    // Some distributions keep unix_chkpwd in /sbin; the command must use the
    // path that was probed, not a hard-coded one.
    const auto command = unlock_command("oskar", "pw", "/sbin/unix_chkpwd");
    CHECK(command.argv.front() == "/sbin/unix_chkpwd");
    return true;
}

}  // namespace

int main() {
    if (!test_argv_names_the_session_user_and_helper()) return 1;
    if (!test_password_is_a_nul_terminated_payload_not_an_argument()) return 1;
    if (!test_helper_path_is_whatever_the_caller_resolved()) return 1;
    std::puts("unlock_command: all tests passed");
    return 0;
}
