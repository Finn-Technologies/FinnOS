// Catalog watch-path resolution for the Start Menu's live refresh.
//
// QFileSystemWatcher can only watch a path that exists. Installers routinely
// create their target directory on first use (~/.local/share/flatpak/exports,
// ~/Applications, a Wine prefix), so watching the final path at login silently
// watches nothing and the first app installed there never appears until the
// shell restarts. The helper walks up to the nearest ancestor that does exist
// so the creation of the missing directory is what wakes the watcher.

#ifndef FINN_SHELL_CATALOG_WATCH_HPP
#define FINN_SHELL_CATALOG_WATCH_HPP

#include <filesystem>
#include <string>
#include <system_error>

namespace finn::shell {

// Returns the nearest existing path at or above `path`, or an empty string
// when nothing in the chain exists (or the root is reached). A directory or
// file that exists already is returned unchanged: file targets (the
// installed list, windows.conf, the OHOS/Android registries, Wine .reg
// files) must stay file watches, because a parent-directory watch does not
// fire for an in-place edit. A missing path falls back to its nearest
// existing ancestor directory.
inline std::string nearest_existing_watch_path(
    const std::string& path,
    const std::filesystem::path& stop_at = "/") {
    if (path.empty()) return {};
    namespace fs = std::filesystem;
    std::error_code ec;
    fs::path current = fs::path(path);
    while (!current.empty()) {
        const bool exists =
            (fs::is_directory(current, ec) && !ec) ||
            (fs::is_regular_file(current, ec) && !ec);
        if (exists) {
            const fs::path canonical = fs::weakly_canonical(current, ec);
            return (ec ? current : canonical).string();
        }
        ec.clear();
        if (current == current.root_path()) return {};
        if (current == stop_at) return {};
        const fs::path parent = current.parent_path();
        if (parent == current) return {};
        current = parent;
    }
    return {};
}

}  // namespace finn::shell

#endif  // FINN_SHELL_CATALOG_WATCH_HPP
