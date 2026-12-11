#include "system/accounts.hpp"

#include <algorithm>
#include <charconv>
#include <cctype>
#include <cstdint>
#include <ctime>
#include <filesystem>
#include <fstream>
#include <limits>
#include <map>
#include <optional>
#include <set>
#include <sstream>
#include <system_error>
#include <utility>

namespace finn::sys {
namespace {

namespace fs = std::filesystem;

constexpr std::string_view kPasswordCharset = "abcdefghjkmnpqrstuvwxyz23456789";
constexpr long kSecondsPerDay = 86400;

std::optional<std::string> read_file(const std::string& path) {
    std::ifstream in(path, std::ios::binary);
    if (!in) return std::nullopt;
    std::ostringstream buffer;
    buffer << in.rdbuf();
    if (in.bad()) return std::nullopt;
    return buffer.str();
}

std::string trim(std::string_view text) {
    const std::size_t first = text.find_first_not_of(" \t\r\n");
    if (first == std::string_view::npos) return {};
    const std::size_t last = text.find_last_not_of(" \t\r\n");
    return std::string(text.substr(first, last - first + 1));
}

std::string lowercase(std::string_view text) {
    std::string result(text);
    for (char& c : result) {
        c = static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
    }
    return result;
}

std::string capitalized(std::string_view text) {
    std::string result(text);
    if (!result.empty()) {
        result[0] = static_cast<char>(std::toupper(static_cast<unsigned char>(result[0])));
    }
    return result;
}

// Distributions disagree about whether a login shell lives in /bin or
// /usr/bin, so compare the executable name rather than the literal path.
bool shell_allowed(std::string_view shell, const std::vector<std::string>& allowed) {
    const std::string basename = fs::path(std::string(shell)).filename().string();
    if (basename.empty()) return false;
    for (const std::string& candidate : allowed) {
        if (shell == candidate) return true;
        if (fs::path(candidate).filename().string() == basename) return true;
    }
    return false;
}

std::vector<std::string> split(std::string_view text, char separator) {
    std::vector<std::string> fields;
    std::size_t start = 0;
    while (true) {
        const std::size_t end = text.find(separator, start);
        const std::size_t length =
            end == std::string_view::npos ? text.size() - start : end - start;
        fields.emplace_back(text.substr(start, length));
        if (end == std::string_view::npos) break;
        start = end + 1;
    }
    return fields;
}

std::vector<std::string> split_lines(std::string_view text) {
    std::vector<std::string> lines;
    std::size_t start = 0;
    while (start <= text.size()) {
        std::size_t end = text.find('\n', start);
        if (end == std::string_view::npos) end = text.size();
        std::string_view line = text.substr(start, end - start);
        if (!line.empty() && line.back() == '\r') line.remove_suffix(1);
        lines.emplace_back(line);
        if (end == text.size()) break;
        start = end + 1;
    }
    return lines;
}

bool parse_uid(std::string_view text, uid_t& out) {
    if (text.empty()) return false;
    unsigned long long value = 0;
    const auto result = std::from_chars(text.data(), text.data() + text.size(), value);
    if (result.ec != std::errc{} || result.ptr != text.data() + text.size()) return false;
    if (value > std::numeric_limits<uid_t>::max()) return false;
    out = static_cast<uid_t>(value);
    return true;
}

std::vector<std::string> account_groups(const AccountPolicy& policy, bool admin) {
    std::vector<std::string> groups;
    if (admin && !policy.admin_group.empty()) {
        const bool already_base =
            std::find(policy.base_groups.begin(), policy.base_groups.end(),
                      policy.admin_group) != policy.base_groups.end();
        if (!already_base) groups.push_back(policy.admin_group);
    }
    groups.insert(groups.end(), policy.base_groups.begin(), policy.base_groups.end());
    return groups;
}

std::string joined(const std::vector<std::string>& values, char separator) {
    std::string result;
    for (const std::string& value : values) {
        if (!result.empty()) result.push_back(separator);
        result += value;
    }
    return result;
}

bool parse_long(std::string_view text, long& out) {
    if (text.empty()) return false;
    long value = 0;
    const auto result = std::from_chars(text.data(), text.data() + text.size(), value);
    if (result.ec != std::errc{} || result.ptr != text.data() + text.size()) return false;
    out = value;
    return true;
}

long today_in_days() {
    return static_cast<long>(std::time(nullptr) / kSecondsPerDay);
}

std::string full_name_from_gecos(std::string_view gecos, std::string_view username) {
    const std::size_t comma = gecos.find(',');
    std::string name = sanitize_full_name(
        gecos.substr(0, comma == std::string_view::npos ? gecos.size() : comma));
    if (name.empty()) name = capitalized(username);
    return name;
}

struct ShadowEntry {
    std::string password;
    std::optional<long> expire;
};

bool read_shadow(const std::string& path, std::map<std::string, ShadowEntry>& entries) {
    const auto text = read_file(path);
    if (!text) return false;
    for (const std::string& raw : split_lines(*text)) {
        if (raw.empty()) continue;
        const auto fields = split(raw, ':');
        if (fields.size() < 2) continue;
        ShadowEntry entry;
        entry.password = fields[1];
        if (fields.size() > 7 && !fields[7].empty()) {
            long value = 0;
            if (parse_long(fields[7], value)) entry.expire = value;
        }
        entries[fields[0]] = std::move(entry);
    }
    return true;
}

std::string read_primary_user(const std::string& path) {
    const auto text = read_file(path);
    if (!text) return {};
    for (const std::string& line : split_lines(*text)) {
        const std::string value = trim(line);
        if (!value.empty()) return value;
    }
    return {};
}

struct AdminGroups {
    std::set<std::string> names;
    std::set<gid_t> gids;
};

AdminGroups read_admin_groups(const std::string& path, const AccountPolicy& policy,
                              bool& known) {
    AdminGroups result;
    const auto text = read_file(path);
    known = text.has_value();
    if (!text) return result;
    for (const std::string& raw : split_lines(*text)) {
        if (raw.empty()) continue;
        const auto fields = split(raw, ':');
        if (fields.size() < 4) continue;
        if (fields[0] != policy.admin_group && fields[0] != policy.sudo_group) continue;
        gid_t gid = 0;
        if (parse_uid(fields[2], gid)) result.gids.insert(gid);
        for (const std::string& member : split(fields[3], ',')) {
            const std::string name = trim(member);
            if (!name.empty()) result.names.insert(name);
        }
    }
    return result;
}

void collect_sudoers_subjects(const std::string& path, std::set<std::string>& subjects) {
    const auto text = read_file(path);
    if (!text) return;
    for (const std::string& raw : split_lines(*text)) {
        const std::string line = trim(raw);
        if (line.empty() || line[0] == '#') continue;
        std::size_t end = 0;
        while (end < line.size() && !std::isspace(static_cast<unsigned char>(line[end]))) {
            ++end;
        }
        if (end > 0) subjects.insert(line.substr(0, end));
    }
}

std::set<std::string> read_sudoers_subjects(const AccountPaths& paths) {
    std::set<std::string> subjects;
    collect_sudoers_subjects(paths.sudoers, subjects);
    std::error_code ec;
    fs::directory_iterator it(paths.sudoers_dir, ec);
    const fs::directory_iterator end;
    while (!ec && it != end) {
        std::error_code file_ec;
        if (it->is_regular_file(file_ec) && !file_ec) {
            collect_sudoers_subjects(it->path().string(), subjects);
        }
        it.increment(ec);
    }
    return subjects;
}

}  // namespace

bool is_valid_username(std::string_view username) {
    if (username.empty() || username.size() > 32) return false;
    const auto is_lower = [](char c) { return c >= 'a' && c <= 'z'; };
    const auto is_digit = [](char c) { return c >= '0' && c <= '9'; };
    const char first = username.front();
    if (!is_lower(first) && first != '_') return false;
    for (std::size_t i = 1; i < username.size(); ++i) {
        const char c = username[i];
        if (!is_lower(c) && !is_digit(c) && c != '_' && c != '-') return false;
    }
    // root is a system identity; accepting it would make the human-account
    // filter and the helper disagree about what a user is.
    return username != "root";
}

std::string sanitize_full_name(std::string_view name) {
    std::string result;
    result.reserve(name.size());
    for (const char c : name) {
        const auto byte = static_cast<unsigned char>(c);
        // ':' separates GECOS fields and ';' separates passwd entries; control
        // characters would split a file line or reach a terminal.
        if (c == ':' || c == ';' || byte < 0x20 || byte == 0x7F) continue;
        result.push_back(c);
    }
    return trim(result);
}

bool load_login_defs(const std::string& path, AccountPolicy& policy, std::string* error) {
    if (error) error->clear();
    const auto text = read_file(path);
    if (!text) {
        if (error) *error = "cannot read " + path;
        return false;
    }
    std::optional<uid_t> uid_min;
    std::optional<uid_t> uid_max;
    for (const std::string& raw : split_lines(*text)) {
        const std::string line = trim(raw);
        if (line.empty() || line[0] == '#') continue;
        std::size_t split_at = 0;
        while (split_at < line.size() &&
               !std::isspace(static_cast<unsigned char>(line[split_at]))) {
            ++split_at;
        }
        if (split_at == line.size()) continue;
        const std::string key = line.substr(0, split_at);
        const std::string value = trim(std::string_view(line).substr(split_at));
        uid_t parsed = 0;
        if (!parse_uid(value, parsed)) continue;
        if (key == "UID_MIN") {
            uid_min = parsed;
        } else if (key == "UID_MAX") {
            uid_max = parsed;
        }
    }
    // A host's login.defs may be older or more permissive than FinnOS policy.
    // Clamping keeps service accounts out of the human range and keeps the
    // managed range reserved even on a host with a huge UID_MAX.
    if (uid_min) policy.local_uid_min = std::max(policy.local_uid_min, *uid_min);
    if (uid_max) policy.managed_uid_max = std::min(policy.managed_uid_max, *uid_max);
    return true;
}

AccountList list_accounts(const AccountPaths& paths, const AccountPolicy& policy,
                          std::string_view current_user) {
    AccountList list;
    const auto passwd_text = read_file(paths.passwd);
    if (!passwd_text) {
        list.error = "cannot read " + paths.passwd;
        return list;
    }

    // login.defs is advisory: an unreadable or malformed file leaves the
    // caller's policy in force.
    AccountPolicy effective = policy;
    std::string ignored;
    load_login_defs(paths.login_defs, effective, &ignored);

    bool admin_known = true;
    const AdminGroups admin_groups = read_admin_groups(paths.group, effective, admin_known);
    list.admin_known = admin_known;
    const std::string primary_user = read_primary_user(paths.primary_user);
    std::map<std::string, ShadowEntry> shadow;
    const bool shadow_readable = read_shadow(paths.shadow, shadow);
    const std::set<std::string> sudoers_subjects = read_sudoers_subjects(paths);
    const long today = today_in_days();

    for (const std::string& raw : split_lines(*passwd_text)) {
        if (raw.empty()) continue;
        const auto fields = split(raw, ':');
        if (fields.size() < 7) continue;
        uid_t uid = 0;
        gid_t gid = 0;
        if (!parse_uid(fields[2], uid) || !parse_uid(fields[3], gid)) continue;

        // Every passwd line reserves its UID, including service accounts that
        // the human filter below will hide. Reusing a filtered UID would make
        // two identities share files and mail spool ownership.
        list.used_uids.insert(uid);

        Account account;
        account.username = fields[0];
        if (account.username == "root" || account.username == "nobody") continue;
        if (uid < effective.local_uid_min || uid > effective.managed_uid_max) continue;
        if (fields[5].empty() || fields[5] == "/") continue;
        if (!shell_allowed(fields[6], effective.allowed_shells)) continue;
        // The bootstrap finn account is a machine identity once someone else
        // owns the primary session.
        if (account.username == "finn" && current_user != "finn" && primary_user != "finn") {
            continue;
        }

        account.uid = uid;
        account.gid = gid;
        account.home = fields[5];
        account.shell = fields[6];
        account.full_name = full_name_from_gecos(fields[4], account.username);
        account.is_admin = admin_groups.names.count(account.username) > 0 ||
                           admin_groups.gids.count(gid) > 0;
        account.is_primary = !primary_user.empty() && account.username == primary_user;
        account.is_current = !current_user.empty() && account.username == current_user;
        account.is_managed =
            uid >= effective.managed_uid_min && uid <= effective.managed_uid_max;
        account.custom_sudo = sudoers_subjects.count(account.username) > 0;

        const auto shadow_entry = shadow.find(account.username);
        if (shadow_readable && shadow_entry != shadow.end()) {
            const ShadowEntry& entry = shadow_entry->second;
            const bool locked = !entry.password.empty() &&
                                (entry.password.front() == '!' || entry.password.front() == '*');
            const bool expired =
                entry.expire && *entry.expire >= 0 && *entry.expire < today;
            account.passwordless = entry.password.empty();
            account.enabled = !locked && !expired;
            account.enabled_known = true;
        } else {
            // No shadow entry or no readable shadow: report that the status is
            // unknown instead of inventing "enabled".
            account.enabled = true;
            account.enabled_known = false;
        }

        std::error_code ec;
        account.active_session = fs::exists(
            fs::path(paths.run_dir) / "user" / std::to_string(uid), ec);

        list.accounts.push_back(std::move(account));
    }

    const auto rank = [](const Account& account) {
        if (account.is_primary || account.is_current) return 0;
        if (account.is_admin) return 1;
        return 2;
    };
    std::sort(list.accounts.begin(), list.accounts.end(),
              [&rank](const Account& left, const Account& right) {
                  const int left_rank = rank(left);
                  const int right_rank = rank(right);
                  if (left_rank != right_rank) return left_rank < right_rank;
                  const std::string left_name = lowercase(left.full_name);
                  const std::string right_name = lowercase(right.full_name);
                  if (left_name != right_name) return left_name < right_name;
                  return left.username < right.username;
              });
    return list;
}

std::optional<uid_t> next_local_uid(const AccountList& list, const AccountPolicy& policy) {
    if (policy.local_uid_min > policy.local_uid_max) return std::nullopt;
    for (std::uint64_t uid = policy.local_uid_min; uid <= policy.local_uid_max; ++uid) {
        if (list.used_uids.count(static_cast<uid_t>(uid)) == 0) {
            return static_cast<uid_t>(uid);
        }
    }
    return std::nullopt;
}

bool is_last_enabled_admin(const AccountList& list, std::string_view username) {
    const Account* target = nullptr;
    std::size_t enabled_admins = 0;
    for (const Account& account : list.accounts) {
        if (std::string_view(account.username) == username) target = &account;
        if (account.is_admin && account.enabled) ++enabled_admins;
    }
    if (target == nullptr || !target->is_admin || !target->enabled) return false;
    return enabled_admins == 1;
}

bool is_admin_caller(uid_t euid, std::string_view sudo_user, const AccountList& list) {
    // SUDO_USER is only evidence when the process is already root: an
    // unprivileged caller can export it freely. Direct root is allowed for
    // provisioning and tests; a sudo invocation is only allowed when the
    // recorded invoking user is an enabled admin.
    if (euid != 0) return false;
    if (sudo_user.empty()) return true;
    for (const Account& account : list.accounts) {
        if (std::string_view(account.username) == sudo_user) {
            return account.is_admin && account.enabled;
        }
    }
    return false;
}

bool may_reset_password(const AccountList& list, std::string_view target,
                        std::string_view sudo_user) {
    const Account* account = nullptr;
    for (const Account& candidate : list.accounts) {
        if (std::string_view(candidate.username) == target) {
            account = &candidate;
            break;
        }
    }
    if (account == nullptr) return false;
    if (!account->is_primary) return true;
    // The invoking account may change its own password; nobody else may
    // overwrite the break-glass account's password from a different login.
    return !sudo_user.empty() && sudo_user == target;
}

std::string canonical_wheel_sudoers() { return "%wheel ALL=(ALL:ALL) ALL\n"; }

std::string generate_password(std::mt19937_64& rng, std::size_t length) {
    std::uniform_int_distribution<std::size_t> pick(0, kPasswordCharset.size() - 1);
    std::string password;
    password.reserve(length);
    for (std::size_t i = 0; i < length; ++i) {
        password.push_back(kPasswordCharset[pick(rng)]);
    }
    return password;
}

std::vector<std::string> useradd_argv(const CreateRequest& request, uid_t uid,
                                      const AccountPolicy& policy) {
    // The full name is sanitized here rather than trusted from the caller: it
    // lands in the GECOS field, where ':' and control characters would split a
    // passwd line or reach a terminal.
    return {"useradd",
            "-m",
            "-u",
            std::to_string(uid),
            "-c",
            sanitize_full_name(request.full_name),
            "-G",
            joined(account_groups(policy, request.is_admin), ','),
            "-s",
            "/bin/bash",
            request.username};
}

std::vector<std::string> usermod_role_argv(std::string_view username, bool admin,
                                           const AccountPolicy& policy) {
    return {"usermod", "-G", joined(account_groups(policy, admin), ','),
            std::string(username)};
}

std::pair<std::vector<std::string>, std::vector<std::string>>
set_enabled_argv(std::string_view username, bool enabled) {
    const std::string user(username);
    if (enabled) {
        return {{"usermod", "-U", user}, {"chage", "-E", "-1", user}};
    }
    return {{"usermod", "-L", user}, {"chage", "-E", "0", user}};
}

std::vector<std::string> delete_argv(std::string_view username, bool remove_home) {
    std::vector<std::string> argv{"userdel"};
    if (remove_home) argv.push_back("-r");
    argv.emplace_back(username);
    return argv;
}

std::vector<std::string> rollback_delete_argv(std::string_view username,
                                              bool home_preexisted) {
    return delete_argv(username, !home_preexisted);
}

std::vector<AccountRow> parse_account_rows(std::string_view text) {
    std::vector<AccountRow> rows;
    std::set<std::string> seen;
    for (const std::string& raw : split_lines(text)) {
        const std::string line = trim(raw);
        if (line.empty()) continue;
        const char separator = line.find('\t') != std::string::npos ? '\t' : ',';
        std::vector<std::string> fields = split(line, separator);
        for (std::string& field : fields) field = trim(field);
        while (fields.size() > 1 && fields.back().empty()) fields.pop_back();

        AccountRow row;
        std::string role;
        if (fields.size() >= 3) {
            const std::string candidate = lowercase(fields.back());
            if (candidate == "admin" || candidate == "standard") {
                role = candidate;
                fields.pop_back();
            } else if (!fields.back().empty()) {
                row.error = "invalid role '" + fields.back() + "' (use admin or standard)";
                fields.pop_back();
            }
        }
        if (fields.size() < 2) {
            if (row.error.empty()) {
                row.error = "expected \"Full Name, username[, admin|standard]\"";
            }
            if (!fields.empty()) row.full_name = sanitize_full_name(fields[0]);
            rows.push_back(std::move(row));
            continue;
        }

        row.username = fields.back();
        fields.pop_back();
        std::string full_name;
        for (std::size_t i = 0; i < fields.size(); ++i) {
            if (i > 0) full_name += separator;
            full_name += fields[i];
        }
        row.full_name = sanitize_full_name(full_name);
        if (row.full_name.empty()) row.full_name = capitalized(row.username);
        row.is_admin = role == "admin";

        if (row.error.empty()) {
            if (!is_valid_username(row.username)) {
                row.error = "invalid username '" + row.username + "'";
            } else if (!seen.insert(row.username).second) {
                row.error = "duplicate username '" + row.username + "' in batch";
            }
        }
        rows.push_back(std::move(row));
    }
    return rows;
}

}  // namespace finn::sys
