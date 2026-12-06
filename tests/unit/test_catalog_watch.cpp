#include "shell/catalog_watch.hpp"

#include <cstdio>
#include <filesystem>
#include <string>
#include <system_error>
#include <unistd.h>

namespace fs = std::filesystem;
namespace {

#define CHECK(condition)                                                     \
    do {                                                                     \
        if (!(condition)) {                                                  \
            std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__,      \
                         __LINE__, #condition);                              \
            return false;                                                    \
        }                                                                    \
    } while (false)

class TempDir {
public:
    TempDir() {
        path_ = fs::temp_directory_path() /
                ("finn-catalog-watch-" + std::to_string(::getpid()));
        std::error_code ec;
        fs::remove_all(path_, ec);
        fs::create_directories(path_, ec);
    }
    ~TempDir() {
        std::error_code ec;
        fs::remove_all(path_, ec);
    }
    std::string path() const { return path_.string(); }

private:
    fs::path path_;
};

// An installer renames a temporary file over the watched path; the watcher
// must be able to re-add the parent directory afterwards.
bool test_existing_path_is_returned() {
    const TempDir dir;
    const std::string resolved =
        finn::shell::nearest_existing_watch_path(dir.path());
    CHECK(!resolved.empty());
    CHECK(fs::is_directory(resolved));
    return true;
}

// The core bug: ~/.local/share/finn/apps does not exist at login. Watching the
// ancestor means creating it is what triggers the refresh.
bool test_missing_leaf_falls_back_to_ancestor() {
    const TempDir dir;
    const std::string missing = dir.path() + "/finn/apps";
    CHECK(!fs::exists(missing));
    const std::string resolved =
        finn::shell::nearest_existing_watch_path(missing);
    CHECK(!resolved.empty());
    CHECK(fs::is_directory(resolved));
    CHECK(fs::equivalent(resolved, fs::weakly_canonical(dir.path())));
    return true;
}

bool test_deep_missing_chain_falls_back_to_nearest_existing() {
    const TempDir dir;
    const std::string nested = dir.path() + "/a/b/c/d";
    std::error_code ec;
    fs::create_directories(dir.path() + "/a", ec);
    const std::string resolved =
        finn::shell::nearest_existing_watch_path(nested);
    CHECK(!resolved.empty());
    CHECK(fs::equivalent(resolved, fs::weakly_canonical(dir.path() + "/a")));
    return true;
}

// A relative or empty path must not throw or return a bogus value.
bool test_empty_path_is_empty() {
    CHECK(finn::shell::nearest_existing_watch_path("").empty());
    return true;
}

// A path whose ancestors do not exist still resolves to a real directory (the
// filesystem root), so a creation at that level can wake the watcher.
bool test_nonexistent_root_resolves_to_existing_dir() {
    const std::string resolved =
        finn::shell::nearest_existing_watch_path("/nonexistent-finn-xyz/abc");
    CHECK(!resolved.empty());
    CHECK(fs::is_directory(resolved));
    return true;
}

// A file target that exists must resolve to itself, not its parent directory:
// /var/lib/finn/installed, windows.conf and the OHOS/Android registries are
// edited in place, and a directory watch does not fire for in-place edits.
bool test_existing_file_is_returned_unchanged() {
    const TempDir dir;
    const std::string target = dir.path() + "/installed";
    {
        std::FILE* f = std::fopen(target.c_str(), "w");
        CHECK(f != nullptr);
        std::fputs("files\n", f);
        std::fclose(f);
    }
    const std::string resolved =
        finn::shell::nearest_existing_watch_path(target);
    CHECK(!resolved.empty());
    CHECK(fs::is_regular_file(resolved));
    CHECK(fs::equivalent(resolved, fs::weakly_canonical(target)));
    return true;
}

// Re-watching after an atomic rename must resolve to the same directory so the
// watch is not lost.
bool test_resolution_is_stable_across_rename() {
    const TempDir dir;
    const std::string target = dir.path() + "/installed";
    {
        std::FILE* f = std::fopen(target.c_str(), "w");
        CHECK(f != nullptr);
        std::fputs("files\n", f);
        std::fclose(f);
    }
    const std::string before = finn::shell::nearest_existing_watch_path(target);
    {
        std::error_code ec;
        fs::rename(target, dir.path() + "/installed.tmp", ec);
        std::FILE* f = std::fopen(target.c_str(), "w");
        CHECK(f != nullptr);
        std::fputs("files\nsettings\n", f);
        std::fclose(f);
    }
    const std::string after = finn::shell::nearest_existing_watch_path(target);
    CHECK(!before.empty());
    CHECK(before == after);
    return true;
}

}  // namespace

int main() {
    bool ok = true;
    ok &= test_existing_path_is_returned();
    ok &= test_missing_leaf_falls_back_to_ancestor();
    ok &= test_deep_missing_chain_falls_back_to_nearest_existing();
    ok &= test_empty_path_is_empty();
    ok &= test_nonexistent_root_resolves_to_existing_dir();
    ok &= test_existing_file_is_returned_unchanged();
    ok &= test_resolution_is_stable_across_rename();
    if (!ok) return 1;
    std::puts("test_catalog_watch: ok");
    return 0;
}
