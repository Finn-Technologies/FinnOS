#pragma once

#include "system/accounts.hpp"

#include <algorithm>
#include <charconv>
#include <set>
#include <string>
#include <string_view>
#include <vector>

namespace finn::sys {

// The administrator pins both numeric IDs. A reassigned name must not
// silently inherit another student's home or desktop services.
struct DirectoryUser {
    std::string name;
    uid_t uid;
    gid_t gid;
};

inline bool directory_id(std::string_view field, unsigned& value) {
    if (field.empty() || field.front() == '0') return false;
    const auto end = field.data() + field.size();
    const auto parsed = std::from_chars(field.data(), end, value);
    return parsed.ec == std::errc{} && parsed.ptr == end && value >= 3000 &&
           (value < 60000 || value > 65535) && value <= 2147483647;
}

inline std::vector<DirectoryUser> directory_roster(std::string_view text) {
    std::vector<DirectoryUser> users;
    if (text.size() > 8192 || text.empty() || text.back() == ',') return users;
    std::set<std::string> names;
    std::set<uid_t> ids;
    while (!text.empty()) {
        const auto end = text.find(',');
        const auto row = text.substr(0, end);
        const auto first = row.find(':');
        const auto last = row.rfind(':');
        if (first == last || users.size() >= 128) return {};
        const std::string name(row.substr(0, first));
        unsigned uid = 0, gid = 0;
        if (!is_valid_username(name) || name == "finn" || name == "greeter" || name == "nobody" ||
            !directory_id(row.substr(first + 1, last - first - 1), uid) ||
            !directory_id(row.substr(last + 1), gid) ||
            !names.insert(name).second || !ids.insert(uid).second) return {};
        users.push_back({name, uid, gid});
        if (end == std::string_view::npos) break;
        text.remove_prefix(end + 1);
    }
    return users;
}

inline bool directory_identity_matches(const DirectoryUser& pinned, const Account& current) {
    const auto shells = AccountPolicy{}.allowed_shells;
    return current.username == pinned.name && current.uid == pinned.uid && current.gid == pinned.gid &&
           current.home == "/home/" + pinned.name &&
           std::find(shells.begin(), shells.end(), current.shell) != shells.end();
}

// Only a single newly issued SSSD cache can belong to this desktop. Do
// not pick a default from a collection, or copy arbitrary output into a unit.
inline constexpr std::string_view kKcmHeadings =
    "Principal name                 Cache name\n"
    "--------------                 ----------\n";

inline std::string session_cache(std::string_view listing, const Account& account) {
    if (!listing.starts_with(kKcmHeadings) || !listing.ends_with('\n')) return {};
    listing.remove_prefix(kKcmHeadings.size());
    if (listing.empty()) return {};
    listing.remove_suffix(1);
    const auto split = listing.find(' ');
    const auto principal = listing.substr(0, split);
    const std::string start = account.username + "@";
    if (!principal.starts_with(start) || principal.size() <= start.size() ||
        principal.find_first_not_of("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789.-_",
                                    start.size()) != std::string_view::npos) return {};
    if (split == std::string_view::npos) return {};
    const auto offset = listing.find_first_not_of(' ', split);
    if (offset == std::string_view::npos) return {};
    const auto cache = listing.substr(offset);
    const std::string prefix = "KCM:" + std::to_string(account.uid) + ":";
    if (!cache.starts_with(prefix) || cache.size() <= prefix.size() ||
        cache.size() > prefix.size() + 10 ||
        cache.find_first_not_of("0123456789", prefix.size()) != std::string_view::npos) return {};
    return std::string(cache);
}

}  // namespace finn::sys
