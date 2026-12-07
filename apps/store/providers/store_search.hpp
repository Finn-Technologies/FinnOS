// Ranked local search scoring for Finn Store (pure C++20, zero Qt).
//
// Search used to be a single substring test per field, so typing two
// words matched nothing unless one field contained the whole phrase,
// and results kept catalog order regardless of relevance. This header
// tokenises the query, requires every token to match somewhere
// (AND semantics across fields), and weights where it matched:
// an app *named* what you typed outranks one merely mentioning it in
// its summary. Scores are deterministic and unit-tested headlessly.

#ifndef FINN_STORE_SEARCH_HPP
#define FINN_STORE_SEARCH_HPP

#include <string>
#include <string_view>
#include <vector>

namespace finn::store {

inline std::string ascii_lower_copy(std::string_view text) {
    std::string out;
    out.reserve(text.size());
    for (const char ch : text) {
        const unsigned char c = static_cast<unsigned char>(ch);
        out.push_back(static_cast<char>((c >= 'A' && c <= 'Z') ? c + 32 : ch));
    }
    return out;
}

// Splits a query into lowercase alphanumeric tokens. Punctuation and
// repeated whitespace are separators: "  VS Code! " -> {"vs", "code"}.
inline std::vector<std::string> search_tokens(std::string_view query) {
    std::vector<std::string> out;
    std::string current;
    const auto flush = [&]() {
        if (!current.empty()) {
            out.push_back(current);
            current.clear();
        }
    };
    for (const char ch : query) {
        const unsigned char c = static_cast<unsigned char>(ch);
        const bool alnum = (c >= 'A' && c <= 'Z') || (c >= 'a' && c <= 'z') ||
                           (c >= '0' && c <= '9');
        if (alnum) {
            current.push_back(static_cast<char>((c >= 'A' && c <= 'Z') ? c + 32 : ch));
        } else {
            flush();
        }
    }
    flush();
    return out;
}

inline const char* search_field_names[] = {"name", "subtitle", "developer", "category", "keywords", "install_ref"};

// Scores `tokens` against one catalog entry. Returns -1 when any token
// matches nowhere (AND semantics), otherwise a positive relevance
// score. Field weights, strongest first:
//   name prefix 100 · name contains 60 · developer 40 ·
//   subtitle/keywords 25 · category 20 · install ref 10
// plus a phrase bonus when the whole (normalised) query appears in the
// name. An empty token list scores 0 ("matches everything, unranked").
inline int search_score(const std::vector<std::string>& tokens, std::string_view name,
                        std::string_view subtitle, std::string_view developer,
                        std::string_view category, std::string_view keywords,
                        std::string_view install_ref) {
    if (tokens.empty()) return 0;

    const std::string n = ascii_lower_copy(name);
    const std::string s = ascii_lower_copy(subtitle);
    const std::string d = ascii_lower_copy(developer);
    const std::string c = ascii_lower_copy(category);
    const std::string k = ascii_lower_copy(keywords);
    const std::string r = ascii_lower_copy(install_ref);

    int total = 0;
    for (const std::string& tok : tokens) {
        int best = 0;
        if (n.rfind(tok, 0) == 0) {
            best = std::max(best, 100);
        } else if (n.find(tok) != std::string::npos) {
            best = std::max(best, 60);
        }
        if (d.find(tok) != std::string::npos) best = std::max(best, 40);
        if (s.find(tok) != std::string::npos) best = std::max(best, 25);
        if (k.find(tok) != std::string::npos) best = std::max(best, 25);
        if (c.find(tok) != std::string::npos) best = std::max(best, 20);
        if (r.find(tok) != std::string::npos) best = std::max(best, 10);
        if (best == 0) return -1;
        total += best;
    }

    // Phrase bonus: tokens joined in order appear verbatim in the name
    // ("visual studio code" the app beats three separate mentions).
    if (tokens.size() > 1) {
        std::string phrase;
        for (std::size_t i = 0; i < tokens.size(); ++i) {
            if (i) phrase.push_back(' ');
            phrase += tokens[i];
        }
        if (n.find(phrase) != std::string::npos) total += 50;
    }
    return total;
}

}  // namespace finn::store

#endif  // FINN_STORE_SEARCH_HPP
