// JNI bridge: loads host-ABI native libraries shipped inside an APK
// (lib/<host abi>/*.so), runs their JNI_OnLoad, honours RegisterNatives,
// and calls native methods directly on the host CPU — this is the
// "performance like native apps" path: no emulation, no container.
// Non-host ABI libraries never reach this code; the installer reports
// them instead of pretending to translate them.
//
// The JNIEnv/JavaVM tables are populated for the documented subset in
// jni_bridge.cpp (class/method/field lookup, Call*Method family, arrays,
// strings, buffers, RegisterNatives, monitor and exception plumbing).
// Local/global reference distinction is not modelled (refs are heap ids).

#ifndef FINN_ANDROID_JNI_BRIDGE_HPP
#define FINN_ANDROID_JNI_BRIDGE_HPP

#include "android/dex_vm.hpp"

#include <string>
#include <vector>

namespace finn::android {

class JniBridge {
public:
    JniBridge();
    ~JniBridge();
    JniBridge(const JniBridge&) = delete;
    JniBridge& operator=(const JniBridge&) = delete;

    // dlopen()s a host-ABI library and calls JNI_OnLoad when present.
    // Failures (missing bionic symbols, wrong machine, ...) are returned
    // in `error` verbatim from dlerror().
    bool load_library(const std::string& path, DexVm& vm, std::string* error = nullptr);

    // DexVm::DispatchFn-compatible native method call.
    bool dispatch(DexVm& vm, const std::string& class_name, const std::string& name,
                  const std::string& signature, const std::vector<VmValue>& args,
                  VmValue* out, std::string* error);

    bool register_native(const std::string& class_descriptor, const std::string& name,
                         const std::string& signature, void* fn);
    bool has_library(const std::string& path) const;
    const std::vector<std::string>& loaded_libraries() const { return loaded_; }
    const std::vector<std::string>& load_failures() const { return failures_; }
    std::size_t registered_count() const;

    // JNI symbol mangling (exposed for tests): Java_<class>_<method> and
    // the long form with the parameter signature appended.
    static std::string mangle_short(const std::string& class_descriptor,
                                    const std::string& method_name);
    static std::string mangle_long(const std::string& class_descriptor,
                                   const std::string& method_name,
                                   const std::string& signature);

    // Internal implementation (defined in jni_bridge.cpp).
    struct Impl;
    Impl* impl_;

private:
    std::vector<std::string> loaded_;
    std::vector<std::string> failures_;
};

}  // namespace finn::android

#endif  // FINN_ANDROID_JNI_BRIDGE_HPP
