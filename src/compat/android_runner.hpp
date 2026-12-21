#pragma once

#include <string>
#include <vector>

namespace finn::compat {

struct AndroidRuntimeStatus {
    std::string host_android_abi = "arm64-v8a";
    std::string bin = "/usr/bin/apklayer";
    bool ready = false;
    std::string summary;
};

bool is_apk_package_path(const std::string& path);
AndroidRuntimeStatus probe_android_runtime();
std::string apklayer_package(const std::string& desktop_id, const std::string& exec);

}  // namespace finn::compat
