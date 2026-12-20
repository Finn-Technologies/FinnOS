#include "compat/finnapp_installer.hpp"

#include "common/paths.hpp"

#include <algorithm>
#include <cctype>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <sstream>
#include <string_view>
#include <sys/wait.h>
#include <unistd.h>

namespace fs = std::filesystem;

namespace finn::compat {
namespace {

bool ends_with_ci(std::string_view s, std::string_view suffix) {
    if (s.size() < suffix.size()) return false;
    const std::size_t off = s.size() - suffix.size();
    for (std::size_t i = 0; i < suffix.size(); ++i) {
        if (std::tolower(static_cast<unsigned char>(s[off + i])) !=
            std::tolower(static_cast<unsigned char>(suffix[i]))) {
            return false;
        }
    }
    return true;
}

std::string trim(std::string_view s) {
    const std::size_t a = s.find_first_not_of(" \t\r\n");
    if (a == std::string_view::npos) return {};
    const std::size_t b = s.find_last_not_of(" \t\r\n");
    return std::string(s.substr(a, b - a + 1));
}

std::string slugify(std::string_view s) {
    std::string out;
    bool dash = false;
    for (char c : s) {
        const unsigned char uc = static_cast<unsigned char>(c);
        if (std::isalnum(uc)) {
            out.push_back(static_cast<char>(std::tolower(uc)));
            dash = false;
        } else if (!dash && !out.empty()) {
            out.push_back('-');
            dash = true;
        }
    }
    while (!out.empty() && out.back() == '-') out.pop_back();
    return out.empty() ? "finn-app" : out;
}

std::string default_apps_root() {
    if (const char* home = std::getenv("HOME"); home && *home) {
        return std::string(home) + "/" + kUserAppsRel;
    }
    return "/tmp/finn-apps";
}

std::string default_desktop_dir() {
    if (const char* home = std::getenv("HOME"); home && *home) {
        return std::string(home) + "/.local/share/applications";
    }
    return "/tmp/finn-desktop";
}

std::string shell_quote(const std::string& value) {
    std::string out = "'";
    for (char c : value) {
        if (c == '\'') out += "'\\''";
        else out.push_back(c);
    }
    out.push_back('\'');
    return out;
}

bool run_command(const std::string& command) {
    const int status = std::system(command.c_str());
    return status != -1 && WIFEXITED(status) && WEXITSTATUS(status) == 0;
}

struct ArchiveTemp {
    std::string path;
    ArchiveTemp() {
        char pattern[] = "/tmp/finn-finnapp-XXXXXX";
        char* made = ::mkdtemp(pattern);
        if (made) path = made;
    }
    ~ArchiveTemp() {
        if (!path.empty()) {
            std::error_code ec;
            fs::remove_all(path, ec);
        }
    }
};

bool safe_leaf(std::string_view name) {
    return !name.empty() && name != "." && name != ".." &&
           name.find('/') == std::string_view::npos &&
           name.find('\\') == std::string_view::npos;
}

std::string json_string_field(const std::string& json, std::string_view key) {
    const std::string needle = "\"" + std::string(key) + "\"";
    std::size_t pos = 0;
    while ((pos = json.find(needle, pos)) != std::string::npos) {
        std::size_t i = pos + needle.size();
        while (i < json.size() && std::isspace(static_cast<unsigned char>(json[i]))) ++i;
        if (i >= json.size() || json[i] != ':') {
            pos = i;
            continue;
        }
        ++i;
        while (i < json.size() && std::isspace(static_cast<unsigned char>(json[i]))) ++i;
        if (i >= json.size()) return {};
        if (json[i] != '"') {
            const std::size_t start = i;
            while (i < json.size() && json[i] != ',' && json[i] != '}' &&
                   !std::isspace(static_cast<unsigned char>(json[i]))) {
                ++i;
            }
            return json.substr(start, i - start);
        }
        ++i;
        std::string out;
        while (i < json.size() && json[i] != '"') {
            char c = json[i++];
            if (c != '\\' || i >= json.size()) {
                out.push_back(c);
                continue;
            }
            const char e = json[i++];
            switch (e) {
                case '"': out.push_back('"'); break;
                case '\\': out.push_back('\\'); break;
                case '/': out.push_back('/'); break;
                case 'n': out.push_back('\n'); break;
                case 't': out.push_back('\t'); break;
                case 'r': out.push_back('\r'); break;
                case 'b': out.push_back('\b'); break;
                case 'f': out.push_back('\f'); break;
                case 'u': {
                    if (i + 4 <= json.size()) {
                        unsigned cp = 0;
                        for (int k = 0; k < 4; ++k) {
                            const char h = json[i + k];
                            cp <<= 4;
                            if (h >= '0' && h <= '9') cp |= static_cast<unsigned>(h - '0');
                            else if (h >= 'a' && h <= 'f') cp |= static_cast<unsigned>(h - 'a' + 10);
                            else if (h >= 'A' && h <= 'F') cp |= static_cast<unsigned>(h - 'A' + 10);
                        }
                        i += 4;
                        if (cp < 0x80) {
                            out.push_back(static_cast<char>(cp));
                        } else if (cp < 0x800) {
                            out.push_back(static_cast<char>(0xC0 | (cp >> 6)));
                            out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
                        } else {
                            out.push_back(static_cast<char>(0xE0 | (cp >> 12)));
                            out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3F)));
                            out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
                        }
                    }
                    break;
                }
                default: out.push_back(e); break;
            }
        }
        return out;
    }
    return {};
}

// tar -tf listing check: rejects absolute paths, parent segments and members
// outside the allowed prefixes before anything is extracted.
bool tar_members_safe(const std::string& archive, bool zstd,
                      const std::vector<std::string>& allowed_prefixes,
                      std::string* error) {
    std::string reader = "tar -tf " + shell_quote(archive);
    if (zstd) reader = "zstd -q -d -c " + shell_quote(archive) + " | tar -tf -";
    FILE* pipe = ::popen(reader.c_str(), "r");
    if (!pipe) {
        if (error) *error = "cannot list archive members";
        return false;
    }
    char buffer[1024];
    bool ok = true;
    while (std::fgets(buffer, sizeof(buffer), pipe)) {
        std::string name(buffer);
        while (!name.empty() && (name.back() == '\n' || name.back() == '\r')) name.pop_back();
        if (name.rfind("./", 0) == 0) name = name.substr(2);
        if (name.empty()) continue;
        if (name.front() == '/' || name.find("..") != std::string::npos) {
            if (error) *error = "unsafe archive member: " + name;
            ok = false;
            break;
        }
        if (!allowed_prefixes.empty()) {
            const bool allowed = std::any_of(
                allowed_prefixes.begin(), allowed_prefixes.end(),
                [&](const std::string& prefix) { return name.rfind(prefix, 0) == 0; });
            if (!allowed) {
                if (error) *error = "unexpected archive member: " + name;
                ok = false;
                break;
            }
        }
    }
    const int status = ::pclose(pipe);
    if (!ok) return false;
    if (status == -1 || !WIFEXITED(status) || WEXITSTATUS(status) != 0) {
        if (error) *error = "archive listing failed";
        return false;
    }
    return true;
}

// Unpacks the outer archive into `tmp` and fills `meta` from manifest.json.
bool extract_finnapp_archive(const std::string& archive_path, const ArchiveTemp& tmp,
                             FinnAppMeta* meta, std::string* error) {
    if (tmp.path.empty()) {
        if (error) *error = "cannot create temporary directory";
        return false;
    }
    if (!is_finnapp_archive(archive_path)) {
        if (error) *error = "not a finnapp-v1 archive: " + archive_path;
        return false;
    }
    std::string listing_error;
    if (!tar_members_safe(archive_path, false,
                          {"manifest.json", "manifest.sig", "payload.tar.zst"},
                          &listing_error)) {
        if (error) *error = listing_error;
        return false;
    }
    if (!run_command("tar -xf " + shell_quote(archive_path) + " -C " + shell_quote(tmp.path))) {
        if (error) *error = "cannot unpack archive";
        return false;
    }
    std::error_code ec;
    const fs::path manifest_file = fs::path(tmp.path) / "manifest.json";
    const fs::path payload_file = fs::path(tmp.path) / "payload.tar.zst";
    if (!fs::is_regular_file(manifest_file, ec) ||
        !fs::is_regular_file(payload_file, ec)) {
        if (error) *error = "archive is missing manifest.json or payload.tar.zst";
        return false;
    }
    std::ifstream in(manifest_file);
    std::stringstream buffer;
    buffer << in.rdbuf();
    const std::string json = buffer.str();

    FinnAppMeta parsed;
    parsed.bundle_path = archive_path;
    parsed.id = json_string_field(json, "id");
    parsed.name = json_string_field(json, "name");
    parsed.version = json_string_field(json, "version");
    parsed.note = json_string_field(json, "summary");
    parsed.category = json_string_field(json, "category");
    if (parsed.category.empty()) parsed.category = "System";
    parsed.exec_rel = json_string_field(json, "executable");
    parsed.icon_rel = json_string_field(json, "icon");
    const std::size_t slash = parsed.exec_rel.find_last_of('/');
    if (slash != std::string::npos) parsed.exec_rel = parsed.exec_rel.substr(slash + 1);
    const std::size_t icon_slash = parsed.icon_rel.find_last_of('/');
    if (icon_slash != std::string::npos) parsed.icon_rel = parsed.icon_rel.substr(icon_slash + 1);
    if (!safe_leaf(parsed.id) || parsed.name.empty() || parsed.version.empty() ||
        !safe_leaf(parsed.exec_rel)) {
        if (error) *error = "manifest.json is missing id, name, version or executable";
        return false;
    }
    if (!parsed.icon_rel.empty() && !safe_leaf(parsed.icon_rel)) {
        if (error) *error = "manifest.json icon must be a file name";
        return false;
    }
    parsed.valid = true;
    if (meta) *meta = parsed;
    return true;
}

}  // namespace

bool is_finnapp_bundle(const std::string& path) {
    if (!ends_with_ci(path, ".finnapp")) return false;
    std::error_code ec;
    return fs::is_directory(path, ec) &&
           fs::is_regular_file(fs::path(path) / "manifest.conf", ec);
}

FinnAppMeta inspect_finnapp(const std::string& bundle_path) {
    FinnAppMeta m;
    m.bundle_path = bundle_path;
    std::error_code ec;
    if (!fs::is_directory(bundle_path, ec)) {
        m.error = "not a .finnapp directory: " + bundle_path;
        return m;
    }
    const fs::path mf = fs::path(bundle_path) / "manifest.conf";
    std::ifstream in(mf);
    if (!in) {
        m.error = "missing manifest.conf inside .finnapp bundle";
        return m;
    }
    std::string line;
    while (std::getline(in, line)) {
        const std::string t = trim(line);
        if (t.empty() || t[0] == '#') continue;
        const std::size_t eq = t.find('=');
        if (eq == std::string::npos) continue;
        const std::string k = trim(t.substr(0, eq));
        const std::string v = trim(t.substr(eq + 1));
        if (k == "id") m.id = v;
        else if (k == "name") m.name = v;
        else if (k == "version") m.version = v;
        else if (k == "exec") m.exec_rel = v;
        else if (k == "icon") m.icon_rel = v;
        else if (k == "category") m.category = v;
        else if (k == "note" || k == "comment") m.note = v;
    }
    if (m.name.empty()) m.name = fs::path(bundle_path).stem().string();
    if (m.id.empty()) m.id = slugify(m.name);
    if (m.exec_rel.empty()) {
        m.error = "manifest.conf missing exec= entry";
        return m;
    }
    if (!fs::is_regular_file(fs::path(bundle_path) / m.exec_rel, ec)) {
        m.error = "declared executable missing: " + m.exec_rel;
        return m;
    }
    m.valid = true;
    return m;
}

FinnAppInstallResult install_finnapp(const std::string& bundle_path,
                                     const std::string& apps_root,
                                     const std::string& desktop_dir) {
    FinnAppInstallResult res;
    res.meta = inspect_finnapp(bundle_path);
    if (!res.meta.valid) {
        res.error = res.meta.error;
        return res;
    }
    const std::string root = apps_root.empty() ? default_apps_root() : apps_root;
    const std::string desk = desktop_dir.empty() ? default_desktop_dir() : desktop_dir;
    const std::string safe_id = slugify(res.meta.id);

    std::error_code ec;
    fs::create_directories(root, ec);
    fs::create_directories(desk, ec);

    const fs::path dst_dir = fs::path(root) / (safe_id + ".finnapp");
    fs::remove_all(dst_dir, ec);
    ec.clear();
    fs::copy(bundle_path, dst_dir, fs::copy_options::recursive | fs::copy_options::overwrite_existing, ec);
    if (ec) {
        res.error = "failed to copy bundle: " + ec.message();
        return res;
    }

    const fs::path bin_path = dst_dir / res.meta.exec_rel;
    fs::permissions(bin_path,
                    fs::perms::owner_exec | fs::perms::group_exec | fs::perms::others_exec,
                    fs::perm_options::add, ec);

    std::string icon_field = "app-grid.svg";
    if (!res.meta.icon_rel.empty() && fs::is_regular_file(dst_dir / res.meta.icon_rel, ec)) {
        icon_field = (dst_dir / res.meta.icon_rel).string();
    }

    const fs::path manifest_file = fs::path(root) / (safe_id + ".manifest");
    {
        std::ofstream mf(manifest_file, std::ios::trunc);
        if (!mf) {
            res.error = "failed to write manifest: " + manifest_file.string();
            return res;
        }
        mf << safe_id << "|" << res.meta.name << "|" << icon_field << "|"
           << bin_path.string() << "|" << res.meta.note << "|native|"
           << res.meta.category << "\n";
    }

    const fs::path desktop_file = fs::path(desk) / ("finn-app-" + safe_id + ".desktop");
    {
        std::ofstream df(desktop_file, std::ios::trunc);
        if (df) {
            df << "[Desktop Entry]\n"
               << "Type=Application\n"
               << "Name=" << res.meta.name << "\n"
               << "Comment=" << (res.meta.note.empty() ? "FinnOS native application" : res.meta.note) << "\n"
               << "Exec=" << bin_path.string() << "\n"
               << "Icon=" << icon_field << "\n"
               << "Categories=" << res.meta.category << ";\n";
        }
    }

    res.ok = true;
    res.install_dir = dst_dir.string();
    res.manifest_path = manifest_file.string();
    res.desktop_path = desktop_file.string();
    return res;
}

bool is_finnapp_archive(const std::string& path) {
    if (!ends_with_ci(path, ".finnapp")) return false;
    std::error_code ec;
    if (!fs::is_regular_file(path, ec)) return false;
    std::ifstream in(path, std::ios::binary);
    if (!in) return false;
    char header[512] = {};
    in.read(header, sizeof(header));
    if (in.gcount() < 262) return false;
    // POSIX USTAR magic sits at offset 257. finn-sdk writes USTAR archives.
    return std::string_view(header + 257, 5) == "ustar";
}

FinnAppMeta inspect_finnapp_archive(const std::string& archive_path) {
    FinnAppMeta meta;
    ArchiveTemp tmp;
    std::string error;
    if (!extract_finnapp_archive(archive_path, tmp, &meta, &error)) {
        meta.valid = false;
        meta.error = error;
    }
    return meta;
}

FinnAppInstallResult install_finnapp_archive(const std::string& archive_path,
                                             const std::string& apps_root,
                                             const std::string& desktop_dir) {
    FinnAppInstallResult res;
    ArchiveTemp tmp;
    std::string error;
    FinnAppMeta meta;
    if (!extract_finnapp_archive(archive_path, tmp, &meta, &error)) {
        res.error = error;
        return res;
    }
    res.meta = meta;

    const std::string payload_dir = tmp.path + "/payload";
    std::error_code ec;
    fs::create_directories(payload_dir, ec);
    const std::string unpack_cmd =
        "zstd -q -d -c " + shell_quote(tmp.path + "/payload.tar.zst") + " > " +
        shell_quote(tmp.path + "/payload.tar") + " && tar -xf " +
        shell_quote(tmp.path + "/payload.tar") + " -C " + shell_quote(payload_dir);
    if (!run_command(unpack_cmd)) {
        res.error = "cannot unpack payload.tar.zst";
        return res;
    }
    const std::string payload_archive = tmp.path + "/payload.tar";
    if (!tar_members_safe(payload_archive, false, {"bin/", "share/"}, &error)) {
        res.error = error;
        return res;
    }

    const fs::path binary = fs::path(payload_dir) / "bin" / meta.exec_rel;
    if (!fs::is_regular_file(binary, ec)) {
        res.error = "payload is missing bin/" + meta.exec_rel;
        return res;
    }

    const fs::path bundle = fs::path(tmp.path) / "bundle" / (meta.id + ".finnapp");
    fs::create_directories(bundle, ec);
    fs::copy_file(binary, bundle / meta.exec_rel, fs::copy_options::overwrite_existing, ec);
    if (ec) {
        res.error = "cannot stage executable: " + ec.message();
        return res;
    }
    std::string icon_field = "app-grid.svg";
    if (!meta.icon_rel.empty()) {
        const fs::path icon_src = fs::path(payload_dir) / "share" / "icons" / meta.icon_rel;
        if (fs::is_regular_file(icon_src, ec)) {
            fs::copy_file(icon_src, bundle / meta.icon_rel,
                          fs::copy_options::overwrite_existing, ec);
            if (!ec) icon_field = meta.icon_rel;
        }
    }
    {
        std::ofstream conf(bundle / "manifest.conf", std::ios::trunc);
        if (!conf) {
            res.error = "cannot write manifest.conf";
            return res;
        }
        conf << "id=" << meta.id << "\n"
             << "name=" << meta.name << "\n"
             << "version=" << meta.version << "\n"
             << "exec=" << meta.exec_rel << "\n"
             << "icon=" << icon_field << "\n"
             << "category=" << meta.category << "\n"
             << "note=" << meta.note << "\n";
    }

    return install_finnapp(bundle.string(), apps_root, desktop_dir);
}

bool uninstall_finnapp(const std::string& app_id,
                       const std::string& apps_root,
                       const std::string& desktop_dir,
                       std::string* error) {
    if (app_id.empty()) {
        if (error) *error = "empty app id";
        return false;
    }
    const std::string root = apps_root.empty() ? default_apps_root() : apps_root;
    const std::string desk = desktop_dir.empty() ? default_desktop_dir() : desktop_dir;
    const std::string safe_id = slugify(app_id);

    std::error_code ec;
    const fs::path dst_dir = fs::path(root) / (safe_id + ".finnapp");
    const fs::path manifest_file = fs::path(root) / (safe_id + ".manifest");
    const fs::path desktop_file = fs::path(desk) / ("finn-app-" + safe_id + ".desktop");

    bool removed = false;
    if (fs::exists(dst_dir, ec)) {
        fs::remove_all(dst_dir, ec);
        removed = true;
    }
    if (fs::exists(manifest_file, ec)) {
        fs::remove(manifest_file, ec);
        removed = true;
    }
    if (fs::exists(desktop_file, ec)) {
        fs::remove(desktop_file, ec);
        removed = true;
    }
    if (!removed) {
        if (error) *error = "native .finnapp not found: " + safe_id;
        return false;
    }
    return true;
}

}  // namespace finn::compat
