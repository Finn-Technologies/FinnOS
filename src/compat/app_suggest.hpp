// Matches a Windows installer filename against the FinnOS app-alternatives
// list. Pure C++20: the session and the Store share one parser, and unit tests
// run without Qt or a display.

#ifndef FINN_COMPAT_APP_SUGGEST_HPP
#define FINN_COMPAT_APP_SUGGEST_HPP

#include <string>

namespace finn::compat {

enum class AppSuggestionClass {
    None,
    Native,
    Alternative,
    Finn,
    Web,
    Skip,
};

struct AppSuggestion {
    AppSuggestionClass cls = AppSuggestionClass::None;
    std::string target;
    std::string windows_name;
    std::string replacement_name;
    std::string note;
    std::string source;

    bool matched() const { return cls != AppSuggestionClass::None; }
};

/// Lower-case class name used by the TSV and by the Store/QML boundary.
std::string app_suggestion_class_name(AppSuggestionClass cls);

/// Removes browser-style " (1)" duplicates inserted before the extension.
std::string normalise_installer_filename(std::string filename);

/// Looks up one filename (not a path). The optional list path overrides
/// kAppAlternativesPath and exists for tests; an empty path uses the default.
AppSuggestion find_app_suggestion(const std::string& filename,
                                  const std::string& list_path = {});

/// Looks up a full path. Files inside the Wine prefix never match: those are
/// already installed Windows programs, not installers offered to the user.
AppSuggestion suggest_for_path(const std::string& path,
                               const std::string& list_path = {});

}  // namespace finn::compat

#endif  // FINN_COMPAT_APP_SUGGEST_HPP
