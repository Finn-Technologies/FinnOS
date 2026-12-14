// Pure C++20 zero-Qt Notes storage, sanitization, CLI parsing, and text logic.

#ifndef FINN_APPS_NOTES_CORE_HPP
#define FINN_APPS_NOTES_CORE_HPP

#include <cstdint>
#include <filesystem>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace finn::apps {

struct NoteEntry {
    std::string id;
    std::string label;
    std::int64_t modified_epoch_sec = 0;
};

struct NotesResult {
    bool ok = false;
    std::string message;
    std::string severity;  // "info" | "success" | "warning" | "error"
};

// Parse CLI arguments for finn-notes, skipping FinnQmlApp value flags and
// decoding file:// URLs. Supports `--` to terminate option parsing.
std::string parse_cli_open_target(int argc, const char* const* argv);

// Validate a managed note filename (bare non-hidden filename inside storage dir).
bool is_valid_note_id(std::string_view id);

// Sanitize a user-provided note title into a safe, non-hidden filename stem.
std::string sanitize_note_title(std::string_view raw_title);

// Return the filename stem (preserving embedded dots like "v1.2" in "v1.2.md").
std::string note_stem(std::string_view filename);

// Return the extension (including leading '.'), defaulting to ".md".
std::string note_extension(std::string_view filename);

// Single-pass zero-allocation word and line counters.
int count_words(std::string_view text);
int count_lines(std::string_view text);

// Literal (non-regex) match counting and replacement with consistent case handling.
int count_matches(std::string_view content, std::string_view query, bool match_case);
std::pair<std::string, int> replace_all(std::string_view content,
                                        std::string_view query,
                                        std::string_view replacement,
                                        bool match_case);

// Atomically write bytes to target via sibling temp file + fsync + rename.
// Leaves target untouched on any error.
bool atomic_write_file(const std::filesystem::path& target,
                       std::string_view bytes,
                       std::string* err_out = nullptr);

class NotesStore {
public:
    explicit NotesStore(std::filesystem::path storage_dir);

    const std::filesystem::path& storage_dir() const { return storage_dir_; }
    const std::vector<NoteEntry>& notes() const { return notes_; }
    const std::string& active_id() const { return active_id_; }
    const std::string& active_external_path() const { return active_external_path_; }
    bool is_external() const { return !active_external_path_.empty(); }
    std::string active_file_path() const;
    const std::string& active_title() const { return active_title_; }
    const std::string& active_content() const { return active_content_; }
    bool dirty() const { return dirty_; }
    bool active_uses_crlf() const { return active_use_crlf_; }

    int word_count() const { return count_words(active_content_); }
    int line_count() const { return count_lines(active_content_); }

    bool set_active_title(std::string_view title);
    bool set_active_content(std::string_view content);

    void ensure_default_note();
    void refresh_list();

    NotesResult open_note(std::string_view id);
    NotesResult open_external_file(const std::filesystem::path& path);
    NotesResult create_note(std::string_view timestamp_override = {});
    NotesResult save_active();
    NotesResult delete_active();

    int count_active_matches(std::string_view query, bool match_case) const;
    int replace_all_in_active(std::string_view query,
                              std::string_view replacement,
                              bool match_case);

private:
    std::string current_timestamp_stamp() const;

    std::filesystem::path storage_dir_;
    std::vector<NoteEntry> notes_;
    std::string active_id_;
    std::string active_external_path_;
    std::string active_title_;
    std::string active_content_;
    bool active_use_crlf_ = false;
    bool dirty_ = false;
};

}  // namespace finn::apps

#endif  // FINN_APPS_NOTES_CORE_HPP
