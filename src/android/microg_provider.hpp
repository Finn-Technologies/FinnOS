// microG-compatible provider built into finn-android (pre-installed, zero
// disk payload: com.google.android.gms / com.google.android.gsf are
// registered as system packages backed by this code, not by APK files).
//
// Scope is deliberately honest: availability probes answer SUCCESS because
// the provider exists; location returns no fix (there is no host location
// source, exactly like a device with location off); GCM/Firebase/Auth
// return their real "no registration / no account" failures instead of
// fabricated tokens. Real microG APKs (org.microg.gms etc.) can still be
// sideloaded through the normal installer and take over these packages.

#ifndef FINN_ANDROID_MICROG_PROVIDER_HPP
#define FINN_ANDROID_MICROG_PROVIDER_HPP

#include "android/dex_vm.hpp"

#include <string>
#include <vector>

namespace finn::android {

inline constexpr const char* kMicrogGmsPackage = "com.google.android.gms";
inline constexpr const char* kMicrogGsfPackage = "com.google.android.gsf";
inline constexpr const char* kMicrogProviderVersion = "FinnOS provider (microG subset)";

bool microg_is_provider_class(std::string_view descriptor);
bool microg_is_provider_package(std::string_view package_name);

// DexVm::DispatchFn-compatible handler for com.google.android.gms/**,
// com.google.android.gcm/** and com.google.firebase/** classes. Returns
// false for anything outside that surface.
bool microg_dispatch(DexVm& vm, const std::string& class_name, const std::string& name,
                     const std::string& signature, const std::vector<VmValue>& args,
                     VmValue* out, std::string* error);

// Registers the two provider packages under `android_root` (idempotent).
// `log` receives one line per action taken; returns false on IO failure.
bool ensure_microg_system_packages(const std::string& android_root,
                                   std::vector<std::string>* log, std::string* error);

}  // namespace finn::android

#endif  // FINN_ANDROID_MICROG_PROVIDER_HPP
