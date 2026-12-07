// Native Android framework layer for finn-android: real implementations of
// the java.* / android.* surface the VM dispatches to when app bytecode
// calls out of its own DEX files. Where a class is not modelled, the
// dispatch defaults it only for framework namespaces and counts every
// default in VmStats (see dex_vm.hpp) so the run report lists it; app
// classes that are missing a method fail with NoSuchMethodError instead.

#ifndef FINN_ANDROID_FRAMEWORK_HPP
#define FINN_ANDROID_FRAMEWORK_HPP

#include "android/android_format.hpp"
#include "android/dex_vm.hpp"

#include <functional>
#include <optional>
#include <string>
#include <vector>

namespace finn::android {

struct FrameworkPackage {
    std::string name;
    std::string package_name;
    std::string version_name;
    std::uint32_t version_code = 0;
    std::string main_activity;
    std::vector<std::string> permissions;
    std::string signer_fingerprint_sha256;
    std::string signer_cert_path;  // absolute path to signer-cert.der, if any
    bool microg_provider = false;
};

struct FrameworkHost {
    std::string package_name;  // the running app's package
    std::string apk_path;      // where its APK lives (ApplicationInfo.sourceDir)
    std::string host_abi;      // Build.SUPPORTED_ABIS / CPU_ABI value
    std::function<std::vector<FrameworkPackage>()> packages;
    // Resolves a compiled resource id to ("layout", "main") style parts.
    std::function<std::optional<std::pair<std::string, std::string>>(
        std::uint32_t resource_id)>
        resolve_resource;
    // The running activity's theme resource id (0 = none declared), and a
    // style attribute lookup following the arsc parent chain.
    std::uint32_t activity_theme = 0;
    std::function<std::optional<std::pair<std::uint8_t, std::uint32_t>>(
        std::uint32_t style_id, std::uint32_t attr_id)>
        theme_attr;
    std::function<bool(std::uint32_t style_id)> style_reaches_framework;
    // Reads an entry from the running APK's assets/ tree.
    std::function<std::optional<std::vector<std::uint8_t>>(const std::string&)>
        read_asset;
    // (width, height) of the FinnOS window the app renders into.
    std::function<std::pair<int, int>()> window_size;
};

class AndroidFramework {
public:
    explicit AndroidFramework(FrameworkHost host);
    ~AndroidFramework();
    AndroidFramework(const AndroidFramework&) = delete;
    AndroidFramework& operator=(const AndroidFramework&) = delete;

    // Seeds android/os/Build* statics. Call once after VM creation, before
    // any app bytecode runs (sget does not dispatch).
    void seed_statics(DexVm& vm);

    // DexVm::DispatchFn-compatible entry point.
    bool dispatch(DexVm& vm, const std::string& class_name, const std::string& name,
                  const std::string& signature, const std::vector<VmValue>& args,
                  VmValue* out, std::string* error);

    static bool is_framework_class(std::string_view descriptor);

    // Internal state, defined in framework_internal.hpp for the two
    // framework translation units.
    struct State;
    State& state_ref();

private:
    State* state_ = nullptr;
};

// Convenience for the installer: an Intent framework object with `action`
// already set, and the per-activity intent slot the framework reads back
// in Activity.getIntent().
std::int32_t framework_create_intent(DexVm& vm, const std::string& action);
void framework_seed_activity_intent(DexVm& vm, std::int32_t activity_ref,
                                    std::int32_t intent_ref);

}  // namespace finn::android

#endif  // FINN_ANDROID_FRAMEWORK_HPP
