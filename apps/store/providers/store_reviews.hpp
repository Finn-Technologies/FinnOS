// Provider review parsing + rating distribution (pure C++20, zero Qt).
//
// Honesty rule for the Store: a review is only ever shown when some
// provider actually reported it, or when the signed-in user wrote it
// on this device (stored locally by StoreController). Flathub's API
// currently reports no ratings/reviews at all, in which case this
// parser simply finds none and the UI says so — nothing is invented.
// The parser understands the field spellings providers commonly use
// (author/name/user, rating/stars/score, text/body/comment) so a
// future provider payload needs no UI change.

#ifndef FINN_STORE_REVIEWS_HPP
#define FINN_STORE_REVIEWS_HPP

#include "store_types.hpp"

#include <array>
#include <cctype>
#include <cmath>
#include <cstdlib>
#include <string>
#include <string_view>
#include <vector>

namespace finn::store {
namespace detail {

inline std::string review_json_str(std::string_view obj, std::string_view key) {
    const std::string needle = "\"" + std::string(key) + "\"";
    std::size_t pos = obj.find(needle);
    while (pos != std::string_view::npos) {
        std::size_t colon = pos + needle.size();
        while (colon < obj.size() && std::isspace(static_cast<unsigned char>(obj[colon]))) ++colon;
        if (colon < obj.size() && obj[colon] == ':') {
            std::size_t v = colon + 1;
            while (v < obj.size() && std::isspace(static_cast<unsigned char>(obj[v]))) ++v;
            if (v < obj.size() && obj[v] == '"') {
                std::string out;
                for (std::size_t i = v + 1; i < obj.size(); ++i) {
                    if (obj[i] == '\\' && i + 1 < obj.size()) {
                        const char esc = obj[++i];
                        if (esc == 'n') out.push_back('\n');
                        else if (esc == 't') out.push_back(' ');
                        else if (esc == 'r') continue;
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

inline bool review_json_num(std::string_view obj, std::string_view key, double* out) {
    const std::string needle = "\"" + std::string(key) + "\"";
    const std::size_t pos = obj.find(needle);
    if (pos == std::string_view::npos) return false;
    const std::size_t colon = obj.find(':', pos + needle.size());
    if (colon == std::string_view::npos) return false;
    std::size_t v = colon + 1;
    while (v < obj.size() && std::isspace(static_cast<unsigned char>(obj[v]))) ++v;
    if (v < obj.size() && obj[v] == '"') ++v;  // tolerate quoted numbers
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
    if (parse_end == token.c_str() || !std::isfinite(value)) return false;
    if (out) *out = value;
    return true;
}

inline std::string first_nonempty_str(std::string_view obj,
                                      const std::vector<std::string_view>& keys) {
    for (const auto key : keys) {
        std::string value = review_json_str(obj, key);
        if (!value.empty()) return value;
    }
    return {};
}

inline bool first_numeric(std::string_view obj, const std::vector<std::string_view>& keys,
                          double* out) {
    for (const auto key : keys) {
        if (review_json_num(obj, key, out)) return true;
    }
    return false;
}

}  // namespace detail

// Extracts every object inside the top-level "reviews":[...] array of a
// provider JSON payload. `source` labels where the reviews came from
// (shown verbatim in the UI). Objects without a body are skipped;
// rating-only entries are kept.
inline std::vector<StoreReview> parse_provider_reviews(std::string_view json,
                                                       std::string_view source) {
    std::vector<StoreReview> out;
    const std::size_t key_pos = json.find("\"reviews\"");
    if (key_pos == std::string_view::npos) return out;
    const std::size_t lb = json.find('[', key_pos);
    if (lb == std::string_view::npos) return out;

    int depth = 0;
    bool in_str = false;
    bool esc = false;
    std::size_t start = 0;
    const auto finish_object = [&](std::string_view obj) {
        StoreReview review;
        review.author = detail::first_nonempty_str(
            obj, {"author", "name", "user_name", "user", "login_name", "reviewer"});
        review.text = detail::first_nonempty_str(obj, {"text", "body", "comment", "content"});
        review.date = detail::first_nonempty_str(obj, {"date", "created_at", "timestamp"});
        double rating = 0.0;
        if (detail::first_numeric(obj, {"rating", "stars", "score", "rating_average"}, &rating)) {
            review.rating = rating;
        }
        review.id = detail::first_nonempty_str(obj, {"id", "review_id"});
        review.source = std::string(source);
        if (!review.text.empty() || review.rating > 0.0) out.push_back(std::move(review));
    };

    for (std::size_t i = lb; i < json.size(); ++i) {
        const char c = json[i];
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
            if (depth == 0) finish_object(json.substr(start, i - start + 1));
        } else if (c == ']' && depth == 0) {
            break;
        }
    }
    return out;
}

// Star distribution of a review list: index 0 counts 5-star reviews,
// index 4 counts 1-star. Ratings are rounded to the nearest star and
// clamped to [1, 5]; unrated text reviews are not counted.
inline std::array<int, 5> star_distribution(const std::vector<StoreReview>& reviews) {
    std::array<int, 5> counts{0, 0, 0, 0, 0};
    for (const auto& r : reviews) {
        if (!(r.rating > 0.0) || !std::isfinite(r.rating)) continue;
        const int stars = static_cast<int>(std::lround(r.rating));
        const int clamped = stars < 1 ? 1 : (stars > 5 ? 5 : stars);
        counts[static_cast<std::size_t>(5 - clamped)] += 1;
    }
    return counts;
}

}  // namespace finn::store

#endif  // FINN_STORE_REVIEWS_HPP
