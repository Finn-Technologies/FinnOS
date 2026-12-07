// JNI bridge implementation. See jni_bridge.hpp for the model. Native
// calls are marshaled through libffi (loaded at runtime so the FinnOS
// binary does not gain a link dependency); the JNIEnv/JavaVM function
// tables are filled by index per the JNI specification.

#include "android/jni_bridge.hpp"

#include "android/framework_internal.hpp"
#include "android/microg_provider.hpp"

#include <dlfcn.h>
#include <unistd.h>

#include <algorithm>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <unordered_map>

namespace finn::android {

struct JniBridge::Impl {
    DexVm* vm = nullptr;
    JniBridge* bridge = nullptr;
    std::int32_t pending_exception = -1;
    std::unordered_map<void*, std::int32_t> string_buffers;
    std::unordered_map<void*, std::int32_t> array_buffers;
    std::unordered_map<void*, int> buffer_kinds;
    std::unordered_map<std::int32_t, int> monitor_depth;
    std::unordered_map<std::string, void*> registry;  // cls|name|sig -> fn
    std::vector<void*> handles;
    void* env_table[232] = {};
    void* vm_table[8] = {};
    void* env_cell[1] = {};
    void* vm_cell[1] = {};
    bool table_installed = false;
};

namespace {

using Impl = JniBridge::Impl;

void* encode_ref(std::int32_t ref) {
    return ref < 0 ? nullptr
                   : reinterpret_cast<void*>(static_cast<std::intptr_t>(ref) + 1);
}
std::int32_t decode_ref(void* p) {
    return p ? static_cast<std::int32_t>(reinterpret_cast<std::intptr_t>(p)) - 1 : -1;
}

union JVal {
    unsigned char z;
    signed char b;
    unsigned short c;
    short s;
    int i;
    long long j;
    float f;
    double d;
    void* l;
};

struct FfiType {
    unsigned long size;
    unsigned short alignment;
    unsigned short type;
    FfiType** elements;
};
struct FfiApi {
    void* handle = nullptr;
    int (*prep_cif)(void*, int, unsigned, FfiType*, FfiType**) = nullptr;
    void (*call)(void*, void*, void*, void**) = nullptr;
    FfiType* t_void = nullptr;
    FfiType* t_sint32 = nullptr;
    FfiType* t_sint64 = nullptr;
    FfiType* t_float = nullptr;
    FfiType* t_double = nullptr;
    FfiType* t_pointer = nullptr;
    bool tried = false;
    bool ok = false;
};

FfiApi& ffi_api() {
    static FfiApi api;
    if (api.tried) return api;
    api.tried = true;
    const char* candidates[] = {"libffi.so.8", "libffi.so", "libffi.dylib",
                                "/usr/lib/libffi.dylib",
                                "/opt/homebrew/lib/libffi.dylib", nullptr};
    for (int i = 0; candidates[i]; ++i) {
        api.handle = ::dlopen(candidates[i], RTLD_NOW | RTLD_LOCAL);
        if (api.handle) break;
    }
    if (!api.handle) return api;
    api.prep_cif = reinterpret_cast<decltype(api.prep_cif)>(
        ::dlsym(api.handle, "ffi_prep_cif"));
    api.call = reinterpret_cast<decltype(api.call)>(::dlsym(api.handle, "ffi_call"));
    api.t_void = reinterpret_cast<FfiType*>(::dlsym(api.handle, "ffi_type_void"));
    api.t_sint32 =
        reinterpret_cast<FfiType*>(::dlsym(api.handle, "ffi_type_sint32"));
    api.t_sint64 =
        reinterpret_cast<FfiType*>(::dlsym(api.handle, "ffi_type_sint64"));
    api.t_float = reinterpret_cast<FfiType*>(::dlsym(api.handle, "ffi_type_float"));
    api.t_double =
        reinterpret_cast<FfiType*>(::dlsym(api.handle, "ffi_type_double"));
    api.t_pointer =
        reinterpret_cast<FfiType*>(::dlsym(api.handle, "ffi_type_pointer"));
    api.ok = api.prep_cif && api.call && api.t_void && api.t_sint32 && api.t_sint64 &&
             api.t_float && api.t_double && api.t_pointer;
    return api;
}

int ffi_default_abi() {
    if (const char* env = std::getenv("FINN_JNI_FFI_ABI")) return std::atoi(env);
#if defined(__x86_64__) || defined(_M_X64)
    // libffi x86_64: FFI_FIRST_ABI=1, FFI_UNIX64=2 (FFI_DEFAULT_ABI).
    return 2;
#else
    // libffi aarch64: FFI_FIRST_ABI=0, FFI_SYSV=1 (FFI_DEFAULT_ABI).
    return 1;
#endif
}

void set_pending(Impl& st, std::int32_t ref) { st.pending_exception = ref; }

void throw_pending_new(Impl& st, const std::string& descriptor,
                       const std::string& message) {
    if (!st.vm) return;
    set_pending(st, st.vm->make_exception(descriptor, message));
}

std::vector<std::string> param_types(const std::string& sig) {
    std::vector<std::string> out;
    std::size_t i = sig.find('(');
    if (i == std::string::npos) return out;
    ++i;
    while (i < sig.size() && sig[i] != ')') {
        if (sig[i] == 'L') {
            const std::size_t semi = sig.find(';', i);
            if (semi == std::string::npos) break;
            out.push_back(sig.substr(i, semi - i + 1u));
            i = semi + 1u;
        } else if (sig[i] == '[') {
            std::size_t j = i;
            while (j < sig.size() && sig[j] == '[') ++j;
            if (j < sig.size() && sig[j] == 'L') {
                const std::size_t semi = sig.find(';', j);
                if (semi == std::string::npos) break;
                out.push_back(sig.substr(i, semi - i + 1u));
                i = semi + 1u;
            } else if (j < sig.size()) {
                out.push_back(sig.substr(i, j - i + 1u));
                i = j + 1u;
            } else break;
        } else {
            out.push_back(sig.substr(i, 1));
            ++i;
        }
    }
    return out;
}

std::string sig_return_type(const std::string& sig) {
    const std::size_t close = sig.rfind(')');
    return close == std::string::npos || close + 1u >= sig.size()
               ? "V"
               : sig.substr(close + 1u);
}

VmValue value_from_jvalue(const std::string& type, const JVal& v) {
    if (type == "Z") return VmValue::integer(v.z ? 1 : 0);
    if (type == "B") return VmValue::integer(static_cast<std::int8_t>(v.b));
    if (type == "C") return VmValue::integer(static_cast<std::uint16_t>(v.c));
    if (type == "S") return VmValue::integer(static_cast<std::int16_t>(v.s));
    if (type == "I") return VmValue::integer(v.i);
    if (type == "J") return VmValue::wide(v.j);
    if (type == "F") return VmValue::floating(v.f);
    if (type == "D") return VmValue::doubling(v.d);
    return VmValue::object(decode_ref(v.l));
}

void fill_from_va(const std::vector<std::string>& params, va_list ap,
                  std::vector<VmValue>* args) {
    for (const auto& p : params) {
        if (p == "Z") args->push_back(VmValue::integer(va_arg(ap, int) != 0 ? 1 : 0));
        else if (p == "B") args->push_back(VmValue::integer(static_cast<std::int8_t>(va_arg(ap, int))));
        else if (p == "C") args->push_back(VmValue::integer(static_cast<std::uint16_t>(va_arg(ap, int))));
        else if (p == "S") args->push_back(VmValue::integer(static_cast<std::int16_t>(va_arg(ap, int))));
        else if (p == "I") args->push_back(VmValue::integer(va_arg(ap, int)));
        else if (p == "J") args->push_back(VmValue::wide(static_cast<long long>(va_arg(ap, long long))));
        else if (p == "F") args->push_back(VmValue::floating(static_cast<float>(va_arg(ap, double))));
        else if (p == "D") args->push_back(VmValue::doubling(va_arg(ap, double)));
        else args->push_back(VmValue::object(decode_ref(va_arg(ap, void*))));
    }
}

VmCallResult invoke_by_descriptor(DexVm& vm, void* mid, bool is_static,
                                  const std::vector<VmValue>& args) {
    const std::int32_t ref = decode_ref(mid);
    VmFrameworkObject* fo = ref >= 0 ? vm.framework_get(ref) : nullptr;
    if (!fo || fo->kind != "jni-method") {
        VmCallResult r;
        r.error = "invalid jmethodID";
        return r;
    }
    if (is_static)
        return vm.invoke_static(fo->strings["cls"], fo->strings["name"],
                                fo->strings["sig"], args);
    return vm.invoke_virtual(args.empty() ? -1 : args[0].ref, fo->strings["name"],
                             fo->strings["sig"],
                             std::vector<VmValue>(args.begin() + 1, args.end()));
}

template <typename Gather>
VmValue call_method_common(Impl& st, void* obj_or_class, void* mid, bool is_static,
                           Gather&& gather) {
    DexVm& vm = *st.vm;
    const std::int32_t mref = decode_ref(mid);
    VmFrameworkObject* fo = mref >= 0 ? vm.framework_get(mref) : nullptr;
    if (!fo || fo->kind != "jni-method") {
        throw_pending_new(st, "Ljava/lang/NoSuchMethodError;", "invalid jmethodID");
        return VmValue::null_object();
    }
    const auto params = param_types(fo->strings["sig"]);
    std::vector<VmValue> args;
    if (!is_static) args.push_back(VmValue::object(decode_ref(obj_or_class)));
    gather(params, &args);
    const VmCallResult r = invoke_by_descriptor(vm, mid, is_static, args);
    if (!r.ok) {
        if (r.exception_ref >= 0) set_pending(st, r.exception_ref);
        else throw_pending_new(st, "Ljava/lang/RuntimeException;",
                               r.error.empty() ? "method call failed" : r.error);
        return VmValue::null_object();
    }
    return r.value;
}

Impl& state_of(void** env) {
    void** table = static_cast<void**>(*env);
    return *static_cast<Impl*>(table[0]);
}

std::string descriptor_of_class_ref(DexVm& vm, void* clazz) {
    const std::int32_t ref = decode_ref(clazz);
    if (ref < 0) return {};
    const VmValue type = vm.get_field(ref, "__type", "Ljava/lang/String;");
    return vm.string_value_of(type.ref);
}

void* make_method_id(DexVm& vm, const std::string& cls, const char* name,
                     const char* sig, bool is_static) {
    const std::int32_t ref = vm.new_framework_object("Ljava/lang/reflect/Method;",
                                                     "jni-method");
    if (VmFrameworkObject* fo = vm.framework_get(ref)) {
        fo->strings["cls"] = cls;
        fo->strings["name"] = name;
        fo->strings["sig"] = sig;
        fo->ints["static"] = is_static ? 1 : 0;
    }
    return encode_ref(ref);
}

void* make_field_id(DexVm& vm, const std::string& cls, const char* name,
                    const char* sig) {
    const std::int32_t ref =
        vm.new_framework_object("Ljava/lang/reflect/Field;", "jni-field");
    if (VmFrameworkObject* fo = vm.framework_get(ref)) {
        fo->strings["cls"] = cls;
        fo->strings["name"] = name;
        fo->strings["type"] = sig;
    }
    return encode_ref(ref);
}

VmFrameworkObject* field_of(DexVm& vm, void* fid) {
    const std::int32_t ref = decode_ref(fid);
    VmFrameworkObject* fo = ref >= 0 ? vm.framework_get(ref) : nullptr;
    return (fo && fo->kind == "jni-field") ? fo : nullptr;
}

std::string utf8_to_mutf8(const std::string& s) {
    // Identical bytes for our purposes except embedded NUL handling: JNI
    // strings are NUL-terminated C strings either way.
    return s;
}

std::string utf16_to_utf8(const unsigned short* p, std::size_t n) {
    std::string out;
    for (std::size_t i = 0; i < n; ++i) {
        std::uint32_t cp = p[i];
        if (cp >= 0xd800u && cp <= 0xdbffu && i + 1u < n) {
            const std::uint32_t lo = p[i + 1u];
            if (lo >= 0xdc00u && lo <= 0xdfffu) {
                cp = 0x10000u + ((cp - 0xd800u) << 10) + (lo - 0xdc00u);
                ++i;
            }
        }
        const auto cps = std::vector<std::uint32_t>{cp};
        out += codepoints_to_utf8(cps, 0, 1);
    }
    return out;
}

unsigned short* utf8_to_utf16(const std::string& s, std::size_t* out_units) {
    const auto cps = utf8_codepoints(s);
    std::vector<unsigned short> units;
    for (std::uint32_t cp : cps) {
        if (cp < 0x10000u) {
            units.push_back(static_cast<unsigned short>(cp));
        } else {
            cp -= 0x10000u;
            units.push_back(static_cast<unsigned short>(0xd800u + (cp >> 10)));
            units.push_back(static_cast<unsigned short>(0xdc00u + (cp & 0x3ffu)));
        }
    }
    unsigned short* buf =
        static_cast<unsigned short*>(std::malloc((units.size() + 1u) * sizeof(unsigned short)));
    std::memcpy(buf, units.data(), units.size() * sizeof(unsigned short));
    buf[units.size()] = 0;
    if (out_units) *out_units = units.size();
    return buf;
}

// ------------------------------------------------------------ thunks ----
extern "C" {

int jni_GetVersion(void** env) {
    (void)env;
    return 0x00010008;  // JNI_VERSION_1_8
}

void* jni_FindClass(void** env, const char* name) {
    Impl& st = state_of(env);
    DexVm& vm = *st.vm;
    std::string desc = name;
    if (desc.empty() || desc.front() != 'L') desc = "L" + desc + ";";
    if (vm.type_known(desc) || AndroidFramework::is_framework_class(desc) ||
        microg_is_provider_class(desc)) {
        return encode_ref(vm.alloc_class_object(desc));
    }
    throw_pending_new(st, "Ljava/lang/NoClassDefFoundError;", desc);
    return nullptr;
}

void* jni_GetObjectClass(void** env, void* obj) {
    Impl& st = state_of(env);
    const std::int32_t ref = decode_ref(obj);
    if (ref < 0 || !st.vm->heap_get(ref)) return nullptr;
    return encode_ref(st.vm->alloc_class_object(st.vm->class_of(ref)));
}

int jni_IsInstanceOf(void** env, void* obj, void* clazz) {
    Impl& st = state_of(env);
    return st.vm->is_instance_of(decode_ref(obj), descriptor_of_class_ref(*st.vm, clazz))
               ? 1
               : 0;
}

void* jni_GetMethodID(void** env, void* clazz, const char* name, const char* sig) {
    Impl& st = state_of(env);
    const std::string cls = descriptor_of_class_ref(*st.vm, clazz);
    if (cls.empty()) {
        throw_pending_new(st, "Ljava/lang/NoClassDefFoundError;", "null class");
        return nullptr;
    }
    // App classes are checked exactly; framework classes are accepted and
    // resolved (or defaulted+counted) at call time.
    if (st.vm->has_class(cls) && st.vm->method_access_flags(cls, name, sig) < 0) {
        throw_pending_new(st, "Ljava/lang/NoSuchMethodError;",
                          cls + "->" + name + sig);
        return nullptr;
    }
    return make_method_id(*st.vm, cls, name, sig, false);
}

void* jni_GetStaticMethodID(void** env, void* clazz, const char* name, const char* sig) {
    Impl& st = state_of(env);
    const std::string cls = descriptor_of_class_ref(*st.vm, clazz);
    if (cls.empty()) {
        throw_pending_new(st, "Ljava/lang/NoClassDefFoundError;", "null class");
        return nullptr;
    }
    if (st.vm->has_class(cls) && st.vm->method_access_flags(cls, name, sig) < 0) {
        throw_pending_new(st, "Ljava/lang/NoSuchMethodError;",
                          cls + "->" + name + sig);
        return nullptr;
    }
    return make_method_id(*st.vm, cls, name, sig, true);
}

void* jni_GetFieldID(void** env, void* clazz, const char* name, const char* sig) {
    Impl& st = state_of(env);
    const std::string cls = descriptor_of_class_ref(*st.vm, clazz);
    if (cls.empty()) {
        throw_pending_new(st, "Ljava/lang/NoClassDefFoundError;", "null class");
        return nullptr;
    }
    if (st.vm->has_class(cls) && !st.vm->has_field(cls, name, sig)) {
        throw_pending_new(st, "Ljava/lang/NoSuchFieldError;", cls + "->" + name);
        return nullptr;
    }
    return make_field_id(*st.vm, cls, name, sig);
}

void* jni_GetStaticFieldID(void** env, void* clazz, const char* name, const char* sig) {
    return jni_GetFieldID(env, clazz, name, sig);
}

void* jni_NewStringUTF(void** env, const char* bytes) {
    Impl& st = state_of(env);
    return encode_ref(st.vm->alloc_string(bytes ? bytes : ""));
}

int jni_GetStringUTFLength(void** env, void* str) {
    Impl& st = state_of(env);
    return static_cast<int>(st.vm->string_value_of(decode_ref(str)).size());
}

const char* jni_GetStringUTFChars(void** env, void* str, unsigned char* is_copy) {
    Impl& st = state_of(env);
    const std::string s = utf8_to_mutf8(st.vm->string_value_of(decode_ref(str)));
    char* buf = static_cast<char*>(std::malloc(s.size() + 1u));
    std::memcpy(buf, s.c_str(), s.size() + 1u);
    st.string_buffers[buf] = decode_ref(str);
    if (is_copy) *is_copy = 1;
    return buf;
}

void jni_ReleaseStringUTFChars(void** env, void* str, const char* chars) {
    Impl& st = state_of(env);
    (void)str;
    st.string_buffers.erase(const_cast<char*>(chars));
    std::free(const_cast<char*>(chars));
}

int jni_GetStringLength(void** env, void* str) {
    Impl& st = state_of(env);
    std::size_t units = 0;
    unsigned short* buf = utf8_to_utf16(st.vm->string_value_of(decode_ref(str)), &units);
    std::free(buf);
    return static_cast<int>(units);
}

const unsigned short* jni_GetStringChars(void** env, void* str, unsigned char* is_copy) {
    Impl& st = state_of(env);
    unsigned short* buf =
        utf8_to_utf16(st.vm->string_value_of(decode_ref(str)), nullptr);
    st.string_buffers[buf] = decode_ref(str);
    if (is_copy) *is_copy = 1;
    return buf;
}

void jni_ReleaseStringChars(void** env, void* str, const unsigned short* chars) {
    Impl& st = state_of(env);
    (void)str;
    st.string_buffers.erase(const_cast<unsigned short*>(chars));
    std::free(const_cast<unsigned short*>(chars));
}

void* jni_NewString(void** env, const unsigned short* chars, int len) {
    Impl& st = state_of(env);
    return encode_ref(
        st.vm->alloc_string(utf16_to_utf8(chars, static_cast<std::size_t>(len))));
}

int jni_GetArrayLength(void** env, void* arr) {
    Impl& st = state_of(env);
    const VmHeapObject* obj = st.vm->heap_get(decode_ref(arr));
    if (!obj || !obj->is_array) {
        throw_pending_new(st, "Ljava/lang/ClassCastException;", "not an array");
        return 0;
    }
    return static_cast<int>(obj->elems.size());
}

void* jni_NewObjectArray(void** env, int len, void* clazz, void* init) {
    Impl& st = state_of(env);
    const std::string elem = descriptor_of_class_ref(*st.vm, clazz);
    const std::int32_t ref = st.vm->alloc_array(elem, static_cast<std::size_t>(len));
    if (init && decode_ref(init) >= 0) {
        if (VmHeapObject* arr = st.vm->heap_get(ref))
            for (auto& e : arr->elems) e = VmValue::object(decode_ref(init));
    }
    return encode_ref(ref);
}

void* jni_NewPrimitiveArray(void** env, int len, const char* elem) {
    Impl& st = state_of(env);
    return encode_ref(
        st.vm->alloc_array(elem, static_cast<std::size_t>(std::max(0, len))));
}

void* jni_GetObjectArrayElement(void** env, void* arr, int index) {
    Impl& st = state_of(env);
    VmHeapObject* obj = st.vm->heap_get(decode_ref(arr));
    if (!obj || !obj->is_array || index < 0 ||
        static_cast<std::size_t>(index) >= obj->elems.size()) {
        throw_pending_new(st, "Ljava/lang/ArrayIndexOutOfBoundsException;",
                          std::to_string(index));
        return nullptr;
    }
    return encode_ref(obj->elems[static_cast<std::size_t>(index)].ref);
}

void jni_SetObjectArrayElement(void** env, void* arr, int index, void* value) {
    Impl& st = state_of(env);
    VmHeapObject* obj = st.vm->heap_get(decode_ref(arr));
    if (!obj || !obj->is_array || index < 0 ||
        static_cast<std::size_t>(index) >= obj->elems.size()) {
        throw_pending_new(st, "Ljava/lang/ArrayIndexOutOfBoundsException;",
                          std::to_string(index));
        return;
    }
    obj->elems[static_cast<std::size_t>(index)] =
        VmValue::object(decode_ref(value));
}

struct NativeMethodDef {
    char* name;
    char* signature;
    void* fn_ptr;
};

int jni_RegisterNatives(void** env, void* clazz, const NativeMethodDef* methods,
                        int n_methods) {
    Impl& st = state_of(env);
    const std::string cls = descriptor_of_class_ref(*st.vm, clazz);
    for (int i = 0; i < n_methods; ++i) {
        st.registry[cls + "|" + methods[i].name + "|" + methods[i].signature] =
            methods[i].fn_ptr;
    }
    return 0;
}

int jni_UnregisterNatives(void** env, void* clazz) {
    Impl& st = state_of(env);
    const std::string cls = descriptor_of_class_ref(*st.vm, clazz);
    const std::string prefix = cls + "|";
    for (auto it = st.registry.begin(); it != st.registry.end();) {
        if (it->first.rfind(prefix, 0) == 0) it = st.registry.erase(it);
        else ++it;
    }
    return 0;
}

int jni_MonitorEnter(void** env, void* obj) {
    Impl& st = state_of(env);
    ++st.monitor_depth[decode_ref(obj)];
    return 0;
}

int jni_MonitorExit(void** env, void* obj) {
    Impl& st = state_of(env);
    const std::int32_t ref = decode_ref(obj);
    auto it = st.monitor_depth.find(ref);
    if (it == st.monitor_depth.end() || it->second <= 0) {
        throw_pending_new(st, "Ljava/lang/IllegalMonitorStateException;",
                          "monitor-exit without enter");
        return -1;
    }
    --it->second;
    return 0;
}

void* jni_AllocObject(void** env, void* clazz) {
    Impl& st = state_of(env);
    const std::string cls = descriptor_of_class_ref(*st.vm, clazz);
    if (cls.empty()) return nullptr;
    return encode_ref(st.vm->alloc_object(cls));
}

void* jni_NewObjectA(void** env, void* clazz, void* mid, const JVal* args);
void* jni_NewObjectV(void** env, void* clazz, void* mid, va_list ap);
void* jni_NewObject(void** env, void* clazz, void* mid, ...) {
    va_list ap;
    va_start(ap, mid);
    void* r = jni_NewObjectV(env, clazz, mid, ap);
    va_end(ap);
    return r;
}

void* jni_NewObjectA(void** env, void* clazz, void* mid, const JVal* args) {
    Impl& st = state_of(env);
    DexVm& vm = *st.vm;
    const std::string cls = descriptor_of_class_ref(vm, clazz);
    const std::int32_t ref = vm.alloc_object(cls);
    const std::int32_t mref = decode_ref(mid);
    VmFrameworkObject* fo = mref >= 0 ? vm.framework_get(mref) : nullptr;
    if (!fo || fo->kind != "jni-method") {
        throw_pending_new(st, "Ljava/lang/NoSuchMethodError;", "NewObject init");
        return encode_ref(ref);
    }
    const auto params = param_types(fo->strings["sig"]);
    std::vector<VmValue> call_args;
    for (std::size_t i = 0; i < params.size(); ++i)
        call_args.push_back(value_from_jvalue(params[i], args[i]));
    const VmCallResult r = vm.invoke_virtual(ref, fo->strings["name"],
                                             fo->strings["sig"], call_args);
    if (!r.ok) {
        if (r.exception_ref >= 0) set_pending(st, r.exception_ref);
        else throw_pending_new(st, "Ljava/lang/RuntimeException;",
                               r.error.empty() ? "constructor failed" : r.error);
    }
    return encode_ref(ref);
}

void* jni_NewObjectV(void** env, void* clazz, void* mid, va_list ap) {
    Impl& st = state_of(env);
    DexVm& vm = *st.vm;
    const std::string cls = descriptor_of_class_ref(vm, clazz);
    const std::int32_t ref = vm.alloc_object(cls);
    const std::int32_t mref = decode_ref(mid);
    VmFrameworkObject* fo = mref >= 0 ? vm.framework_get(mref) : nullptr;
    if (!fo || fo->kind != "jni-method") {
        throw_pending_new(st, "Ljava/lang/NoSuchMethodError;", "NewObject init");
        return encode_ref(ref);
    }
    const auto params = param_types(fo->strings["sig"]);
    std::vector<VmValue> call_args;
    va_list copy;
    va_copy(copy, ap);
    fill_from_va(params, copy, &call_args);
    va_end(copy);
    const VmCallResult r = vm.invoke_virtual(ref, fo->strings["name"],
                                             fo->strings["sig"], call_args);
    if (!r.ok) {
        if (r.exception_ref >= 0) set_pending(st, r.exception_ref);
        else throw_pending_new(st, "Ljava/lang/RuntimeException;",
                               r.error.empty() ? "constructor failed" : r.error);
    }
    return encode_ref(ref);
}

}  // extern "C"

// Generic Call*Method bodies (variadic + V + A shapes share one core).

VmValue call_common(Impl& st, void* obj, void* mid, bool is_static,
                    const std::vector<VmValue>& tail_args) {
    std::vector<VmValue> args;
    if (!is_static) args.push_back(VmValue::object(decode_ref(obj)));
    args.insert(args.end(), tail_args.begin(), tail_args.end());
    const std::int32_t mref = decode_ref(mid);
    VmFrameworkObject* fo = mref >= 0 ? st.vm->framework_get(mref) : nullptr;
    if (!fo || fo->kind != "jni-method") {
        throw_pending_new(st, "Ljava/lang/NoSuchMethodError;", "invalid jmethodID");
        return VmValue::null_object();
    }
    const VmCallResult r = invoke_by_descriptor(*st.vm, mid, is_static, args);
    if (!r.ok) {
        if (r.exception_ref >= 0) set_pending(st, r.exception_ref);
        else throw_pending_new(st, "Ljava/lang/RuntimeException;",
                               r.error.empty() ? "method call failed" : r.error);
        return VmValue::null_object();
    }
    return r.value;
}

template <typename Gather>
VmValue call_dispatch(void** env, void* obj, void* mid, bool is_static, Gather&& g) {
    Impl& st = state_of(env);
    const std::int32_t mref = decode_ref(mid);
    VmFrameworkObject* fo = mref >= 0 ? st.vm->framework_get(mref) : nullptr;
    if (!fo || fo->kind != "jni-method") {
        throw_pending_new(st, "Ljava/lang/NoSuchMethodError;", "invalid jmethodID");
        return VmValue::null_object();
    }
    const auto params = param_types(fo->strings["sig"]);
    std::vector<VmValue> tail;
    g(params, &tail);
    return call_common(st, obj, mid, is_static, tail);
}

inline void* cv_obj(const VmValue& v) { return encode_ref(v.ref); }
inline int cv_int(const VmValue& v) { return v.i32(); }
inline long long cv_long(const VmValue& v) { return v.i64(); }
inline unsigned char cv_bool(const VmValue& v) { return v.lo != 0u ? 1 : 0; }
inline float cv_float(const VmValue& v) { return v.f32(); }
inline double cv_double(const VmValue& v) { return v.f64(); }

#define JNI_GATHER_VA(ps, a, apv) fill_from_va(ps, apv, a)
#define JNI_DEF_CALL3(PREFIX, RET, CONV, IS_STATIC)                                  \
    RET PREFIX##Method(void** env, void* o, void* m, ...) {                          \
        va_list ap;                                                                  \
        va_start(ap, m);                                                             \
        const VmValue v = call_dispatch(                                             \
            env, o, m, IS_STATIC,                                                    \
            [&](const std::vector<std::string>& ps, std::vector<VmValue>* a) {       \
                fill_from_va(ps, ap, a);                                             \
            });                                                                      \
        va_end(ap);                                                                  \
        return CONV(v);                                                              \
    }                                                                                \
    RET PREFIX##MethodV(void** env, void* o, void* m, va_list ap) {                  \
        const VmValue v = call_dispatch(                                             \
            env, o, m, IS_STATIC,                                                    \
            [&](const std::vector<std::string>& ps, std::vector<VmValue>* a) {       \
                va_list copy;                                                        \
                va_copy(copy, ap);                                                   \
                fill_from_va(ps, copy, a);                                           \
                va_end(copy);                                                        \
            });                                                                      \
        return CONV(v);                                                              \
    }                                                                                \
    RET PREFIX##MethodA(void** env, void* o, void* m, const JVal* ja) {              \
        const VmValue v = call_dispatch(                                             \
            env, o, m, IS_STATIC,                                                    \
            [&](const std::vector<std::string>& ps, std::vector<VmValue>* a) {       \
                for (std::size_t i = 0; i < ps.size(); ++i)                          \
                    a->push_back(value_from_jvalue(ps[i], ja[i]));                   \
            });                                                                      \
        return CONV(v);                                                              \
    }
#define JNI_DEF_CALL3_VOID(PREFIX, IS_STATIC)                                        \
    void PREFIX##Method(void** env, void* o, void* m, ...) {                         \
        va_list ap;                                                                  \
        va_start(ap, m);                                                             \
        (void)call_dispatch(env, o, m, IS_STATIC,                                    \
                            [&](const std::vector<std::string>& ps,                  \
                                std::vector<VmValue>* a) { fill_from_va(ps, ap, a); }); \
        va_end(ap);                                                                  \
    }                                                                                \
    void PREFIX##MethodV(void** env, void* o, void* m, va_list ap) {                 \
        (void)call_dispatch(                                                         \
            env, o, m, IS_STATIC,                                                    \
            [&](const std::vector<std::string>& ps, std::vector<VmValue>* a) {       \
                va_list copy;                                                        \
                va_copy(copy, ap);                                                   \
                fill_from_va(ps, copy, a);                                           \
                va_end(copy);                                                        \
            });                                                                      \
    }                                                                                \
    void PREFIX##MethodA(void** env, void* o, void* m, const JVal* ja) {             \
        (void)call_dispatch(                                                         \
            env, o, m, IS_STATIC,                                                    \
            [&](const std::vector<std::string>& ps, std::vector<VmValue>* a) {       \
                for (std::size_t i = 0; i < ps.size(); ++i)                          \
                    a->push_back(value_from_jvalue(ps[i], ja[i]));                   \
            });                                                                      \
    }

extern "C" {

JNI_DEF_CALL3(jni_CallObject, void*, cv_obj, false)
JNI_DEF_CALL3(jni_CallBoolean, unsigned char, cv_bool, false)
JNI_DEF_CALL3(jni_CallByte, signed char, cv_int, false)
JNI_DEF_CALL3(jni_CallChar, unsigned short, cv_int, false)
JNI_DEF_CALL3(jni_CallShort, short, cv_int, false)
JNI_DEF_CALL3(jni_CallInt, int, cv_int, false)
JNI_DEF_CALL3(jni_CallLong, long long, cv_long, false)
JNI_DEF_CALL3(jni_CallFloat, float, cv_float, false)
JNI_DEF_CALL3(jni_CallDouble, double, cv_double, false)
JNI_DEF_CALL3_VOID(jni_CallVoid, false)

JNI_DEF_CALL3(jni_CallNonvirtualObject, void*, cv_obj, false)
JNI_DEF_CALL3(jni_CallNonvirtualBoolean, unsigned char, cv_bool, false)
JNI_DEF_CALL3(jni_CallNonvirtualByte, signed char, cv_int, false)
JNI_DEF_CALL3(jni_CallNonvirtualChar, unsigned short, cv_int, false)
JNI_DEF_CALL3(jni_CallNonvirtualShort, short, cv_int, false)
JNI_DEF_CALL3(jni_CallNonvirtualInt, int, cv_int, false)
JNI_DEF_CALL3(jni_CallNonvirtualLong, long long, cv_long, false)
JNI_DEF_CALL3(jni_CallNonvirtualFloat, float, cv_float, false)
JNI_DEF_CALL3(jni_CallNonvirtualDouble, double, cv_double, false)
JNI_DEF_CALL3_VOID(jni_CallNonvirtualVoid, false)

JNI_DEF_CALL3(jni_CallStaticObject, void*, cv_obj, true)
JNI_DEF_CALL3(jni_CallStaticBoolean, unsigned char, cv_bool, true)
JNI_DEF_CALL3(jni_CallStaticByte, signed char, cv_int, true)
JNI_DEF_CALL3(jni_CallStaticChar, unsigned short, cv_int, true)
JNI_DEF_CALL3(jni_CallStaticShort, short, cv_int, true)
JNI_DEF_CALL3(jni_CallStaticInt, int, cv_int, true)
JNI_DEF_CALL3(jni_CallStaticLong, long long, cv_long, true)
JNI_DEF_CALL3(jni_CallStaticFloat, float, cv_float, true)
JNI_DEF_CALL3(jni_CallStaticDouble, double, cv_double, true)
JNI_DEF_CALL3_VOID(jni_CallStaticVoid, true)

// ---- field accessors ----
void* jni_GetObjectField(void** env, void* obj, void* fid) {
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (!fo) return nullptr;
    return encode_ref(st.vm->get_field(decode_ref(obj), fo->strings["name"],
                                       fo->strings["type"]).ref);
}
int jni_GetIntField(void** env, void* obj, void* fid) {
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    return fo ? st.vm->get_field(decode_ref(obj), fo->strings["name"],
                                 fo->strings["type"]).i32() : 0;
}
long long jni_GetLongField(void** env, void* obj, void* fid) {
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    return fo ? st.vm->get_field(decode_ref(obj), fo->strings["name"],
                                 fo->strings["type"]).i64() : 0;
}
unsigned char jni_GetBooleanField(void** env, void* obj, void* fid) {
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    return fo && st.vm->get_field(decode_ref(obj), fo->strings["name"],
                                  fo->strings["type"]).lo != 0u ? 1 : 0;
}
signed char jni_GetByteField(void** env, void* obj, void* fid) {
    return static_cast<signed char>(jni_GetIntField(env, obj, fid));
}
unsigned short jni_GetCharField(void** env, void* obj, void* fid) {
    return static_cast<unsigned short>(jni_GetIntField(env, obj, fid));
}
short jni_GetShortField(void** env, void* obj, void* fid) {
    return static_cast<short>(jni_GetIntField(env, obj, fid));
}
float jni_GetFloatField(void** env, void* obj, void* fid) {
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    return fo ? st.vm->get_field(decode_ref(obj), fo->strings["name"],
                                 fo->strings["type"]).f32() : 0.0f;
}
double jni_GetDoubleField(void** env, void* obj, void* fid) {
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    return fo ? st.vm->get_field(decode_ref(obj), fo->strings["name"],
                                 fo->strings["type"]).f64() : 0.0;
}
void jni_SetObjectField(void** env, void* obj, void* fid, void* value) {
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (fo) st.vm->set_field(decode_ref(obj), fo->strings["name"],
                             VmValue::object(decode_ref(value)), fo->strings["type"]);
}
void jni_SetIntField(void** env, void* obj, void* fid, int value) {
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (fo) st.vm->set_field(decode_ref(obj), fo->strings["name"],
                             VmValue::integer(value), fo->strings["type"]);
}
void jni_SetLongField(void** env, void* obj, void* fid, long long value) {
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (fo) st.vm->set_field(decode_ref(obj), fo->strings["name"],
                             VmValue::wide(value), fo->strings["type"]);
}
void jni_SetBooleanField(void** env, void* obj, void* fid, unsigned char value) {
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (fo) st.vm->set_field(decode_ref(obj), fo->strings["name"],
                             VmValue::integer(value ? 1 : 0), fo->strings["type"]);
}
void jni_SetByteField(void** env, void* obj, void* fid, signed char value) {
    jni_SetIntField(env, obj, fid, value);
}
void jni_SetCharField(void** env, void* obj, void* fid, unsigned short value) {
    jni_SetIntField(env, obj, fid, value);
}
void jni_SetShortField(void** env, void* obj, void* fid, short value) {
    jni_SetIntField(env, obj, fid, value);
}
void jni_SetFloatField(void** env, void* obj, void* fid, float value) {
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (fo) st.vm->set_field(decode_ref(obj), fo->strings["name"],
                             VmValue::floating(value), fo->strings["type"]);
}
void jni_SetDoubleField(void** env, void* obj, void* fid, double value) {
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (fo) st.vm->set_field(decode_ref(obj), fo->strings["name"],
                             VmValue::doubling(value), fo->strings["type"]);
}

void* jni_GetStaticObjectField(void** env, void* clazz, void* fid) {
    (void)clazz;
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (!fo) return nullptr;
    return encode_ref(st.vm->get_static(fo->strings["cls"], fo->strings["name"],
                                        fo->strings["type"]).ref);
}
int jni_GetStaticIntField(void** env, void* clazz, void* fid) {
    (void)clazz;
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    return fo ? st.vm->get_static(fo->strings["cls"], fo->strings["name"],
                                  fo->strings["type"]).i32() : 0;
}
long long jni_GetStaticLongField(void** env, void* clazz, void* fid) {
    (void)clazz;
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    return fo ? st.vm->get_static(fo->strings["cls"], fo->strings["name"],
                                  fo->strings["type"]).i64() : 0;
}
unsigned char jni_GetStaticBooleanField(void** env, void* clazz, void* fid) {
    (void)clazz;
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    return fo && st.vm->get_static(fo->strings["cls"], fo->strings["name"],
                                   fo->strings["type"]).lo != 0u ? 1 : 0;
}
signed char jni_GetStaticByteField(void** env, void* clazz, void* fid) {
    return static_cast<signed char>(jni_GetStaticIntField(env, clazz, fid));
}
unsigned short jni_GetStaticCharField(void** env, void* clazz, void* fid) {
    return static_cast<unsigned short>(jni_GetStaticIntField(env, clazz, fid));
}
short jni_GetStaticShortField(void** env, void* clazz, void* fid) {
    return static_cast<short>(jni_GetStaticIntField(env, clazz, fid));
}
float jni_GetStaticFloatField(void** env, void* clazz, void* fid) {
    (void)clazz;
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    return fo ? st.vm->get_static(fo->strings["cls"], fo->strings["name"],
                                  fo->strings["type"]).f32() : 0.0f;
}
double jni_GetStaticDoubleField(void** env, void* clazz, void* fid) {
    (void)clazz;
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    return fo ? st.vm->get_static(fo->strings["cls"], fo->strings["name"],
                                  fo->strings["type"]).f64() : 0.0;
}
void jni_SetStaticObjectField(void** env, void* clazz, void* fid, void* value) {
    (void)clazz;
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (fo) st.vm->set_static(fo->strings["cls"], fo->strings["name"],
                              VmValue::object(decode_ref(value)), fo->strings["type"]);
}
void jni_SetStaticIntField(void** env, void* clazz, void* fid, int value) {
    (void)clazz;
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (fo) st.vm->set_static(fo->strings["cls"], fo->strings["name"],
                              VmValue::integer(value), fo->strings["type"]);
}
void jni_SetStaticLongField(void** env, void* clazz, void* fid, long long value) {
    (void)clazz;
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (fo) st.vm->set_static(fo->strings["cls"], fo->strings["name"],
                              VmValue::wide(value), fo->strings["type"]);
}
void jni_SetStaticBooleanField(void** env, void* clazz, void* fid, unsigned char value) {
    (void)clazz;
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (fo) st.vm->set_static(fo->strings["cls"], fo->strings["name"],
                              VmValue::integer(value ? 1 : 0), fo->strings["type"]);
}
void jni_SetStaticByteField(void** env, void* clazz, void* fid, signed char value) {
    (void)clazz;
    jni_SetStaticIntField(env, clazz, fid, value);
}
void jni_SetStaticCharField(void** env, void* clazz, void* fid, unsigned short value) {
    (void)clazz;
    jni_SetStaticIntField(env, clazz, fid, value);
}
void jni_SetStaticShortField(void** env, void* clazz, void* fid, short value) {
    (void)clazz;
    jni_SetStaticIntField(env, clazz, fid, value);
}
void jni_SetStaticFloatField(void** env, void* clazz, void* fid, float value) {
    (void)clazz;
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (fo) st.vm->set_static(fo->strings["cls"], fo->strings["name"],
                              VmValue::floating(value), fo->strings["type"]);
}
void jni_SetStaticDoubleField(void** env, void* clazz, void* fid, double value) {
    (void)clazz;
    Impl& st = state_of(env);
    VmFrameworkObject* fo = field_of(*st.vm, fid);
    if (fo) st.vm->set_static(fo->strings["cls"], fo->strings["name"],
                              VmValue::doubling(value), fo->strings["type"]);
}

// ---- exceptions and frame/misc ----
int jni_Throw(void** env, void* throwable) {
    Impl& st = state_of(env);
    set_pending(st, decode_ref(throwable));
    return 0;
}
int jni_ThrowNew(void** env, const char* name, const char* message) {
    Impl& st = state_of(env);
    std::string desc = name ? name : "";
    if (desc.empty() || desc.front() != 'L') desc = "L" + desc + ";";
    throw_pending_new(st, desc, message ? message : "");
    return 0;
}
void* jni_ExceptionOccurred(void** env) {
    Impl& st = state_of(env);
    return encode_ref(st.pending_exception);
}
void jni_ExceptionDescribe(void** env) {
    Impl& st = state_of(env);
    if (st.pending_exception >= 0 && st.vm) {
        const VmValue msg = st.vm->get_field(st.pending_exception, "message",
                                             "Ljava/lang/String;");
        st.vm->log_line("JNI pending exception: " +
                        st.vm->class_of(st.pending_exception) + ": " +
                        st.vm->string_value_of(msg.ref));
    }
}
void jni_ExceptionClear(void** env) {
    Impl& st = state_of(env);
    st.pending_exception = -1;
}
void jni_FatalError(void** env, const char* message) {
    Impl& st = state_of(env);
    if (st.vm) st.vm->log_line(std::string("JNI FatalError: ") + (message ? message : ""));
}

int jni_PushLocalFrame(void** env, int capacity) {
    (void)env; (void)capacity;
    return 0;
}
void* jni_PopLocalFrame(void** env, void* result) {
    (void)env;
    return result;
}
void* jni_NewGlobalRef(void** env, void* obj) {
    (void)env;
    return obj;
}
void jni_DeleteGlobalRef(void** env, void* obj) { (void)env; (void)obj; }
void jni_DeleteLocalRef(void** env, void* obj) { (void)env; (void)obj; }
int jni_IsSameObject(void** env, void* a, void* b) {
    (void)env;
    return a == b ? 1 : 0;
}
void* jni_NewLocalRef(void** env, void* obj) {
    (void)env;
    return obj;
}
int jni_EnsureLocalCapacity(void** env, int capacity) {
    (void)env; (void)capacity;
    return 0;
}
void* jni_GetSuperclass(void** env, void* clazz) {
    Impl& st = state_of(env);
    const std::string desc = descriptor_of_class_ref(*st.vm, clazz);
    const std::string sup = st.vm->superclass_descriptor(desc);
    if (sup.empty()) return nullptr;
    return encode_ref(st.vm->alloc_class_object(sup));
}
int jni_IsAssignableFrom(void** env, void* subclass, void* superclass) {
    Impl& st = state_of(env);
    std::string current = descriptor_of_class_ref(*st.vm, subclass);
    const std::string target = descriptor_of_class_ref(*st.vm, superclass);
    for (int hops = 0; hops < 128 && !current.empty(); ++hops) {
        if (current == target) return 1;
        current = st.vm->superclass_descriptor(current);
    }
    return 0;
}
void* jni_DefineClass(void** env, const char* name, void* loader,
                      const unsigned char* bytes, int len) {
    Impl& st = state_of(env);
    (void)name; (void)loader; (void)bytes; (void)len;
    throw_pending_new(st, "Ljava/lang/ClassFormatError;",
                      "DefineClass is not bridged by finn-android");
    return nullptr;
}
void* jni_FromReflectedMethod(void** env, void* method) {
    Impl& st = state_of(env);
    (void)method;
    throw_pending_new(st, "Ljava/lang/UnsupportedOperationException;",
                      "FromReflectedMethod is not bridged");
    return nullptr;
}
void* jni_FromReflectedField(void** env, void* field) {
    Impl& st = state_of(env);
    (void)field;
    throw_pending_new(st, "Ljava/lang/UnsupportedOperationException;",
                      "FromReflectedField is not bridged");
    return nullptr;
}
void* jni_ToReflectedMethod(void** env, void* clazz, void* mid, int secure) {
    Impl& st = state_of(env);
    (void)clazz; (void)mid; (void)secure;
    throw_pending_new(st, "Ljava/lang/UnsupportedOperationException;",
                      "ToReflectedMethod is not bridged");
    return nullptr;
}
void* jni_ToReflectedField(void** env, void* clazz, void* fid, int secure) {
    Impl& st = state_of(env);
    (void)clazz; (void)fid; (void)secure;
    throw_pending_new(st, "Ljava/lang/UnsupportedOperationException;",
                      "ToReflectedField is not bridged");
    return nullptr;
}
int jni_GetJavaVM(void** env, void*** vm_out) {
    Impl& st = state_of(env);
    if (vm_out) *vm_out = st.vm_cell;
    return 0;
}
void jni_GetStringRegion(void** env, void* str, int start, int len,
                         unsigned short* buf) {
    Impl& st = state_of(env);
    std::size_t units = 0;
    unsigned short* all =
        utf8_to_utf16(st.vm->string_value_of(decode_ref(str)), &units);
    for (int i = 0; i < len; ++i) {
        const std::size_t at = static_cast<std::size_t>(start + i);
        buf[i] = at < units ? all[at] : 0;
    }
    std::free(all);
}
void jni_GetStringUTFRegion(void** env, void* str, int start, int len, char* buf) {
    Impl& st = state_of(env);
    const auto cps = utf8_codepoints(st.vm->string_value_of(decode_ref(str)));
    std::string sub = codepoints_to_utf8(
        cps, static_cast<std::size_t>(std::max(0, start)),
        static_cast<std::size_t>(std::max(0, len)));
    std::memcpy(buf, sub.data(), sub.size());
    buf[sub.size()] = '\0';
}
void* jni_NewDirectByteBuffer(void** env, void* address, long capacity) {
    Impl& st = state_of(env);
    const std::int32_t ref =
        st.vm->new_framework_object("Ljava/nio/ByteBuffer;", "direct-buffer");
    if (VmFrameworkObject* fo = st.vm->framework_get(ref)) {
        fo->ints["ptr"] = reinterpret_cast<std::int64_t>(address);
        fo->ints["capacity"] = capacity;
    }
    return encode_ref(ref);
}
long jni_GetDirectBufferCapacity(void** env, void* buffer) {
    Impl& st = state_of(env);
    VmFrameworkObject* fo = st.vm->framework_get(decode_ref(buffer));
    return fo && fo->kind == "direct-buffer" ? static_cast<long>(fo->ints["capacity"]) : 0;
}
int jni_GetObjectRefType(void** env, void* obj) {
    (void)env; (void)obj;
    return 1;  // JNI_LOCAL_REF_TYPE (distinction not modelled)
}

}  // extern "C"

// ---- primitive array accessors ----
namespace {

enum ElemKind { kBool = 0, kByte, kChar, kShort, kInt, kLong, kFloat, kDouble };

std::size_t elem_size(int kind) {
    switch (kind) {
        case kBool: case kByte: return 1;
        case kChar: case kShort: return 2;
        case kInt: case kFloat: return 4;
        default: return 8;
    }
}

VmValue elem_to_value(int kind, const void* buf, std::size_t i) {
    const unsigned char* p = static_cast<const unsigned char*>(buf) + i * elem_size(kind);
    switch (kind) {
        case kBool: return VmValue::integer(p[0] != 0 ? 1 : 0);
        case kByte: return VmValue::integer(static_cast<std::int8_t>(p[0]));
        case kChar: {
            std::uint16_t v; std::memcpy(&v, p, 2);
            return VmValue::integer(static_cast<std::int32_t>(v));
        }
        case kShort: {
            std::int16_t v; std::memcpy(&v, p, 2);
            return VmValue::integer(static_cast<std::int32_t>(v));
        }
        case kInt: { std::int32_t v; std::memcpy(&v, p, 4); return VmValue::integer(v); }
        case kLong: { std::int64_t v; std::memcpy(&v, p, 8); return VmValue::wide(v); }
        case kFloat: { float v; std::memcpy(&v, p, 4); return VmValue::floating(v); }
        default: { double v; std::memcpy(&v, p, 8); return VmValue::doubling(v); }
    }
}

void value_to_elem(int kind, const VmValue& v, void* buf, std::size_t i) {
    unsigned char* p = static_cast<unsigned char*>(buf) + i * elem_size(kind);
    switch (kind) {
        case kBool: p[0] = v.lo != 0u ? 1 : 0; break;
        case kByte: p[0] = static_cast<unsigned char>(static_cast<std::int8_t>(v.lo)); break;
        case kChar: { const std::uint16_t x = static_cast<std::uint16_t>(v.lo); std::memcpy(p, &x, 2); break; }
        case kShort: { const std::int16_t x = static_cast<std::int16_t>(v.lo); std::memcpy(p, &x, 2); break; }
        case kInt: { const std::int32_t x = v.i32(); std::memcpy(p, &x, 4); break; }
        case kLong: { const std::int64_t x = v.i64(); std::memcpy(p, &x, 8); break; }
        case kFloat: { const float x = v.f32(); std::memcpy(p, &x, 4); break; }
        default: { const double x = v.f64(); std::memcpy(p, &x, 8); break; }
    }
}

void* get_array_elements(Impl& st, void* arr, unsigned char* is_copy, int kind) {
    VmHeapObject* obj = st.vm->heap_get(decode_ref(arr));
    if (!obj || !obj->is_array) {
        throw_pending_new(st, "Ljava/lang/ClassCastException;", "not an array");
        return nullptr;
    }
    void* buf = std::malloc(std::max<std::size_t>(1, obj->elems.size() * elem_size(kind)));
    for (std::size_t i = 0; i < obj->elems.size(); ++i)
        value_to_elem(kind, obj->elems[i], buf, i);
    st.array_buffers[buf] = decode_ref(arr);
    st.buffer_kinds[buf] = kind;
    if (is_copy) *is_copy = 1;
    return buf;
}

void release_array_elements(Impl& st, void* arr, void* elems, int mode, int kind) {
    const std::int32_t ref = decode_ref(arr);
    const auto it = st.array_buffers.find(elems);
    if (it != st.array_buffers.end()) {
        if (mode != 2 /* JNI_ABORT */) {
            if (VmHeapObject* obj = st.vm->heap_get(it->second)) {
                const int k = st.buffer_kinds.count(elems) ? st.buffer_kinds[elems] : kind;
                for (std::size_t i = 0; i < obj->elems.size(); ++i)
                    obj->elems[i] = elem_to_value(k, elems, i);
            }
        }
        st.array_buffers.erase(it);
        st.buffer_kinds.erase(elems);
    }
    (void)ref;
    std::free(elems);
}

int kind_for_elem_type(const std::string& elem) {
    if (elem == "Z") return kBool;
    if (elem == "B") return kByte;
    if (elem == "C") return kChar;
    if (elem == "S") return kShort;
    if (elem == "J") return kLong;
    if (elem == "F") return kFloat;
    if (elem == "D") return kDouble;
    return kInt;
}

}  // namespace

extern "C" {

void* jni_NewBooleanArray(void** env, int len) { return jni_NewPrimitiveArray(env, len, "Z"); }
void* jni_NewByteArray(void** env, int len) { return jni_NewPrimitiveArray(env, len, "B"); }
void* jni_NewCharArray(void** env, int len) { return jni_NewPrimitiveArray(env, len, "C"); }
void* jni_NewShortArray(void** env, int len) { return jni_NewPrimitiveArray(env, len, "S"); }
void* jni_NewIntArray(void** env, int len) { return jni_NewPrimitiveArray(env, len, "I"); }
void* jni_NewLongArray(void** env, int len) { return jni_NewPrimitiveArray(env, len, "J"); }
void* jni_NewFloatArray(void** env, int len) { return jni_NewPrimitiveArray(env, len, "F"); }
void* jni_NewDoubleArray(void** env, int len) { return jni_NewPrimitiveArray(env, len, "D"); }

#define JNI_ARRAY_ELEMS(SUFFIX, KIND)                                                \
    void* jni_Get##SUFFIX##ArrayElements(void** env, void* arr,                      \
                                         unsigned char* is_copy) {                   \
        return get_array_elements(state_of(env), arr, is_copy, KIND);                \
    }                                                                                \
    void jni_Release##SUFFIX##ArrayElements(void** env, void* arr, void* elems,      \
                                            int mode) {                              \
        release_array_elements(state_of(env), arr, elems, mode, KIND);               \
    }                                                                                \
    void jni_Get##SUFFIX##ArrayRegion(void** env, void* arr, int start, int len,     \
                                      void* buf) {                                   \
        Impl& st = state_of(env);                                                    \
        VmHeapObject* obj = st.vm->heap_get(decode_ref(arr));                        \
        if (!obj || !obj->is_array || start < 0 ||                                   \
            start + len > static_cast<int>(obj->elems.size())) {                     \
            throw_pending_new(st, "Ljava/lang/ArrayIndexOutOfBoundsException;",     \
                              "region");                                             \
            return;                                                                  \
        }                                                                            \
        for (int i = 0; i < len; ++i)                                                \
            value_to_elem(KIND, obj->elems[static_cast<std::size_t>(start + i)],     \
                          buf, static_cast<std::size_t>(i));                         \
    }                                                                                \
    void jni_Set##SUFFIX##ArrayRegion(void** env, void* arr, int start, int len,     \
                                      const void* buf) {                             \
        Impl& st = state_of(env);                                                    \
        VmHeapObject* obj = st.vm->heap_get(decode_ref(arr));                        \
        if (!obj || !obj->is_array || start < 0 ||                                   \
            start + len > static_cast<int>(obj->elems.size())) {                     \
            throw_pending_new(st, "Ljava/lang/ArrayIndexOutOfBoundsException;",     \
                              "region");                                             \
            return;                                                                  \
        }                                                                            \
        for (int i = 0; i < len; ++i)                                                \
            obj->elems[static_cast<std::size_t>(start + i)] =                        \
                elem_to_value(KIND, buf, static_cast<std::size_t>(i));               \
    }

JNI_ARRAY_ELEMS(Boolean, kBool)
JNI_ARRAY_ELEMS(Byte, kByte)
JNI_ARRAY_ELEMS(Char, kChar)
JNI_ARRAY_ELEMS(Short, kShort)
JNI_ARRAY_ELEMS(Int, kInt)
JNI_ARRAY_ELEMS(Long, kLong)
JNI_ARRAY_ELEMS(Float, kFloat)
JNI_ARRAY_ELEMS(Double, kDouble)

void* jni_GetPrimitiveArrayCritical(void** env, void* arr, unsigned char* is_copy) {
    Impl& st = state_of(env);
    VmHeapObject* obj = st.vm->heap_get(decode_ref(arr));
    const int kind = obj ? kind_for_elem_type(obj->elem_type) : kInt;
    return get_array_elements(st, arr, is_copy, kind);
}
void jni_ReleasePrimitiveArrayCritical(void** env, void* arr, void* elems, int mode) {
    Impl& st = state_of(env);
    const auto it = st.buffer_kinds.find(elems);
    release_array_elements(st, arr, elems, mode, it == st.buffer_kinds.end() ? kInt : it->second);
}
void* jni_GetStringCritical(void** env, void* str, unsigned char* is_copy) {
    return const_cast<unsigned short*>(jni_GetStringChars(env, str, is_copy));
}
void jni_ReleaseStringCritical(void** env, void* str, const unsigned short* chars) {
    jni_ReleaseStringChars(env, str, chars);
}

int jni_vm_GetEnv(void* vm_ptr, void*** out, int version) {
    Impl& st = state_of(reinterpret_cast<void**>(vm_ptr));
    if (version < 0x00010001) return -4;  // JNI_EVERSION
    if (out) *out = st.env_cell;
    return 0;
}
int jni_vm_AttachCurrentThread(void* vm_ptr, void*** out, void* args) {
    Impl& st = state_of(reinterpret_cast<void**>(vm_ptr));
    (void)args;
    if (out) *out = st.env_cell;
    return 0;
}
int jni_vm_DetachCurrentThread(void* vm_ptr) {
    (void)vm_ptr;
    return 0;
}
int jni_vm_GetVersion(void* vm_ptr) {
    (void)vm_ptr;
    return 0x00010008;
}

}  // extern "C"

void install_jni_table(Impl& st) {
    if (st.table_installed) return;
    st.table_installed = true;
    void** t = st.env_table;
    t[0] = &st;
    const auto set = [&](int idx, void* fn) { t[idx] = fn; };
    set(4, reinterpret_cast<void*>(&jni_GetVersion));
    set(5, reinterpret_cast<void*>(&jni_DefineClass));
    set(6, reinterpret_cast<void*>(&jni_FindClass));
    set(7, reinterpret_cast<void*>(&jni_FromReflectedMethod));
    set(8, reinterpret_cast<void*>(&jni_FromReflectedField));
    set(9, reinterpret_cast<void*>(&jni_ToReflectedMethod));
    set(10, reinterpret_cast<void*>(&jni_GetSuperclass));
    set(11, reinterpret_cast<void*>(&jni_IsAssignableFrom));
    set(12, reinterpret_cast<void*>(&jni_ToReflectedField));
    set(13, reinterpret_cast<void*>(&jni_Throw));
    set(14, reinterpret_cast<void*>(&jni_ThrowNew));
    set(15, reinterpret_cast<void*>(&jni_ExceptionOccurred));
    set(16, reinterpret_cast<void*>(&jni_ExceptionDescribe));
    set(17, reinterpret_cast<void*>(&jni_ExceptionClear));
    set(18, reinterpret_cast<void*>(&jni_FatalError));
    set(19, reinterpret_cast<void*>(&jni_PushLocalFrame));
    set(20, reinterpret_cast<void*>(&jni_PopLocalFrame));
    set(21, reinterpret_cast<void*>(&jni_NewGlobalRef));
    set(22, reinterpret_cast<void*>(&jni_DeleteGlobalRef));
    set(23, reinterpret_cast<void*>(&jni_DeleteLocalRef));
    set(24, reinterpret_cast<void*>(&jni_IsSameObject));
    set(25, reinterpret_cast<void*>(&jni_NewLocalRef));
    set(26, reinterpret_cast<void*>(&jni_EnsureLocalCapacity));
    set(27, reinterpret_cast<void*>(&jni_AllocObject));
    set(28, reinterpret_cast<void*>(&jni_NewObject));
    set(29, reinterpret_cast<void*>(&jni_NewObjectV));
    set(30, reinterpret_cast<void*>(&jni_NewObjectA));
    set(31, reinterpret_cast<void*>(&jni_GetObjectClass));
    set(32, reinterpret_cast<void*>(&jni_IsInstanceOf));
    set(33, reinterpret_cast<void*>(&jni_GetMethodID));
    // Call*Method family: each type is (plain, V, A) triples.
    void* call_fns[] = {
        reinterpret_cast<void*>(&jni_CallObjectMethod),
        reinterpret_cast<void*>(&jni_CallObjectMethodV),
        reinterpret_cast<void*>(&jni_CallObjectMethodA),
        reinterpret_cast<void*>(&jni_CallBooleanMethod),
        reinterpret_cast<void*>(&jni_CallBooleanMethodV),
        reinterpret_cast<void*>(&jni_CallBooleanMethodA),
        reinterpret_cast<void*>(&jni_CallByteMethod),
        reinterpret_cast<void*>(&jni_CallByteMethodV),
        reinterpret_cast<void*>(&jni_CallByteMethodA),
        reinterpret_cast<void*>(&jni_CallCharMethod),
        reinterpret_cast<void*>(&jni_CallCharMethodV),
        reinterpret_cast<void*>(&jni_CallCharMethodA),
        reinterpret_cast<void*>(&jni_CallShortMethod),
        reinterpret_cast<void*>(&jni_CallShortMethodV),
        reinterpret_cast<void*>(&jni_CallShortMethodA),
        reinterpret_cast<void*>(&jni_CallIntMethod),
        reinterpret_cast<void*>(&jni_CallIntMethodV),
        reinterpret_cast<void*>(&jni_CallIntMethodA),
        reinterpret_cast<void*>(&jni_CallLongMethod),
        reinterpret_cast<void*>(&jni_CallLongMethodV),
        reinterpret_cast<void*>(&jni_CallLongMethodA),
        reinterpret_cast<void*>(&jni_CallFloatMethod),
        reinterpret_cast<void*>(&jni_CallFloatMethodV),
        reinterpret_cast<void*>(&jni_CallFloatMethodA),
        reinterpret_cast<void*>(&jni_CallDoubleMethod),
        reinterpret_cast<void*>(&jni_CallDoubleMethodV),
        reinterpret_cast<void*>(&jni_CallDoubleMethodA),
        reinterpret_cast<void*>(&jni_CallVoidMethod),
        reinterpret_cast<void*>(&jni_CallVoidMethodV),
        reinterpret_cast<void*>(&jni_CallVoidMethodA),
    };
    for (int i = 0; i < 30; ++i) set(34 + i, call_fns[i]);
    void* nonvirtual_fns[] = {
        reinterpret_cast<void*>(&jni_CallNonvirtualObjectMethod),
        reinterpret_cast<void*>(&jni_CallNonvirtualObjectMethodV),
        reinterpret_cast<void*>(&jni_CallNonvirtualObjectMethodA),
        reinterpret_cast<void*>(&jni_CallNonvirtualBooleanMethod),
        reinterpret_cast<void*>(&jni_CallNonvirtualBooleanMethodV),
        reinterpret_cast<void*>(&jni_CallNonvirtualBooleanMethodA),
        reinterpret_cast<void*>(&jni_CallNonvirtualByteMethod),
        reinterpret_cast<void*>(&jni_CallNonvirtualByteMethodV),
        reinterpret_cast<void*>(&jni_CallNonvirtualByteMethodA),
        reinterpret_cast<void*>(&jni_CallNonvirtualCharMethod),
        reinterpret_cast<void*>(&jni_CallNonvirtualCharMethodV),
        reinterpret_cast<void*>(&jni_CallNonvirtualCharMethodA),
        reinterpret_cast<void*>(&jni_CallNonvirtualShortMethod),
        reinterpret_cast<void*>(&jni_CallNonvirtualShortMethodV),
        reinterpret_cast<void*>(&jni_CallNonvirtualShortMethodA),
        reinterpret_cast<void*>(&jni_CallNonvirtualIntMethod),
        reinterpret_cast<void*>(&jni_CallNonvirtualIntMethodV),
        reinterpret_cast<void*>(&jni_CallNonvirtualIntMethodA),
        reinterpret_cast<void*>(&jni_CallNonvirtualLongMethod),
        reinterpret_cast<void*>(&jni_CallNonvirtualLongMethodV),
        reinterpret_cast<void*>(&jni_CallNonvirtualLongMethodA),
        reinterpret_cast<void*>(&jni_CallNonvirtualFloatMethod),
        reinterpret_cast<void*>(&jni_CallNonvirtualFloatMethodV),
        reinterpret_cast<void*>(&jni_CallNonvirtualFloatMethodA),
        reinterpret_cast<void*>(&jni_CallNonvirtualDoubleMethod),
        reinterpret_cast<void*>(&jni_CallNonvirtualDoubleMethodV),
        reinterpret_cast<void*>(&jni_CallNonvirtualDoubleMethodA),
        reinterpret_cast<void*>(&jni_CallNonvirtualVoidMethod),
        reinterpret_cast<void*>(&jni_CallNonvirtualVoidMethodV),
        reinterpret_cast<void*>(&jni_CallNonvirtualVoidMethodA),
    };
    for (int i = 0; i < 30; ++i) set(64 + i, nonvirtual_fns[i]);
    set(94, reinterpret_cast<void*>(&jni_GetFieldID));
    void* field_getters[] = {
        reinterpret_cast<void*>(&jni_GetObjectField),
        reinterpret_cast<void*>(&jni_GetBooleanField),
        reinterpret_cast<void*>(&jni_GetByteField),
        reinterpret_cast<void*>(&jni_GetCharField),
        reinterpret_cast<void*>(&jni_GetShortField),
        reinterpret_cast<void*>(&jni_GetIntField),
        reinterpret_cast<void*>(&jni_GetLongField),
        reinterpret_cast<void*>(&jni_GetFloatField),
        reinterpret_cast<void*>(&jni_GetDoubleField),
    };
    for (int i = 0; i < 9; ++i) set(95 + i, field_getters[i]);
    void* field_setters[] = {
        reinterpret_cast<void*>(&jni_SetObjectField),
        reinterpret_cast<void*>(&jni_SetBooleanField),
        reinterpret_cast<void*>(&jni_SetByteField),
        reinterpret_cast<void*>(&jni_SetCharField),
        reinterpret_cast<void*>(&jni_SetShortField),
        reinterpret_cast<void*>(&jni_SetIntField),
        reinterpret_cast<void*>(&jni_SetLongField),
        reinterpret_cast<void*>(&jni_SetFloatField),
        reinterpret_cast<void*>(&jni_SetDoubleField),
    };
    for (int i = 0; i < 9; ++i) set(104 + i, field_setters[i]);
    set(113, reinterpret_cast<void*>(&jni_GetStaticMethodID));
    void* static_call_fns[] = {
        reinterpret_cast<void*>(&jni_CallStaticObjectMethod),
        reinterpret_cast<void*>(&jni_CallStaticObjectMethodV),
        reinterpret_cast<void*>(&jni_CallStaticObjectMethodA),
        reinterpret_cast<void*>(&jni_CallStaticBooleanMethod),
        reinterpret_cast<void*>(&jni_CallStaticBooleanMethodV),
        reinterpret_cast<void*>(&jni_CallStaticBooleanMethodA),
        reinterpret_cast<void*>(&jni_CallStaticByteMethod),
        reinterpret_cast<void*>(&jni_CallStaticByteMethodV),
        reinterpret_cast<void*>(&jni_CallStaticByteMethodA),
        reinterpret_cast<void*>(&jni_CallStaticCharMethod),
        reinterpret_cast<void*>(&jni_CallStaticCharMethodV),
        reinterpret_cast<void*>(&jni_CallStaticCharMethodA),
        reinterpret_cast<void*>(&jni_CallStaticShortMethod),
        reinterpret_cast<void*>(&jni_CallStaticShortMethodV),
        reinterpret_cast<void*>(&jni_CallStaticShortMethodA),
        reinterpret_cast<void*>(&jni_CallStaticIntMethod),
        reinterpret_cast<void*>(&jni_CallStaticIntMethodV),
        reinterpret_cast<void*>(&jni_CallStaticIntMethodA),
        reinterpret_cast<void*>(&jni_CallStaticLongMethod),
        reinterpret_cast<void*>(&jni_CallStaticLongMethodV),
        reinterpret_cast<void*>(&jni_CallStaticLongMethodA),
        reinterpret_cast<void*>(&jni_CallStaticFloatMethod),
        reinterpret_cast<void*>(&jni_CallStaticFloatMethodV),
        reinterpret_cast<void*>(&jni_CallStaticFloatMethodA),
        reinterpret_cast<void*>(&jni_CallStaticDoubleMethod),
        reinterpret_cast<void*>(&jni_CallStaticDoubleMethodV),
        reinterpret_cast<void*>(&jni_CallStaticDoubleMethodA),
        reinterpret_cast<void*>(&jni_CallStaticVoidMethod),
        reinterpret_cast<void*>(&jni_CallStaticVoidMethodV),
        reinterpret_cast<void*>(&jni_CallStaticVoidMethodA),
    };
    for (int i = 0; i < 30; ++i) set(114 + i, static_call_fns[i]);
    set(144, reinterpret_cast<void*>(&jni_GetStaticFieldID));
    void* static_field_getters[] = {
        reinterpret_cast<void*>(&jni_GetStaticObjectField),
        reinterpret_cast<void*>(&jni_GetStaticBooleanField),
        reinterpret_cast<void*>(&jni_GetStaticByteField),
        reinterpret_cast<void*>(&jni_GetStaticCharField),
        reinterpret_cast<void*>(&jni_GetStaticShortField),
        reinterpret_cast<void*>(&jni_GetStaticIntField),
        reinterpret_cast<void*>(&jni_GetStaticLongField),
        reinterpret_cast<void*>(&jni_GetStaticFloatField),
        reinterpret_cast<void*>(&jni_GetStaticDoubleField),
    };
    for (int i = 0; i < 9; ++i) set(145 + i, static_field_getters[i]);
    void* static_field_setters[] = {
        reinterpret_cast<void*>(&jni_SetStaticObjectField),
        reinterpret_cast<void*>(&jni_SetStaticBooleanField),
        reinterpret_cast<void*>(&jni_SetStaticByteField),
        reinterpret_cast<void*>(&jni_SetStaticCharField),
        reinterpret_cast<void*>(&jni_SetStaticShortField),
        reinterpret_cast<void*>(&jni_SetStaticIntField),
        reinterpret_cast<void*>(&jni_SetStaticLongField),
        reinterpret_cast<void*>(&jni_SetStaticFloatField),
        reinterpret_cast<void*>(&jni_SetStaticDoubleField),
    };
    for (int i = 0; i < 9; ++i) set(154 + i, static_field_setters[i]);
    set(163, reinterpret_cast<void*>(&jni_NewString));
    set(164, reinterpret_cast<void*>(&jni_GetStringLength));
    set(165, reinterpret_cast<void*>(&jni_GetStringChars));
    set(166, reinterpret_cast<void*>(&jni_ReleaseStringChars));
    set(167, reinterpret_cast<void*>(&jni_NewStringUTF));
    set(168, reinterpret_cast<void*>(&jni_GetStringUTFLength));
    set(169, reinterpret_cast<void*>(&jni_GetStringUTFChars));
    set(170, reinterpret_cast<void*>(&jni_ReleaseStringUTFChars));
    set(171, reinterpret_cast<void*>(&jni_GetArrayLength));
    set(172, reinterpret_cast<void*>(&jni_NewObjectArray));
    set(173, reinterpret_cast<void*>(&jni_GetObjectArrayElement));
    set(174, reinterpret_cast<void*>(&jni_SetObjectArrayElement));
    set(175, reinterpret_cast<void*>(&jni_NewBooleanArray));
    set(176, reinterpret_cast<void*>(&jni_NewByteArray));
    set(177, reinterpret_cast<void*>(&jni_NewCharArray));
    set(178, reinterpret_cast<void*>(&jni_NewShortArray));
    set(179, reinterpret_cast<void*>(&jni_NewIntArray));
    set(180, reinterpret_cast<void*>(&jni_NewLongArray));
    set(181, reinterpret_cast<void*>(&jni_NewFloatArray));
    set(182, reinterpret_cast<void*>(&jni_NewDoubleArray));
    void* array_get_elems[] = {
        reinterpret_cast<void*>(&jni_GetBooleanArrayElements),
        reinterpret_cast<void*>(&jni_GetByteArrayElements),
        reinterpret_cast<void*>(&jni_GetCharArrayElements),
        reinterpret_cast<void*>(&jni_GetShortArrayElements),
        reinterpret_cast<void*>(&jni_GetIntArrayElements),
        reinterpret_cast<void*>(&jni_GetLongArrayElements),
        reinterpret_cast<void*>(&jni_GetFloatArrayElements),
        reinterpret_cast<void*>(&jni_GetDoubleArrayElements),
    };
    for (int i = 0; i < 8; ++i) set(183 + i, array_get_elems[i]);
    void* array_release_elems[] = {
        reinterpret_cast<void*>(&jni_ReleaseBooleanArrayElements),
        reinterpret_cast<void*>(&jni_ReleaseByteArrayElements),
        reinterpret_cast<void*>(&jni_ReleaseCharArrayElements),
        reinterpret_cast<void*>(&jni_ReleaseShortArrayElements),
        reinterpret_cast<void*>(&jni_ReleaseIntArrayElements),
        reinterpret_cast<void*>(&jni_ReleaseLongArrayElements),
        reinterpret_cast<void*>(&jni_ReleaseFloatArrayElements),
        reinterpret_cast<void*>(&jni_ReleaseDoubleArrayElements),
    };
    for (int i = 0; i < 8; ++i) set(191 + i, array_release_elems[i]);
    void* array_get_regions[] = {
        reinterpret_cast<void*>(&jni_GetBooleanArrayRegion),
        reinterpret_cast<void*>(&jni_GetByteArrayRegion),
        reinterpret_cast<void*>(&jni_GetCharArrayRegion),
        reinterpret_cast<void*>(&jni_GetShortArrayRegion),
        reinterpret_cast<void*>(&jni_GetIntArrayRegion),
        reinterpret_cast<void*>(&jni_GetLongArrayRegion),
        reinterpret_cast<void*>(&jni_GetFloatArrayRegion),
        reinterpret_cast<void*>(&jni_GetDoubleArrayRegion),
    };
    for (int i = 0; i < 8; ++i) set(199 + i, array_get_regions[i]);
    void* array_set_regions[] = {
        reinterpret_cast<void*>(&jni_SetBooleanArrayRegion),
        reinterpret_cast<void*>(&jni_SetByteArrayRegion),
        reinterpret_cast<void*>(&jni_SetCharArrayRegion),
        reinterpret_cast<void*>(&jni_SetShortArrayRegion),
        reinterpret_cast<void*>(&jni_SetIntArrayRegion),
        reinterpret_cast<void*>(&jni_SetLongArrayRegion),
        reinterpret_cast<void*>(&jni_SetFloatArrayRegion),
        reinterpret_cast<void*>(&jni_SetDoubleArrayRegion),
    };
    for (int i = 0; i < 8; ++i) set(207 + i, array_set_regions[i]);
    set(215, reinterpret_cast<void*>(&jni_RegisterNatives));
    set(216, reinterpret_cast<void*>(&jni_UnregisterNatives));
    set(217, reinterpret_cast<void*>(&jni_MonitorEnter));
    set(218, reinterpret_cast<void*>(&jni_MonitorExit));
    set(219, reinterpret_cast<void*>(&jni_GetJavaVM));
    set(220, reinterpret_cast<void*>(&jni_GetStringRegion));
    set(221, reinterpret_cast<void*>(&jni_GetStringUTFRegion));
    set(222, reinterpret_cast<void*>(&jni_GetPrimitiveArrayCritical));
    set(223, reinterpret_cast<void*>(&jni_ReleasePrimitiveArrayCritical));
    set(224, reinterpret_cast<void*>(&jni_GetStringCritical));
    set(225, reinterpret_cast<void*>(&jni_ReleaseStringCritical));
    set(226, reinterpret_cast<void*>(&jni_NewDirectByteBuffer));
    set(227, reinterpret_cast<void*>(&jni_GetDirectBufferCapacity));
    set(228, reinterpret_cast<void*>(&jni_GetObjectRefType));

    st.vm_table[0] = &st;
    st.vm_table[3] = reinterpret_cast<void*>(&jni_vm_GetEnv);
    st.vm_table[4] = reinterpret_cast<void*>(&jni_vm_AttachCurrentThread);
    st.vm_table[5] = reinterpret_cast<void*>(&jni_vm_DetachCurrentThread);
    st.vm_table[6] = reinterpret_cast<void*>(&jni_vm_GetVersion);
    st.env_cell[0] = st.env_table;
    st.vm_cell[0] = st.vm_table;
}

std::string mangle_component(const std::string& s, bool is_signature) {
    std::string out;
    for (char c : s) {
        const unsigned char uc = static_cast<unsigned char>(c);
        if (c == '_') out += "_1";
        else if (c == ';') out += "_2";
        else if (c == '[') out += "_3";
        else if (c == '/') out += "_";
        else if (std::isalnum(uc)) out.push_back(c);
        else if (is_signature) {
            char buf[8];
            std::snprintf(buf, sizeof(buf), "_0%04x", uc);
            out += buf;
        } else {
            out.push_back('_');
        }
    }
    return out;
}

}  // namespace

JniBridge::JniBridge() : impl_(new Impl()) { impl_->bridge = this; }

JniBridge::~JniBridge() {
    for (void* handle : impl_->handles) ::dlclose(handle);
    delete impl_;
}

std::string JniBridge::mangle_short(const std::string& class_descriptor,
                                    const std::string& method_name) {
    std::string cls = class_descriptor;
    if (!cls.empty() && cls.front() == 'L') cls = cls.substr(1);
    if (!cls.empty() && cls.back() == ';') cls.pop_back();
    std::string name = method_name;
    // Strip constructor brackets from the mangled name per JNI spec.
    return "Java_" + mangle_component(cls, false) + "_" +
           mangle_component(name, false);
}

std::string JniBridge::mangle_long(const std::string& class_descriptor,
                                   const std::string& method_name,
                                   const std::string& signature) {
    const std::size_t open = signature.find('(');
    const std::size_t close = signature.rfind(')');
    std::string params;
    if (open != std::string::npos && close != std::string::npos && close > open)
        params = signature.substr(open + 1u, close - open - 1u);
    return mangle_short(class_descriptor, method_name) + "__" +
           mangle_component(params, true);
}

bool JniBridge::register_native(const std::string& class_descriptor,
                                const std::string& name, const std::string& signature,
                                void* fn) {
    impl_->registry[class_descriptor + "|" + name + "|" + signature] = fn;
    return fn != nullptr;
}

std::size_t JniBridge::registered_count() const { return impl_->registry.size(); }

bool JniBridge::has_library(const std::string& path) const {
    return std::find(loaded_.begin(), loaded_.end(), path) != loaded_.end();
}

bool JniBridge::load_library(const std::string& path, DexVm& vm,
                             std::string* error) {
    impl_->vm = &vm;
    install_jni_table(*impl_);
    void* handle = ::dlopen(path.c_str(), RTLD_NOW | RTLD_LOCAL);
    if (!handle) {
        const char* err = ::dlerror();
        const std::string msg = path + ": " + (err ? err : "dlopen failed");
        failures_.push_back(msg);
        if (error) *error = msg;
        return false;
    }
    if (void* onload = ::dlsym(handle, "JNI_OnLoad")) {
        using OnLoadFn = int (*)(void*, void*);
        const int version = reinterpret_cast<OnLoadFn>(onload)(impl_->vm_cell, nullptr);
        if (version < 0x00010001) {
            const std::string msg =
                path + ": JNI_OnLoad returned unsupported version " +
                std::to_string(version);
            failures_.push_back(msg);
            if (error) *error = msg;
            ::dlclose(handle);
            return false;
        }
        if (impl_->pending_exception >= 0) {
            const std::string msg =
                path + ": JNI_OnLoad left a pending exception (" +
                vm.class_of(impl_->pending_exception) + ")";
            impl_->pending_exception = -1;
            failures_.push_back(msg);
            if (error) *error = msg;
            // Keep the library loaded only if it is otherwise usable;
            // reporting the failure is the caller's decision.
        }
    }
    impl_->handles.push_back(handle);
    loaded_.push_back(path);
    return true;
}

bool JniBridge::dispatch(DexVm& vm, const std::string& class_name,
                         const std::string& name, const std::string& signature,
                         const std::vector<VmValue>& args, VmValue* out,
                         std::string* error) {
    impl_->vm = &vm;
    const std::string key = class_name + "|" + name + "|" + signature;
    void* fn = nullptr;
    const auto rit = impl_->registry.find(key);
    if (rit != impl_->registry.end()) fn = rit->second;
    if (!fn) {
        const std::string short_name = mangle_short(class_name, name);
        const std::string long_name = mangle_long(class_name, name, signature);
        for (void* handle : impl_->handles) {
            fn = ::dlsym(handle, short_name.c_str());
            if (!fn) fn = ::dlsym(handle, long_name.c_str());
            if (fn) break;
        }
    }
    if (!fn) return false;

    FfiApi& ffi = ffi_api();
    if (!ffi.ok) {
        if (error)
            *error = "libffi is unavailable; native method " + key + " cannot be called";
        return false;
    }
    const int flags = vm.method_access_flags(class_name, name, signature);
    const bool is_static = flags >= 0 && (flags & 0x0008) != 0;
    const auto params = param_types(signature);
    const std::string ret = sig_return_type(signature);

    // Marshal storage (must outlive the call).
    std::vector<int> int_storage;
    std::vector<long long> long_storage;
    std::vector<float> float_storage;
    std::vector<double> double_storage;
    std::vector<void*> ptr_storage;
    std::vector<void*> argv;
    std::vector<FfiType*> atypes;
    // Reserve before taking element addresses into argv: growth would
    // reallocate and invalidate the pointers already stored there.
    const std::size_t cap = params.size() + 4u;
    int_storage.reserve(cap);
    long_storage.reserve(cap);
    float_storage.reserve(cap);
    double_storage.reserve(cap);
    ptr_storage.reserve(cap);
    argv.reserve(cap);
    atypes.reserve(cap);
    const auto push_int = [&](int v) {
        int_storage.push_back(v);
        argv.push_back(&int_storage.back());
        atypes.push_back(ffi.t_sint32);
    };
    const auto push_ptr = [&](void* v) {
        ptr_storage.push_back(v);
        argv.push_back(&ptr_storage.back());
        atypes.push_back(ffi.t_pointer);
    };
    push_ptr(impl_->env_cell);
    if (is_static) {
        push_ptr(encode_ref(vm.alloc_class_object(class_name)));
    } else {
        push_ptr(args.empty() ? nullptr : encode_ref(args[0].ref));
    }
    std::size_t ai = is_static ? 0u : 1u;
    for (const auto& p : params) {
        const VmValue v = ai < args.size() ? args[ai] : VmValue{};
        ++ai;
        if (p == "J") {
            long_storage.push_back(v.i64());
            argv.push_back(&long_storage.back());
            atypes.push_back(ffi.t_sint64);
        } else if (p == "F") {
            float_storage.push_back(v.f32());
            argv.push_back(&float_storage.back());
            atypes.push_back(ffi.t_float);
        } else if (p == "D") {
            double_storage.push_back(v.f64());
            argv.push_back(&double_storage.back());
            atypes.push_back(ffi.t_double);
        } else if (p == "Z" || p == "B" || p == "C" || p == "S" || p == "I") {
            push_int(v.i32());
        } else {
            push_ptr(encode_ref(v.ref));
        }
    }
    FfiType* rtype = ffi.t_void;
    if (ret == "J") rtype = ffi.t_sint64;
    else if (ret == "F") rtype = ffi.t_float;
    else if (ret == "D") rtype = ffi.t_double;
    else if (ret == "V") rtype = ffi.t_void;
    else if (ret.size() == 1u) rtype = ffi.t_sint32;
    else rtype = ffi.t_pointer;

    alignas(8) unsigned char cif_storage[512] = {};
    const int prep = ffi.prep_cif(cif_storage, ffi_default_abi(),
                                  static_cast<unsigned>(atypes.size()), rtype,
                                  atypes.data());
    if (prep != 0) {
        if (error) *error = "ffi_prep_cif failed for native method " + key;
        return false;
    }
    union {
        int i;
        long long j;
        float f;
        double d;
        void* p;
    } retval{};
    ffi.call(cif_storage, fn, &retval, argv.data());

    if (impl_->pending_exception >= 0) {
        const std::int32_t exc = impl_->pending_exception;
        impl_->pending_exception = -1;
        const VmValue msg = vm.get_field(exc, "message", "Ljava/lang/String;");
        throw VmThrow{exc, vm.class_of(exc), vm.string_value_of(msg.ref)};
    }
    vm.note_native_call();
    if (ret == "V") *out = VmValue{};
    else if (ret == "J") *out = VmValue::wide(retval.j);
    else if (ret == "F") *out = VmValue::floating(retval.f);
    else if (ret == "D") *out = VmValue::doubling(retval.d);
    else if (ret == "Z") *out = VmValue::integer(retval.i ? 1 : 0);
    else if (ret == "B") *out = VmValue::integer(static_cast<std::int8_t>(retval.i));
    else if (ret == "C") *out = VmValue::integer(static_cast<std::uint16_t>(retval.i));
    else if (ret == "S") *out = VmValue::integer(static_cast<std::int16_t>(retval.i));
    else if (ret == "I") *out = VmValue::integer(retval.i);
    else *out = VmValue::object(decode_ref(retval.p));
    return true;
}

}  // namespace finn::android
