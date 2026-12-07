// Built-in microG provider: see microg_provider.hpp for the honesty
// contract. Availability probes succeed (the provider exists); anything
// that would require Google servers, an account, or a forged attestation
// fails with the same errors a real offline microG install produces.

#include "android/microg_provider.hpp"

#include <sys/stat.h>

#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <random>

namespace fs = std::filesystem;

namespace finn::android {
namespace {

std::string slugify(std::string_view s) {
    std::string out;
    bool prev_dash = false;
    for (char c : s) {
        const unsigned char uc = static_cast<unsigned char>(c);
        if (std::isalnum(uc)) {
            out.push_back(static_cast<char>(std::tolower(uc)));
            prev_dash = false;
        } else if (!prev_dash && !out.empty()) {
            out.push_back('-');
            prev_dash = true;
        }
    }
    while (!out.empty() && out.back() == '-') out.pop_back();
    return out.empty() ? "android-app" : out;
}

std::int32_t make_task(DexVm& vm, bool success, std::int32_t result_ref,
                       std::int32_t exception_ref) {
    const std::int32_t ref =
        vm.new_framework_object("Lcom/google/android/gms/tasks/Task;", "task");
    if (VmFrameworkObject* fo = vm.framework_get(ref)) {
        fo->ints["success"] = success ? 1 : 0;
        fo->refs.push_back(result_ref);
        fo->refs.push_back(exception_ref);
    }
    return ref;
}

std::string return_type_of(const std::string& signature) {
    const std::size_t close = signature.rfind(')');
    if (close == std::string::npos || close + 1u >= signature.size()) return "V";
    return signature.substr(close + 1u);
}

bool default_gms_call(DexVm& vm, const std::string& cls, const std::string& name,
                      const std::string& sig, const std::vector<VmValue>& args,
                      VmValue* out) {
    vm.note_framework_default(cls);
    const std::string ret = return_type_of(sig);
    if (name == "<init>") {
        if (!args.empty() && args[0].ref >= 0 && !vm.framework_get(args[0].ref))
            vm.ensure_framework_object(args[0].ref, "gms-default");
        *out = args.empty() ? VmValue::null_object() : args[0];
        return true;
    }
    if (ret == "V") { *out = VmValue{}; return true; }
    if (ret == "J") { *out = VmValue::wide(0); return true; }
    if (ret == "F") { *out = VmValue::floating(0.0f); return true; }
    if (ret == "D") { *out = VmValue::doubling(0.0); return true; }
    if (ret.size() == 1u) { *out = VmValue::integer(0); return true; }
    if (!ret.empty() && ret.front() == '[') {
        *out = VmValue::object(vm.alloc_array(ret.substr(1), 0));
        return true;
    }
    *out = VmValue::object(vm.new_framework_object(ret, "gms-default"));
    return true;
}

std::string instance_id_for(DexVm& vm) {
    const fs::path dir = fs::path(vm.config().data_dir);
    std::error_code ec;
    fs::create_directories(dir, ec);
    const fs::path path = dir / "microg_instance_id";
    std::string id;
    std::ifstream in(path);
    if (in) std::getline(in, id);
    if (id.empty()) {
        unsigned char raw[8] = {};
        std::ifstream rnd("/dev/urandom", std::ios::binary);
        if (rnd) rnd.read(reinterpret_cast<char*>(raw), 8);
        else {
            std::mt19937_64 rng(std::random_device{}());
            const std::uint64_t v = rng();
            std::memcpy(raw, &v, 8);
        }
        char buf[17];
        for (int i = 0; i < 8; ++i) std::snprintf(buf + i * 2, 3, "%02x", raw[i]);
        buf[16] = '\0';
        id = buf;
        std::ofstream out(path, std::ios::trunc);
        out << id << "\n";
    }
    return id;
}

}  // namespace

bool microg_is_provider_class(std::string_view descriptor) {
    return descriptor.rfind("Lcom/google/android/gms/", 0) == 0 ||
           descriptor.rfind("Lcom/google/android/gcm/", 0) == 0 ||
           descriptor.rfind("Lcom/google/firebase/", 0) == 0;
}

bool microg_is_provider_package(std::string_view package_name) {
    return package_name == kMicrogGmsPackage || package_name == kMicrogGsfPackage;
}

bool microg_dispatch(DexVm& vm, const std::string& class_name, const std::string& name,
                     const std::string& signature, const std::vector<VmValue>& args,
                     VmValue* out, std::string* error) {
    (void)error;
    const std::int32_t receiver = args.empty() ? -1 : args[0].ref;
    VmFrameworkObject* rfo = receiver >= 0 ? vm.framework_get(receiver) : nullptr;

    // ---- Tasks (declared on Task, or any receiver holding a task) ----
    if (class_name == "Lcom/google/android/gms/tasks/Task;" ||
        (rfo && rfo->kind == "task")) {
        if (!rfo) return false;
        if (name == "isComplete") { *out = VmValue::integer(1); return true; }
        if (name == "isSuccessful") {
            *out = VmValue::integer(rfo->ints["success"] ? 1 : 0);
            return true;
        }
        if (name == "isCanceled") { *out = VmValue::integer(0); return true; }
        if (name == "getResult") {
            if (!rfo->ints["success"]) {
                const std::int32_t exc = rfo->refs.size() > 1u ? rfo->refs[1] : -1;
                if (exc >= 0)
                    throw VmThrow{exc, vm.class_of(exc),
                                  vm.string_value_of(
                                      vm.get_field(exc, "message", "Ljava/lang/String;").ref)};
                vm.throw_exception("Ljava/lang/RuntimeException;", "task failed");
            }
            *out = VmValue::object(rfo->refs.empty() ? -1 : rfo->refs[0]);
            return true;
        }
        if (name == "getException") {
            *out = VmValue::object(rfo->refs.size() > 1u ? rfo->refs[1] : -1);
            return true;
        }
        if (name == "addOnCompleteListener" || name == "addOnSuccessListener" ||
            name == "addOnFailureListener") {
            const std::int32_t listener = args.size() > 1u ? args[1].ref : -1;
            if (listener >= 0) {
                const char* method = name == "addOnCompleteListener"
                                         ? "onComplete"
                                         : name == "addOnSuccessListener" ? "onSuccess"
                                                                          : "onFailure";
                const bool should_fire =
                    name == "addOnCompleteListener" ||
                    (name == "addOnSuccessListener" && rfo->ints["success"]) ||
                    (name == "addOnFailureListener" && !rfo->ints["success"]);
                if (should_fire) {
                    const VmCallResult r =
                        vm.invoke_virtual(listener, method,
                                          "(Lcom/google/android/gms/tasks/Task;)V",
                                          {VmValue::object(receiver)});
                    if (!r.ok)
                        vm.log_line(std::string("microG task listener ") + method +
                                    " failed: " +
                                    (r.error.empty() ? r.exception_class : r.error));
                }
            }
            *out = VmValue::object(receiver);
            return true;
        }
        if (name == "addOnCanceledListener") {
            // Completed tasks are never canceled, so it simply never fires.
            *out = VmValue::object(receiver);
            return true;
        }
        if (name == "continueWith" || name == "continueWithTask") {
            const std::int32_t exc = vm.make_exception(
                "Ljava/lang/UnsupportedOperationException;",
                "task continuations are not bridged by the FinnOS microG provider");
            *out = VmValue::object(make_task(vm, false, -1, exc));
            return true;
        }
        return false;
    }

    // ---- Availability probes ----
    if (class_name == "Lcom/google/android/gms/common/GooglePlayServicesUtil;" ||
        class_name == "Lcom/google/android/gms/common/GoogleApiAvailability;") {
        if (name == "isGooglePlayServicesAvailable") {
            *out = VmValue::integer(0);  // ConnectionResult.SUCCESS
            return true;
        }
        if (name == "getDialog" || name == "getErrorDialog" ||
            name == "getRemoteInAppNotificationDialog") {
            *out = VmValue::null_object();
            return true;
        }
        if (name == "getErrorString") {
            *out = VmValue::object(vm.alloc_string(""));
            return true;
        }
        if (name == "isUserResolvableError") { *out = VmValue::integer(0); return true; }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }
    if (class_name == "Lcom/google/android/gms/common/ConnectionResult;") {
        if (name == "<init>") {
            VmFrameworkObject& fo = vm.ensure_framework_object(receiver, "connection-result");
            fo.ints["code"] = args.size() > 1u ? args[1].i32() : 0;
            *out = args[0];
            return true;
        }
        if (name == "getErrorCode") {
            *out = VmValue::integer(
                rfo && rfo->ints.count("code") ? static_cast<std::int32_t>(rfo->ints["code"]) : 0);
            return true;
        }
        if (name == "isSuccess") {
            const std::int64_t code =
                rfo && rfo->ints.count("code") ? rfo->ints["code"] : 0;
            *out = VmValue::integer(code == 0 ? 1 : 0);
            return true;
        }
        if (name == "getErrorMessage") {
            *out = VmValue::object(vm.alloc_string(""));
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }

    // ---- Location ----
    if (class_name == "Lcom/google/android/gms/location/LocationServices;" ||
        class_name == "Lcom/google/android/gms/location/FusedLocationProviderClient;") {
        if (name == "getFusedLocationProviderClient") {
            *out = VmValue::object(vm.new_framework_object(
                "Lcom/google/android/gms/location/FusedLocationProviderClient;",
                "location-client"));
            return true;
        }
        if (name == "getLastLocation" || name == "getCurrentLocation") {
            // No host location source: a completed task with a null fix,
            // exactly what Android returns with location unavailable.
            *out = VmValue::object(make_task(vm, true, -1, -1));
            return true;
        }
        if (name == "requestLocationUpdates") {
            vm.log_line("microG location: updates requested but no host location "
                        "source is available in finn-android; no fixes will arrive");
            *out = VmValue::object(make_task(vm, true, -1, -1));
            return true;
        }
        if (name == "removeLocationUpdates" || name == "flushLocations") {
            *out = VmValue::object(make_task(vm, true, -1, -1));
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }
    if (class_name == "Lcom/google/android/gms/location/LocationRequest;") {
        if (name == "create") {
            *out = VmValue::object(vm.new_framework_object(
                "Lcom/google/android/gms/location/LocationRequest;",
                "location-request"));
            return true;
        }
        if (name == "setInterval" || name == "setFastestInterval" ||
            name == "setPriority" || name == "setSmallestDisplacement" ||
            name == "setExpirationDuration" || name == "setMaxUpdateDelayMillis") {
            *out = receiver >= 0 ? VmValue::object(receiver) : VmValue::null_object();
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }
    if (class_name == "Lcom/google/android/gms/location/SettingsClient;" ||
        class_name == "Lcom/google/android/gms/location/LocationSettings;") {
        if (name == "checkLocationSettings") {
            // No host location source exists, so settings are reported as
            // unsatisfied (a failed task), never as a successful response.
            const std::int32_t exc = vm.make_exception(
                "Lcom/google/android/gms/common/api/ResolvableApiException;",
                "location unavailable on this FinnOS host");
            *out = VmValue::object(make_task(vm, false, -1, exc));
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }

    // ---- GCM (legacy + InstanceID) ----
    if (class_name == "Lcom/google/android/gcm/GCMRegistrar;") {
        if (name == "getRegistrationId") {
            *out = VmValue::object(vm.alloc_string(""));  // unregistered
            return true;
        }
        if (name == "isRegistered") { *out = VmValue::integer(0); return true; }
        if (name == "register" || name == "unregister") {
            vm.log_line("microG GCM: registration requires Google push servers; "
                        "not registered (offline provider)");
            *out = VmValue{};
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }
    if (class_name == "Lcom/google/android/gms/iid/InstanceID;" ||
        class_name == "Lcom/google/android/gms/cloudmessaging/CloudMessaging;") {
        if (name == "getInstance") {
            *out = VmValue::object(vm.new_framework_object(
                "Lcom/google/android/gms/iid/InstanceID;", "instance-id"));
            return true;
        }
        if (name == "getId") {
            *out = VmValue::object(vm.alloc_string(instance_id_for(vm)));
            return true;
        }
        if (name == "getToken" || name == "getCreationTime") {
            vm.throw_exception(
                "Ljava/io/IOException;",
                "microG provider: no GCM registration (offline)");
        }
        if (name == "deleteToken") { *out = VmValue::object(vm.alloc_string("")); return true; }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }

    // ---- Auth ----
    if (class_name == "Lcom/google/android/gms/auth/GoogleAuthUtil;") {
        if (name == "getToken" || name == "getTokenWithNotification" ||
            name == "getTokenWithAccount" || name == "getAccountId") {
            vm.throw_exception(
                "Ljava/io/IOException;",
                "microG provider: no Google account is signed in on FinnOS");
        }
        if (name == "clearToken") { *out = VmValue{}; return true; }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }
    if (class_name == "Lcom/google/android/gms/auth/api/signin/GoogleSignIn;") {
        if (name == "getLastSignedInAccount" || name == "getSignedInAccountFromIntent") {
            *out = VmValue::null_object();  // not signed in (real Android value)
            return true;
        }
        if (name == "isSignedIn") { *out = VmValue::integer(0); return true; }
        if (name == "silentSignIn") {
            const std::int32_t exc = vm.make_exception(
                "Lcom/google/android/gms/common/api/ApiException;",
                "SIGN_IN_REQUIRED (10)");
            *out = VmValue::object(make_task(vm, false, -1, exc));
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }
    if (class_name == "Lcom/google/android/gms/auth/api/signin/GoogleSignInClient;") {
        if (name == "silentSignIn") {
            const std::int32_t exc = vm.make_exception(
                "Lcom/google/android/gms/common/api/ApiException;",
                "SIGN_IN_REQUIRED (10)");
            *out = VmValue::object(make_task(vm, false, -1, exc));
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }

    // ---- SafetyNet / Play Integrity probes ----
    if (class_name == "Lcom/google/android/gms/safetyNet/SafetyNetClient;" ||
        class_name == "Lcom/google/android/gms/safetyNet/SafetyNet;") {
        if (name == "getClient") {
            *out = VmValue::object(vm.new_framework_object(
                "Lcom/google/android/gms/safetyNet/SafetyNetClient;", "safety-net"));
            return true;
        }
        if (name == "attest") {
            const std::int32_t exc = vm.make_exception(
                "Ljava/io/IOException;",
                "microG provider: attestation is unavailable (cannot forge Play Integrity)");
            *out = VmValue::object(make_task(vm, false, -1, exc));
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }

    // ---- Firebase (subset) ----
    if (class_name == "Lcom/google/firebase/FirebaseApp;") {
        if (name == "initializeApp" || name == "getInstance") {
            *out = VmValue::object(vm.new_framework_object(
                "Lcom/google/firebase/FirebaseApp;", "firebase-app"));
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }
    if (class_name == "Lcom/google/firebase/messaging/FirebaseMessaging;") {
        if (name == "getInstance") {
            *out = VmValue::object(vm.new_framework_object(
                "Lcom/google/firebase/messaging/FirebaseMessaging;",
                "firebase-messaging"));
            return true;
        }
        if (name == "getToken") {
            const std::int32_t exc = vm.make_exception(
                "Ljava/io/IOException;",
                "FCM token unavailable: no Firebase project is configured");
            *out = VmValue::object(make_task(vm, false, -1, exc));
            return true;
        }
        if (name == "subscribeToTopic" || name == "unsubscribeFromTopic") {
            const std::int32_t exc = vm.make_exception(
                "Ljava/io/IOException;",
                "FCM topic subscription unavailable: no Firebase project is configured");
            *out = VmValue::object(make_task(vm, false, -1, exc));
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }
    if (class_name == "Lcom/google/firebase/auth/FirebaseAuth;") {
        if (name == "getInstance") {
            *out = VmValue::object(vm.new_framework_object(
                "Lcom/google/firebase/auth/FirebaseAuth;", "firebase-auth"));
            return true;
        }
        if (name == "getCurrentUser") { *out = VmValue::null_object(); return true; }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }

    // ---- Games sign-in probe ----
    if (class_name ==
        "Lcom/google/android/gms/games/GamesSignInClient;") {
        if (name == "isAuthenticated") {
            const std::int32_t resp = vm.new_framework_object(
                "Lcom/google/android/gms/games/AuthResponse;", "auth-response");
            vm.set_field(resp, "isAuthenticated", VmValue::integer(0), "Z");
            *out = VmValue::object(make_task(vm, true, resp, -1));
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }
    if (class_name == "Lcom/google/android/gms/games/Games;") {
        if (name == "getGamesClient" || name == "getSignInClient") {
            *out = VmValue::object(vm.new_framework_object(
                "Lcom/google/android/gms/games/GamesSignInClient;", "games-client"));
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }

    // ---- Ads: present but serving nothing ----
    if (class_name == "Lcom/google/android/gms/ads/MobileAds;") {
        if (name == "initialize") {
            vm.log_line("microG ads: initialize() no-op (no ad network configured)");
            *out = VmValue{};
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }
    if (class_name == "Lcom/google/android/gms/ads/AdView;") {
        if (name == "loadAd") {
            vm.log_line("microG ads: loadAd ignored (no ad network configured)");
            *out = VmValue{};
            return true;
        }
        return default_gms_call(vm, class_name, name, signature, args, out);
    }

    // ---- Everything else under GMS/GCM/Firebase: counted default ----
    if (microg_is_provider_class(class_name))
        return default_gms_call(vm, class_name, name, signature, args, out);
    return false;
}

bool ensure_microg_system_packages(const std::string& android_root,
                                   std::vector<std::string>* log,
                                   std::string* error) {
    const fs::path root(android_root);
    const fs::path registry = root / "registry.conf";
    const fs::path apps_dir = root / "apps";
    std::error_code ec;
    fs::create_directories(apps_dir, ec);
    if (ec) {
        if (error) *error = "cannot create microG provider dir: " + ec.message();
        return false;
    }

    struct Provider {
        const char* package;
        const char* name;
    };
    static const Provider kProviders[] = {
        {kMicrogGmsPackage, "microG Services"},
        {kMicrogGsfPackage, "Google Services Framework"},
    };

    std::vector<std::string> lines;
    {
        std::ifstream in(registry);
        std::string line;
        while (std::getline(in, line)) {
            while (!line.empty() && (line.back() == '\r' || line.back() == '\n'))
                line.pop_back();
            lines.push_back(line);
        }
    }
    const auto package_of_line = [](const std::string& line) {
        // id|name|package|...
        const std::size_t p1 = line.find('|');
        if (p1 == std::string::npos) return std::string();
        const std::size_t p2 = line.find('|', p1 + 1u);
        if (p2 == std::string::npos) return std::string();
        const std::size_t p3 = line.find('|', p2 + 1u);
        return line.substr(p2 + 1u, p3 == std::string::npos ? std::string::npos
                                                            : p3 - p2 - 1u);
    };
    bool changed = false;
    for (const auto& provider : kProviders) {
        bool present = false;
        bool provider_owned = false;
        for (const auto& line : lines) {
            if (line.empty() || line.front() == '#') continue;
            if (package_of_line(line) == provider.package) {
                present = true;
                provider_owned =
                    line.find("|microg-provider") != std::string::npos;
                break;
            }
        }
        const fs::path install_dir = apps_dir / provider.package;
        if (present) {
            if (log)
                log->push_back(provider_owned
                                   ? std::string(provider.package) +
                                         ": FinnOS microG provider already registered"
                                   : std::string(provider.package) +
                                         ": a user-installed package owns this id; "
                                         "keeping it");
            continue;
        }
        fs::create_directories(install_dir, ec);
        {
            std::ofstream marker(install_dir / "finn-microg-provider", std::ios::trunc);
            marker << "Pre-installed FinnOS microG provider package.\n"
                   << "Backed by finn-android's in-process GMS surface, not an APK.\n"
                   << "Install a real microG APK (org.microg.*) to replace it.\n";
        }
        // id|name|package|versionName|versionCode|minSdk|targetSdk|activity|
        // installDir|packagePath|iconPath|abis|permissions|flags
        std::string row = "android:" + slugify(provider.package) + "|" + provider.name +
                          "|" + provider.package + "|" + kMicrogProviderVersion +
                          "|1|21|37||" + install_dir.string() + "|||||" +
                          "microg-provider";
        lines.push_back(row);
        changed = true;
        if (log)
            log->push_back(std::string(provider.package) +
                           ": registered FinnOS microG provider (system package)");
    }
    if (!changed) return true;

    fs::create_directories(registry.parent_path(), ec);
    const fs::path tmp = registry.string() + ".tmp";
    {
        std::ofstream out(tmp, std::ios::trunc);
        if (!out) {
            if (error) *error = "cannot write microG registry: " + registry.string();
            return false;
        }
        const bool header_seen =
            !lines.empty() &&
            lines.front().rfind("# FinnOS Android installed app registry", 0) == 0;
        if (!header_seen) out << "# FinnOS Android installed app registry\n";
        for (const auto& line : lines) out << line << "\n";
    }
    fs::rename(tmp, registry, ec);
    if (ec) {
        if (error) *error = "cannot commit microG registry: " + ec.message();
        return false;
    }
    return true;
}

}  // namespace finn::android
