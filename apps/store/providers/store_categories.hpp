// Canonical Store category taxonomy (pure C++20, zero Qt).
//
// Providers disagree about category names: Flathub reports Freedesktop
// categories ("Network", "AudioVideo", "Office"), the curated FinnOS
// catalog uses storefront words ("Productivity", "Media", "Internet"),
// and installed apps carry registry categories ("System", ...). This
// header is the one place those raw strings are folded into the small
// canonical set the Store browses by, so ranking, shelves, counts and
// the detail page all agree on what "Games" means.
//
// Anything unrecognised maps to the "apps" catch-all rather than being
// guessed into a real category.

#ifndef FINN_STORE_CATEGORIES_HPP
#define FINN_STORE_CATEGORIES_HPP

#include <string>
#include <string_view>
#include <vector>

namespace finn::store {

struct CategoryDef {
    const char* id;        // canonical id ("audio-video"), also used in URLs/state
    const char* label;     // English label (translated at the Qt boundary)
    const char* icon;      // FinnIcon name for tiles/chips
    const char* flathub;   // Flathub /collection/category/<name>, or "" if none
};

// The browsable canonical categories. "all" (no filter) and "apps"
// (catch-all for unmapped provider values) are handled by helpers below
// and are deliberately not browsable tiles.
inline const std::vector<CategoryDef>& store_categories() {
    static const std::vector<CategoryDef> defs = {
        {"productivity", "Productivity", "file-text", "Office"},
        {"development", "Developer", "terminal", "Development"},
        {"graphics", "Graphics", "image", "Graphics"},
        {"audio-video", "Audio & Video", "play", "AudioVideo"},
        {"games", "Games", "layers", "Game"},
        {"internet", "Internet", "globe", "Network"},
        {"utilities", "Utilities", "sliders", "Utility"},
        {"system", "System", "cpu", "System"},
        {"education", "Education", "folder", "Education"},
        {"science", "Science", "activity", "Science"},
    };
    return defs;
}

inline const CategoryDef* category_def(std::string_view canonical_id) {
    for (const auto& d : store_categories()) {
        if (canonical_id == d.id) return &d;
    }
    return nullptr;
}

inline std::string category_label_for(std::string_view canonical_id) {
    if (canonical_id == "apps") return "Apps";
    if (const auto* d = category_def(canonical_id)) return d->label;
    return "Apps";
}

inline std::string category_icon_for(std::string_view canonical_id) {
    if (const auto* d = category_def(canonical_id)) return d->icon;
    return "grid";
}

// Flathub collection name to fetch for a canonical category ("" for
// all/apps, which are not fetchable collections).
inline std::string flathub_collection_for_category(std::string_view canonical_id) {
    if (const auto* d = category_def(canonical_id)) return d->flathub;
    return {};
}

// The special (non-category) Flathub collections offered as segmented
// choices next to the category chips.
inline bool is_special_collection(std::string_view id) {
    return id == "popular" || id == "trending" || id == "recently-updated" ||
           id == "recently-added";
}

namespace detail {

inline std::string normalize_category_key(std::string_view raw) {
    std::string out;
    out.reserve(raw.size());
    for (const char ch : raw) {
        const unsigned char c = static_cast<unsigned char>(ch);
        if ((c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z')) {
            out.push_back(static_cast<char>(c >= 'A' && c <= 'Z' ? c + 32 : c));
        } else if (c >= '0' && c <= '9') {
            out.push_back(static_cast<char>(c));
        }
        // Spaces, '-', '_' and '&' are dropped: "AudioVideo", "audio-video"
        // and "Audio & Video" all normalise to "audiovideo".
    }
    return out;
}

}  // namespace detail

// Folds any provider category string into a canonical id ("apps" when
// the value is empty or unrecognised — never a guessed real category).
inline std::string canonical_category_id(std::string_view raw) {
    const std::string key = detail::normalize_category_key(raw);
    if (key.empty()) return "apps";

    // Exact / aliased matches first.
    struct Rule {
        const char* canonical;
        std::vector<const char*> aliases;
    };
    static const std::vector<Rule> rules = {
        {"productivity", {"productivity", "office", "productivityutility"}},
        {"development", {"development", "developer", "programming", "code", "ide"}},
        {"graphics", {"graphics", "design", "photography", "photo", "3d", "imageeditor"}},
        {"audio-video",
         {"audiovideo", "audio", "video", "media", "music", "player", "streaming"}},
        {"games", {"game", "games", "gaming"}},
        {"internet",
         {"internet", "network", "webbrowser", "browser", "chat", "messaging",
          "communication", "email", "mail", "web"}},
        {"utilities", {"utility", "utilities", "tool", "tools", "accessory", "accessories"}},
        {"system", {"system", "settings", "administration", "admin", "monitor", "hardware"}},
        {"education", {"education", "learning", "reference", "book", "books"}},
        {"science", {"science", "scientific", "math", "mathematics"}},
    };
    for (const auto& rule : rules) {
        for (const char* alias : rule.aliases) {
            if (key == alias) return rule.canonical;
        }
    }

    // Substring fallbacks for compound Freedesktop values ("AudioVideo"
    // already matched exactly above; these catch e.g. "UtilityTrivial").
    const auto contains = [&key](const char* needle) {
        return key.find(needle) != std::string::npos;
    };
    if (contains("develop") || contains("program")) return "development";
    if (contains("graphic") || contains("design")) return "graphics";
    if (contains("audio") || contains("video") || contains("media") || contains("music"))
        return "audio-video";
    if (contains("office") || contains("productiv")) return "productivity";
    if (contains("game") || contains("gaming")) return "games";
    if (contains("network") || contains("internet") || contains("browser") ||
        contains("chat") || contains("messag") || contains("communica"))
        return "internet";
    if (contains("science") || contains("math")) return "science";
    if (contains("education") || contains("learn")) return "education";
    if (contains("system") || contains("setting")) return "system";
    if (key == "apps" || key == "app") return "apps";
    if (contains("utilit") || contains("tool")) return "utilities";
    return "apps";
}

// Canonical id for an item given every category string its provider
// reported (first recognised non-"apps" value wins, mirroring how a
// storefront picks a primary shelf).
inline std::string primary_canonical_category(const std::vector<std::string>& raw_categories) {
    for (const auto& raw : raw_categories) {
        const std::string id = canonical_category_id(raw);
        if (id != "apps") return id;
    }
    return "apps";
}

}  // namespace finn::store

#endif  // FINN_STORE_CATEGORIES_HPP
