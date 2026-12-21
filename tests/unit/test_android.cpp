#include "compat/android_runner.hpp"
#include <cassert>

int main() {
    using namespace finn::compat;
    assert(is_apk_package_path("/tmp/Trusted App.ApK"));
    assert(!is_apk_package_path("split.apks"));
    assert(!is_apk_package_path("file.apk.exe"));
    const std::string id = "apklayer-org.example.app";
    assert(apklayer_package(id, "/usr/lib/apklayer/cli/apklayer run org.example.app") == "org.example.app");
    assert(apklayer_package(id, "/usr/bin/apklayer open org.example.app %f") == "org.example.app");
    assert(apklayer_package(id, "apklayer run org.other").empty());
    assert(apklayer_package(id, "apklayer run org.example.app extra").empty());
    assert(apklayer_package("apklayer---help", "apklayer run --help").empty());
    assert(apklayer_package(id, "/tmp/apklayer run org.example.app").empty());
}
