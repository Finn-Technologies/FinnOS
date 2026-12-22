// Pure C++20 data types shared across Finn Store catalog providers,
// the Qt6 StoreController, and headless ASan/UBSan unit tests.

#ifndef FINN_STORE_TYPES_HPP
#define FINN_STORE_TYPES_HPP

#include <cstdint>
#include <string>
#include <vector>

namespace finn::store {

enum class StoreEcosystem {
    Native,
    Flatpak,
    Android,
    Windows,
    Macos,
    Ohos,
};

inline const char* ecosystem_id(StoreEcosystem eco) {
    switch (eco) {
        case StoreEcosystem::Native:  return "native";
        case StoreEcosystem::Flatpak: return "flatpak";
        case StoreEcosystem::Android: return "android";
        case StoreEcosystem::Windows: return "windows";
        case StoreEcosystem::Macos:   return "macos";
        case StoreEcosystem::Ohos:    return "ohos";
    }
    return "native";
}

inline const char* ecosystem_label(StoreEcosystem eco) {
    switch (eco) {
        case StoreEcosystem::Native:  return "Native FinnOS";
        case StoreEcosystem::Flatpak: return "Linux (Flatpak)";
        case StoreEcosystem::Android: return "Android";
        case StoreEcosystem::Windows: return "Windows";
        case StoreEcosystem::Macos:   return "macOS";
        case StoreEcosystem::Ohos:    return "OpenHarmony";
    }
    return "Native FinnOS";
}

// One user review of an app, as reported by a provider or written by
// the local user. Reviews are only ever created from real payloads or
// real local input — the Store never fabricates review text/authors.
struct StoreReview {
    std::string id;
    std::string author;
    double rating = 0.0;     // 1..5, or 0 for a text-only review
    std::string text;
    std::string date;        // provider/local ISO date string, may be empty
    std::string source;      // e.g. "Flathub", provider name, or "You" (local)
};

struct StoreAppItem {
    std::string id;            // Stable store ID (e.g. "files", "flatpak:org.mozilla.firefox", "android:org.thoughtcrime.securesms", "winget:7zip.7zip")
    std::string name;
    std::string subtitle;
    std::string description;
    std::string developer;
    std::string version;
    std::string category = "Utilities";
    StoreEcosystem ecosystem = StoreEcosystem::Native;
    std::string icon;          // Built-in icon name, abs file path, or https:// URL
    std::vector<std::string> screenshots;
    double rating = 0.0;       // 0.0 means unrated / not reported
    int review_count = 0;
    std::string size_label;
    bool verified = false;
    std::string verified_source;  // e.g. "FinnOS Core", "mozilla.org", "Play Store"
    bool installed = false;
    bool update_available = false;
    bool curated = false;
    bool featured_hero = false;
    std::string editorial_tag;    // e.g. "EDITOR'S CHOICE", "ESSENTIAL"
    std::string accent_hex = "#3b82f6";
    std::vector<std::string> permissions;
    std::string install_ref;      // Flathub ID, Android pkg, winget ID, or binary/bundle path
    std::string download_url;
    std::string sha256;
    std::string session_app_id;   // Matched AppRegistry::id when installed
    std::vector<std::string> categories;  // Every category the provider reported, in order
    std::string keywords;         // Provider keywords joined with spaces (search aid)
    std::string content_rating;   // e.g. "Everyone" from AppStream content rating, may be empty
    std::vector<StoreReview> reviews;  // Provider-reported reviews (empty when none reported)
};

// apklayer launchers are a local library, not a source for remote installs.
inline bool show_android_library_item(bool installed, bool installed_tab,
                                      bool browsing, bool searching) {
    return installed && (installed_tab || (browsing && searching));
}

struct LocalPackagePreview {
    bool valid = false;
    std::string path;
    std::string filename;
    std::string format_label;     // "FinnOS Native Bundle (.finnapp)", "Android APK", etc.
    StoreEcosystem ecosystem = StoreEcosystem::Native;
    std::string app_name;
    std::string app_id;
    std::string version;
    std::string summary;
    bool runtime_ready = false;
    std::string runtime_note;
    std::string error;
};

}  // namespace finn::store

#endif  // FINN_STORE_TYPES_HPP
