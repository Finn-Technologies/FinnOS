// Dalvik bytecode virtual machine for finn-android: executes real DEX
// bytecode from an APK (multi-DEX) against a small managed heap, with
// method dispatch into (a) app bytecode, (b) the native framework layer
// (framework.cpp), (c) the microG provider (microg_provider.cpp) and
// (d) host-ABI native libraries through JNI (jni_bridge.cpp).
//
// This is not a container and does not boot Android: there is no kernel,
// no Zygote, no Binder. Framework calls that finn-android does not model
// are defaulted only where framework.cpp explicitly does so, and every
// default is counted in `stats().defaulted_framework` and surfaced in the
// run report — never silently faked.

#ifndef FINN_ANDROID_DEX_VM_HPP
#define FINN_ANDROID_DEX_VM_HPP

#include "android/dex_runtime.hpp"

#include <cstdint>
#include <cstring>
#include <functional>
#include <memory>
#include <string>
#include <unordered_map>
#include <utility>
#include <vector>

namespace finn::android {

// One Dalvik register pair: 32-bit slots `lo`/`hi` plus an optional heap
// reference (refs live in `lo` as int32 for object values; `ref` mirrors it
// for host-side convenience and is -1 for non-objects).
struct VmValue {
    std::uint32_t lo = 0;
    std::uint32_t hi = 0;
    std::int32_t ref = -1;

    static VmValue integer(std::int32_t v) {
        VmValue r;
        r.lo = static_cast<std::uint32_t>(v);
        return r;
    }
    static VmValue wide(std::int64_t v) {
        VmValue r;
        r.lo = static_cast<std::uint32_t>(v);
        r.hi = static_cast<std::uint32_t>(static_cast<std::uint64_t>(v) >> 32);
        return r;
    }
    static VmValue floating(float v) {
        VmValue r;
        std::memcpy(&r.lo, &v, 4);
        return r;
    }
    static VmValue doubling(double v) {
        VmValue r;
        std::uint64_t bits = 0;
        std::memcpy(&bits, &v, 8);
        r.lo = static_cast<std::uint32_t>(bits);
        r.hi = static_cast<std::uint32_t>(bits >> 32);
        return r;
    }
    static VmValue object(std::int32_t r) {
        VmValue v;
        // References are tagged (ref+1) so a null reference is the 32-bit
        // word 0 — Dalvik if-eqz/if-nez and friends compare the word.
        v.lo = r < 0 ? 0u : static_cast<std::uint32_t>(r) + 1u;
        v.ref = r;
        return v;
    }
    static VmValue null_object() { return object(-1); }
    bool is_null() const { return ref < 0; }
    std::int32_t i32() const { return static_cast<std::int32_t>(lo); }
    std::int64_t i64() const {
        return static_cast<std::int64_t>(std::uint64_t(lo) |
                                         (std::uint64_t(hi) << 32));
    }
    float f32() const {
        float v = 0;
        std::memcpy(&v, &lo, 4);
        return v;
    }
    double f64() const {
        double v = 0;
        const std::uint64_t bits = std::uint64_t(lo) | (std::uint64_t(hi) << 32);
        std::memcpy(&v, &bits, 8);
        return v;
    }
};

struct VmThrow {
    std::int32_t ref = -1;          // exception object in the heap
    std::string class_name;         // descriptor, e.g. Ljava/lang/Exception;
    std::string message;
};

struct VmStats {
    std::uint64_t instructions = 0;
    std::uint64_t invocations = 0;
    std::uint64_t framework_calls = 0;
    std::uint64_t native_calls = 0;
    std::unordered_map<std::string, std::uint64_t> defaulted_framework;
};

// Side storage for objects implemented by the framework/microG layers
// (Bundle contents, SharedPreferences file, Intent extras, ...). The heap
// object itself carries the Java-visible class and fields.
struct VmFrameworkObject {
    std::string kind;  // e.g. "android/os/Bundle"
    std::string text;
    std::unordered_map<std::string, std::string> strings;
    std::unordered_map<std::string, std::int64_t> ints;
    std::vector<std::int32_t> refs;
    std::vector<std::uint8_t> bytes;  // stream buffers (java/io streams)
    std::int32_t ref = -1;
};

struct VmHeapObject {
    std::string class_name;  // descriptor form
    std::unordered_map<std::string, VmValue> fields;
    bool is_array = false;
    std::string elem_type;   // element descriptor for arrays
    std::vector<VmValue> elems;
    bool is_string = false;
    std::string string_value;
};

struct VmCallResult {
    bool ok = false;
    VmValue value;
    std::string error;             // VM/host failure (not a Java exception)
    std::string exception_class;   // uncaught Java exception, when !ok
    std::string exception_message;
    std::int32_t exception_ref = -1;  // heap ref of the exception object
};

class DexVm {
public:
    struct Config {
        std::size_t max_steps = 50'000'000u;
        std::size_t max_call_depth = 512u;
        std::string package_name;
        // Per-package writable data root (files/, shared_prefs/, cache/).
        std::string data_dir;
    };

    // Returns false from the dispatch callback to mean "not handled here";
    // the VM then tries the next layer. `err` is only consulted when the
    // callback returns true with ok=false handled by the callback itself.
    using DispatchFn = std::function<bool(
        DexVm& vm, const std::string& class_name, const std::string& name,
        const std::string& signature, const std::vector<VmValue>& args,
        VmValue* out, std::string* error)>;

    DexVm();
    explicit DexVm(Config config);
    ~DexVm() = default;
    DexVm(const DexVm&) = delete;
    DexVm& operator=(const DexVm&) = delete;
    DexVm(DexVm&&) = default;
    DexVm& operator=(DexVm&&) = default;

    bool load_dex(DexFile dex, std::string* error = nullptr);
    std::size_t dex_count() const { return dexes_.size(); }
    std::size_t class_count() const { return classes_.size(); }
    bool has_class(std::string_view descriptor) const;
    // Installed-class check used by instance-of/check-cast: true when the
    // descriptor names a loaded app class, a known JDK/Android framework
    // class (framework.cpp owns the table), an array type, or a primitive.
    bool type_known(std::string_view descriptor) const;

    void set_framework_dispatch(DispatchFn fn) { framework_dispatch_ = std::move(fn); }
    void set_native_dispatch(DispatchFn fn) { native_dispatch_ = std::move(fn); }

    // ---- heap allocation (used by the VM and by framework/JNI code) ----
    std::int32_t alloc_object(std::string class_descriptor);
    std::int32_t alloc_string(const std::string& value);
    std::int32_t alloc_array(std::string elem_descriptor, std::size_t length);
    std::int32_t alloc_class_object(const std::string& type_descriptor);
    std::int32_t new_framework_object(const std::string& class_descriptor,
                                      const std::string& kind);
    VmHeapObject* heap_get(std::int32_t ref);
    const VmHeapObject* heap_get(std::int32_t ref) const;
    VmFrameworkObject* framework_get(std::int32_t ref);
    // Returns the side-storage entry for `ref`, creating it with `kind`
    // when absent (objects allocated by app `new-instance` get their
    // framework state attached here from the framework <init> handlers).
    VmFrameworkObject& ensure_framework_object(std::int32_t ref,
                                               const std::string& kind);
    std::string class_of(std::int32_t ref) const;
    std::string string_value_of(std::int32_t ref) const;
    bool string_from_value(const VmValue& v, std::string* out) const;
    bool is_instance_of(std::int32_t ref, std::string_view type_descriptor) const;
    VmValue default_value_for(const std::string& type_descriptor) const;

    // Field access shared by bytecode execution and the framework layer.
    // Bytecode accesses pass the declaring class so obfuscated field names
    // (`a`, `b`, …) in different classes do not collide; framework calls
    // pass no declaring class and use the plain name. Reads fall back from
    // the qualified key to the plain one. Statics live per declaring class.
    VmValue get_field(std::int32_t ref, const std::string& name,
                      const std::string& type_descriptor,
                      const std::string& declaring_class = {});
    void set_field(std::int32_t ref, const std::string& name, const VmValue& value,
                   const std::string& type_descriptor,
                   const std::string& declaring_class = {});
    VmValue get_static(const std::string& class_descriptor, const std::string& name,
                       const std::string& type_descriptor);
    void set_static(const std::string& class_descriptor, const std::string& name,
                    const VmValue& value, const std::string& type_descriptor);
    void seed_static(const std::string& class_descriptor, const std::string& name,
                     const VmValue& value, const std::string& type_descriptor) {
        set_static(class_descriptor, name, value, type_descriptor);
    }

    // ---- invocation entry points (host side) ----
    VmCallResult invoke_static(const std::string& class_descriptor,
                               const std::string& name, const std::string& signature,
                               const std::vector<VmValue>& args);
    VmCallResult invoke_virtual(std::int32_t receiver, const std::string& name,
                                const std::string& signature,
                                const std::vector<VmValue>& args);
    // Full method-ref invocation used by bytecode and by the JNI bridge.
    // `kind`: 0 virtual, 1 super, 2 direct, 3 static, 4 interface.
    VmCallResult invoke_ref(const DexFile* dex, std::uint32_t method_idx,
                            const std::vector<VmValue>& args, int kind);
    // Executes an encoded method placing `args` verbatim into its trailing
    // ins registers (the placement contract of ArtBridge::execute_simple).
    VmCallResult execute_ins_args(const std::string& class_descriptor,
                                  const std::string& name, const std::string& signature,
                                  const std::vector<VmValue>& args);

    [[noreturn]] void throw_exception(const std::string& class_descriptor,
                                      const std::string& message);
    std::int32_t make_exception(const std::string& class_descriptor,
                                const std::string& message);

    void log_line(const std::string& line) { log_.push_back(line); }
    const std::vector<std::string>& log() const { return log_; }
    void clear_log() { log_.clear(); }
    const VmStats& stats() const { return stats_; }
    void note_framework_call() { ++stats_.framework_calls; }
    void note_framework_default(const std::string& class_name) {
        ++stats_.defaulted_framework[class_name];
    }
    void note_native_call() { ++stats_.native_calls; }
    // Bytecode frames currently executing, outermost first (for
    // Throwable.getStackTrace synthesis).
    const std::vector<std::pair<std::string, std::string>>& call_stack() const {
        return call_stack_;
    }
    const Config& config() const { return config_; }
    // The single Application instance for this process (seeded by the
    // installer); Context.getApplication[Context]() returns it.
    void set_application_ref(std::int32_t ref) { application_ref_ = ref; }
    std::int32_t application_ref() const { return application_ref_; }
    bool stop_requested() const { return stop_; }
    void request_stop() { stop_ = true; }

    // UI hook: android.app.Activity.setContentView(int) lands here with the
    // layout resource key ("layout/main") when the framework resolves it.
    std::function<void(const std::string& layout_key)> on_set_content_view;
    // Activity.finish() lands here (the run loop simply unwinds).
    std::function<void()> on_activity_finish;

    // Class-initialization (<clinit>) guard used by the executor.
    void ensure_class_initialized(const std::string& class_descriptor);

    // Superclass descriptor for instance-of walks and the JNI bridge
    // (empty for Ljava/lang/Object; itself).
    std::string superclass_descriptor(const std::string& descriptor) const {
        return superclass_of(descriptor);
    }
    // Access flags of the encoded method matching name+signature in the
    // class hierarchy, or -1 when no such encoded method exists.
    int method_access_flags(const std::string& class_descriptor,
                            const std::string& name,
                            const std::string& signature) const;
    // True when any loaded DEX declares a method with this name on the
    // class (any signature) — used by reflection/JNI existence checks.
    bool has_method_named(const std::string& class_descriptor,
                          const std::string& name) const;
    // True when the class declares a field with this name (and type, when
    // type_descriptor is non-empty) in any loaded DEX.
    bool has_field(const std::string& class_descriptor, const std::string& name,
                   const std::string& type_descriptor = {}) const;

private:
    struct Predecoded {
        std::vector<DexInstruction> insns;
        std::unordered_map<std::uint32_t, std::size_t> by_offset;
    };
    struct LoadedMethod {
        const DexFile* dex = nullptr;
        const DexEncodedMethod* encoded = nullptr;
    };

    const DexMethod* method_ref(const DexFile* dex, std::uint32_t idx) const;
    bool find_encoded(const std::string& class_descriptor, const std::string& name,
                      const std::string& signature, LoadedMethod* out) const;
    bool find_encoded_in_hierarchy(const std::string& class_descriptor,
                                   const std::string& name,
                                   const std::string& signature,
                                   LoadedMethod* out) const;
    VmCallResult execute(const LoadedMethod& target,
                         const std::vector<VmValue>& args,
                         bool force_static_placement = false);
    VmCallResult dispatch_external(const std::string& class_descriptor,
                                   const std::string& name,
                                   const std::string& signature,
                                   const std::vector<VmValue>& args, bool is_static);
    std::string framework_boundary_class(const std::string& start) const;
    std::shared_ptr<const Predecoded> predecode(const DexFile* dex,
                                                const DexEncodedMethod* encoded);
    std::string superclass_of(const std::string& descriptor) const;
    static VmValue coerce_for_type(const VmValue& v, const std::string& type);
    static std::size_t param_slots(const std::string& descriptor) {
        return (descriptor == "J" || descriptor == "D") ? 2u : 1u;
    }

    Config config_;
    std::vector<DexFile> dexes_;
    std::unordered_map<std::string, const DexClass*> classes_;
    std::unordered_map<std::string, int> dex_index_of_class_;
    std::unordered_map<const DexEncodedMethod*, std::shared_ptr<const Predecoded>>
        predecoded_;
    std::vector<VmHeapObject> heap_;
    std::unordered_map<std::int32_t, VmFrameworkObject> framework_objects_;
    std::unordered_map<std::string, std::unordered_map<std::string, VmValue>>
        static_fields_;
    std::unordered_map<std::string, bool> initialized_;
    std::unordered_map<std::int32_t, int> monitor_depth_;
    std::unordered_map<std::string, std::int32_t> interned_strings_;
    std::unordered_map<std::string, std::int32_t> interned_classes_;
    std::vector<std::pair<std::string, std::string>> call_stack_;
    std::int32_t application_ref_ = -1;
    std::vector<std::string> log_;
    VmStats stats_;
    DispatchFn framework_dispatch_;
    DispatchFn native_dispatch_;
    std::size_t depth_ = 0;
    bool stop_ = false;
};

}  // namespace finn::android

#endif  // FINN_ANDROID_DEX_VM_HPP
