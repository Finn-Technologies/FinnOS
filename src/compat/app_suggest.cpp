#include "app_suggest.hpp"

#include "../common/paths.hpp"

#include <algorithm>
#include <cctype>
#include <cstdlib>
#include <fstream>
#include <regex>
#include <string_view>
#include <vector>

namespace finn::compat {
namespace {

std::string trim_cr(std::string line) {
    if (!line.empty() && line.back() == '\r') line.pop_back();
    return line;
}

std::vector<std::string> split_tabs(const std::string& line) {
    std::vector<std::string> fields;
    std::size_t start = 0;
    while (true) {
        const std::size_t tab = line.find('\t', start);
        if (tab == std::string::npos) {
            fields.push_back(line.substr(start));
            break;
        }
        fields.push_back(line.substr(start, tab - start));
        start = tab + 1;
    }
    return fields;
}

AppSuggestionClass parse_class(std::string_view value) {
    if (value == "native") return AppSuggestionClass::Native;
    if (value == "alternative") return AppSuggestionClass::Alternative;
    if (value == "finn") return AppSuggestionClass::Finn;
    if (value == "web") return AppSuggestionClass::Web;
    if (value == "skip") return AppSuggestionClass::Skip;
    return AppSuggestionClass::None;
}

std::string list_path_from_env() {
    if (const char* env = std::getenv("FINN_APP_ALTERNATIVES"); env && *env) {
        return std::string(env);
    }
    return std::string(kAppAlternativesPath);
}

bool inside_wine_prefix(std::string path) {
    std::replace(path.begin(), path.end(), '\\', '/');
    const std::string needle = std::string("/") + kWinePrefixRel + "/";
    if (path.find(needle) != std::string::npos) return true;
    const std::string rel = std::string(kWinePrefixRel) + "/";
    return path.rfind(rel, 0) == 0;
}

}  // namespace

std::string app_suggestion_class_name(AppSuggestionClass cls) {
    switch (cls) {
    case AppSuggestionClass::Native: return "native";
    case AppSuggestionClass::Alternative: return "alternative";
    case AppSuggestionClass::Finn: return "finn";
    case AppSuggestionClass::Web: return "web";
    case AppSuggestionClass::Skip: return "skip";
    case AppSuggestionClass::None: break;
    }
    return {};
}

std::string normalise_installer_filename(std::string filename) {
    // Browsers append " (1)", " (2)" before the extension on duplicate
    // downloads. Strip it so the real installer pattern still matches.
    static const std::regex duplicate_suffix(
        R"( \([0-9]+\)(\.[^./\\]+)$)",
        std::regex::ECMAScript | std::regex::icase);
    return std::regex_replace(filename, duplicate_suffix, "$1");
}

AppSuggestion find_app_suggestion(const std::string& filename,
                                  const std::string& list_path) {
    AppSuggestion result;
    if (filename.empty()) return result;

    const std::string path = list_path.empty() ? list_path_from_env() : list_path;
    std::ifstream in(path);
    if (!in) return result;

    const std::string candidate = normalise_installer_filename(filename);
    std::string line;
    while (std::getline(in, line)) {
        line = trim_cr(std::move(line));
        if (line.empty() || line.front() == '#') continue;

        const auto fields = split_tabs(line);
        if (fields.size() != 7) continue;

        const AppSuggestionClass cls = parse_class(fields[1]);
        if (cls == AppSuggestionClass::None) continue;

        try {
            const std::regex pattern(fields[0],
                                     std::regex::ECMAScript | std::regex::icase);
            if (!std::regex_match(candidate, pattern)) continue;
        } catch (const std::regex_error&) {
            // One broken row must not take the whole list down. The Python
            // validator rejects such rows before release.
            continue;
        }

        result.cls = cls;
        result.target = fields[2];
        result.windows_name = fields[3];
        result.replacement_name = fields[4];
        result.note = fields[5];
        result.source = fields[6];
        return result;
    }
    return result;
}

AppSuggestion suggest_for_path(const std::string& path,
                               const std::string& list_path) {
    if (inside_wine_prefix(path)) return {};

    std::string name = path;
    std::replace(name.begin(), name.end(), '\\', '/');
    const std::size_t slash = name.find_last_of('/');
    if (slash != std::string::npos) name.erase(0, slash + 1);
    return find_app_suggestion(name, list_path);
}

}  // namespace finn::compat
