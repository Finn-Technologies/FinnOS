// Whether an `nmcli` `SECURITY` field value means a Wi-Fi network is encrypted.
//
// NetworkManager renders an open network's security as an empty field, `--`,
// `-`, `none`, or `open` depending on version and output mode; anything else
// (WPA/WPA2/WPA3, WEP, 802.1X, ...) means a credential is required to join.
// Comparison is trimmed and case-insensitive so a spelling or spacing change
// in `nmcli` never silently drops the Wi-Fi password prompt on setup.
//
// Qt-free so it can be unit-tested without a display or NetworkManager.

#ifndef FINN_SYSTEM_NMCLI_SECURITY_HPP
#define FINN_SYSTEM_NMCLI_SECURITY_HPP

#include <cctype>
#include <string_view>

namespace finn::sys {

inline bool nmcli_security_is_secured(std::string_view security) {
    // Trim ASCII whitespace.
    size_t begin = 0;
    size_t end = security.size();
    auto is_space = [](char c) {
        return c == ' ' || c == '\t' || c == '\n' || c == '\r' ||
               c == '\f' || c == '\v';
    };
    while (begin < end && is_space(security[begin])) ++begin;
    while (end > begin && is_space(security[end - 1])) --end;
    const std::string_view s = security.substr(begin, end - begin);
    if (s.empty()) return false;

    auto ieq = [](std::string_view a, std::string_view b) {
        if (a.size() != b.size()) return false;
        for (size_t i = 0; i < a.size(); ++i) {
            const unsigned char ca = static_cast<unsigned char>(a[i]);
            const unsigned char cb = static_cast<unsigned char>(b[i]);
            if (std::tolower(ca) != std::tolower(cb)) return false;
        }
        return true;
    };

    // nmcli renders "no security" differently across versions and output modes.
    static constexpr std::string_view kOpenMarkers[] = {
        "--", "-", "none", "open", "no security", "insecure", "unencrypted"
    };
    for (std::string_view open : kOpenMarkers) {
        if (ieq(s, open)) return false;
    }
    return true;
}

}  // namespace finn::sys

#endif  // FINN_SYSTEM_NMCLI_SECURITY_HPP
