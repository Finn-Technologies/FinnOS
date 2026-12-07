// Shared internals for framework.cpp and framework_android.cpp.

#ifndef FINN_ANDROID_FRAMEWORK_INTERNAL_HPP
#define FINN_ANDROID_FRAMEWORK_INTERNAL_HPP

#include "android/framework.hpp"

#include <cstdint>
#include <string>
#include <unordered_map>
#include <vector>

namespace finn::android {

struct AndroidFramework::State {
    FrameworkHost host;
    std::int32_t thread_ref = -1;
    std::int32_t pm_ref = -1;
    std::int32_t resources_ref = -1;
    std::int32_t assets_ref = -1;
    std::int32_t resolver_ref = -1;
    std::int32_t looper_ref = -1;
    std::int32_t app_context_ref = -1;
    std::unordered_map<std::string, std::string> settings_values;
};

inline AndroidFramework::State& fwk_state(AndroidFramework& fwk) {
    // AndroidFramework stores its State* in the (single) private member;
    // reached through a const_cast-free accessor defined in framework.cpp
    // via this inline friend-style helper declared here.
    return fwk.state_ref();
}

// ---- argument helpers ----
inline std::int32_t arg_ref(const std::vector<VmValue>& args, std::size_t i) {
    return i < args.size() ? args[i].ref : -1;
}
inline std::int32_t arg_int(const std::vector<VmValue>& args, std::size_t i) {
    return i < args.size() ? args[i].i32() : 0;
}
inline std::int64_t arg_long(const std::vector<VmValue>& args, std::size_t i) {
    return i < args.size() ? args[i].i64() : 0;
}
inline std::string arg_string(DexVm& vm, const std::vector<VmValue>& args,
                              std::size_t i) {
    return i < args.size() ? vm.string_value_of(args[i].ref) : std::string();
}
inline bool arg_is_null_string(DexVm& vm, const std::vector<VmValue>& args,
                               std::size_t i) {
    return i >= args.size() || args[i].ref < 0 || !vm.heap_get(args[i].ref) ||
           !vm.heap_get(args[i].ref)->is_string;
}

// ---- return helpers ----
inline void ret_void(VmValue* out) { *out = VmValue{}; }
inline void ret_int(VmValue* out, std::int32_t v) { *out = VmValue::integer(v); }
inline void ret_long(VmValue* out, std::int64_t v) { *out = VmValue::wide(v); }
inline void ret_bool(VmValue* out, bool v) { *out = VmValue::integer(v ? 1 : 0); }
inline void ret_float(VmValue* out, float v) { *out = VmValue::floating(v); }
inline void ret_double(VmValue* out, double v) { *out = VmValue::doubling(v); }
inline void ret_ref(VmValue* out, std::int32_t r) { *out = VmValue::object(r); }
inline void ret_null(VmValue* out) { *out = VmValue::null_object(); }
inline void ret_string(DexVm& vm, VmValue* out, const std::string& s) {
    *out = VmValue::object(vm.alloc_string(s));
}

// Return-type head of a method signature, e.g. "I", "Ljava/lang/String;".
inline std::string return_type_of(const std::string& signature) {
    const std::size_t close = signature.rfind(')');
    if (close == std::string::npos || close + 1u >= signature.size()) return "V";
    return signature.substr(close + 1u);
}

// "Lcom/example/Foo;" -> "com.example.Foo"; arrays keep brackets simple.
inline std::string dotted_name(std::string_view descriptor) {
    std::string out;
    std::size_t i = 0;
    if (!descriptor.empty() && descriptor.front() == '[') return std::string(descriptor);
    if (!descriptor.empty() && descriptor.front() == 'L') i = 1;
    for (; i < descriptor.size(); ++i) {
        const char c = descriptor[i];
        if (c == ';') break;
        out.push_back(c == '/' ? '.' : c);
    }
    return out;
}

inline std::string simple_name(std::string_view descriptor) {
    const std::string dotted = dotted_name(descriptor);
    const std::size_t dot = dotted.rfind('.');
    std::string simple = dot == std::string::npos ? dotted : dotted.substr(dot + 1u);
    const std::size_t dollar = simple.rfind('$');
    if (dollar != std::string::npos) simple = simple.substr(dollar + 1u);
    return simple;
}

std::int32_t java_string_hash(const std::string& s);
bool vm_values_equal(DexVm& vm, const VmValue& a, const VmValue& b);
std::string vm_value_identity(DexVm& vm, const VmValue& v);
std::string vm_value_to_string(DexVm& vm, const VmValue& v);

// Attaches/returns framework side storage for `ref` with `kind`.
inline VmFrameworkObject& ensure_kind(DexVm& vm, std::int32_t ref,
                                      const std::string& kind) {
    return vm.ensure_framework_object(ref, kind);
}

// UTF-8 codepoint helpers (Java strings are UTF-16; for BMP text the
// codepoint and UTF-16 unit indices agree, which covers the overwhelming
// majority of app-visible strings — astral characters differ, noted in
// docs/android-coverage.md).
std::vector<std::uint32_t> utf8_codepoints(const std::string& s);
std::string codepoints_to_utf8(const std::vector<std::uint32_t>& cps,
                               std::size_t begin, std::size_t count);

bool handle_java_surface(AndroidFramework::State& state, DexVm& vm,
                         const std::string& class_name, const std::string& name,
                         const std::string& signature,
                         const std::vector<VmValue>& args, VmValue* out,
                         std::string* error);
bool handle_android_surface(AndroidFramework::State& state, DexVm& vm,
                            const std::string& class_name, const std::string& name,
                            const std::string& signature,
                            const std::vector<VmValue>& args, VmValue* out,
                            std::string* error);

}  // namespace finn::android

#endif  // FINN_ANDROID_FRAMEWORK_INTERNAL_HPP
