#include "system/accounts.hpp"

#include <algorithm>
#include <cstdint>
#include <cstdio>
#include <filesystem>
#include <fstream>
#include <initializer_list>
#include <random>
#include <string>
#include <string_view>
#include <unistd.h>
#include <vector>

namespace {

namespace fs = std::filesystem;
using finn::sys::Account;
using finn::sys::AccountList;
using finn::sys::AccountPaths;
using finn::sys::AccountPolicy;

#define CHECK(condition)                                                        \
    do {                                                                        \
        if (!(condition)) {                                                     \
            std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__,         \
                         __LINE__, #condition);                                  \
            return false;                                                       \
        }                                                                       \
    } while (false)

class TempDir {
public:
    TempDir() {
        path_ = fs::temp_directory_path() /
                ("finn-accounts-test-" + std::to_string(::getpid()));
        std::error_code ignored;
        fs::remove_all(path_, ignored);
        fs::create_directories(path_);
    }
    ~TempDir() {
        std::error_code ignored;
        fs::remove_all(path_, ignored);
    }
    TempDir(const TempDir&) = delete;
    TempDir& operator=(const TempDir&) = delete;
    const fs::path& path() const { return path_; }

private:
    fs::path path_;
};

void write_text(const fs::path& path, std::string_view text) {
    std::ofstream out(path, std::ios::binary | std::ios::trunc);
    out << text;
}

void write_fixture(const fs::path& dir) {
    fs::create_directories(dir / "sudoers.d");
    fs::create_directories(dir / "run");

    write_text(dir / "passwd",
               "finn:x:1000:1000:Finn Bootstrap:/home/finn:/bin/bash\n"
               "oskar:x:1001:1001:Oskar Häßler:/home/oskar:/bin/bash\n"
               "anna:x:1002:1002:Anna:/home/anna:/bin/bash\n"
               "bob:x:1003:1003:Bob:/home/bob:/bin/zsh\n"
               "git:x:965:965:git daemon user:/:/usr/bin/git-shell\n"
               "nobody:x:65534:65534:nobody:/:/usr/sbin/nologin\n"
               "carol:x:1004:1004:Carol:/home/carol:/usr/bin/nologin\n"
               "dave:x:1005:1005:Dave:/:/bin/bash\n"
               "zsh:x:1006:1006:Z:/home/zsh:/usr/bin/zsh\n");
    write_text(dir / "group",
               "wheel:x:10:oskar,anna\n"
               "sudo:x:27:\n"
               "input:x:96:finn\n"
               "video:x:97:finn\n");
    // UID_MIN below the FinnOS floor and UID_MAX above the managed ceiling:
    // list_accounts must clamp both rather than trust the host verbatim.
    write_text(dir / "login.defs", "UID_MIN 500\nUID_MAX 60000\n");
    write_text(dir / "shadow",
               "finn:!:19000:0:99999:7:::\n"
               "oskar:$6$hash:19000:0:99999:7:::\n"
               "anna:$6$hash:19000:0:99999:7:::\n"
               "bob:$6$hash:19000:0:99999:7:::\n");
    write_text(dir / "primary_user", "oskar\n");
    write_text(dir / "sudoers", "Defaults env_keep += \"HOME\"\n");
    write_text(dir / "sudoers.d" / "10-wheel", "%wheel ALL=(ALL:ALL) ALL\n");
}

AccountPaths paths_for(const fs::path& dir) {
    AccountPaths paths;
    paths.passwd = (dir / "passwd").string();
    paths.group = (dir / "group").string();
    paths.shadow = (dir / "shadow").string();
    paths.login_defs = (dir / "login.defs").string();
    paths.primary_user = (dir / "primary_user").string();
    paths.sudoers = (dir / "sudoers").string();
    paths.sudoers_dir = (dir / "sudoers.d").string();
    paths.run_dir = (dir / "run").string();
    return paths;
}

struct FixtureDir {
    TempDir dir;
    FixtureDir() { write_fixture(dir.path()); }
};

const fs::path& fixture_dir() {
    static FixtureDir fixture;
    return fixture.dir.path();
}

AccountPaths fixture_paths() { return paths_for(fixture_dir()); }

AccountPolicy fixture_policy() { return AccountPolicy{}; }

std::string capitalized(std::string_view text) {
    std::string result(text);
    if (!result.empty() && result[0] >= 'a' && result[0] <= 'z') {
        result[0] = static_cast<char>(result[0] - 'a' + 'A');
    }
    return result;
}

struct AccountSeed {
    std::string username;
    bool is_admin = false;
    bool enabled = true;
    uid_t uid = 0;
};

AccountList fixture_accounts(std::initializer_list<AccountSeed> seeds) {
    AccountList list;
    uid_t next_uid = 1000;
    for (const auto& seed : seeds) {
        Account account;
        account.username = seed.username;
        account.full_name = capitalized(seed.username);
        account.uid = seed.uid != 0 ? seed.uid : next_uid;
        account.gid = account.uid;
        account.home = "/home/" + seed.username;
        account.shell = "/bin/bash";
        account.is_admin = seed.is_admin;
        account.enabled = seed.enabled;
        account.enabled_known = true;
        list.used_uids.insert(account.uid);
        list.accounts.push_back(std::move(account));
        ++next_uid;
    }
    return list;
}

const Account* find_account(const AccountList& list, std::string_view username) {
    for (const auto& account : list.accounts) {
        if (account.username == username) return &account;
    }
    return nullptr;
}

bool test_username_validation() {
    CHECK(finn::sys::is_valid_username("anna"));
    CHECK(finn::sys::is_valid_username("anna-b_2"));
    CHECK(!finn::sys::is_valid_username("Anna"));
    CHECK(!finn::sys::is_valid_username("1anna"));
    CHECK(!finn::sys::is_valid_username("anna b"));
    CHECK(!finn::sys::is_valid_username("anna\nroot"));
    CHECK(!finn::sys::is_valid_username("root"));
    // Review Focus 1: a username may never carry passwd or shell syntax.
    CHECK(!finn::sys::is_valid_username("anna:root"));
    CHECK(!finn::sys::is_valid_username("anna;id"));
    CHECK(!finn::sys::is_valid_username("anna$(id)"));
    CHECK(!finn::sys::is_valid_username(""));
    CHECK(finn::sys::is_valid_username("_svc"));
    return true;
}

bool test_full_name_sanitizing() {
    CHECK(finn::sys::sanitize_full_name("  Anna:B;C\tD\r\nE  ") == "AnnaBCDE");
    CHECK(finn::sys::sanitize_full_name("Anna\nRoot") == "AnnaRoot");
    CHECK(finn::sys::sanitize_full_name("Anna Maria") == "Anna Maria");
    CHECK(finn::sys::sanitize_full_name(" :; \t ") == "");
    return true;
}

bool test_account_filtering() {
    auto list = finn::sys::list_accounts(fixture_paths(), fixture_policy(), "oskar");
    CHECK(list.admin_known);
    CHECK(list.accounts.size() == 4);
    CHECK(list.accounts[0].username == "oskar");
    CHECK(list.accounts[0].is_primary);
    CHECK(list.accounts[1].username == "anna");
    CHECK(list.accounts[1].is_admin);
    CHECK(list.accounts[2].username == "bob");
    CHECK(!list.accounts[2].is_admin);
    // A shell in /usr/bin is as much a login shell as /bin.
    CHECK(list.accounts[3].username == "zsh");
    CHECK(list.accounts[3].shell == "/usr/bin/zsh");
    for (const auto& account : list.accounts) {
        CHECK(account.username != "git");
        CHECK(account.username != "nobody");
        CHECK(account.shell != "/usr/bin/nologin");
    }
    // The filtered service users still reserve their UIDs.
    CHECK(list.used_uids.count(965) == 1);
    CHECK(list.used_uids.count(1004) == 1);
    CHECK(list.used_uids.count(1005) == 1);
    CHECK(list.used_uids.count(65534) == 1);
    return true;
}

bool test_account_fields() {
    auto list = finn::sys::list_accounts(fixture_paths(), fixture_policy(), "oskar");
    const auto* oskar = find_account(list, "oskar");
    CHECK(oskar != nullptr);
    CHECK(oskar->uid == 1001);
    CHECK(oskar->gid == 1001);
    CHECK(oskar->home == "/home/oskar");
    CHECK(oskar->shell == "/bin/bash");
    CHECK(oskar->full_name == "Oskar Häßler");
    CHECK(oskar->is_current);
    CHECK(oskar->is_primary);
    CHECK(oskar->is_admin);
    CHECK(oskar->enabled);
    CHECK(oskar->enabled_known);
    CHECK(!oskar->is_managed);
    CHECK(!oskar->custom_sudo);
    CHECK(!oskar->active_session);

    const auto* bob = find_account(list, "bob");
    CHECK(bob != nullptr);
    CHECK(bob->full_name == "Bob");
    CHECK(!bob->is_current);
    CHECK(!bob->is_primary);
    CHECK(!bob->is_admin);
    return true;
}

bool test_last_admin_guard() {
    auto list = fixture_accounts({{"oskar", true, true}, {"anna", true, true}, {"bob", false, true}});
    CHECK(!finn::sys::is_last_enabled_admin(list, "oskar"));
    CHECK(!finn::sys::is_last_enabled_admin(list, "anna"));
    list.accounts[1].enabled = false;
    CHECK(finn::sys::is_last_enabled_admin(list, "oskar"));
    CHECK(!finn::sys::is_last_enabled_admin(list, "bob"));
    CHECK(!finn::sys::is_last_enabled_admin(list, "nobody-here"));
    return true;
}

bool test_uid_allocation() {
    auto list = fixture_accounts({{"a", false, true, 1000}, {"b", false, true, 1001}});
    list.used_uids = {1000, 1001};
    CHECK(finn::sys::next_local_uid(list, fixture_policy()) == 1002);
    list.used_uids.insert(1002);
    CHECK(finn::sys::next_local_uid(list, fixture_policy()) == 1003);
    return true;
}

bool test_uid_allocation_skips_filtered_users() {
    auto list = fixture_accounts({});
    list.used_uids = {1000, 1001, 1002};
    CHECK(finn::sys::next_local_uid(list, fixture_policy()) == 1003);
    auto small = fixture_policy();
    small.local_uid_min = 1000;
    small.local_uid_max = 1002;
    CHECK(!finn::sys::next_local_uid(list, small).has_value());
    return true;
}

bool test_active_session_detection() {
    auto paths = fixture_paths();
    std::filesystem::create_directories(paths.run_dir + "/user/1001");
    auto list = finn::sys::list_accounts(paths, fixture_policy(), "oskar");
    CHECK(list.accounts[0].active_session);
    CHECK(!list.accounts[2].active_session);
    return true;
}

bool test_password_generation() {
    std::mt19937_64 rng(7);
    const auto password = finn::sys::generate_password(rng, 20);
    CHECK(password.size() == 20);
    for (char c : password) CHECK(std::string("abcdefghjkmnpqrstuvwxyz23456789").find(c) != std::string::npos);

    const auto empty = finn::sys::generate_password(rng, 0);
    CHECK(empty.empty());
    return true;
}

bool test_login_defs_clamping() {
    auto policy = fixture_policy();
    const auto path = std::filesystem::temp_directory_path() / "finn-login-defs";
    std::ofstream out(path);
    out << "UID_MIN 500\nUID_MAX 60000\n";
    out.close();
    std::string error;
    CHECK(finn::sys::load_login_defs(path.string(), policy, &error));
    CHECK(policy.local_uid_min == 1000);
    CHECK(policy.managed_uid_max == 2999);
    CHECK(error.empty());
    std::filesystem::remove(path);
    return true;
}

bool test_login_defs_raises_floor_and_lowers_ceiling() {
    TempDir dir;
    const auto path = dir.path() / "login.defs";
    write_text(path, "# comment\nUID_MIN 2000\nUID_MAX 2500\n");
    auto policy = fixture_policy();
    std::string error;
    CHECK(finn::sys::load_login_defs(path.string(), policy, &error));
    CHECK(policy.local_uid_min == 2000);
    CHECK(policy.managed_uid_max == 2500);
    return true;
}

bool test_login_defs_missing_file() {
    TempDir dir;
    auto policy = fixture_policy();
    std::string error;
    CHECK(!finn::sys::load_login_defs((dir.path() / "absent").string(), policy, &error));
    CHECK(!error.empty());
    CHECK(policy.local_uid_min == 1000);
    CHECK(policy.managed_uid_max == 2999);
    return true;
}

bool test_shadow_status() {
    TempDir dir;
    write_fixture(dir.path());
    write_text(dir.path() / "shadow",
               "finn:!:19000:0:99999:7:::\n"
               "oskar:!$6$hash:19000:0:99999:7:::\n"
               "anna:$6$hash:19000:0:99999:7::1\n"
               "bob:$6$hash:19000:0:99999:7:::\n");
    auto list = finn::sys::list_accounts(paths_for(dir.path()), fixture_policy(), "oskar");
    CHECK(list.accounts.size() == 4);
    const auto* oskar = find_account(list, "oskar");
    const auto* anna = find_account(list, "anna");
    const auto* bob = find_account(list, "bob");
    CHECK(oskar != nullptr && anna != nullptr && bob != nullptr);
    CHECK(!oskar->enabled);
    CHECK(oskar->enabled_known);
    CHECK(!anna->enabled);
    CHECK(anna->enabled_known);
    CHECK(bob->enabled);
    CHECK(bob->enabled_known);

    auto unreadable = paths_for(dir.path());
    unreadable.shadow = (dir.path() / "missing-shadow").string();
    auto unknown = finn::sys::list_accounts(unreadable, fixture_policy(), "oskar");
    CHECK(unknown.accounts.size() == 4);
    for (const auto& account : unknown.accounts) {
        CHECK(!account.enabled_known);
        CHECK(account.enabled);
    }
    return true;
}

bool test_admin_status_unknown() {
    TempDir dir;
    write_fixture(dir.path());
    auto paths = paths_for(dir.path());
    paths.group = (dir.path() / "missing-group").string();
    auto list = finn::sys::list_accounts(paths, fixture_policy(), "oskar");
    CHECK(!list.admin_known);
    CHECK(list.accounts.size() == 4);
    for (const auto& account : list.accounts) CHECK(!account.is_admin);
    // Without the group file the admin set is unknown; the last-admin guard
    // cannot prove anything and callers must refuse the mutation.
    CHECK(!finn::sys::is_last_enabled_admin(list, "oskar"));

    auto known = finn::sys::list_accounts(paths_for(dir.path()), fixture_policy(), "oskar");
    CHECK(known.admin_known);
    const auto* anna = find_account(known, "anna");
    CHECK(anna != nullptr && anna->is_admin);
    return true;
}

bool test_list_accounts_applies_login_defs() {
    TempDir dir;
    write_fixture(dir.path());
    write_text(dir.path() / "login.defs", "UID_MIN 1100\nUID_MAX 60000\n");
    auto list = finn::sys::list_accounts(paths_for(dir.path()), fixture_policy(), "oskar");
    // oskar (1001) is below the host's raised floor, so it is not a human
    // account, but its UID stays reserved. Removing the load_login_defs call
    // would surface oskar again at the default floor of 1000.
    CHECK(find_account(list, "oskar") == nullptr);
    CHECK(find_account(list, "anna") == nullptr);
    CHECK(list.accounts.empty());
    CHECK(list.used_uids.count(1001) == 1);
    CHECK(list.used_uids.count(1002) == 1);
    CHECK(list.admin_known);
    return true;
}

bool test_custom_sudo_flag() {
    TempDir dir;
    write_fixture(dir.path());
    write_text(dir.path() / "sudoers.d" / "50-bob", "bob ALL=(ALL) NOPASSWD: ALL\n");
    auto list = finn::sys::list_accounts(paths_for(dir.path()), fixture_policy(), "oskar");
    const auto* bob = find_account(list, "bob");
    const auto* oskar = find_account(list, "oskar");
    const auto* anna = find_account(list, "anna");
    CHECK(bob != nullptr && oskar != nullptr && anna != nullptr);
    CHECK(bob->custom_sudo);
    CHECK(!oskar->custom_sudo);
    CHECK(!anna->custom_sudo);
    return true;
}

bool test_managed_account_range() {
    TempDir dir;
    write_fixture(dir.path());
    {
        std::ofstream passwd(dir.path() / "passwd", std::ios::app);
        passwd << "mia:x:2000:2000:Mia:/home/mia:/bin/bash\n"
                  "nate:x:3000:3000:Nate:/home/nate:/bin/bash\n";
    }
    auto list = finn::sys::list_accounts(paths_for(dir.path()), fixture_policy(), "oskar");
    const auto* mia = find_account(list, "mia");
    CHECK(mia != nullptr);
    CHECK(mia->is_managed);
    CHECK(find_account(list, "nate") == nullptr);
    const auto* oskar = find_account(list, "oskar");
    CHECK(oskar != nullptr && !oskar->is_managed);
    return true;
}

bool test_missing_passwd_reports_error() {
    TempDir dir;
    auto paths = paths_for(dir.path());
    paths.passwd = (dir.path() / "missing-passwd").string();
    auto list = finn::sys::list_accounts(paths, fixture_policy(), "oskar");
    CHECK(list.accounts.empty());
    CHECK(!list.error.empty());
    return true;
}

bool test_parse_account_rows() {
    const auto rows = finn::sys::parse_account_rows(
        "\n"
        "Anna Berg, anna, admin\n"
        "Bob\tbob\tstandard\n"
        "Carol, carol\n"
        "Anna Again, anna, admin\n"
        "Bad Name, Anna\n"
        "Chuck, chuck, teacher\n"
        ", erin\n"
        "Dora:Root, dora\n");
    CHECK(rows.size() == 8);

    CHECK(rows[0].full_name == "Anna Berg");
    CHECK(rows[0].username == "anna");
    CHECK(rows[0].is_admin);
    CHECK(rows[0].error.empty());

    CHECK(rows[1].full_name == "Bob");
    CHECK(rows[1].username == "bob");
    CHECK(!rows[1].is_admin);
    CHECK(rows[1].error.empty());

    CHECK(rows[2].full_name == "Carol");
    CHECK(rows[2].username == "carol");
    CHECK(!rows[2].is_admin);
    CHECK(rows[2].error.empty());

    CHECK(rows[3].username == "anna");
    CHECK(!rows[3].error.empty());  // duplicate

    CHECK(rows[4].username == "Anna");
    CHECK(!rows[4].error.empty());  // invalid username

    CHECK(rows[5].username == "chuck");
    CHECK(!rows[5].error.empty());  // invalid role

    CHECK(rows[6].full_name == "Erin");  // empty full name falls back
    CHECK(rows[6].username == "erin");
    CHECK(rows[6].error.empty());

    CHECK(rows[7].full_name == "DoraRoot");  // GECOS-safe
    CHECK(rows[7].username == "dora");
    CHECK(rows[7].error.empty());
    return true;
}

bool test_canonical_wheel_sudoers() {
    CHECK(finn::sys::canonical_wheel_sudoers() == "%wheel ALL=(ALL:ALL) ALL\n");
    return true;
}

bool test_useradd_argv_is_safe() {
    finn::sys::CreateRequest request;
    request.full_name = "Anna:Root;$(id)";
    request.username = "anna";
    request.is_admin = true;
    request.avatar_color = "blue";
    const auto argv = finn::sys::useradd_argv(request, 1002, fixture_policy());
    CHECK(argv[0] == "useradd");
    CHECK(std::find(argv.begin(), argv.end(), "-u") != argv.end());
    CHECK(std::find(argv.begin(), argv.end(), "1002") != argv.end());
    CHECK(std::find(argv.begin(), argv.end(), "wheel,input,video,render,seat,finn,audio") !=
          argv.end());
    // The dangerous characters stay inside one argument: there is no shell to
    // expand $(id) or split on ';'.
    CHECK(std::find(argv.begin(), argv.end(), "AnnaRoot$(id)") != argv.end());
    CHECK(std::find(argv.begin(), argv.end(), "-c") != argv.end());
    CHECK(std::find(argv.begin(), argv.end(), "-m") != argv.end());
    CHECK(argv.back() == "anna");
    return true;
}

bool test_usermod_role_argv_replaces_groups() {
    const std::vector<std::string> admin_expected{
        "usermod", "-G", "wheel,input,video,render,seat,finn,audio", "anna"};
    const std::vector<std::string> standard_expected{
        "usermod", "-G", "input,video,render,seat,finn,audio", "anna"};
    CHECK(finn::sys::usermod_role_argv("anna", true, fixture_policy()) == admin_expected);
    CHECK(finn::sys::usermod_role_argv("anna", false, fixture_policy()) == standard_expected);
    return true;
}

bool test_set_enabled_argv() {
    const auto disabled = finn::sys::set_enabled_argv("anna", false);
    CHECK(disabled.first == (std::vector<std::string>{"usermod", "-L", "anna"}));
    CHECK(disabled.second == (std::vector<std::string>{"chage", "-E", "0", "anna"}));
    const auto enabled = finn::sys::set_enabled_argv("anna", true);
    CHECK(enabled.first == (std::vector<std::string>{"usermod", "-U", "anna"}));
    CHECK(enabled.second == (std::vector<std::string>{"chage", "-E", "-1", "anna"}));
    return true;
}

bool test_delete_argv_keeps_home_by_default() {
    CHECK(finn::sys::delete_argv("anna", false) ==
          (std::vector<std::string>{"userdel", "anna"}));
    CHECK(finn::sys::delete_argv("anna", true) ==
          (std::vector<std::string>{"userdel", "-r", "anna"}));
    return true;
}

bool test_rollback_delete_keeps_a_preexisting_home() {
    // useradd -m reuses an existing /home/<user>; rolling that create back
    // must not take the directory with it.
    CHECK(finn::sys::rollback_delete_argv("anna", true) ==
          (std::vector<std::string>{"userdel", "anna"}));
    CHECK(finn::sys::rollback_delete_argv("anna", false) ==
          (std::vector<std::string>{"userdel", "-r", "anna"}));
    return true;
}

bool test_password_reset_policy() {
    auto list =
        fixture_accounts({{"oskar", true, true}, {"bob", false, true}, {"anna", false, true}});
    list.accounts[0].is_primary = true;
    // Another login may not reset the break-glass account's password.
    CHECK(!finn::sys::may_reset_password(list, "oskar", "bob"));
    CHECK(!finn::sys::may_reset_password(list, "oskar", ""));
    // Self-service password change keeps working for the primary user.
    CHECK(finn::sys::may_reset_password(list, "oskar", "oskar"));
    // An ordinary account may be reset by any caller, including root direct.
    CHECK(finn::sys::may_reset_password(list, "bob", "oskar"));
    CHECK(finn::sys::may_reset_password(list, "bob", ""));
    CHECK(finn::sys::may_reset_password(list, "anna", "bob"));
    // Unknown and system identities are refused.
    CHECK(!finn::sys::may_reset_password(list, "nobody", "oskar"));
    CHECK(!finn::sys::may_reset_password(list, "root", "oskar"));
    return true;
}

bool test_admin_caller() {
    auto list = fixture_accounts({{"oskar", true, true}, {"bob", false, true}});
    CHECK(finn::sys::is_admin_caller(0, "", list));
    CHECK(finn::sys::is_admin_caller(0, "oskar", list));
    // An unprivileged caller can export SUDO_USER freely; it is only
    // evidence when the process is already root.
    CHECK(!finn::sys::is_admin_caller(1001, "oskar", list));
    CHECK(!finn::sys::is_admin_caller(1003, "bob", list));
    CHECK(!finn::sys::is_admin_caller(1003, "", list));
    CHECK(!finn::sys::is_admin_caller(0, "bob", list));
    list.accounts[0].enabled = false;
    CHECK(!finn::sys::is_admin_caller(0, "oskar", list));
    return true;
}

bool test_passwordless_is_marked() {
    TempDir temp;
    const fs::path dir = temp.path();
    write_text(dir / "passwd",
               "anna:x:1001:1001:Anna:/home/anna:/bin/bash\n"
               "eve:x:1002:1002:Eve:/home/eve:/bin/bash\n");
    write_text(dir / "group", "wheel:x:10:anna\n");
    write_text(dir / "shadow",
               "anna:$6$hash:19000:0:99999:7:::\n"
               "eve::19000:0:99999:7:::\n");
    const AccountList list =
        finn::sys::list_accounts(paths_for(dir), AccountPolicy{}, "anna");
    CHECK(list.error.empty());
    const Account* anna = find_account(list, "anna");
    const Account* eve = find_account(list, "eve");
    CHECK(anna != nullptr && !anna->passwordless);
    CHECK(eve != nullptr && eve->passwordless);
    CHECK(eve->enabled_known && eve->enabled);  // locked check alone would offer it
    return true;
}

}  // namespace

int main() {
    if (!test_username_validation()) return 1;
    if (!test_full_name_sanitizing()) return 1;
    if (!test_account_filtering()) return 1;
    if (!test_account_fields()) return 1;
    if (!test_last_admin_guard()) return 1;
    if (!test_uid_allocation()) return 1;
    if (!test_uid_allocation_skips_filtered_users()) return 1;
    if (!test_active_session_detection()) return 1;
    if (!test_password_generation()) return 1;
    if (!test_login_defs_clamping()) return 1;
    if (!test_login_defs_raises_floor_and_lowers_ceiling()) return 1;
    if (!test_login_defs_missing_file()) return 1;
    if (!test_shadow_status()) return 1;
    if (!test_admin_status_unknown()) return 1;
    if (!test_list_accounts_applies_login_defs()) return 1;
    if (!test_custom_sudo_flag()) return 1;
    if (!test_managed_account_range()) return 1;
    if (!test_missing_passwd_reports_error()) return 1;
    if (!test_parse_account_rows()) return 1;
    if (!test_canonical_wheel_sudoers()) return 1;
    if (!test_useradd_argv_is_safe()) return 1;
    if (!test_usermod_role_argv_replaces_groups()) return 1;
    if (!test_set_enabled_argv()) return 1;
    if (!test_delete_argv_keeps_home_by_default()) return 1;
    if (!test_rollback_delete_keeps_a_preexisting_home()) return 1;
    if (!test_password_reset_policy()) return 1;
    if (!test_admin_caller()) return 1;
    if (!test_passwordless_is_marked()) return 1;
    std::puts("accounts: all tests passed");
    return 0;
}
