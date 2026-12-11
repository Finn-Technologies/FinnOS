// Account model and policy shared by the finn-accounts helper and Settings.
// Pure C++20 with no Qt so the helper and tests/unit build on a host without it.

#ifndef FINN_SYSTEM_ACCOUNTS_HPP
#define FINN_SYSTEM_ACCOUNTS_HPP

#include "common/paths.hpp"

#include <sys/types.h>

#include <cstddef>
#include <optional>
#include <random>
#include <set>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace finn::sys {

struct AccountPaths {
    std::string passwd = "/etc/passwd";
    std::string group = "/etc/group";
    std::string shadow = "/etc/shadow";
    std::string login_defs = "/etc/login.defs";
    std::string primary_user = finn::kPrimaryUserPath;
    std::string sudoers = "/etc/sudoers";
    std::string sudoers_dir = "/etc/sudoers.d";
    std::string run_dir = "/run";
};

struct AccountPolicy {
    uid_t local_uid_min = 1000;
    uid_t local_uid_max = 1999;
    uid_t managed_uid_min = 2000;
    uid_t managed_uid_max = 2999;
    std::vector<std::string> allowed_shells = {"/bin/bash", "/bin/zsh", "/bin/sh"};
    std::vector<std::string> base_groups = {"input", "video", "render", "seat", "finn", "audio"};
    std::string admin_group = "wheel";
    std::string sudo_group = "sudo";
};

struct Account {
    std::string username;
    std::string full_name;
    uid_t uid = 0;
    gid_t gid = 0;
    std::string home;
    std::string shell;
    bool is_admin = false;
    bool is_primary = false;
    bool is_current = false;
    bool is_managed = false;
    bool custom_sudo = false;
    bool enabled = true;
    bool enabled_known = true;
    // True when the shadow entry exists with an empty password field. Such an
    // account has no password to authenticate with, so the greeter must not
    // offer it even though a locked check would call the entry "enabled".
    bool passwordless = false;
    bool active_session = false;
};

struct AccountRow {
    std::string full_name;
    std::string username;
    bool is_admin = false;
    std::string error;
};

// A request to create one account. The helper and the command builders take
// this instead of loose strings so the same sanitizing and group policy apply
// to a single create and to a bulk import.
struct CreateRequest {
    std::string full_name;
    std::string username;
    std::string avatar_color;
    bool is_admin = false;
};

struct AccountList {
    std::vector<Account> accounts;
    std::set<uid_t> used_uids;
    std::string error;
    // False when the group file could not be read. A list built without group
    // membership cannot prove which accounts are admins, so authorization
    // decisions must refuse rather than trust the empty is_admin flags.
    bool admin_known = true;
};

bool load_login_defs(const std::string& path, AccountPolicy& policy, std::string* error);
AccountList list_accounts(const AccountPaths&, const AccountPolicy&, std::string_view current_user);
bool is_valid_username(std::string_view username);
std::string sanitize_full_name(std::string_view name);
std::optional<uid_t> next_local_uid(const AccountList&, const AccountPolicy&);
// Only meaningful when AccountList::admin_known is true. When it is false the
// caller does not know the admin set and must not authorize a delete, demote,
// or disable on the result.
bool is_last_enabled_admin(const AccountList&, std::string_view username);
std::string canonical_wheel_sudoers();
std::string generate_password(std::mt19937_64&, std::size_t length = 20);
std::vector<AccountRow> parse_account_rows(std::string_view text);
bool is_admin_caller(uid_t euid, std::string_view sudo_user, const AccountList&);
// A caller may always reset an ordinary account's password, including their
// own. The primary account is the break-glass identity, so only a session
// running as that account may reset it from another login. Unknown targets are
// refused. This is deliberately not the current/primary guard used for
// demote/disable/delete: self-service password change must keep working.
bool may_reset_password(const AccountList&, std::string_view target,
                        std::string_view sudo_user);

// Command construction for the root helper. Each function returns the argv of
// exactly one process so the caller can fork/execvp it without a shell, and so
// the shape can be tested without forking anything.
//
// useradd -m -u <uid> -c <sanitized full name> -G <groups> -s /bin/bash <user>
std::vector<std::string> useradd_argv(const CreateRequest&, uid_t uid, const AccountPolicy&);
// usermod -G <groups> <user>; the list is replaced, not appended, so demotion
// removes the admin group. Extra local groups are not preserved in v1.
std::vector<std::string> usermod_role_argv(std::string_view username, bool admin,
                                           const AccountPolicy&);
// {usermod -L <user>, chage -E 0 <user>} to disable, the -U/-1 pair to enable.
// Both must run; the helper reports the first failure.
std::pair<std::vector<std::string>, std::vector<std::string>>
set_enabled_argv(std::string_view username, bool enabled);
std::vector<std::string> delete_argv(std::string_view username, bool remove_home);
// `useradd -m` keeps a home directory that already exists. Rolling back such a
// create must not delete what it did not create, so pass whether the home was
// there before useradd ran.
std::vector<std::string> rollback_delete_argv(std::string_view username,
                                              bool home_preexisted);

}  // namespace finn::sys

#endif  // FINN_SYSTEM_ACCOUNTS_HPP
