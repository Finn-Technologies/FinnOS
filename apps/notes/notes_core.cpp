// Pure C++20 zero-Qt Notes storage, sanitization, CLI parsing, and text logic.

#include "notes_core.hpp"

#include <algorithm>
#include <cerrno>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

namespace finn::apps {

namespace fs = std::filesystem;

namespace {

bool is_ascii_space(unsigned char c) {
    return c == ' ' || c == '\t' || c == '\n' || c == '\r' || c == '\v' || c == '\f';
}

unsigned char ascii_lower(unsigned char c) {
    if (c >= 'A' && c <= 'Z') return static_cast<unsigned char>(c - 'A' + 'a');
    return c;
}

int hex_nibble(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return 10 + (c - 'a');
    if (c >= 'A' && c <= 'F') return 10 + (c - 'A');
    return -1;
}

std::string decode_file_url(std::string_view arg) {
    constexpr std::string_view kScheme = "file://";
    if (arg.size() < kScheme.size() || arg.substr(0, kScheme.size()) != kScheme) {
        return std::string(arg);
    }
    std::string_view rest = arg.substr(kScheme.size());
    constexpr std::string_view kLocalhost = "localhost/";
    if (rest.size() >= kLocalhost.size() && rest.substr(0, kLocalhost.size()) == kLocalhost) {
        rest.remove_prefix(kLocalhost.size() - 1);  // keep leading '/'
    }
    if (rest.empty() || rest.front() != '/') {
        return std::string(arg);
    }
    std::string decoded;
    decoded.reserve(rest.size());
    for (std::size_t i = 0; i < rest.size(); ++i) {
        if (rest[i] == '%' && i + 2 < rest.size()) {
            const int hi = hex_nibble(rest[i + 1]);
            const int lo = hex_nibble(rest[i + 2]);
            if (hi >= 0 && lo >= 0) {
                const char ch = static_cast<char>((hi << 4) | lo);
                if (ch != '\0') {
                    decoded.push_back(ch);
                }
                i += 2;
                continue;
            }
        }
        decoded.push_back(rest[i]);
    }
    return decoded;
}

bool is_value_flag(std::string_view arg) {
    return arg == "--form-factor" || arg == "-f" || arg == "--screenshot" ||
           arg == "--screenshot-delay" || arg == "--open" ||
           arg == "--width" || arg == "--height";
}

bool has_managed_extension(std::string_view filename) {
    return filename.ends_with(".md") || filename.ends_with(".txt");
}

bool write_all_fd(int fd, std::string_view bytes, int* err_no) {
    const char* ptr = bytes.data();
    std::size_t remaining = bytes.size();
    while (remaining > 0) {
        const ssize_t n = ::write(fd, ptr, remaining);
        if (n < 0) {
            if (errno == EINTR) continue;
            if (err_no) *err_no = errno;
            return false;
        }
        ptr += n;
        remaining -= static_cast<std::size_t>(n);
    }
    return true;
}

bool create_exclusive_file(const fs::path& path,
                           std::string_view bytes,
                           bool* already_exists,
                           std::string* err_out) {
    if (already_exists) *already_exists = false;
    const int fd = ::open(path.c_str(), O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0600);
    if (fd < 0) {
        const int saved = errno;
        if (saved == EEXIST && already_exists) *already_exists = true;
        if (err_out) *err_out = std::strerror(saved);
        return false;
    }

    int io_err = 0;
    bool ok = write_all_fd(fd, bytes, &io_err);
    if (ok && ::fsync(fd) != 0 && errno != EINVAL) {
        io_err = errno;
        ok = false;
    }
    if (::close(fd) != 0 && ok) {
        io_err = errno;
        ok = false;
    }
    if (!ok) {
        ::unlink(path.c_str());
        if (err_out) *err_out = std::strerror(io_err ? io_err : EIO);
        return false;
    }
    return true;
}

bool rename_no_clobber(const fs::path& from,
                       const fs::path& to,
                       bool* already_exists,
                       std::string* err_out) {
    if (already_exists) *already_exists = false;
    std::error_code ec;
    if (fs::exists(to, ec)) {
        if (already_exists) *already_exists = true;
        if (err_out) *err_out = "File already exists";
        return false;
    }
    if (::link(from.c_str(), to.c_str()) == 0) {
        if (::unlink(from.c_str()) != 0) {
            const int saved = errno;
            // Roll back the new link only if we failed to remove the old name.
            ::unlink(to.c_str());
            if (err_out) *err_out = std::strerror(saved);
            return false;
        }
        return true;
    }
    const int link_err = errno;
    if (link_err == EEXIST) {
        if (already_exists) *already_exists = true;
        if (err_out) *err_out = "File already exists";
        return false;
    }
    if (link_err == EPERM || link_err == EXDEV || link_err == ENOTSUP || link_err == EOPNOTSUPP) {
        // Fallback for filesystems without hard links (e.g. FAT32/exFAT).
        if (fs::exists(to, ec)) {
            if (already_exists) *already_exists = true;
            if (err_out) *err_out = "File already exists";
            return false;
        }
        if (::rename(from.c_str(), to.c_str()) == 0) {
            return true;
        }
        if (err_out) *err_out = std::strerror(errno);
        return false;
    }
    if (err_out) *err_out = std::strerror(link_err);
    return false;
}

bool read_regular_file(const fs::path& path,
                       std::string* content_out,
                       bool* use_crlf_out,
                       std::string* err_out) {
    const int fd = ::open(path.c_str(), O_RDONLY | O_CLOEXEC);
    if (fd < 0) {
        if (err_out) *err_out = std::strerror(errno);
        return false;
    }
    struct stat st {};
    if (::fstat(fd, &st) != 0) {
        const int saved = errno;
        ::close(fd);
        if (err_out) *err_out = std::strerror(saved);
        return false;
    }
    if (!S_ISREG(st.st_mode)) {
        ::close(fd);
        if (err_out) *err_out = "Not a regular file";
        return false;
    }

    std::string raw;
    if (st.st_size > 0) {
        raw.reserve(static_cast<std::size_t>(st.st_size));
    }
    char buf[16384];
    for (;;) {
        const ssize_t n = ::read(fd, buf, sizeof(buf));
        if (n < 0) {
            if (errno == EINTR) continue;
            const int saved = errno;
            ::close(fd);
            if (err_out) *err_out = std::strerror(saved);
            return false;
        }
        if (n == 0) break;
        raw.append(buf, static_cast<std::size_t>(n));
    }
    ::close(fd);

    bool saw_crlf = false;
    bool saw_bare_lf = false;
    for (std::size_t i = 0; i < raw.size(); ++i) {
        if (raw[i] == '\n') {
            if (i > 0 && raw[i - 1] == '\r') {
                saw_crlf = true;
            } else {
                saw_bare_lf = true;
            }
        }
    }
    const bool use_crlf = saw_crlf && !saw_bare_lf;
    if (use_crlf_out) *use_crlf_out = use_crlf;

    if (!saw_crlf) {
        *content_out = std::move(raw);
    } else {
        std::string normalized;
        normalized.reserve(raw.size());
        for (std::size_t i = 0; i < raw.size(); ++i) {
            if (raw[i] == '\r' && i + 1 < raw.size() && raw[i + 1] == '\n') {
                continue;
            }
            normalized.push_back(raw[i]);
        }
        *content_out = std::move(normalized);
    }
    return true;
}

std::string serialize_line_endings(std::string_view content, bool use_crlf) {
    if (!use_crlf) return std::string(content);
    std::string out;
    out.reserve(content.size() + 32);
    for (std::size_t i = 0; i < content.size(); ++i) {
        if (content[i] == '\n' && (i == 0 || content[i - 1] != '\r')) {
            out.push_back('\r');
        }
        out.push_back(content[i]);
    }
    return out;
}

std::string make_lower_ascii(std::string_view s) {
    std::string out(s.size(), '\0');
    for (std::size_t i = 0; i < s.size(); ++i) {
        out[i] = static_cast<char>(ascii_lower(static_cast<unsigned char>(s[i])));
    }
    return out;
}

}  // namespace

std::string parse_cli_open_target(int argc, const char* const* argv) {
    bool end_of_opts = false;
    for (int i = 1; i < argc; ++i) {
        if (!argv[i]) continue;
        const std::string_view arg(argv[i]);
        if (arg.empty()) continue;
        if (!end_of_opts) {
            if (arg == "--") {
                end_of_opts = true;
                continue;
            }
            if (is_value_flag(arg)) {
                ++i;  // skip flag's value argument
                continue;
            }
            if (arg.front() == '-') {
                continue;
            }
        }
        return decode_file_url(arg);
    }
    return {};
}

bool is_valid_note_id(std::string_view id) {
    if (id.empty() || id == "." || id == "..") return false;
    if (id.front() == '.') return false;
    for (char ch : id) {
        const unsigned char c = static_cast<unsigned char>(ch);
        if (c < 0x20 || c == 0x7f || ch == '/' || ch == '\\') {
            return false;
        }
    }
    return true;
}

std::string sanitize_note_title(std::string_view raw_title) {
    std::string out;
    out.reserve(raw_title.size());
    for (char ch : raw_title) {
        const unsigned char c = static_cast<unsigned char>(ch);
        if (c < 0x20 || c == 0x7f || ch == '/' || ch == '\\') continue;
        out.push_back(ch);
    }

    auto trim = [](std::string& s) {
        std::size_t start = 0;
        while (start < s.size() && is_ascii_space(static_cast<unsigned char>(s[start]))) {
            ++start;
        }
        std::size_t end = s.size();
        while (end > start && is_ascii_space(static_cast<unsigned char>(s[end - 1]))) {
            --end;
        }
        s = s.substr(start, end - start);
    };

    trim(out);
    while (!out.empty() && out.front() == '.') {
        out.erase(out.begin());
    }
    trim(out);

    if (out.empty()) return "Untitled";
    return out;
}

std::string note_stem(std::string_view filename) {
    const std::size_t dot = filename.rfind('.');
    if (dot == std::string_view::npos || dot == 0) {
        return std::string(filename);
    }
    return std::string(filename.substr(0, dot));
}

std::string note_extension(std::string_view filename) {
    const std::size_t dot = filename.rfind('.');
    if (dot == std::string_view::npos || dot == 0 || dot + 1 >= filename.size()) {
        return ".md";
    }
    return std::string(filename.substr(dot));
}

int count_words(std::string_view text) {
    int words = 0;
    bool in_word = false;
    for (char ch : text) {
        if (is_ascii_space(static_cast<unsigned char>(ch))) {
            in_word = false;
        } else if (!in_word) {
            in_word = true;
            ++words;
        }
    }
    return words;
}

int count_lines(std::string_view text) {
    if (text.empty()) return 1;
    int lines = 1;
    for (char ch : text) {
        if (ch == '\n') ++lines;
    }
    return lines;
}

int count_matches(std::string_view content, std::string_view query, bool match_case) {
    if (query.empty() || content.size() < query.size()) return 0;
    std::string hay_storage;
    std::string needle_storage;
    std::string_view hay = content;
    std::string_view needle = query;
    if (!match_case) {
        hay_storage = make_lower_ascii(content);
        needle_storage = make_lower_ascii(query);
        hay = hay_storage;
        needle = needle_storage;
    }
    int count = 0;
    std::size_t pos = 0;
    while ((pos = hay.find(needle, pos)) != std::string_view::npos) {
        ++count;
        pos += needle.size();
    }
    return count;
}

std::pair<std::string, int> replace_all(std::string_view content,
                                        std::string_view query,
                                        std::string_view replacement,
                                        bool match_case) {
    if (query.empty() || content.size() < query.size()) {
        return {std::string(content), 0};
    }
    std::string hay_storage;
    std::string needle_storage;
    std::string_view hay = content;
    std::string_view needle = query;
    if (!match_case) {
        hay_storage = make_lower_ascii(content);
        needle_storage = make_lower_ascii(query);
        hay = hay_storage;
        needle = needle_storage;
    }

    std::string out;
    out.reserve(content.size());
    int replaced = 0;
    std::size_t pos = 0;
    while (true) {
        const std::size_t hit = hay.find(needle, pos);
        if (hit == std::string_view::npos) {
            out.append(content.substr(pos));
            break;
        }
        out.append(content.substr(pos, hit - pos));
        out.append(replacement);
        ++replaced;
        pos = hit + needle.size();
    }
    return {std::move(out), replaced};
}

bool atomic_write_file(const fs::path& target,
                       std::string_view bytes,
                       std::string* err_out) {
    std::error_code ec;
    fs::path write_target = target;
    if (fs::is_symlink(target, ec) && fs::exists(target, ec)) {
        const fs::path resolved = fs::canonical(target, ec);
        if (!ec) write_target = resolved;
    }

    const fs::path parent = write_target.has_parent_path() ? write_target.parent_path() : fs::path(".");
    const std::string base = write_target.filename().string();
    if (base.empty()) {
        if (err_out) *err_out = "Invalid target path";
        return false;
    }

    struct stat existing_stat {};
    const bool had_existing = (::stat(write_target.c_str(), &existing_stat) == 0);

    const std::string tmpl_str = (parent / ("." + base + ".finn-tmp-XXXXXX")).string();
    std::vector<char> tmpl(tmpl_str.begin(), tmpl_str.end());
    tmpl.push_back('\0');

    const int fd = ::mkstemp(tmpl.data());
    if (fd < 0) {
        if (err_out) *err_out = std::strerror(errno);
        return false;
    }
    const std::string tmp_path(tmpl.data());

    const mode_t mode = had_existing ? (existing_stat.st_mode & 0777) : static_cast<mode_t>(0600);
    if (::fchmod(fd, mode) != 0) {
        const int saved = errno;
        ::close(fd);
        ::unlink(tmp_path.c_str());
        if (err_out) *err_out = std::strerror(saved);
        return false;
    }

    int io_err = 0;
    bool ok = write_all_fd(fd, bytes, &io_err);
    if (ok && ::fsync(fd) != 0 && errno != EINVAL) {
        io_err = errno;
        ok = false;
    }
    if (::close(fd) != 0 && ok) {
        io_err = errno;
        ok = false;
    }
    if (!ok) {
        ::unlink(tmp_path.c_str());
        if (err_out) *err_out = std::strerror(io_err ? io_err : EIO);
        return false;
    }

    if (::rename(tmp_path.c_str(), write_target.c_str()) != 0) {
        const int saved = errno;
        ::unlink(tmp_path.c_str());
        if (err_out) *err_out = std::strerror(saved);
        return false;
    }
    return true;
}

NotesStore::NotesStore(fs::path storage_dir) : storage_dir_(std::move(storage_dir)) {
    std::error_code ec;
    fs::create_directories(storage_dir_, ec);
    ensure_default_note();
    refresh_list();
    if (!notes_.empty()) {
        (void)open_note(notes_.front().id);
    }
}

std::string NotesStore::active_file_path() const {
    if (!active_external_path_.empty()) return active_external_path_;
    if (!active_id_.empty()) return (storage_dir_ / active_id_).string();
    return {};
}

bool NotesStore::set_active_title(std::string_view title) {
    if (title == active_title_) return false;
    active_title_ = std::string(title);
    dirty_ = true;
    return true;
}

bool NotesStore::set_active_content(std::string_view content) {
    if (content == active_content_) return false;
    active_content_ = std::string(content);
    dirty_ = true;
    return true;
}

void NotesStore::ensure_default_note() {
    std::error_code ec;
    for (const auto& entry : fs::directory_iterator(storage_dir_, ec)) {
        if (!entry.is_regular_file(ec)) continue;
        const std::string name = entry.path().filename().string();
        if (is_valid_note_id(name) && has_managed_extension(name)) {
            return;
        }
    }
    constexpr std::string_view kWelcome =
        "# Notes\n\nYour notes are saved in `~/Documents/FinnNotes`.\n";
    bool exists = false;
    (void)create_exclusive_file(storage_dir_ / "Welcome.md", kWelcome, &exists, nullptr);
}

void NotesStore::refresh_list() {
    notes_.clear();
    std::error_code ec;
    for (const auto& entry : fs::directory_iterator(storage_dir_, ec)) {
        if (!entry.is_regular_file(ec)) continue;
        const std::string name = entry.path().filename().string();
        if (!is_valid_note_id(name) || !has_managed_extension(name)) continue;

        struct stat st {};
        std::int64_t mtime = 0;
        if (::stat(entry.path().c_str(), &st) == 0) {
            mtime = static_cast<std::int64_t>(st.st_mtime);
        }
        notes_.push_back(NoteEntry{name, note_stem(name), mtime});
    }
    std::sort(notes_.begin(), notes_.end(), [](const NoteEntry& a, const NoteEntry& b) {
        if (a.modified_epoch_sec != b.modified_epoch_sec) {
            return a.modified_epoch_sec > b.modified_epoch_sec;
        }
        return a.id < b.id;
    });
}

NotesResult NotesStore::open_note(std::string_view id) {
    if (!is_valid_note_id(id)) {
        return {false, "Invalid note name", "error"};
    }
    if (!is_external() && id == active_id_) {
        return {true, {}, {}};
    }
    const fs::path path = storage_dir_ / std::string(id);
    std::string content;
    bool use_crlf = false;
    std::string err;
    if (!read_regular_file(path, &content, &use_crlf, &err)) {
        return {false, "Could not open \"" + std::string(id) + "\": " + err, "error"};
    }
    active_external_path_.clear();
    active_id_ = std::string(id);
    active_title_ = note_stem(id);
    active_content_ = std::move(content);
    active_use_crlf_ = use_crlf;
    dirty_ = false;
    return {true, {}, {}};
}

NotesResult NotesStore::open_external_file(const fs::path& path) {
    std::error_code ec;
    const fs::path abs_path = fs::absolute(path, ec);
    if (ec || !fs::exists(abs_path, ec) || !fs::is_regular_file(abs_path, ec)) {
        return {false, "Could not open \"" + path.filename().string() + "\"", "error"};
    }

    // If the file actually lives directly inside storage_dir_ as a managed note,
    // open it as a managed note so sidebar selection and delete semantics stay consistent.
    const fs::path canon_file = fs::canonical(abs_path, ec);
    const fs::path canon_dir = fs::canonical(storage_dir_, ec);
    if (!ec && canon_file.parent_path() == canon_dir) {
        const std::string fname = canon_file.filename().string();
        if (is_valid_note_id(fname) && has_managed_extension(fname)) {
            refresh_list();
            return open_note(fname);
        }
    }

    std::string content;
    bool use_crlf = false;
    std::string err;
    if (!read_regular_file(abs_path, &content, &use_crlf, &err)) {
        return {false, "Could not open \"" + abs_path.filename().string() + "\": " + err, "error"};
    }

    active_external_path_ = abs_path.string();
    active_id_.clear();  // never collide with a managed note of the same basename
    active_title_ = abs_path.filename().string();
    active_content_ = std::move(content);
    active_use_crlf_ = use_crlf;
    dirty_ = false;
    return {true, {}, {}};
}

std::string NotesStore::current_timestamp_stamp() const {
    const std::time_t now = std::time(nullptr);
    struct tm tm_buf {};
    ::localtime_r(&now, &tm_buf);
    char buf[32];
    std::strftime(buf, sizeof(buf), "%Y%m%d-%H%M%S", &tm_buf);
    return std::string(buf);
}

NotesResult NotesStore::create_note(std::string_view timestamp_override) {
    const std::string stamp = timestamp_override.empty()
                                  ? current_timestamp_stamp()
                                  : sanitize_note_title(timestamp_override);
    constexpr std::string_view kInitial = "# New Note\n\n";

    std::string chosen_name;
    std::string last_err;
    for (int suffix = 1; suffix <= 10000; ++suffix) {
        const std::string candidate =
            (suffix == 1)
                ? ("Note-" + stamp + ".md")
                : ("Note-" + stamp + "-" + std::to_string(suffix) + ".md");
        bool already_exists = false;
        if (create_exclusive_file(storage_dir_ / candidate, kInitial, &already_exists, &last_err)) {
            chosen_name = candidate;
            break;
        }
        if (!already_exists) {
            return {false, "Could not create note: " + last_err, "error"};
        }
    }
    if (chosen_name.empty()) {
        return {false, "Could not allocate a unique note name", "error"};
    }

    refresh_list();
    const NotesResult opened = open_note(chosen_name);
    if (!opened.ok) return opened;
    return {true, "Created new note", "success"};
}

NotesResult NotesStore::save_active() {
    const std::string payload = serialize_line_endings(active_content_, active_use_crlf_);

    if (!active_external_path_.empty()) {
        std::string err;
        if (!atomic_write_file(active_external_path_, payload, &err)) {
            return {false, "Could not save \"" + active_title_ + "\": " + err, "error"};
        }
        dirty_ = false;
        return {true, "Saved \"" + active_title_ + "\"", "success"};
    }

    // If all notes were deleted and the user typed new content, create a fresh file on save.
    if (active_id_.empty()) {
        const std::string base = active_title_.empty()
                                     ? ("Note-" + current_timestamp_stamp())
                                     : sanitize_note_title(active_title_);
        std::string chosen_name;
        std::string last_err;
        for (int suffix = 1; suffix <= 10000; ++suffix) {
            const std::string candidate =
                (suffix == 1)
                    ? (base + ".md")
                    : (base + "-" + std::to_string(suffix) + ".md");
            bool already_exists = false;
            if (create_exclusive_file(storage_dir_ / candidate, payload, &already_exists, &last_err)) {
                chosen_name = candidate;
                break;
            }
            if (!already_exists) {
                return {false, "Could not save note: " + last_err, "error"};
            }
        }
        if (chosen_name.empty()) {
            return {false, "Could not allocate a unique note name", "error"};
        }
        active_id_ = chosen_name;
        active_title_ = note_stem(chosen_name);
        dirty_ = false;
        refresh_list();
        return {true, "Saved \"" + active_title_ + "\"", "success"};
    }

    if (!is_valid_note_id(active_id_)) {
        return {false, "Invalid active note name", "error"};
    }

    const std::string ext = note_extension(active_id_);
    const std::string clean_title = sanitize_note_title(active_title_);
    const std::string new_id = clean_title + ext;
    const fs::path old_path = storage_dir_ / active_id_;
    const fs::path new_path = storage_dir_ / new_id;

    std::error_code ec;
    if (new_id != active_id_) {
        if (fs::exists(new_path, ec)) {
            return {false, "A note named \"" + clean_title + "\" already exists", "error"};
        }
        if (fs::exists(old_path, ec)) {
            std::string err;
            if (!atomic_write_file(old_path, payload, &err)) {
                return {false, "Could not save \"" + clean_title + "\": " + err, "error"};
            }
            bool already_exists = false;
            if (!rename_no_clobber(old_path, new_path, &already_exists, &err)) {
                if (already_exists) {
                    return {false, "A note named \"" + clean_title + "\" already exists", "error"};
                }
                return {false, "Could not rename note: " + err, "error"};
            }
            active_id_ = new_id;
        } else {
            bool already_exists = false;
            std::string err;
            if (!create_exclusive_file(new_path, payload, &already_exists, &err)) {
                if (already_exists) {
                    return {false, "A note named \"" + clean_title + "\" already exists", "error"};
                }
                return {false, "Could not save \"" + clean_title + "\": " + err, "error"};
            }
            active_id_ = new_id;
        }
    } else {
        std::string err;
        if (!atomic_write_file(old_path, payload, &err)) {
            return {false, "Could not save \"" + clean_title + "\": " + err, "error"};
        }
    }

    active_title_ = clean_title;
    dirty_ = false;
    refresh_list();
    return {true, "Saved \"" + clean_title + "\"", "success"};
}

NotesResult NotesStore::delete_active() {
    if (!active_external_path_.empty()) {
        return {false, "External files cannot be deleted from Notes", "warning"};
    }
    if (active_id_.empty() || !is_valid_note_id(active_id_)) {
        return {false, "No note selected", "info"};
    }

    const std::string removed_title = active_title_;
    std::error_code ec;
    const bool removed = fs::remove(storage_dir_ / active_id_, ec);
    if (ec || !removed) {
        return {false, "Could not delete \"" + removed_title + "\"", "error"};
    }

    active_id_.clear();
    active_title_.clear();
    active_content_.clear();
    active_use_crlf_ = false;
    dirty_ = false;
    refresh_list();
    if (!notes_.empty()) {
        (void)open_note(notes_.front().id);
    }
    return {true, "Deleted \"" + removed_title + "\"", "info"};
}

int NotesStore::count_active_matches(std::string_view query, bool match_case) const {
    return count_matches(active_content_, query, match_case);
}

int NotesStore::replace_all_in_active(std::string_view query,
                                      std::string_view replacement,
                                      bool match_case) {
    auto [updated, count] = replace_all(active_content_, query, replacement, match_case);
    if (count > 0 && updated != active_content_) {
        active_content_ = std::move(updated);
        dirty_ = true;
    }
    return count;
}

}  // namespace finn::apps
