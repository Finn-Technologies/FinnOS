#include "compat/android_runner.hpp"
#include "compat/desktop_entry.hpp"

#include <cstdlib>
#include <unistd.h>

namespace finn::compat {

bool is_apk_package_path(const std::string& path) {
    return path.size() >= 4 && path[path.size()-4] == '.' &&
           (path[path.size()-3] == 'a' || path[path.size()-3] == 'A') &&
           (path[path.size()-2] == 'p' || path[path.size()-2] == 'P') &&
           (path.back() == 'k' || path.back() == 'K');
}

AndroidRuntimeStatus probe_android_runtime() {
    AndroidRuntimeStatus st;
    const char* data = std::getenv("XDG_DATA_HOME");
    const char* home = std::getenv("HOME");
    std::string root = data && *data ? data : std::string(home ? home : "") + "/.local/share";
    st.ready = access(st.bin.c_str(), X_OK) == 0 &&
               access((root + "/apklayer/runtime/current/runtime.json").c_str(), R_OK) == 0 &&
               access((root + "/apklayer/setup-done").c_str(), R_OK) == 0;
    st.summary = st.ready ? "apklayer • Only install trusted apps. APKs run with your user privileges."
                          : "Run finn-apklayer-setup in Terminal before installing trusted APKs.";
    return st;
}

std::string apklayer_package(const std::string& desktop_id, const std::string& exec) {
    const auto args = expand_desktop_exec(exec);
    if (args.size() != 3 || (args[0] != "/usr/bin/apklayer" &&
        args[0] != "/usr/lib/apklayer/cli/apklayer" && args[0] != "apklayer") ||
        (args[1] != "run" && args[1] != "open")) return {};
    const auto& pkg = args[2];
    if (desktop_id != "apklayer-" + pkg || pkg.empty() || pkg.front() == '.' ||
        pkg.back() == '.' || pkg.find("..") != std::string::npos ||
        pkg.find_first_not_of("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_.") !=
            std::string::npos) return {};
    return pkg;
}

}  // namespace finn::compat
