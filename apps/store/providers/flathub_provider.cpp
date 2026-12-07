#include "flathub_provider.hpp"

#include "store_categories.hpp"
#include "store_reviews.hpp"

#include <sys/utsname.h>

#include <cctype>
#include <cstdlib>
#include <sstream>

namespace finn::store {
namespace {

std::string host_flatpak_arch() {
    struct utsname u{};
    if (::uname(&u) == 0) {
        std::string m(u.machine);
        if (m == "arm64") return "aarch64";
        return m;
    }
    return {};
}

bool arches_supports_host(std::string_view obj, const std::string& host_arch) {
    if (host_arch.empty()) return true;
    const std::size_t pos = obj.find("\"arches\"");
    if (pos == std::string_view::npos) return true;
    const std::size_t lb = obj.find('[', pos);
    const std::size_t rb = (lb != std::string_view::npos) ? obj.find(']', lb) : std::string_view::npos;
    if (lb == std::string_view::npos || rb == std::string_view::npos) return true;
    const std::string_view arr = obj.substr(lb, rb - lb + 1);
    if (arr.find('"') == std::string_view::npos) return true;
    return arr.find("\"" + host_arch + "\"") != std::string_view::npos;
}

std::string json_str(std::string_view obj, std::string_view key) {
    const std::string needle = "\"" + std::string(key) + "\"";
    std::size_t pos = obj.find(needle);
    while (pos != std::string_view::npos) {
        std::size_t colon = pos + needle.size();
        while (colon < obj.size() && std::isspace(static_cast<unsigned char>(obj[colon]))) ++colon;
        if (colon < obj.size() && obj[colon] == ':') {
            std::size_t v = colon + 1;
            while (v < obj.size() && std::isspace(static_cast<unsigned char>(obj[v]))) ++v;
            // A non-string value (e.g. `"description":null` inside a
            // release entry ahead of the real description) must not
            // shadow a later string value for the same key.
            if (!(v < obj.size() && obj[v] == '"')) {
                pos = obj.find(needle, colon + 1);
                continue;
            }
            if (v < obj.size() && obj[v] == '"') {
                std::string out;
                for (std::size_t i = v + 1; i < obj.size(); ++i) {
                    if (obj[i] == '\\' && i + 1 < obj.size()) {
                        const char esc = obj[++i];
                        if (esc == 'n') out.push_back('\n');
                        else if (esc == 't') out.push_back(' ');
                        else out.push_back(esc);
                    } else if (obj[i] == '"') {
                        return out;
                    } else {
                        out.push_back(obj[i]);
                    }
                }
            }
            return {};
        }
        pos = obj.find(needle, pos + needle.size());
    }
    return {};
}

bool json_bool(std::string_view obj, std::string_view key) {
    const std::string needle = "\"" + std::string(key) + "\"";
    const std::size_t pos = obj.find(needle);
    if (pos == std::string_view::npos) return false;
    const std::size_t colon = obj.find(':', pos + needle.size());
    if (colon == std::string_view::npos) return false;
    std::size_t v = colon + 1;
    while (v < obj.size() && std::isspace(static_cast<unsigned char>(obj[v]))) ++v;
    return obj.substr(v, 4) == "true";
}

bool json_num(std::string_view obj, std::string_view key, double* out) {
    const std::string needle = "\"" + std::string(key) + "\"";
    const std::size_t pos = obj.find(needle);
    if (pos == std::string_view::npos) return false;
    const std::size_t colon = obj.find(':', pos + needle.size());
    if (colon == std::string_view::npos) return false;
    std::size_t v = colon + 1;
    while (v < obj.size() && std::isspace(static_cast<unsigned char>(obj[v]))) ++v;
    if (v < obj.size() && obj[v] == '"') ++v;
    std::size_t end = v;
    bool any_digit = false;
    while (end < obj.size()) {
        const char c = obj[end];
        if ((c >= '0' && c <= '9') || c == '.' || c == '-' || c == '+') {
            if (c >= '0' && c <= '9') any_digit = true;
            ++end;
        } else {
            break;
        }
    }
    if (!any_digit || end == v) return false;
    const std::string token(obj.substr(v, end - v));
    char* parse_end = nullptr;
    const double value = std::strtod(token.c_str(), &parse_end);
    if (parse_end == token.c_str()) return false;
    if (out) *out = value;
    return true;
}

// Longest string value among all `"key": "..."` occurrences. AppStream
// payloads repeat keys in nested objects (release notes, content-rating
// categories) whose short descriptions must not shadow the app's own
// long top-level description.
std::string json_str_longest(std::string_view obj, std::string_view key) {
    std::string best;
    std::size_t pos = 0;
    while (true) {
        const std::string needle = "\"" + std::string(key) + "\"";
        pos = obj.find(needle, pos);
        if (pos == std::string_view::npos) break;
        std::size_t colon = pos + needle.size();
        while (colon < obj.size() && std::isspace(static_cast<unsigned char>(obj[colon]))) ++colon;
        if (colon < obj.size() && obj[colon] == ':') {
            std::size_t v = colon + 1;
            while (v < obj.size() && std::isspace(static_cast<unsigned char>(obj[v]))) ++v;
            if (v < obj.size() && obj[v] == '"') {
                std::string value;
                for (std::size_t i = v + 1; i < obj.size(); ++i) {
                    if (obj[i] == '\\' && i + 1 < obj.size()) {
                        value.push_back(obj[++i]);
                    } else if (obj[i] == '"') {
                        break;
                    } else {
                        value.push_back(obj[i]);
                    }
                }
                if (value.size() > best.size()) best = value;
                pos = v + 1;
                continue;
            }
        }
        pos += needle.size();
    }
    return best;
}

// Pulls every string in a `"key": ["a", "b", ...]` array, in order.
std::vector<std::string> json_str_array(std::string_view obj, std::string_view key) {
    std::vector<std::string> out;
    const std::string needle = "\"" + std::string(key) + "\"";
    const std::size_t pos = obj.find(needle);
    if (pos == std::string_view::npos) return out;
    const std::size_t lb = obj.find('[', pos + needle.size());
    if (lb == std::string_view::npos) return out;
    const std::size_t rb = obj.find(']', lb);
    if (rb == std::string_view::npos) return out;
    const std::string_view arr = obj.substr(lb, rb - lb + 1);
    std::size_t i = 0;
    while (i < arr.size()) {
        const std::size_t q1 = arr.find('"', i);
        if (q1 == std::string_view::npos) break;
        std::string value;
        bool closed = false;
        for (std::size_t j = q1 + 1; j < arr.size(); ++j) {
            if (arr[j] == '\\' && j + 1 < arr.size()) {
                value.push_back(arr[++j]);
            } else if (arr[j] == '"') {
                i = j + 1;
                closed = true;
                break;
            } else {
                value.push_back(arr[j]);
            }
        }
        if (!closed) break;
        if (!value.empty()) out.push_back(std::move(value));
    }
    return out;
}

std::string join_strings(const std::vector<std::string>& values, const char* sep) {
    std::string out;
    for (std::size_t i = 0; i < values.size(); ++i) {
        if (i) out += sep;
        out += values[i];
    }
    return out;
}

// Splits top-level JSON objects inside an array "[{...}, {...}]"
std::vector<std::string_view> split_json_objects(std::string_view arr) {
    std::vector<std::string_view> objs;
    bool in_str = false;
    bool esc = false;
    int depth = 0;
    std::size_t start = 0;
    for (std::size_t i = 0; i < arr.size(); ++i) {
        const char c = arr[i];
        if (in_str) {
            if (esc) { esc = false; continue; }
            if (c == '\\') { esc = true; continue; }
            if (c == '"') in_str = false;
            continue;
        }
        if (c == '"') { in_str = true; continue; }
        if (c == '{') {
            if (depth == 0) start = i;
            ++depth;
        } else if (c == '}') {
            --depth;
            if (depth == 0) {
                objs.push_back(arr.substr(start, i - start + 1));
            }
        }
    }
    return objs;
}

}  // namespace

std::vector<StoreAppItem> parse_flathub_hits_json(std::string_view json) {
    std::vector<StoreAppItem> out;
    std::string_view slice = json;
    const std::size_t hits_pos = json.find("\"hits\"");
    if (hits_pos != std::string_view::npos) {
        const std::size_t lb = json.find('[', hits_pos);
        if (lb != std::string_view::npos) slice = json.substr(lb);
    }
    const std::string host_arch = host_flatpak_arch();
    for (std::string_view obj : split_json_objects(slice)) {
        if (!arches_supports_host(obj, host_arch)) continue;
        const std::string app_id = json_str(obj, "app_id");
        const std::string name = json_str(obj, "name");
        if (app_id.empty() || name.empty()) continue;

        StoreAppItem item;
        item.id = "flatpak:" + app_id;
        item.install_ref = app_id;
        item.name = name;
        item.subtitle = json_str(obj, "summary");
        item.description = item.subtitle;
        item.developer = json_str(obj, "developer_name");
        item.icon = json_str(obj, "icon");
        if (item.icon.empty()) item.icon = "linux-app";
        item.ecosystem = StoreEcosystem::Flatpak;
        // Keep every provider category; the canonical shelf is picked
        // from the first recognised one (store_categories.hpp).
        item.categories = json_str_array(obj, "categories");
        const std::string main_cat = json_str(obj, "main_categories");
        if (!main_cat.empty() && item.categories.empty()) {
            item.categories = {main_cat};
        }
        item.category = item.categories.empty() ? "Apps" : item.categories.front();
        item.keywords = join_strings(json_str_array(obj, "keywords"), " ");
        // Flathub reports no star rating today; parse one only when a
        // payload actually carries it, so the UI never invents stars.
        double rating_value = 0.0;
        if (json_num(obj, "rating_average", &rating_value) ||
            json_num(obj, "average_rating", &rating_value) ||
            json_num(obj, "rating", &rating_value)) {
            if (rating_value > 0.0 && rating_value <= 5.0) item.rating = rating_value;
        }
        double review_value = 0.0;
        if (json_num(obj, "review_count", &review_value) ||
            json_num(obj, "ratings_count", &review_value) ||
            json_num(obj, "rating_count", &review_value)) {
            if (review_value > 0.0) item.review_count = static_cast<int>(review_value);
        }
        item.verified = json_bool(obj, "verification_verified");
        item.verified_source = json_str(obj, "verification_website");
        if (item.verified && item.verified_source.empty()) {
            item.verified_source = "Flathub Verified";
        }
        item.accent_hex = "#38bdf8";
        item.permissions = {"Flatpak Sandbox", "Wayland Display", "Network Access"};
        out.push_back(std::move(item));
        if (out.size() >= 60) break;
    }
    return out;
}

bool enrich_flathub_appstream_json(std::string_view json, StoreAppItem* item) {
    if (!item || json.empty()) return false;
    const std::string desc = json_str_longest(json, "description");
    if (!desc.empty()) {
        // Strip minimal HTML tags from Flathub AppStream descriptions
        std::string plain;
        bool in_tag = false;
        for (char c : desc) {
            if (c == '<') { in_tag = true; continue; }
            if (c == '>') { in_tag = false; plain.push_back(' '); continue; }
            if (!in_tag) plain.push_back(c);
        }
        item->description = plain;
    }
    const std::string ver = json_str(json, "version");
    if (!ver.empty()) item->version = ver;

    // Full AppStream categories/keywords enrich ranking and search.
    std::vector<std::string> cats = json_str_array(json, "categories");
    if (!cats.empty()) {
        item->categories = cats;
        item->category = cats.front();
    }
    const std::vector<std::string> kws = json_str_array(json, "keywords");
    if (!kws.empty()) item->keywords = join_strings(kws, " ");

    // Content rating ("Everyone", "Teen", ...) when AppStream reports one.
    const std::string age_text = json_str(json, "minimumAgeText");
    if (!age_text.empty()) {
        item->content_rating = age_text;
    } else {
        double age = 0.0;
        if (json_num(json, "minimumAge", &age) && age >= 0.0) {
            item->content_rating = "Age " + std::to_string(static_cast<long long>(age)) + "+";
        }
    }

    // Provider reviews: currently Flathub reports none; parsed verbatim
    // if a payload ever carries them, never synthesised.
    std::vector<StoreReview> provider_reviews = parse_provider_reviews(json, "Flathub");
    if (!provider_reviews.empty()) item->reviews = std::move(provider_reviews);

    // Extract screenshot URLs ("src": "https://dl.flathub.org/...")
    std::size_t pos = 0;
    while (item->screenshots.size() < 6) {
        const std::size_t sp = json.find("\"src\"", pos);
        if (sp == std::string_view::npos) break;
        const std::string url = json_str(json.substr(sp, 300), "src");
        if (url.rfind("https://", 0) == 0 &&
            (url.find(".png") != std::string::npos || url.find(".webp") != std::string::npos ||
             url.find(".jpg") != std::string::npos)) {
            item->screenshots.push_back(url);
        }
        pos = sp + 5;
    }
    return true;
}

std::vector<std::string> parse_flatpak_updates_output(std::string_view stdout_text) {
    std::vector<std::string> ids;
    std::istringstream in{std::string(stdout_text)};
    std::string line;
    while (std::getline(in, line)) {
        const std::size_t tab = line.find_first_of("\t ");
        const std::string id = (tab == std::string::npos) ? line : line.substr(0, tab);
        if (!id.empty() && id.find('.') != std::string::npos) {
            ids.push_back(id);
        }
    }
    return ids;
}

}  // namespace finn::store
