// Java-language surface of the Android framework layer (see framework.hpp).
// Android-specific classes live in framework_android.cpp.

#include "android/framework_internal.hpp"

#include "android/microg_provider.hpp"

#include <sys/utsname.h>
#include <unistd.h>
#if defined(__linux__)
#include <sys/sysinfo.h>
#endif

#include <algorithm>
#include <cerrno>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <random>
#include <set>
#include <thread>

namespace finn::android {
namespace {

using State = AndroidFramework::State;

std::vector<std::uint32_t> decode_utf8(const std::string& s) {
    std::vector<std::uint32_t> out;
    std::size_t i = 0;
    while (i < s.size()) {
        const unsigned char c = static_cast<unsigned char>(s[i]);
        if (c < 0x80u) {
            out.push_back(c);
            ++i;
        } else if ((c & 0xe0u) == 0xc0u && i + 1u < s.size()) {
            out.push_back(((c & 0x1fu) << 6) |
                          (static_cast<unsigned char>(s[i + 1]) & 0x3fu));
            i += 2;
        } else if ((c & 0xf0u) == 0xe0u && i + 2u < s.size()) {
            out.push_back(((c & 0x0fu) << 12) |
                          ((static_cast<unsigned char>(s[i + 1]) & 0x3fu) << 6) |
                          (static_cast<unsigned char>(s[i + 2]) & 0x3fu));
            i += 3;
        } else if ((c & 0xf8u) == 0xf0u && i + 3u < s.size()) {
            out.push_back(((c & 0x07u) << 18) |
                          ((static_cast<unsigned char>(s[i + 1]) & 0x3fu) << 12) |
                          ((static_cast<unsigned char>(s[i + 2]) & 0x3fu) << 6) |
                          (static_cast<unsigned char>(s[i + 3]) & 0x3fu));
            i += 4;
        } else {
            out.push_back(c);
            ++i;
        }
    }
    return out;
}

void append_utf8(std::string* out, std::uint32_t cp) {
    if (cp < 0x80u) {
        out->push_back(static_cast<char>(cp));
    } else if (cp < 0x800u) {
        out->push_back(static_cast<char>(0xc0u | (cp >> 6)));
        out->push_back(static_cast<char>(0x80u | (cp & 0x3fu)));
    } else if (cp < 0x10000u) {
        out->push_back(static_cast<char>(0xe0u | (cp >> 12)));
        out->push_back(static_cast<char>(0x80u | ((cp >> 6) & 0x3fu)));
        out->push_back(static_cast<char>(0x80u | (cp & 0x3fu)));
    } else {
        out->push_back(static_cast<char>(0xf0u | (cp >> 18)));
        out->push_back(static_cast<char>(0x80u | ((cp >> 12) & 0x3fu)));
        out->push_back(static_cast<char>(0x80u | ((cp >> 6) & 0x3fu)));
        out->push_back(static_cast<char>(0x80u | (cp & 0x3fu)));
    }
}

bool is_throwable_class(const std::string& cls) {
    static const std::set<std::string> kSet = {
        "Ljava/lang/Throwable;", "Ljava/lang/Exception;", "Ljava/lang/Error;",
        "Ljava/lang/RuntimeException;", "Ljava/io/IOException;",
        "Ljava/lang/IllegalArgumentException;", "Ljava/lang/IllegalStateException;",
        "Ljava/lang/NullPointerException;", "Ljava/lang/ClassCastException;",
        "Ljava/lang/ArithmeticException;", "Ljava/lang/IndexOutOfBoundsException;",
        "Ljava/lang/ArrayIndexOutOfBoundsException;", "Ljava/lang/NumberFormatException;",
        "Ljava/lang/ClassNotFoundException;", "Ljava/lang/NoSuchMethodError;",
        "Ljava/lang/UnsatisfiedLinkError;", "Ljava/lang/LinkageError;",
        "Ljava/lang/UnsupportedOperationException;", "Ljava/lang/StackOverflowError;",
        "Ljava/lang/OutOfMemoryError;", "Ljava/io/FileNotFoundException;",
        "Ljava/util/NoSuchElementException;", "Ljava/util/ConcurrentModificationException;",
        "Ljava/lang/IllegalMonitorStateException;", "Ljava/lang/NegativeArraySizeException;",
        "Ljava/lang/InterruptedException;", "Ljava/lang/ReflectiveOperationException;",
        "Ljava/lang/NoSuchFieldException;", "Ljava/lang/InstantiationException;",
        "Ljava/lang/InvocationTargetException;", "Ljava/sql/SQLException;",
        "Ljava/security/GeneralSecurityException;"};
    if (kSet.count(cls) != 0u) return true;
    /* "Exception;" is 10 bytes. The old 11-byte window counted the trailing
       NUL, so the compare never matched and <init>/getMessage on an app
       exception dropped the message. The same window also hid short
       "*Error;" names. */
    const bool is_exception = cls.size() >= 10u &&
        cls.compare(cls.size() - 10u, 10u, "Exception;") == 0;
    const bool is_error = cls.size() >= 6u &&
        cls.compare(cls.size() - 6u, 6u, "Error;") == 0;
    return is_exception || is_error;
}

void seed_throwable_message(DexVm& vm, std::int32_t ref, const VmValue& arg0) {
    // <init>(String) and <init>(String, Throwable).
    if (arg0.ref >= 0 && vm.heap_get(arg0.ref) && vm.heap_get(arg0.ref)->is_string) {
        vm.set_field(ref, "message", arg0, "Ljava/lang/String;");
    }
}

std::int32_t box_primitive(DexVm& vm, const VmValue& v, const std::string& type) {
    std::string cls;
    if (type == "I" || type == "B" || type == "S" || type == "C") cls = "Ljava/lang/Integer;";
    else if (type == "J") cls = "Ljava/lang/Long;";
    else if (type == "Z") cls = "Ljava/lang/Boolean;";
    else if (type == "F") cls = "Ljava/lang/Float;";
    else if (type == "D") cls = "Ljava/lang/Double;";
    else return v.ref;
    if (type == "C") cls = "Ljava/lang/Character;";
    const std::int32_t ref = vm.alloc_object(cls);
    vm.ensure_framework_object(ref, "boxed");
    vm.set_field(ref, "value", v, type == "C" ? "C" : type);
    return ref;
}

VmValue unbox_value(DexVm& vm, const VmValue& v) {
    if (v.ref < 0) return v;
    const std::string cls = vm.class_of(v.ref);
    const VmHeapObject* obj = vm.heap_get(v.ref);
    if (!obj) return v;
    const auto get = [&](const char* fname, const char* type) {
        return vm.get_field(v.ref, fname, type);
    };
    if (cls == "Ljava/lang/Integer;") return VmValue::integer(get("value", "I").i32());
    if (cls == "Ljava/lang/Long;") return VmValue::wide(get("value", "J").i64());
    if (cls == "Ljava/lang/Boolean;") return VmValue::integer(get("value", "Z").lo);
    if (cls == "Ljava/lang/Float;") return VmValue::floating(get("value", "F").f32());
    if (cls == "Ljava/lang/Double;") return VmValue::doubling(get("value", "D").f64());
    if (cls == "Ljava/lang/Character;") return VmValue::integer(get("value", "C").i32());
    return v;
}

std::vector<std::string> candidate_descriptors(DexVm& vm, const VmValue& v) {
    if (v.ref >= 0) {
        const VmHeapObject* obj = vm.heap_get(v.ref);
        if (obj && obj->is_string) return {"Ljava/lang/String;"};
        return {vm.class_of(v.ref)};
    }
    return {"I", "J", "Z"};
}

}  // namespace

std::vector<std::uint32_t> utf8_codepoints(const std::string& s) {
    return decode_utf8(s);
}

std::string codepoints_to_utf8(const std::vector<std::uint32_t>& cps,
                               std::size_t begin, std::size_t count) {
    std::string out;
    for (std::size_t i = begin; i < cps.size() && count > 0u; ++i, --count)
        append_utf8(&out, cps[i]);
    return out;
}

std::int32_t java_string_hash(const std::string& s) {
    std::int32_t h = 0;
    for (const std::uint32_t cp : decode_utf8(s))
        h = static_cast<std::int32_t>(static_cast<std::uint32_t>(h) * 31u + cp);
    return h;
}

bool vm_values_equal(DexVm& vm, const VmValue& a, const VmValue& b) {
    if (a.ref >= 0 || b.ref >= 0) {
        const VmHeapObject* oa = a.ref >= 0 ? vm.heap_get(a.ref) : nullptr;
        const VmHeapObject* ob = b.ref >= 0 ? vm.heap_get(b.ref) : nullptr;
        if (oa && ob && oa->is_string && ob->is_string)
            return oa->string_value == ob->string_value;
        return a.ref == b.ref && a.ref >= 0;
    }
    return a.lo == b.lo && a.hi == b.hi;
}

// Synthesizes a StackTraceElement[] from the VM's real bytecode frames
// (innermost first, capped). Line numbers are not modelled (-1).
std::int32_t make_stack_trace(DexVm& vm) {
    const auto& frames = vm.call_stack();
    const std::size_t total = frames.size();
    const std::size_t count = total > 256u ? 256u : total;
    const std::int32_t arr =
        vm.alloc_array("Ljava/lang/StackTraceElement;", count);
    for (std::size_t i = 0; i < count; ++i) {
        const auto& [cls, meth] = frames[total - 1u - i];
        const std::int32_t el = vm.alloc_object("Ljava/lang/StackTraceElement;");
        vm.set_field(el, "className",
                     VmValue::object(vm.alloc_string(dotted_name(cls))),
                     "Ljava/lang/String;");
        vm.set_field(el, "methodName", VmValue::object(vm.alloc_string(meth)),
                     "Ljava/lang/String;");
        vm.set_field(el, "fileName", VmValue::null_object(), "Ljava/lang/String;");
        vm.set_field(el, "lineNumber", VmValue::integer(-1), "I");
        if (VmHeapObject* a = vm.heap_get(arr)) a->elems[i] = VmValue::object(el);
    }
    return arr;
}

std::string vm_value_identity(DexVm& vm, const VmValue& v) {
    if (v.ref >= 0) {
        const VmHeapObject* obj = vm.heap_get(v.ref);
        if (obj && obj->is_string) return "s:" + obj->string_value;
        return "r:" + std::to_string(v.ref);
    }
    return "n:" + std::to_string(v.i64());
}

std::string vm_value_to_string(DexVm& vm, const VmValue& v) {
    if (v.ref < 0) return v.lo == 0u && v.hi == 0u ? std::string("0") : std::to_string(v.i64());
    const VmHeapObject* obj = vm.heap_get(v.ref);
    if (obj && obj->is_string) return obj->string_value;
    // Boxed primitives stringify as their wrapped value.
    if (obj) {
        const std::string& cls = obj->class_name;
        const auto value_field = obj->fields.find("value");
        if (value_field != obj->fields.end()) {
            const VmValue& inner = value_field->second;
            if (cls == "Ljava/lang/Integer;") return std::to_string(inner.i32());
            if (cls == "Ljava/lang/Long;") return std::to_string(inner.i64());
            if (cls == "Ljava/lang/Boolean;") return inner.lo != 0u ? "true" : "false";
            if (cls == "Ljava/lang/Float;") return std::to_string(inner.f32());
            if (cls == "Ljava/lang/Double;") return std::to_string(inner.f64());
            if (cls == "Ljava/lang/Character;") {
                std::string s;
                const auto cps = std::vector<std::uint32_t>{
                    static_cast<std::uint32_t>(static_cast<std::uint16_t>(inner.lo))};
                return codepoints_to_utf8(cps, 0, 1);
            }
        }
    }
    if (const VmFrameworkObject* fo = vm.framework_get(v.ref)) {
        if (fo->kind == "string-builder" || fo->kind == "string-buffer") return fo->text;
        if (fo->kind == "file") return fo->text;
        if (fo->kind == "uri") return fo->text;
    }
    return vm.class_of(v.ref) + "@" + std::to_string(v.ref);
}

AndroidFramework::AndroidFramework(FrameworkHost host) {
    state_ = new State();
    state_->host = std::move(host);
}

AndroidFramework::~AndroidFramework() { delete state_; }

AndroidFramework::State& AndroidFramework::state_ref() { return *state_; }

bool AndroidFramework::is_framework_class(std::string_view descriptor) {
    return descriptor.rfind("Ljava/", 0) == 0 || descriptor.rfind("Landroid/", 0) == 0 ||
           descriptor.rfind("Landroidx/", 0) == 0 || descriptor.rfind("Ljavax/", 0) == 0 ||
           descriptor.rfind("Lorg/json", 0) == 0 || descriptor.rfind("Lorg/w3c", 0) == 0 ||
           descriptor.rfind("Lorg/xmlpull", 0) == 0 ||
           descriptor.rfind("Ldalvik/system/", 0) == 0 ||
           descriptor.rfind("Llibcore/", 0) == 0;
}

void AndroidFramework::seed_statics(DexVm& vm) {
    State& st = *state_;
    const std::string& abi = st.host.host_abi;
    const auto str_field = [&](const std::string& cls, const std::string& name,
                               const std::string& value) {
        vm.seed_static(cls, name, VmValue::object(vm.alloc_string(value)),
                       "Ljava/lang/String;");
    };
    str_field("Landroid/os/Build;", "MANUFACTURER", "FinnOS");
    str_field("Landroid/os/Build;", "BRAND", "FinnOS");
    str_field("Landroid/os/Build;", "MODEL", "FinnOS Desktop");
    str_field("Landroid/os/Build;", "DEVICE", "finnos");
    str_field("Landroid/os/Build;", "PRODUCT", "finnos");
    str_field("Landroid/os/Build;", "BOARD", "finnos");
    str_field("Landroid/os/Build;", "HARDWARE", abi.empty() ? "unknown" : abi);
    str_field("Landroid/os/Build;", "CPU_ABI", abi);
    str_field("Landroid/os/Build;", "CPU_ABI2", "");
    str_field("Landroid/os/Build;", "FINGERPRINT", "FinnOS/finnos/finnos:17/API37/release-keys");
    str_field("Landroid/os/Build;", "DISPLAY", "finnos-17");
    str_field("Landroid/os/Build;", "HOST", "finnos");
    str_field("Landroid/os/Build;", "ID", "API37");
    str_field("Landroid/os/Build;", "TYPE", "release");
    str_field("Landroid/os/Build;", "TAGS", "release-keys");
    str_field("Landroid/os/Build;", "USER", "finnos");
    str_field("Landroid/os/Build;", "BOOTLOADER", "unknown");
    str_field("Landroid/os/Build;", "SERIAL", "unknown");
    vm.seed_static("Landroid/os/Build;", "TIME",
                   VmValue::wide(std::chrono::duration_cast<std::chrono::milliseconds>(
                                     std::chrono::system_clock::now().time_since_epoch())
                                     .count()),
                   "J");
    const std::int32_t abi_ref = vm.alloc_array("Ljava/lang/String;", 1);
    if (VmHeapObject* arr = vm.heap_get(abi_ref))
        arr->elems[0] = VmValue::object(vm.alloc_string(abi));
    vm.seed_static("Landroid/os/Build;", "SUPPORTED_ABIS",
                   VmValue::object(abi_ref), "[Ljava/lang/String;");
    const bool is64 = abi.find("64") != std::string::npos;
    const std::int32_t abi64_ref = vm.alloc_array("Ljava/lang/String;", is64 ? 1u : 0u);
    if (VmHeapObject* arr = vm.heap_get(abi64_ref); arr && is64)
        arr->elems[0] = VmValue::object(vm.alloc_string(abi));
    vm.seed_static("Landroid/os/Build;", "SUPPORTED_64_BIT_ABIS",
                   VmValue::object(abi64_ref), "[Ljava/lang/String;");
    const std::int32_t abi32_ref = vm.alloc_array("Ljava/lang/String;", is64 ? 0u : 1u);
    if (VmHeapObject* arr = vm.heap_get(abi32_ref); arr && !is64)
        arr->elems[0] = VmValue::object(vm.alloc_string(abi));
    vm.seed_static("Landroid/os/Build;", "SUPPORTED_32_BIT_ABIS",
                   VmValue::object(abi32_ref), "[Ljava/lang/String;");

    str_field("Landroid/os/Build$VERSION;", "INCREMENTAL", "finnos");
    str_field("Landroid/os/Build$VERSION;", "RELEASE", "17");
    str_field("Landroid/os/Build$VERSION;", "SDK", "37");
    str_field("Landroid/os/Build$VERSION;", "CODENAME", "REL");
    str_field("Landroid/os/Build$VERSION;", "SECURITY_PATCH", "");
    str_field("Landroid/os/Build$VERSION;", "BASE_OS", "");
    vm.seed_static("Landroid/os/Build$VERSION;", "SDK_INT", VmValue::integer(37), "I");
    vm.seed_static("Landroid/os/Build$VERSION;", "PREVIEW_SDK_INT",
                   VmValue::integer(0), "I");

    // System.out / System.err print streams (real stdout/stderr sinks).
    const std::int32_t out_ref =
        vm.new_framework_object("Ljava/io/PrintStream;", "print-stream");
    if (VmFrameworkObject* fo = vm.framework_get(out_ref)) fo->text = "stdout";
    vm.seed_static("Ljava/lang/System;", "out", VmValue::object(out_ref),
                   "Ljava/io/PrintStream;");
    const std::int32_t err_ref =
        vm.new_framework_object("Ljava/io/PrintStream;", "print-stream");
    if (VmFrameworkObject* fo = vm.framework_get(err_ref)) fo->text = "stderr";
    vm.seed_static("Ljava/lang/System;", "err", VmValue::object(err_ref),
                   "Ljava/io/PrintStream;");

    // Wrapper constants bytecode reads via sget (Boolean.TRUE/FALSE are
    // dereferenced by Kotlin reflection caches during class initialization).
    const std::int32_t true_ref = box_primitive(vm, VmValue::integer(1), "Z");
    vm.seed_static("Ljava/lang/Boolean;", "TRUE", VmValue::object(true_ref),
                   "Ljava/lang/Boolean;");
    const std::int32_t false_ref = box_primitive(vm, VmValue::integer(0), "Z");
    vm.seed_static("Ljava/lang/Boolean;", "FALSE", VmValue::object(false_ref),
                   "Ljava/lang/Boolean;");
    vm.seed_static("Ljava/lang/Integer;", "MIN_VALUE",
                   VmValue::integer(std::numeric_limits<std::int32_t>::min()), "I");
    vm.seed_static("Ljava/lang/Integer;", "MAX_VALUE",
                   VmValue::integer(std::numeric_limits<std::int32_t>::max()), "I");
    vm.seed_static("Ljava/lang/Integer;", "SIZE", VmValue::integer(32), "I");
    vm.seed_static("Ljava/lang/Integer;", "BYTES", VmValue::integer(4), "I");
    vm.seed_static("Ljava/lang/Long;", "MIN_VALUE",
                   VmValue::wide(std::numeric_limits<std::int64_t>::min()), "J");
    vm.seed_static("Ljava/lang/Long;", "MAX_VALUE",
                   VmValue::wide(std::numeric_limits<std::int64_t>::max()), "J");
    vm.seed_static("Ljava/lang/Long;", "SIZE", VmValue::integer(64), "I");
    vm.seed_static("Ljava/lang/Long;", "BYTES", VmValue::integer(8), "I");
    vm.seed_static("Ljava/lang/Short;", "SIZE", VmValue::integer(16), "I");
    vm.seed_static("Ljava/lang/Short;", "BYTES", VmValue::integer(2), "I");
    vm.seed_static("Ljava/lang/Byte;", "SIZE", VmValue::integer(8), "I");
    vm.seed_static("Ljava/lang/Byte;", "BYTES", VmValue::integer(1), "I");
    vm.seed_static("Ljava/lang/Character;", "SIZE", VmValue::integer(16), "I");
    vm.seed_static("Ljava/lang/Character;", "BYTES", VmValue::integer(2), "I");
    const auto type_field = [&](const std::string& cls, const std::string& prim) {
        vm.seed_static(cls, "TYPE",
                       VmValue::object(vm.alloc_class_object(prim)),
                       "Ljava/lang/Class;");
    };
    type_field("Ljava/lang/Integer;", "I");
    type_field("Ljava/lang/Long;", "J");
    type_field("Ljava/lang/Boolean;", "Z");
    type_field("Ljava/lang/Character;", "C");
    type_field("Ljava/lang/Float;", "F");
    type_field("Ljava/lang/Double;", "D");
    type_field("Ljava/lang/Short;", "S");
    type_field("Ljava/lang/Byte;", "B");
    type_field("Ljava/lang/Void;", "V");

    // TimeUnit enum constants (read via sget by coroutine schedulers).
    {
        const std::pair<const char*, std::int64_t> units[] = {
            {"NANOSECONDS", 1},
            {"MICROSECONDS", 1000},
            {"MILLISECONDS", 1000000},
            {"SECONDS", 1000000000},
            {"MINUTES", 60000000000LL},
            {"HOURS", 3600000000000LL},
            {"DAYS", 86400000000000LL},
        };
        int ordinal = 0;
        for (const auto& [uname, mult] : units) {
            const std::int32_t ref =
                vm.alloc_object("Ljava/util/concurrent/TimeUnit;");
            vm.set_field(ref, "name", VmValue::object(vm.alloc_string(uname)),
                         "Ljava/lang/String;");
            vm.set_field(ref, "ordinal", VmValue::integer(ordinal), "I");
            vm.set_field(ref, "multiplier", VmValue::wide(mult), "J");
            vm.seed_static("Ljava/util/concurrent/TimeUnit;", uname,
                           VmValue::object(ref),
                           "Ljava/util/concurrent/TimeUnit;");
            ++ordinal;
        }
    }

    // java.util.Collections empty singletons (read via sget by libraries).
    {
        const std::int32_t empty_list = vm.new_framework_object(
            "Ljava/util/Collections$EmptyList;", "array-list");
        vm.seed_static("Ljava/util/Collections;", "EMPTY_LIST",
                       VmValue::object(empty_list), "Ljava/util/List;");
        const std::int32_t empty_map = vm.new_framework_object(
            "Ljava/util/Collections$EmptyMap;", "hash-map");
        vm.seed_static("Ljava/util/Collections;", "EMPTY_MAP",
                       VmValue::object(empty_map), "Ljava/util/Map;");
        const std::int32_t empty_set = vm.new_framework_object(
            "Ljava/util/Collections$EmptySet;", "hash-set");
        vm.seed_static("Ljava/util/Collections;", "EMPTY_SET",
                       VmValue::object(empty_set), "Ljava/util/Set;");
    }
}

namespace {

bool handle_string_value(const std::string& value, DexVm& vm, const std::string& name,
                         const std::string& signature,
                         const std::vector<VmValue>& args, VmValue* out) {
    const auto cps = decode_utf8(value);
    if (name == "length") { ret_int(out, static_cast<std::int32_t>(cps.size())); return true; }
    if (name == "isEmpty") { ret_bool(out, value.empty()); return true; }
    if (name == "charAt") {
        const std::int32_t i = arg_int(args, 1);
        if (i < 0 || static_cast<std::size_t>(i) >= cps.size())
            vm.throw_exception("Ljava/lang/StringIndexOutOfBoundsException;",
                               "index " + std::to_string(i));
        ret_int(out, static_cast<std::int32_t>(cps[static_cast<std::size_t>(i)]));
        return true;
    }
    if (name == "substring") {
        std::size_t begin = 0;
        std::size_t end = cps.size();
        if (signature.find(",") != std::string::npos || signature == "(II)Ljava/lang/String;") {
            begin = static_cast<std::size_t>(std::max(0, arg_int(args, 1)));
            end = static_cast<std::size_t>(std::max(0, arg_int(args, 2)));
        } else {
            begin = static_cast<std::size_t>(std::max(0, arg_int(args, 1)));
        }
        if (begin > cps.size() || end > cps.size() || begin > end)
            vm.throw_exception("Ljava/lang/StringIndexOutOfBoundsException;",
                               "begin " + std::to_string(begin) + " end " +
                                   std::to_string(end) + " length " +
                                   std::to_string(cps.size()));
        ret_string(vm, out, codepoints_to_utf8(cps, begin, end - begin));
        return true;
    }
    if (name == "equals") {
        ret_bool(out, value == arg_string(vm, args, 1) && args.size() > 1u &&
                          args[1].ref >= 0);
        return true;
    }
    if (name == "equalsIgnoreCase") {
        std::string other = arg_string(vm, args, 1);
        auto lower = [](std::string s) {
            for (char& c : s)
                if (c >= 'A' && c <= 'Z') c = static_cast<char>(c - 'A' + 'a');
            return s;
        };
        ret_bool(out, lower(value) == lower(other));
        return true;
    }
    if (name == "hashCode") { ret_int(out, java_string_hash(value)); return true; }
    if (name == "toString") { ret_ref(out, args[0].ref); return true; }
    if (name == "contains") {
        ret_bool(out, value.find(arg_string(vm, args, 1)) != std::string::npos);
        return true;
    }
    if (name == "startsWith") {
        const std::string prefix = arg_string(vm, args, 1);
        std::size_t from = signature == "(Ljava/lang/String;I)Z"
                               ? static_cast<std::size_t>(arg_int(args, 2))
                               : 0u;
        ret_bool(out, from <= value.size() &&
                          value.compare(from, prefix.size(), prefix) == 0);
        return true;
    }
    if (name == "endsWith") {
        const std::string suffix = arg_string(vm, args, 1);
        ret_bool(out, value.size() >= suffix.size() &&
                          value.compare(value.size() - suffix.size(), suffix.size(),
                                        suffix) == 0);
        return true;
    }
    if (name == "indexOf") {
        std::size_t from = 0;
        if (signature.rfind("(I", 0) == 0) {
            const std::int32_t ch = arg_int(args, 1);
            if (signature == "(II)I") from = static_cast<std::size_t>(arg_int(args, 2));
            for (std::size_t i = from; i < cps.size(); ++i)
                if (static_cast<std::int32_t>(cps[i]) == ch) {
                    ret_int(out, static_cast<std::int32_t>(i));
                    return true;
                }
            ret_int(out, -1);
            return true;
        }
        const std::string needle = arg_string(vm, args, 1);
        if (args.size() > 2u)
            from = static_cast<std::size_t>(std::max(0, arg_int(args, 2)));
        const std::size_t at = value.find(needle, from);
        if (at == std::string::npos) { ret_int(out, -1); return true; }
        ret_int(out, static_cast<std::int32_t>(decode_utf8(value.substr(0, at)).size()));
        return true;
    }
    if (name == "lastIndexOf") {
        const std::string needle = arg_string(vm, args, 1);
        const std::size_t at = value.rfind(needle);
        if (at == std::string::npos) { ret_int(out, -1); return true; }
        ret_int(out, static_cast<std::int32_t>(decode_utf8(value.substr(0, at)).size()));
        return true;
    }
    if (name == "trim") {
        std::size_t begin = 0;
        while (begin < value.size() && value[begin] <= ' ') ++begin;
        std::size_t end = value.size();
        while (end > begin && value[end - 1u] <= ' ') --end;
        ret_string(vm, out, value.substr(begin, end - begin));
        return true;
    }
    if (name == "toUpperCase" || name == "toLowerCase") {
        std::string s = value;
        for (char& c : s) {
            if (name == "toUpperCase" && c >= 'a' && c <= 'z') c = static_cast<char>(c - 'a' + 'A');
            if (name == "toLowerCase" && c >= 'A' && c <= 'Z') c = static_cast<char>(c - 'A' + 'a');
        }
        ret_string(vm, out, s);
        return true;
    }
    if (name == "concat") {
        ret_string(vm, out, value + arg_string(vm, args, 1));
        return true;
    }
    if (name == "replace") {
        if (signature == "(CC)Ljava/lang/String;") {
            std::string s = codepoints_to_utf8(cps, 0, cps.size());
            std::string from_s = codepoints_to_utf8({static_cast<std::uint32_t>(arg_int(args, 1))}, 0, 1);
            std::string to_s = codepoints_to_utf8({static_cast<std::uint32_t>(arg_int(args, 2))}, 0, 1);
            std::size_t at = 0;
            while ((at = s.find(from_s, at)) != std::string::npos) {
                s.replace(at, from_s.size(), to_s);
                at += to_s.size();
            }
            ret_string(vm, out, s);
            return true;
        }
        std::string s = value;
        const std::string from = arg_string(vm, args, 1);
        const std::string to = arg_string(vm, args, 2);
        std::size_t at = 0;
        while ((at = s.find(from, at)) != std::string::npos) {
            s.replace(at, from.size(), to);
            at += to.size();
            if (from.empty()) break;
        }
        ret_string(vm, out, s);
        return true;
    }
    if (name == "getBytes") {
        const std::int32_t ref = vm.alloc_array("B", value.size());
        if (VmHeapObject* arr = vm.heap_get(ref))
            for (std::size_t i = 0; i < value.size(); ++i)
                arr->elems[i] = VmValue::integer(
                    static_cast<std::int8_t>(value[i]));
        ret_ref(out, ref);
        return true;
    }
    if (name == "split") {
        const std::string sep = arg_string(vm, args, 1);
        std::vector<std::string> parts;
        if (sep.empty()) {
            for (const auto cpv : cps)
                parts.push_back(codepoints_to_utf8({cpv}, 0, 1));
        } else {
            std::size_t at = 0;
            std::size_t pos = 0;
            while ((pos = value.find(sep, at)) != std::string::npos) {
                parts.push_back(value.substr(at, pos - at));
                at = pos + sep.size();
            }
            parts.push_back(value.substr(at));
            while (!parts.empty() && parts.back().empty() && parts.size() > 1u)
                parts.pop_back();
        }
        const std::int32_t ref =
            vm.alloc_array("Ljava/lang/String;", parts.size());
        if (VmHeapObject* arr = vm.heap_get(ref))
            for (std::size_t i = 0; i < parts.size(); ++i)
                arr->elems[i] = VmValue::object(vm.alloc_string(parts[i]));
        ret_ref(out, ref);
        return true;
    }
    if (name == "compareTo") {
        const std::string other = arg_string(vm, args, 1);
        ret_int(out, value < other ? -1 : (value > other ? 1 : 0));
        return true;
    }
    if (name == "compareToIgnoreCase") {
        std::string a = value, b = arg_string(vm, args, 1);
        for (char& c : a) if (c >= 'A' && c <= 'Z') c = static_cast<char>(c - 'A' + 'a');
        for (char& c : b) if (c >= 'A' && c <= 'Z') c = static_cast<char>(c - 'A' + 'a');
        ret_int(out, a < b ? -1 : (a > b ? 1 : 0));
        return true;
    }
    return false;
}

std::int32_t make_arraylist(DexVm& vm) {
    const std::int32_t ref = vm.new_framework_object("Ljava/util/ArrayList;", "array-list");
    return ref;
}

bool handle_java_surface_impl(State& st, DexVm& vm, const std::string& cls,
                              const std::string& name, const std::string& sig,
                              const std::vector<VmValue>& args, VmValue* out,
                              std::string* error) {
    (void)st;
    (void)error;
    const std::int32_t receiver = args.empty() ? -1 : args[0].ref;

    // ---- java/lang/Enum (and enum subclasses: compareTo/name refs are
    // often declared on the subclass by Kotlin compilers) ----
    const bool is_enum_class = [&]() {
        std::string cur = cls;
        for (int hops = 0; hops < 16 && !cur.empty(); ++hops) {
            if (cur == "Ljava/lang/Enum;") return true;
            cur = vm.superclass_descriptor(cur);
        }
        return false;
    }();
    if (is_enum_class) {
        if (name == "<init>") {
            if (receiver >= 0) {
                ensure_kind(vm, receiver, "enum");
                if (args.size() > 1u)
                    vm.set_field(receiver, "name", args[1], "Ljava/lang/String;");
                if (args.size() > 2u)
                    vm.set_field(receiver, "ordinal", args[2], "I");
            }
            ret_void(out);
            return true;
        }
        if (name == "name") {
            const VmValue n = vm.get_field(receiver, "name", "Ljava/lang/String;");
            ret_ref(out, n.ref >= 0 ? n.ref : vm.alloc_string(""));
            return true;
        }
        if (name == "ordinal") {
            ret_int(out, vm.get_field(receiver, "ordinal", "I").i32());
            return true;
        }
        if (name == "compareTo") {
            const std::int32_t mine = vm.get_field(receiver, "ordinal", "I").i32();
            const std::int32_t theirs =
                vm.get_field(arg_ref(args, 1), "ordinal", "I").i32();
            ret_int(out, mine - theirs);
            return true;
        }
        if (name == "toString") {
            const VmValue n = vm.get_field(receiver, "name", "Ljava/lang/String;");
            ret_ref(out, n.ref >= 0 ? n.ref : vm.alloc_string(vm_value_to_string(vm, args[0])));
            return true;
        }
        if (name == "equals") {
            ret_bool(out, receiver == arg_ref(args, 1));
            return true;
        }
        if (name == "hashCode") {
            ret_int(out, receiver + 1);
            return true;
        }
        if (name == "getDeclaringClass") {
            ret_ref(out, vm.alloc_class_object(vm.superclass_descriptor(vm.class_of(receiver))));
            return true;
        }
        return false;
    }

    // ---- java/util/concurrent/TimeUnit ----
    if (cls == "Ljava/util/concurrent/TimeUnit;") {
        const auto multiplier_of = [&](std::int32_t ref) -> std::int64_t {
            return vm.get_field(ref, "multiplier", "J").i64();
        };
        const auto convert_val = [&](std::int64_t x, std::int64_t from_mult,
                                     std::int64_t to_mult) -> std::int64_t {
            // Result is x * from_mult / to_mult, saturated.
            if (from_mult == to_mult) return x;
            if (to_mult > from_mult) return x / (to_mult / from_mult);
            const std::int64_t r = from_mult / to_mult;
            if (x > 0 && x > std::numeric_limits<std::int64_t>::max() / r)
                return std::numeric_limits<std::int64_t>::max();
            if (x < 0 && x < std::numeric_limits<std::int64_t>::min() / r)
                return std::numeric_limits<std::int64_t>::min();
            return x * r;
        };
        if (name == "name") {
            const VmValue n = vm.get_field(receiver, "name", "Ljava/lang/String;");
            ret_ref(out, n.ref >= 0 ? n.ref : vm.alloc_string(""));
            return true;
        }
        if (name == "ordinal") {
            ret_int(out, vm.get_field(receiver, "ordinal", "I").i32());
            return true;
        }
        if (name == "toString") {
            std::string n = vm.string_value_of(
                vm.get_field(receiver, "name", "Ljava/lang/String;").ref);
            for (char& c : n)
                if (c >= 'A' && c <= 'Z') c = static_cast<char>(c - 'A' + 'a');
            ret_string(vm, out, n);
            return true;
        }
        if (name == "compareTo") {
            const std::int32_t mine = vm.get_field(receiver, "ordinal", "I").i32();
            const std::int32_t theirs =
                vm.get_field(arg_ref(args, 1), "ordinal", "I").i32();
            ret_int(out, mine < theirs ? -1 : (mine > theirs ? 1 : 0));
            return true;
        }
        if (name == "values") {
            const std::int32_t arr =
                vm.alloc_array("Ljava/util/concurrent/TimeUnit;", 7);
            const char* names[] = {"NANOSECONDS", "MICROSECONDS", "MILLISECONDS",
                                   "SECONDS",    "MINUTES",     "HOURS",
                                   "DAYS"};
            if (VmHeapObject* a = vm.heap_get(arr)) {
                for (int i = 0; i < 7; ++i)
                    a->elems[static_cast<std::size_t>(i)] = vm.get_static(
                        "Ljava/util/concurrent/TimeUnit;", names[i],
                        "Ljava/util/concurrent/TimeUnit;");
            }
            ret_ref(out, arr);
            return true;
        }
        if (name == "toNanos" || name == "toMicros" || name == "toMillis" ||
            name == "toSeconds" || name == "toMinutes" || name == "toHours" ||
            name == "toDays") {
            const std::int64_t target =
                name == "toNanos" ? 1
                : name == "toMicros" ? 1000
                : name == "toMillis" ? 1000000
                : name == "toSeconds" ? 1000000000LL
                : name == "toMinutes" ? 60000000000LL
                : name == "toHours" ? 3600000000000LL
                                     : 86400000000000LL;
            ret_long(out, convert_val(arg_long(args, 1), multiplier_of(receiver),
                                      target));
            return true;
        }
        if (name == "convert") {
            const std::int64_t from_mult = multiplier_of(arg_ref(args, 2));
            ret_long(out, convert_val(arg_long(args, 1), from_mult,
                                      multiplier_of(receiver)));
            return true;
        }
        return false;
    }

    // ---- java/lang/Object ----
    if (cls == "Ljava/lang/Object;") {
        if (name == "<init>") { ret_void(out); return true; }
        if (name == "toString") {
            if (receiver >= 0 && vm.heap_get(receiver) && vm.heap_get(receiver)->is_string) {
                ret_ref(out, receiver);
                return true;
            }
            ret_string(vm, out, vm_value_to_string(vm, args[0]));
            return true;
        }
        if (name == "equals") {
            ret_bool(out, vm_values_equal(vm, args[0], arg_ref(args, 1) >= 0
                                                        ? VmValue::object(arg_ref(args, 1))
                                                        : VmValue::null_object()));
            return true;
        }
        if (name == "hashCode") {
            if (receiver >= 0 && vm.heap_get(receiver) && vm.heap_get(receiver)->is_string) {
                ret_int(out, java_string_hash(vm.string_value_of(receiver)));
                return true;
            }
            ret_int(out, receiver + 1);
            return true;
        }
        if (name == "getClass") {
            ret_ref(out, vm.alloc_class_object(vm.class_of(receiver)));
            return true;
        }
        if (name == "clone") {
            std::int32_t ref = -1;
            if (const VmHeapObject* src = vm.heap_get(receiver);
                src && src->is_array) {
                // Array clone must stay an array of the same type (enum
                // values() casts the clone back to the array type).
                ref = vm.alloc_array(src->elem_type, src->elems.size());
                if (VmHeapObject* dst = vm.heap_get(ref))
                    dst->elems = src->elems;
                ret_ref(out, ref);
                return true;
            }
            ref = vm.alloc_object(vm.class_of(receiver));
            if (VmHeapObject* src = vm.heap_get(receiver)) {
                if (VmHeapObject* dst = vm.heap_get(ref)) {
                    dst->fields = src->fields;
                    dst->is_string = src->is_string;
                    dst->string_value = src->string_value;
                }
            }
            if (vm.framework_get(receiver)) {
                *vm.framework_get(ref) = *vm.framework_get(receiver);
                vm.framework_get(ref)->ref = ref;
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "wait" || name == "notify" || name == "notifyAll") {
            ret_void(out);  // single-threaded bridge: nothing to wait for
            return true;
        }
        return false;
    }

    // ---- StackTraceElement ----
    if (cls == "Ljava/lang/StackTraceElement;") {
        if (name == "<init>") {
            if (receiver >= 0 && args.size() > 4u) {
                vm.set_field(receiver, "className", args[1], "Ljava/lang/String;");
                vm.set_field(receiver, "methodName", args[2], "Ljava/lang/String;");
                vm.set_field(receiver, "fileName", args[3], "Ljava/lang/String;");
                vm.set_field(receiver, "lineNumber", args[4], "I");
            }
            ret_void(out);
            return true;
        }
        if (name == "getClassName") {
            ret_ref(out, vm.get_field(receiver, "className", "Ljava/lang/String;").ref);
            return true;
        }
        if (name == "getMethodName") {
            ret_ref(out, vm.get_field(receiver, "methodName", "Ljava/lang/String;").ref);
            return true;
        }
        if (name == "getFileName") {
            ret_ref(out, vm.get_field(receiver, "fileName", "Ljava/lang/String;").ref);
            return true;
        }
        if (name == "getLineNumber") {
            ret_int(out, vm.get_field(receiver, "lineNumber", "I").i32());
            return true;
        }
        if (name == "isNativeMethod") {
            ret_bool(out, vm.get_field(receiver, "lineNumber", "I").i32() == -2);
            return true;
        }
        return false;
    }

    // ---- Throwable family ----
    if (is_throwable_class(cls)) {
        if (name == "<init>") {
            if (receiver >= 0) {
                seed_throwable_message(vm, receiver, args.size() > 1u ? args[1] : VmValue{});
                if (args.size() > 2u && args[2].ref >= 0)
                    vm.set_field(receiver, "cause", args[2], "Ljava/lang/Throwable;");
            }
            ret_void(out);
            return true;
        }
        if (name == "getMessage") {
            const VmValue msg = vm.get_field(receiver, "message", "Ljava/lang/String;");
            if (msg.ref >= 0) ret_ref(out, msg.ref);
            else ret_null(out);
            return true;
        }
        if (name == "getCause") {
            const VmValue cause = vm.get_field(receiver, "cause", "Ljava/lang/Throwable;");
            ret_ref(out, cause.ref);
            return true;
        }
        if (name == "toString") {
            const VmValue msg = vm.get_field(receiver, "message", "Ljava/lang/String;");
            const std::string m = vm.string_value_of(msg.ref);
            ret_string(vm, out, simple_name(cls) + (m.empty() ? "" : (": " + m)));
            return true;
        }
        if (name == "fillInStackTrace") { ret_ref(out, receiver); return true; }
        if (name == "getStackTrace") {
            ret_ref(out, make_stack_trace(vm));
            return true;
        }
        if (name == "setStackTrace") { ret_void(out); return true; }
        if (name == "printStackTrace") {
            const VmValue msg = vm.get_field(receiver, "message", "Ljava/lang/String;");
            vm.log_line("stack trace: " + cls + ": " + vm.string_value_of(msg.ref));
            ret_void(out);
            return true;
        }
        return false;
    }

    // ---- java/lang/String ----
    if (cls == "Ljava/lang/String;") {
        if (name == "<init>") {
            if (receiver >= 0) {
                std::string value;
                if (args.size() > 1u) {
                    const VmHeapObject* a0 = vm.heap_get(args[1].ref);
                    if (a0 && a0->is_string) value = a0->string_value;
                    else if (a0 && a0->is_array) {
                        for (const auto& e : a0->elems) {
                            const char c = static_cast<char>(e.lo);
                            value.push_back(c);
                        }
                    } else if (sig.find("[C") != std::string::npos ||
                               sig.find("[B") != std::string::npos) {
                        // char[]/byte[] constructor covered above via array
                    }
                }
                if (VmHeapObject* obj = vm.heap_get(receiver)) {
                    obj->is_string = true;
                    obj->string_value = value;
                }
            }
            ret_void(out);
            return true;
        }
        if (name == "valueOf") {
            if (sig == "(Ljava/lang/Object;)Ljava/lang/String;") {
                if (args.size() < 2u || args[1].ref < 0) {
                    ret_string(vm, out, "null");
                    return true;
                }
                ret_string(vm, out, vm_value_to_string(vm, args[1]));
                return true;
            }
            if (sig == "([C)Ljava/lang/String;" || sig == "([CII)Ljava/lang/String;") {
                const VmHeapObject* arr = vm.heap_get(args[1].ref);
                std::string s;
                if (arr)
                    for (const auto& e : arr->elems)
                        append_utf8(&s, static_cast<std::uint32_t>(
                                            static_cast<std::uint16_t>(e.lo)));
                ret_string(vm, out, s);
                return true;
            }
            if (args.size() > 1u) {
                if (sig.find("(Z)") != std::string::npos)
                    ret_string(vm, out, args[1].lo != 0u ? "true" : "false");
                else if (sig.find("(J)") != std::string::npos)
                    ret_string(vm, out, std::to_string(args[1].i64()));
                else if (sig.find("(F)") != std::string::npos)
                    ret_string(vm, out, std::to_string(args[1].f32()));
                else if (sig.find("(D)") != std::string::npos)
                    ret_string(vm, out, std::to_string(args[1].f64()));
                else if (sig.find("(C)") != std::string::npos) {
                    std::string s;
                    append_utf8(&s, static_cast<std::uint32_t>(
                                        static_cast<std::uint16_t>(args[1].lo)));
                    ret_string(vm, out, s);
                } else
                    ret_string(vm, out, std::to_string(args[1].i32()));
                return true;
            }
            return false;
        }
        if (name == "format") {
            // Minimal %s/%d substitution over the string form of varargs.
            std::string fmt = arg_string(vm, args, 1);
            const VmHeapObject* arr =
                args.size() > 2u ? vm.heap_get(args[2].ref) : nullptr;
            std::size_t ai = 0;
            std::string result;
            for (std::size_t i = 0; i < fmt.size(); ++i) {
                if (fmt[i] == '%' && i + 1u < fmt.size() && fmt[i + 1u] != '%') {
                    ++i;
                    VmValue v;
                    if (arr && ai < arr->elems.size()) v = arr->elems[ai++];
                    result += vm_value_to_string(vm, v);
                } else {
                    result.push_back(fmt[i]);
                }
            }
            ret_string(vm, out, result);
            return true;
        }
        if (receiver >= 0 && vm.heap_get(receiver) && vm.heap_get(receiver)->is_string) {
            if (handle_string_value(vm.string_value_of(receiver), vm, name, sig, args, out))
                return true;
        }
        // static helpers used through the class even without a receiver obj
        if (name == "join") {
            const std::string sep = arg_string(vm, args, 1);
            std::string joined;
            bool first = true;
            const VmHeapObject* arr = args.size() > 2u ? vm.heap_get(args[2].ref) : nullptr;
            const auto push = [&](const std::string& part) {
                if (!first) joined += sep;
                first = false;
                joined += part;
            };
            if (arr && arr->is_array) {
                for (const auto& e : arr->elems) push(vm.string_value_of(e.ref));
            } else if (args.size() > 2u) {
                if (VmFrameworkObject* fo = vm.framework_get(args[2].ref)) {
                    for (const std::int32_t r : fo->refs) push(vm.string_value_of(r));
                }
            }
            ret_string(vm, out, joined);
            return true;
        }
        return false;
    }
    if (cls == "Ljava/lang/CharSequence;") {
        if (receiver >= 0 && vm.heap_get(receiver) && vm.heap_get(receiver)->is_string)
            return handle_string_value(vm.string_value_of(receiver), vm, name, sig, args, out);
        return false;
    }

    // ---- StringBuilder / StringBuffer ----
    if (cls == "Ljava/lang/StringBuilder;" || cls == "Ljava/lang/StringBuffer;") {
        if (name == "<init>") {
            VmFrameworkObject& fo = ensure_kind(vm, receiver, "string-builder");
            fo.text.clear();
            if (args.size() > 1u) {
                const VmHeapObject* a0 = vm.heap_get(args[1].ref);
                if (a0 && a0->is_string) fo.text = a0->string_value;
                else if (a0 && a0->is_array) {
                    for (const auto& e : a0->elems) fo.text.push_back(static_cast<char>(e.lo));
                }
            }
            ret_void(out);
            return true;
        }
        VmFrameworkObject* fo = vm.framework_get(receiver);
        if (!fo) return false;
        if (name == "append") {
            const VmValue v = args.size() > 1u ? args[1] : VmValue{};
            if (v.ref >= 0 && vm.heap_get(v.ref) && vm.heap_get(v.ref)->is_string)
                fo->text += vm.string_value_of(v.ref);
            else if (sig.find("([C") != std::string::npos && vm.heap_get(v.ref) &&
                     vm.heap_get(v.ref)->is_array) {
                for (const auto& e : vm.heap_get(v.ref)->elems)
                    fo->text.push_back(static_cast<char>(e.lo));
            } else if (sig.find("(C)") != std::string::npos) {
                std::string s;
                append_utf8(&s, static_cast<std::uint32_t>(
                                    static_cast<std::uint16_t>(v.lo)));
                fo->text += s;
            } else if (sig.find("(Z)") != std::string::npos)
                fo->text += (v.lo != 0u ? "true" : "false");
            else if (sig.find("(J)") != std::string::npos)
                fo->text += std::to_string(v.i64());
            else if (sig.find("(F)") != std::string::npos)
                fo->text += std::to_string(v.f32());
            else if (sig.find("(D)") != std::string::npos)
                fo->text += std::to_string(v.f64());
            else if (v.ref >= 0)
                fo->text += vm_value_to_string(vm, v);
            else
                fo->text += std::to_string(v.i32());
            ret_ref(out, receiver);
            return true;
        }
        if (name == "toString") { ret_string(vm, out, fo->text); return true; }
        if (name == "length") {
            ret_int(out, static_cast<std::int32_t>(decode_utf8(fo->text).size()));
            return true;
        }
        if (name == "charAt") {
            const auto cps = decode_utf8(fo->text);
            const std::int32_t i = arg_int(args, 1);
            if (i < 0 || static_cast<std::size_t>(i) >= cps.size())
                vm.throw_exception("Ljava/lang/StringIndexOutOfBoundsException;",
                                   "index " + std::to_string(i));
            ret_int(out, static_cast<std::int32_t>(cps[static_cast<std::size_t>(i)]));
            return true;
        }
        if (name == "setLength") {
            const std::int32_t n = arg_int(args, 1);
            if (n >= 0 && static_cast<std::size_t>(n) < fo->text.size())
                fo->text.resize(static_cast<std::size_t>(n));
            return true;
        }
        if (name == "delete") {
            const std::int32_t a = arg_int(args, 1), b = arg_int(args, 2);
            if (a >= 0 && b > a && static_cast<std::size_t>(b) <= fo->text.size())
                fo->text.erase(static_cast<std::size_t>(a),
                               static_cast<std::size_t>(b - a));
            ret_ref(out, receiver);
            return true;
        }
        if (name == "reverse") {
            const auto cps = decode_utf8(fo->text);
            fo->text.clear();
            for (std::size_t i = cps.size(); i-- > 0;) append_utf8(&fo->text, cps[i]);
            ret_ref(out, receiver);
            return true;
        }
        if (name == "insert") {
            const std::size_t at = static_cast<std::size_t>(
                std::max(0, arg_int(args, 1)));
            const std::string piece = args.size() > 2u
                                          ? vm_value_to_string(vm, args[2])
                                          : std::string();
            if (at <= fo->text.size()) fo->text.insert(at, piece);
            ret_ref(out, receiver);
            return true;
        }
        return false;
    }

    // ---- System ----
    if (cls == "Ljava/lang/System;") {
        if (name == "currentTimeMillis") {
            ret_long(out, std::chrono::duration_cast<std::chrono::milliseconds>(
                              std::chrono::system_clock::now().time_since_epoch())
                              .count());
            return true;
        }
        if (name == "nanoTime") {
            ret_long(out, std::chrono::duration_cast<std::chrono::nanoseconds>(
                              std::chrono::steady_clock::now().time_since_epoch())
                              .count());
            return true;
        }
        if (name == "arraycopy") {
            VmHeapObject* src = vm.heap_get(arg_ref(args, 0));
            VmHeapObject* dst = vm.heap_get(arg_ref(args, 2));
            if (!src || !dst || !src->is_array || !dst->is_array)
                vm.throw_exception("Ljava/lang/ArrayStoreException;",
                                   "arraycopy on non-array");
            const std::int32_t soff = arg_int(args, 1), doff = arg_int(args, 3),
                               len = arg_int(args, 4);
            if (soff < 0 || doff < 0 || len < 0 ||
                soff + len > static_cast<std::int32_t>(src->elems.size()) ||
                doff + len > static_cast<std::int32_t>(dst->elems.size()))
                vm.throw_exception("Ljava/lang/IndexOutOfBoundsException;",
                                   "arraycopy range");
            for (std::int32_t i = 0; i < len; ++i)
                dst->elems[static_cast<std::size_t>(doff + i)] =
                    src->elems[static_cast<std::size_t>(soff + i)];
            ret_void(out);
            return true;
        }
        if (name == "identityHashCode") {
            ret_int(out, arg_ref(args, 0) + 1);
            return true;
        }
        if (name == "getProperty") {
            const std::string key = arg_string(vm, args, 0);
            std::string value;
            bool known = true;
            struct utsname uts {};
            if (key == "os.name") value = (::uname(&uts) == 0 ? uts.sysname : "Linux");
            else if (key == "os.arch") value = (::uname(&uts) == 0 ? uts.machine : "");
            else if (key == "user.home")
                value = std::getenv("HOME") ? std::getenv("HOME") : "";
            else if (key == "user.name") {
                if (const char* u = std::getenv("USER")) value = u;
                else known = false;
            } else if (key == "file.separator") value = "/";
            else if (key == "path.separator") value = ":";
            else if (key == "line.separator") value = "\n";
            else if (key == "java.version") value = "17";
            else if (key == "http.agent") value = "FinnOS/Android17";
            else known = false;
            if (!known) {
                // getProperty(key, default): unknown keys yield the default.
                if (args.size() > 1u && args[1].ref >= 0) {
                    ret_ref(out, args[1].ref);
                    return true;
                }
                ret_null(out);
                return true;
            }
            ret_string(vm, out, value);
            return true;
        }
        if (name == "exit") {
            vm.log_line("System.exit(" + std::to_string(arg_int(args, 0)) + ")");
            vm.request_stop();
            ret_void(out);
            return true;
        }
        if (name == "gc") { ret_void(out); return true; }
        return false;
    }

    // ---- Math ----
    if (cls == "Ljava/lang/Math;") {
        const bool is_long = return_type_of(sig) == "J";
        const bool is_float = return_type_of(sig) == "F";
        const bool is_double = return_type_of(sig) == "D";
        if (name == "max" || name == "min") {
            const bool want_max = name == "max";
            if (is_long) {
                const std::int64_t a = arg_long(args, 0), b = arg_long(args, 1);
                ret_long(out, want_max ? std::max(a, b) : std::min(a, b));
            } else if (is_float) {
                const float a = args[0].f32(), b = args[1].f32();
                ret_float(out, want_max ? std::max(a, b) : std::min(a, b));
            } else if (is_double) {
                const double a = args[0].f64(), b = args[1].f64();
                ret_double(out, want_max ? std::max(a, b) : std::min(a, b));
            } else {
                const std::int32_t a = arg_int(args, 0), b = arg_int(args, 1);
                ret_int(out, want_max ? std::max(a, b) : std::min(a, b));
            }
            return true;
        }
        if (name == "abs") {
            if (is_long) ret_long(out, llabs(arg_long(args, 0)));
            else if (is_float) ret_float(out, std::fabs(args[0].f32()));
            else if (is_double) ret_double(out, std::fabs(args[0].f64()));
            else ret_int(out, std::abs(arg_int(args, 0)));
            return true;
        }
        if (name == "sqrt") { ret_double(out, std::sqrt(args[0].f64())); return true; }
        if (name == "pow") { ret_double(out, std::pow(args[0].f64(), args[1].f64())); return true; }
        if (name == "floor") { ret_double(out, std::floor(args[0].f64())); return true; }
        if (name == "ceil") { ret_double(out, std::ceil(args[0].f64())); return true; }
        if (name == "round") {
            if (is_float) {
                ret_int(out, static_cast<std::int32_t>(std::lround(args[0].f32())));
            } else {
                ret_long(out, std::lround(args[0].f64()));
            }
            return true;
        }
        if (name == "sin") { ret_double(out, std::sin(args[0].f64())); return true; }
        if (name == "cos") { ret_double(out, std::cos(args[0].f64())); return true; }
        if (name == "tan") { ret_double(out, std::tan(args[0].f64())); return true; }
        if (name == "exp") { ret_double(out, std::exp(args[0].f64())); return true; }
        if (name == "log") { ret_double(out, std::log(args[0].f64())); return true; }
        if (name == "log10") { ret_double(out, std::log10(args[0].f64())); return true; }
        if (name == "asin") { ret_double(out, std::asin(args[0].f64())); return true; }
        if (name == "acos") { ret_double(out, std::acos(args[0].f64())); return true; }
        if (name == "atan") { ret_double(out, std::atan(args[0].f64())); return true; }
        if (name == "atan2") { ret_double(out, std::atan2(args[0].f64(), args[1].f64())); return true; }
        if (name == "random") {
            static thread_local std::mt19937_64 rng(
                std::random_device{}() ^ static_cast<unsigned long long>(::getpid()));
            ret_double(out, std::uniform_real_distribution<double>(0.0, 1.0)(rng));
            return true;
        }
        return false;
    }

    // ---- Number wrappers ----
    const bool is_number = cls == "Ljava/lang/Integer;" || cls == "Ljava/lang/Long;" ||
                           cls == "Ljava/lang/Float;" || cls == "Ljava/lang/Double;" ||
                           cls == "Ljava/lang/Boolean;" || cls == "Ljava/lang/Character;" ||
                           cls == "Ljava/lang/Byte;" || cls == "Ljava/lang/Short;";
    if (is_number) {
        if (name == "<init>") {
            if (args.size() > 1u && receiver >= 0) {
                VmValue value = unbox_value(vm, args[1]);
                std::string type = sig.size() > 3u &&
                                           sig.find(')') != std::string::npos
                                       ? sig.substr(1, sig.find(')') - 1u)
                                       : std::string("I");
                if (type == "Ljava/lang/String;") {
                    // Integer(String) / Long(String) / Double(String) ...
                    const std::string s = vm.string_value_of(args[1].ref);
                    try {
                        if (cls.find("Long") != std::string::npos &&
                            cls.find("Integer") == std::string::npos) {
                            value = VmValue::wide(std::stoll(s));
                            type = "J";
                        } else if (cls.find("Double") != std::string::npos) {
                            value = VmValue::doubling(std::stod(s));
                            type = "D";
                        } else if (cls.find("Float") != std::string::npos) {
                            value = VmValue::floating(std::stof(s));
                            type = "F";
                        } else {
                            value = VmValue::integer(std::stoi(s));
                            type = "I";
                        }
                    } catch (...) {
                        vm.throw_exception("Ljava/lang/NumberFormatException;",
                                           "For input string: \"" + s + "\"");
                    }
                }
                vm.set_field(receiver, "value", value, type.empty() ? "I" : type);
            }
            ret_void(out);
            return true;
        }
        if (name == "valueOf") {
            if (sig.rfind("(Ljava/lang/String;", 0) == 0) {
                const std::string s = arg_string(vm, args, 0);
                VmValue parsed;
                if (cls.find("Integer") != std::string::npos) {
                    try { parsed = VmValue::integer(std::stoi(s)); }
                    catch (...) { vm.throw_exception("Ljava/lang/NumberFormatException;", "For input string: \"" + s + "\""); }
                } else if (cls.find("Long") != std::string::npos) {
                    try { parsed = VmValue::wide(std::stoll(s)); }
                    catch (...) { vm.throw_exception("Ljava/lang/NumberFormatException;", "For input string: \"" + s + "\""); }
                } else if (cls.find("Double") != std::string::npos) {
                    try { parsed = VmValue::doubling(std::stod(s)); }
                    catch (...) { vm.throw_exception("Ljava/lang/NumberFormatException;", "For input string: \"" + s + "\""); }
                } else if (cls.find("Float") != std::string::npos) {
                    try { parsed = VmValue::floating(std::stof(s)); }
                    catch (...) { vm.throw_exception("Ljava/lang/NumberFormatException;", "For input string: \"" + s + "\""); }
                } else if (cls.find("Boolean") != std::string::npos) {
                    parsed = VmValue::integer(s == "true" ? 1 : 0);
                } else {
                    parsed = VmValue::integer(s.empty() ? 0 : static_cast<unsigned char>(s[0]));
                }
                ret_ref(out, box_primitive(vm, parsed,
                                           cls.find("Long") != std::string::npos && cls.find("Integer") == std::string::npos ? "J"
                                           : cls.find("Double") != std::string::npos ? "D"
                                           : cls.find("Float") != std::string::npos ? "F"
                                           : cls.find("Boolean") != std::string::npos ? "Z"
                                           : cls.find("Character") != std::string::npos ? "C"
                                                                                       : "I"));
                return true;
            }
            const VmValue v = args.empty() ? VmValue{} : args[0];
            const std::string type = cls.find("Long") != std::string::npos && cls.find("Integer") == std::string::npos ? "J"
                : cls.find("Double") != std::string::npos ? "D"
                : cls.find("Float") != std::string::npos ? "F"
                : cls.find("Boolean") != std::string::npos ? "Z"
                : cls.find("Character") != std::string::npos ? "C"
                                                             : "I";
            ret_ref(out, box_primitive(vm, v, type));
            return true;
        }
        if (name == "parseInt" || name == "parseLong" || name == "parseDouble" ||
            name == "parseFloat" || name == "parseBoolean") {
            const std::string s = arg_string(vm, args, 0);
            try {
                std::size_t used = 0;
                if (name == "parseInt") {
                    const int v = std::stoi(s, &used);
                    if (used != s.size()) throw std::invalid_argument("trailing");
                    ret_int(out, v);
                } else if (name == "parseLong") {
                    const long long v = std::stoll(s, &used);
                    if (used != s.size()) throw std::invalid_argument("trailing");
                    ret_long(out, v);
                } else if (name == "parseDouble") {
                    const double v = std::stod(s, &used);
                    if (used != s.size()) throw std::invalid_argument("trailing");
                    ret_double(out, v);
                } else if (name == "parseFloat") {
                    const float v = std::stof(s, &used);
                    if (used != s.size()) throw std::invalid_argument("trailing");
                    ret_float(out, v);
                } else {
                    ret_bool(out, s == "true");
                }
            } catch (const VmThrow&) {
                throw;
            } catch (...) {
                vm.throw_exception("Ljava/lang/NumberFormatException;",
                                   "For input string: \"" + s + "\"");
            }
            return true;
        }
        if (name == "toString") {
            if (receiver >= 0 && vm.framework_get(receiver) == nullptr &&
                vm.heap_get(receiver) && vm.heap_get(receiver)->fields.count("value")) {
                // instance toString -> handled below via value read
            }
            if (args.size() == 1u) {  // static toString(x)
                if (sig.find("(J)") != std::string::npos)
                    ret_string(vm, out, std::to_string(arg_long(args, 0)));
                else if (sig.find("(Z)") != std::string::npos)
                    ret_string(vm, out, arg_int(args, 0) != 0 ? "true" : "false");
                else if (sig.find("(F)") != std::string::npos)
                    ret_string(vm, out, std::to_string(args[0].f32()));
                else if (sig.find("(D)") != std::string::npos)
                    ret_string(vm, out, std::to_string(args[0].f64()));
                else
                    ret_string(vm, out, std::to_string(arg_int(args, 0)));
                return true;
            }
            const VmValue v = unbox_value(vm, args[0]);
            const std::string type = cls.find("Long") != std::string::npos && cls.find("Integer") == std::string::npos ? "J"
                : cls.find("Double") != std::string::npos ? "D"
                : cls.find("Float") != std::string::npos ? "F"
                : cls.find("Boolean") != std::string::npos ? "Z"
                                                           : "I";
            if (type == "J") ret_string(vm, out, std::to_string(v.i64()));
            else if (type == "D") ret_string(vm, out, std::to_string(v.f64()));
            else if (type == "F") ret_string(vm, out, std::to_string(v.f32()));
            else if (type == "Z") ret_string(vm, out, v.lo != 0u ? "true" : "false");
            else ret_string(vm, out, std::to_string(v.i32()));
            return true;
        }
        if (name == "intValue" || name == "longValue" || name == "floatValue" ||
            name == "doubleValue" || name == "booleanValue" || name == "charValue" ||
            name == "byteValue" || name == "shortValue") {
            const VmHeapObject* obj = vm.heap_get(receiver);
            VmValue v;
            if (obj) {
                const auto it = obj->fields.find("value");
                if (it != obj->fields.end()) v = it->second;
            }
            if (name == "longValue") ret_long(out, v.i64());
            else if (name == "floatValue") ret_float(out, v.f32());
            else if (name == "doubleValue") ret_double(out, v.f64());
            else if (name == "booleanValue") ret_bool(out, v.lo != 0u);
            else ret_int(out, v.i32());
            return true;
        }
        if (name == "toHexString") {
            char buf[32];
            std::snprintf(buf, sizeof(buf), "%x", static_cast<unsigned>(arg_int(args, 0)));
            ret_string(vm, out, buf);
            return true;
        }
        if (name == "toBinaryString") {
            std::string s;
            unsigned v = static_cast<unsigned>(arg_int(args, 0));
            if (v == 0u) s = "0";
            while (v) { s.insert(s.begin(), (v & 1u) ? '1' : '0'); v >>= 1; }
            ret_string(vm, out, s);
            return true;
        }
        if (cls == "Ljava/lang/Integer;" || cls == "Ljava/lang/Long;") {
            // Bit utilities used by hash-table implementations (missing these
            // used to fall through to the counted default of 0, corrupting
            // e.g. AndroidX MutableScatterMap slot arithmetic).
            const bool is_long = cls == "Ljava/lang/Long;";
            const unsigned width = is_long ? 64u : 32u;
            const std::uint64_t mask =
                is_long ? ~std::uint64_t{0}
                        : static_cast<std::uint64_t>(
                              std::numeric_limits<std::uint32_t>::max());
            const auto bits = [&](std::size_t i) -> std::uint64_t {
                return (is_long ? static_cast<std::uint64_t>(arg_long(args, i))
                                : static_cast<std::uint64_t>(
                                      static_cast<std::uint32_t>(
                                          arg_int(args, i)))) &
                       mask;
            };
            const auto ret_bits = [&](std::uint64_t v) {
                v &= mask;
                if (is_long)
                    ret_long(out, static_cast<std::int64_t>(v));
                else
                    ret_int(out, static_cast<std::int32_t>(
                                     static_cast<std::uint32_t>(v)));
            };
            if (name == "numberOfTrailingZeros" || name == "numberOfLeadingZeros" ||
                name == "bitCount") {
                std::uint64_t v = bits(0);
                int count = 0;
                if (name == "bitCount") {
                    while (v != 0u) {
                        v &= v - 1u;
                        ++count;
                    }
                } else if (name == "numberOfTrailingZeros") {
                    if (v == 0u) {
                        count = static_cast<int>(width);
                    } else {
                        while ((v & 1u) == 0u) {
                            ++count;
                            v >>= 1u;
                        }
                    }
                } else {
                    if (v == 0u) {
                        count = static_cast<int>(width);
                    } else {
                        for (unsigned bit = width; bit-- > 0u;) {
                            if ((v & (std::uint64_t{1} << bit)) != 0u) break;
                            ++count;
                        }
                    }
                }
                ret_int(out, count);
                return true;
            }
            if (name == "highestOneBit") {
                std::uint64_t v = bits(0);
                std::uint64_t result = 0;
                for (unsigned bit = width; bit-- > 0u;) {
                    if ((v & (std::uint64_t{1} << bit)) != 0u) {
                        result = std::uint64_t{1} << bit;
                        break;
                    }
                }
                ret_bits(result);
                return true;
            }
            if (name == "lowestOneBit") {
                const std::uint64_t v = bits(0);
                ret_bits(v == 0u ? 0u : (v & (~v + 1u)));
                return true;
            }
            if (name == "reverse") {
                std::uint64_t v = bits(0);
                std::uint64_t result = 0;
                for (unsigned i = 0; i < width; ++i) {
                    result = (result << 1u) | (v & 1u);
                    v >>= 1u;
                }
                ret_bits(result);
                return true;
            }
            if (name == "reverseBytes") {
                std::uint64_t v = bits(0);
                std::uint64_t result = 0;
                for (unsigned i = 0; i < width / 8u; ++i) {
                    result = (result << 8u) | (v & 0xffu);
                    v >>= 8u;
                }
                ret_bits(result);
                return true;
            }
            if (name == "rotateLeft" || name == "rotateRight") {
                const std::uint64_t v = bits(0);
                const unsigned dist =
                    static_cast<unsigned>(arg_int(args, 1)) & (width - 1u);
                std::uint64_t result = v;
                if (dist != 0u) {
                    if (name == "rotateLeft")
                        result = ((v << dist) | (v >> (width - dist))) & mask;
                    else
                        result = ((v >> dist) | (v << (width - dist))) & mask;
                }
                ret_bits(result);
                return true;
            }
            if (name == "signum") {
                const std::int64_t v = is_long ? arg_long(args, 0) : arg_int(args, 0);
                ret_int(out, static_cast<std::int32_t>((v > 0) - (v < 0)));
                return true;
            }
            if (name == "compare") {
                const std::int64_t cmp =
                    is_long
                        ? (arg_long(args, 0) < arg_long(args, 1) ? -1
                           : arg_long(args, 0) > arg_long(args, 1) ? 1 : 0)
                        : (arg_int(args, 0) < arg_int(args, 1) ? -1
                           : arg_int(args, 0) > arg_int(args, 1) ? 1 : 0);
                ret_int(out, static_cast<std::int32_t>(cmp));
                return true;
            }
            if (name == "compareUnsigned") {
                const std::uint64_t a = bits(0);
                const std::uint64_t b = bits(1);
                ret_int(out, a < b ? -1 : (a > b ? 1 : 0));
                return true;
            }
        }
        return false;
    }

    // ---- java/lang/Class ----
    if (cls == "Ljava/lang/Class;") {
        const VmValue msg = vm.get_field(receiver, "__type", "Ljava/lang/String;");
        const std::string type = vm.string_value_of(msg.ref);
        if (name == "forName") {
            const std::string dotted = arg_string(vm, args, 0);
            std::string desc = "L";
            for (char c : dotted) desc.push_back(c == '.' ? '/' : c);
            desc.push_back(';');
            if (vm.type_known(desc) || AndroidFramework::is_framework_class(desc) ||
                microg_is_provider_class(desc)) {
                ret_ref(out, vm.alloc_class_object(desc));
                return true;
            }
            vm.throw_exception("Ljava/lang/ClassNotFoundException;", dotted);
        }
        if (name == "getName") {
            if (type.empty()) { ret_string(vm, out, ""); return true; }
            if (type.front() == '[') { ret_string(vm, out, type); return true; }
            ret_string(vm, out, dotted_name(type));
            return true;
        }
        if (name == "getSimpleName") {
            ret_string(vm, out, simple_name(type));
            return true;
        }
        if (name == "getCanonicalName") {
            if (type.empty()) { ret_null(out); return true; }
            if (type.front() == '[') {
                ret_string(vm, out, dotted_name(type.substr(1)) + "[]");
                return true;
            }
            // Local/anonymous classes (name segment like Foo$1) have no
            // canonical name.
            const std::size_t slash = type.rfind('/');
            const std::string seg =
                slash == std::string::npos ? type : type.substr(slash + 1u);
            for (std::size_t i = 0; i + 1u < seg.size(); ++i) {
                if (seg[i] == '$' && seg[i + 1u] >= '0' && seg[i + 1u] <= '9') {
                    ret_null(out);
                    return true;
                }
            }
            ret_string(vm, out, dotted_name(type));
            return true;
        }
        if (name == "isArray") {
            ret_bool(out, !type.empty() && type.front() == '[');
            return true;
        }
        if (name == "getEnclosingMethod" || name == "getEnclosingConstructor") {
            // No enclosing member is modelled; top-level classes (the common
            // case Kotlin reflection distinguishes) have none.
            ret_null(out);
            return true;
        }
        if (name == "getEnclosingClass" || name == "getDeclaringClass") {
            // Derived from the descriptor: Outer$Inner -> Outer. Top-level
            // classes have neither (Kotlin reflection treats a non-null
            // enclosing class as a local class, so this must be null here).
            const std::size_t dollar = type.rfind('$');
            if (dollar == std::string::npos || dollar == 0u ||
                type.front() != 'L') {
                ret_null(out);
                return true;
            }
            std::string outer = type.substr(0, dollar);
            // Strip trailing $N / $name segments until a known class or the
            // first '$' remains.
            while (!outer.empty() && outer.back() != '$' &&
                   !vm.has_class(outer + ";")) {
                const std::size_t d = outer.rfind('$');
                if (d == std::string::npos) break;
                outer = outer.substr(0, d);
            }
            if (outer.empty() || outer == type.substr(0, type.size() - 1u)) {
                ret_null(out);
                return true;
            }
            ret_ref(out, vm.alloc_class_object(outer + ";"));
            return true;
        }
        if (name == "getSuperclass") {
            if (type.empty() || type == "Ljava/lang/Object;" ||
                (!type.empty() && type.front() == '[')) {
                ret_null(out);
                return true;
            }
            const std::string sup = vm.superclass_descriptor(type);
            if (sup.empty() || sup == type) {
                ret_null(out);
                return true;
            }
            ret_ref(out, vm.alloc_class_object(sup));
            return true;
        }
        if (name == "getComponentType") {
            if (!type.empty() && type.front() == '[')
                ret_ref(out, vm.alloc_class_object(type.substr(1)));
            else
                ret_null(out);
            return true;
        }
        if (name == "isPrimitive") {
            ret_bool(out, type.size() == 1u &&
                              std::string("ZBCSIJFD").find(type[0]) !=
                                  std::string::npos);
            return true;
        }
        if (name == "isAnonymousClass" || name == "isLocalClass" ||
            name == "isSynthetic") {
            bool anon = false;
            const std::size_t slash = type.rfind('/');
            const std::string seg =
                slash == std::string::npos ? type : type.substr(slash + 1u);
            for (std::size_t i = 0; i + 1u < seg.size(); ++i) {
                if (seg[i] == '$' && seg[i + 1u] >= '0' && seg[i + 1u] <= '9') {
                    anon = true;
                    break;
                }
            }
            ret_bool(out, anon);
            return true;
        }
        if (name == "isEnum") {
            ret_bool(out, vm.superclass_descriptor(type) == "Ljava/lang/Enum;");
            return true;
        }
        if (name == "getComponentType") {
            if (!type.empty() && type.front() == '[')
                ret_ref(out, vm.alloc_class_object(type.substr(1)));
            else
                ret_null(out);
            return true;
        }
        if (name == "getPackage") {
            const std::string dotted = dotted_name(type);
            const std::size_t dot = dotted.rfind('.');
            const std::int32_t ref =
                vm.new_framework_object("Ljava/lang/Package;", "package");
            if (VmFrameworkObject* fo = vm.framework_get(ref))
                fo->text = dot == std::string::npos ? "" : dotted.substr(0, dot);
            ret_ref(out, ref);
            return true;
        }
        if (name == "isInstance") {
            ret_bool(out, vm.is_instance_of(arg_ref(args, 1), type));
            return true;
        }
        if (name == "cast") {
            ret_ref(out, arg_ref(args, 1));
            return true;
        }
        if (name == "newInstance") {
            if (!vm.has_class(type) && !AndroidFramework::is_framework_class(type))
                vm.throw_exception("Ljava/lang/InstantiationException;", type);
            const std::int32_t ref = vm.alloc_object(type);
            std::vector<VmValue> init_args{VmValue::object(ref)};
            const VmCallResult r = vm.invoke_virtual(ref, "<init>", "()V", {});
            (void)init_args;
            if (!r.ok && r.exception_ref >= 0) {
                // Class.newInstance propagates the constructor's own
                // exception unwrapped (Java semantics).
                throw VmThrow{r.exception_ref, r.exception_class, r.exception_message};
            }
            if (!r.ok && !r.error.empty()) {
                vm.throw_exception("Ljava/lang/InstantiationException;",
                                   type + ": " + r.error);
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "getMethod" || name == "getDeclaredMethod") {
            const std::string mname = arg_string(vm, args, 1);
            if (vm.has_class(type) && !vm.has_method_named(type, mname))
                vm.throw_exception("Ljava/lang/NoSuchMethodException;", mname);
            const std::int32_t ref =
                vm.new_framework_object("Ljava/lang/reflect/Method;", "reflect-method");
            if (VmFrameworkObject* fo = vm.framework_get(ref)) {
                fo->strings["cls"] = type;
                fo->strings["name"] = mname;
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "getField" || name == "getDeclaredField") {
            const std::string fname = arg_string(vm, args, 1);
            if (vm.has_class(type) && !vm.has_field(type, fname))
                vm.throw_exception("Ljava/lang/NoSuchFieldException;", fname);
            const std::int32_t ref =
                vm.new_framework_object("Ljava/lang/reflect/Field;", "reflect-field");
            if (VmFrameworkObject* fo = vm.framework_get(ref)) {
                fo->strings["cls"] = type;
                fo->strings["name"] = fname;
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "getConstructor" || name == "getDeclaredConstructor") {
            if (vm.has_class(type) && !vm.has_method_named(type, "<init>"))
                vm.throw_exception("Ljava/lang/NoSuchMethodException;", "<init>");
            const std::int32_t ref =
                vm.new_framework_object("Ljava/lang/reflect/Constructor;", "reflect-ctor");
            if (VmFrameworkObject* fo = vm.framework_get(ref)) fo->strings["cls"] = type;
            ret_ref(out, ref);
            return true;
        }
        if (name == "getDeclaredClasses" || name == "getClasses") {
            ret_ref(out, vm.alloc_array("Ljava/lang/Class;", 0));
            return true;
        }
        if (name == "getSuperclass") {
            const std::string super = vm.superclass_descriptor(type);
            if (super.empty()) ret_null(out);
            else ret_ref(out, vm.alloc_class_object(super));
            return true;
        }
        if (name == "desiredAssertionStatus") { ret_bool(out, false); return true; }
        return false;
    }
    if (cls == "Ljava/lang/Package;") {
        if (name == "getName") {
            if (VmFrameworkObject* fo = vm.framework_get(receiver)) {
                ret_string(vm, out, fo->text);
                return true;
            }
        }
        return false;
    }

    // ---- reflection-lite ----
    if (cls == "Ljava/lang/reflect/Method;" || cls == "Ljava/lang/reflect/Constructor;" ||
        cls == "Ljava/lang/reflect/Field;") {
        VmFrameworkObject* fo = vm.framework_get(receiver);
        if (!fo) return false;
        if (name == "getName") {
            ret_string(vm, out, fo->strings["name"]);
            return true;
        }
        if (name == "setAccessible") { ret_void(out); return true; }
        if (cls.find("Method") != std::string::npos && name == "invoke") {
            // Method.invoke(Object receiver, Object[] args): receiver is
            // args[1] (null for static), the argument array is args[2].
            const std::int32_t target_ref = arg_ref(args, 1);
            std::vector<VmValue> call_args;
            if (const VmHeapObject* arr = vm.heap_get(arg_ref(args, 2))) {
                for (const auto& e : arr->elems) call_args.push_back(unbox_value(vm, e));
            }
            // Try candidate signatures built from the boxed argument types.
            std::vector<std::vector<std::string>> combos = {{}};
            for (const auto& a : call_args) {
                std::vector<std::vector<std::string>> next;
                for (const auto& base : combos) {
                    for (const auto& d : candidate_descriptors(vm, a)) {
                        auto copy = base;
                        copy.push_back(d);
                        next.push_back(copy);
                        if (next.size() >= 64u) break;
                    }
                    if (next.size() >= 64u) break;
                }
                combos = std::move(next);
            }
            const std::string mname = fo->strings["name"];
            for (const char* ret : {"V", "I", "J", "Z", "F", "D", "Ljava/lang/Object;"}) {
                for (const auto& combo : combos) {
                    std::string sig = "(";
                    for (const auto& d : combo) sig += d;
                    sig += ")";
                    sig += ret;
                    const int mflags =
                        vm.method_access_flags(fo->strings["cls"], mname, sig);
                    if (mflags < 0 && vm.has_class(fo->strings["cls"])) continue;
                    if (mflags < 0 && std::string(ret) != "Ljava/lang/Object;") continue;
                    VmCallResult r;
                    const bool use_static =
                        mflags >= 0 ? ((mflags & 0x0008) != 0) : target_ref < 0;
                    if (use_static) {
                        r = vm.invoke_static(fo->strings["cls"], mname, sig, call_args);
                    } else {
                        if (target_ref < 0)
                            vm.throw_exception("Ljava/lang/NullPointerException;",
                                               mname + " on null receiver");
                        r = vm.invoke_virtual(target_ref, mname, sig, call_args);
                    }
                    if (r.ok) {
                        if (std::string(ret) == "V") ret_null(out);
                        else if (std::string(ret) == "I" || std::string(ret) == "Z")
                            ret_ref(out, box_primitive(vm, r.value, ret));
                        else if (std::string(ret) == "J")
                            ret_ref(out, box_primitive(vm, r.value, "J"));
                        else if (std::string(ret) == "F")
                            ret_ref(out, box_primitive(vm, r.value, "F"));
                        else if (std::string(ret) == "D")
                            ret_ref(out, box_primitive(vm, r.value, "D"));
                        else
                            *out = r.value;
                        return true;
                    }
                }
            }
            vm.throw_exception("Ljava/lang/reflect/InvocationTargetException;",
                               "no matching method " + mname + " bridged by reflection-lite");
        }
        if (cls.find("Field") != std::string::npos && name == "get") {
            if (VmHeapObject* obj = vm.heap_get(arg_ref(args, 1))) {
                const auto it = obj->fields.find(fo->strings["name"]);
                if (it != obj->fields.end()) { *out = it->second; return true; }
            }
            ret_null(out);
            return true;
        }
        if (cls.find("Field") != std::string::npos && name == "set") {
            if (VmHeapObject* obj = vm.heap_get(arg_ref(args, 1)))
                obj->fields[fo->strings["name"]] =
                    unbox_value(vm, args.size() > 2u ? args[2] : VmValue{});
            ret_void(out);
            return true;
        }
        if (cls.find("Constructor") != std::string::npos && name == "newInstance") {
            const std::string target_cls = fo->strings["cls"];
            const std::int32_t ref = vm.alloc_object(target_cls);
            std::vector<VmValue> call_args;
            if (const VmHeapObject* arr = vm.heap_get(arg_ref(args, 1))) {
                for (const auto& e : arr->elems) call_args.push_back(unbox_value(vm, e));
            }
            std::string sig = "(";
            for (const auto& a : call_args) sig += candidate_descriptors(vm, a).front();
            sig += ")V";
            const VmCallResult r = vm.invoke_virtual(ref, "<init>", sig, call_args);
            if (!r.ok)
                vm.throw_exception("Ljava/lang/reflect/InvocationTargetException;",
                                   target_cls + sig + " not bridged");
            ret_ref(out, ref);
            return true;
        }
        return false;
    }

    // ---- Thread ----
    if (cls == "Ljava/lang/Thread;") {
        if (name == "<init>") {
            VmFrameworkObject& fo = ensure_kind(vm, receiver, "thread");
            if (args.size() > 1u) fo.refs.push_back(arg_ref(args, 1));
            ret_void(out);
            return true;
        }
        if (name == "getStackTrace") {
            ret_ref(out, make_stack_trace(vm));
            return true;
        }
        if (name == "currentThread") {
            if (st.thread_ref < 0) {
                st.thread_ref =
                    vm.new_framework_object("Ljava/lang/Thread;", "thread-main");
                if (VmFrameworkObject* fo = vm.framework_get(st.thread_ref))
                    fo->ints["id"] = 1;
            }
            ret_ref(out, st.thread_ref);
            return true;
        }
        if (name == "sleep") {
            const std::int64_t ms = arg_long(args, 0);
            if (ms > 2000) vm.log_line("Thread.sleep truncated to 2000ms (bridge)");
            std::this_thread::sleep_for(std::chrono::milliseconds(
                static_cast<long long>(std::min<std::int64_t>(ms, 2000))));
            ret_void(out);
            return true;
        }
        if (name == "getId") {
            if (VmFrameworkObject* fo = vm.framework_get(receiver)) {
                ret_long(out, fo->ints.count("id") ? fo->ints["id"] : 2);
                return true;
            }
            ret_long(out, 1);
            return true;
        }
        if (name == "getName") {
            ret_string(vm, out, receiver == st.thread_ref ? "main" : "finn-android-thread");
            return true;
        }
        if (name == "start") {
            if (VmFrameworkObject* fo = vm.framework_get(receiver)) {
                if (!fo->refs.empty()) {
                    const VmCallResult r =
                        vm.invoke_virtual(fo->refs[0], "run", "()V", {});
                    if (!r.ok)
                        vm.log_line("Thread.run failed: " +
                                    (r.error.empty() ? r.exception_class + ": " +
                                                         r.exception_message
                                                     : r.error));
                }
            }
            ret_void(out);
            return true;
        }
        if (name == "run") { ret_void(out); return true; }
        if (name == "yield") { ret_void(out); return true; }
        if (name == "isInterrupted" || name == "interrupted") { ret_bool(out, false); return true; }
        return false;
    }

    // ---- java/util/concurrent/atomic field updaters ----
    // Kotlin's SafePublicationLazyImpl publishes through an
    // AtomicReferenceFieldUpdater; a defaulted compareAndSet (false) made
    // lazy values stick at the UNINITIALIZED sentinel.
    if (cls == "Ljava/util/concurrent/atomic/AtomicReferenceFieldUpdater;" ||
        cls == "Ljava/util/concurrent/atomic/AtomicIntegerFieldUpdater;" ||
        cls == "Ljava/util/concurrent/atomic/AtomicLongFieldUpdater;" ||
        cls == "Ljava/util/concurrent/atomic/AtomicBooleanFieldUpdater;") {
        const bool up_long =
            cls == "Ljava/util/concurrent/atomic/AtomicLongFieldUpdater;";
        const bool up_bool =
            cls == "Ljava/util/concurrent/atomic/AtomicBooleanFieldUpdater;";
        const bool up_int =
            cls == "Ljava/util/concurrent/atomic/AtomicIntegerFieldUpdater;";
        const char* up_type = up_long ? "J" : up_bool ? "Z" : up_int ? "I" : "Ljava/lang/Object;";
        const auto read_up = [&](std::int32_t obj_ref, const std::string& fname) -> VmValue {
            VmHeapObject* o = vm.heap_get(obj_ref);
            if (!o) return VmValue{};
            std::string key = fname;
            if (!o->fields.count(key)) {
                for (const auto& [k, v] : o->fields) {
                    (void)v;
                    if (k.size() > fname.size() &&
                        k.compare(k.size() - fname.size() - 1u, fname.size() + 1u,
                                  "#" + fname) == 0) {
                        key = k;
                        break;
                    }
                }
            }
            const std::size_t hash = key.find('#');
            const std::string decl = hash == std::string::npos ? std::string() : key.substr(0, hash);
            const std::string plain = hash == std::string::npos ? key : key.substr(hash + 1u);
            return vm.get_field(obj_ref, plain, up_type, decl);
        };
        const auto write_up = [&](std::int32_t obj_ref, const std::string& fname,
                                  const VmValue& v) {
            VmHeapObject* o = vm.heap_get(obj_ref);
            if (!o) return;
            std::string key = fname;
            if (!o->fields.count(key)) {
                for (const auto& [k, val] : o->fields) {
                    (void)val;
                    if (k.size() > fname.size() &&
                        k.compare(k.size() - fname.size() - 1u, fname.size() + 1u,
                                  "#" + fname) == 0) {
                        key = k;
                        break;
                    }
                }
            }
            const std::size_t hash = key.find('#');
            const std::string decl = hash == std::string::npos ? std::string() : key.substr(0, hash);
            const std::string plain = hash == std::string::npos ? key : key.substr(hash + 1u);
            vm.set_field(obj_ref, plain, v, up_type, decl);
        };
        const auto field_name_from = [&](std::size_t skip) -> std::string {
            // newUpdater(Class, String) or newUpdater(Class, Class, String):
            // the field name is the trailing String argument.
            for (std::size_t i = args.size(); i-- > skip;) {
                const VmHeapObject* o = vm.heap_get(args[i].ref);
                if (o && o->is_string) return o->string_value;
            }
            return "value";
        };
        if (name == "newUpdater") {
            const std::int32_t ref = vm.new_framework_object(cls, "field-updater");
            if (VmFrameworkObject* fo = vm.framework_get(ref))
                fo->strings["field"] = field_name_from(0);
            ret_ref(out, ref);
            return true;
        }
        if (name == "<init>") {
            VmFrameworkObject& fo = ensure_kind(vm, receiver, "field-updater");
            fo.strings["field"] = field_name_from(1);
            ret_void(out);
            return true;
        }
        VmFrameworkObject* fo = vm.framework_get(receiver);
        if (!fo) return false;
        const std::string fname = fo->strings.count("field") ? fo->strings["field"] : "value";
        const std::int32_t obj_ref = arg_ref(args, 1);
        if (name == "get") {
            const VmValue cur = read_up(obj_ref, fname);
            if (up_long) ret_long(out, cur.i64());
            else if (up_bool) ret_bool(out, cur.lo != 0u);
            else if (up_int) ret_int(out, cur.i32());
            else ret_ref(out, cur.ref);
            return true;
        }
        if (name == "set" || name == "lazySet") {
            if (args.size() > 2u) write_up(obj_ref, fname, args[2]);
            ret_void(out);
            return true;
        }
        if (name == "getAndSet") {
            const VmValue old = read_up(obj_ref, fname);
            if (args.size() > 2u) write_up(obj_ref, fname, args[2]);
            if (up_long) ret_long(out, old.i64());
            else if (up_bool) ret_bool(out, old.lo != 0u);
            else if (up_int) ret_int(out, old.i32());
            else ret_ref(out, old.ref);
            return true;
        }
        if (name == "compareAndSet" || name == "weakCompareAndSet") {
            const VmValue cur = read_up(obj_ref, fname);
            bool equal = false;
            if (up_long) equal = cur.i64() == arg_long(args, 2);
            else if (up_bool) equal = (cur.lo != 0u) == (arg_int(args, 2) != 0);
            else if (up_int) equal = cur.i32() == arg_int(args, 2);
            else equal = cur.ref == arg_ref(args, 2);
            if (equal && args.size() > 3u) write_up(obj_ref, fname, args[3]);
            ret_bool(out, equal);
            return true;
        }
        if (up_int || up_long) {
            const std::int64_t cur = up_long ? read_up(obj_ref, fname).i64() : read_up(obj_ref, fname).i32();
            const auto finish = [&](std::int64_t v, bool return_new) {
                if (up_long) {
                    write_up(obj_ref, fname, VmValue::wide(v));
                    ret_long(out, return_new ? v : cur);
                } else {
                    write_up(obj_ref, fname, VmValue::integer(static_cast<std::int32_t>(v)));
                    ret_int(out, static_cast<std::int32_t>(return_new ? v : cur));
                }
            };
            if (name == "getAndIncrement") { finish(cur + 1, false); return true; }
            if (name == "incrementAndGet") { finish(cur + 1, true); return true; }
            if (name == "getAndDecrement") { finish(cur - 1, false); return true; }
            if (name == "decrementAndGet") { finish(cur - 1, true); return true; }
            if (name == "getAndAdd") { finish(cur + arg_int(args, 2), false); return true; }
            if (name == "addAndGet") { finish(cur + arg_int(args, 2), true); return true; }
        }
        return false;
    }

    // ---- java/util/concurrent/atomic ----
    // These are value holders the VM must model faithfully: Kotlin's
    // ConstrainedOnceSequence keeps its sequence in an AtomicReference, and
    // a defaulted getAndSet() previously fabricated an empty Sequence.
    if (cls == "Ljava/util/concurrent/atomic/AtomicReference;" ||
        cls == "Ljava/util/concurrent/atomic/AtomicInteger;" ||
        cls == "Ljava/util/concurrent/atomic/AtomicLong;" ||
        cls == "Ljava/util/concurrent/atomic/AtomicBoolean;" ||
        cls == "Ljava/util/concurrent/atomic/AtomicReferenceArray;") {
        const bool is_ref_array =
            cls == "Ljava/util/concurrent/atomic/AtomicReferenceArray;";
        const bool is_long =
            cls == "Ljava/util/concurrent/atomic/AtomicLong;";
        const bool is_bool =
            cls == "Ljava/util/concurrent/atomic/AtomicBoolean;";
        const bool is_int =
            cls == "Ljava/util/concurrent/atomic/AtomicInteger;";
        const char* field_type =
            is_long ? "J" : is_bool ? "Z" : is_int ? "I" : "Ljava/lang/Object;";
        if (receiver < 0) return false;
        if (name == "<init>") {
            if (is_ref_array) {
                std::int32_t arr = -1;
                if (args.size() > 1u && args[1].ref >= 0 &&
                    vm.heap_get(args[1].ref) &&
                    vm.heap_get(args[1].ref)->is_array) {
                    arr = args[1].ref;  // Object[] constructor
                } else {
                    const std::int32_t len = args.size() > 1u ? arg_int(args, 1) : 0;
                    arr = vm.alloc_array("Ljava/lang/Object;",
                                         len > 0 ? static_cast<std::size_t>(len) : 0u);
                }
                vm.set_field(receiver, "value", VmValue::object(arr),
                             "[Ljava/lang/Object;");
            } else if (args.size() > 1u) {
                vm.set_field(receiver, "value", args[1], field_type);
            } else {
                vm.set_field(receiver, "value",
                             is_long ? VmValue::wide(0)
                             : is_int || is_bool ? VmValue::integer(0)
                                                 : VmValue::null_object(),
                             field_type);
            }
            ret_void(out);
            return true;
        }
        const auto stored = [&]() -> VmValue {
            return vm.get_field(receiver, "value",
                                is_ref_array ? "[Ljava/lang/Object;" : field_type,
                                std::string());
        };
        const auto store = [&](const VmValue& v) {
            vm.set_field(receiver, "value", v,
                         is_ref_array ? "[Ljava/lang/Object;" : field_type,
                         std::string());
        };
        if (is_ref_array) {
            VmHeapObject* arr = vm.heap_get(stored().ref);
            if (!arr) return false;
            if (name == "length") {
                ret_int(out, static_cast<std::int32_t>(arr->elems.size()));
                return true;
            }
            if (name == "get") {
                const std::int32_t i = arg_int(args, 1);
                ret_ref(out, (i >= 0 && static_cast<std::size_t>(i) < arr->elems.size())
                                 ? arr->elems[static_cast<std::size_t>(i)].ref
                                 : -1);
                return true;
            }
            if (name == "set" || name == "lazySet") {
                const std::int32_t i = arg_int(args, 1);
                if (i >= 0 && static_cast<std::size_t>(i) < arr->elems.size())
                    arr->elems[static_cast<std::size_t>(i)] = args[2];
                ret_void(out);
                return true;
            }
            if (name == "compareAndSet" || name == "weakCompareAndSet") {
                const std::int32_t i = arg_int(args, 1);
                const bool equal =
                    i >= 0 && static_cast<std::size_t>(i) < arr->elems.size() &&
                    arr->elems[static_cast<std::size_t>(i)].ref == arg_ref(args, 2);
                if (equal) arr->elems[static_cast<std::size_t>(i)] = args[3];
                ret_bool(out, equal);
                return true;
            }
            return false;
        }
        if (name == "get") {
            if (is_long) ret_long(out, stored().i64());
            else if (is_bool) ret_bool(out, stored().lo != 0u);
            else if (is_int) ret_int(out, stored().i32());
            else ret_ref(out, stored().ref);
            return true;
        }
        if (name == "set" || name == "lazySet") {
            if (args.size() > 1u) store(args[1]);
            ret_void(out);
            return true;
        }
        if (name == "getAndSet") {
            const VmValue old = stored();
            if (args.size() > 1u) store(args[1]);
            if (is_long) ret_long(out, old.i64());
            else if (is_bool) ret_bool(out, old.lo != 0u);
            else if (is_int) ret_int(out, old.i32());
            else ret_ref(out, old.ref);
            return true;
        }
        if (name == "compareAndSet" || name == "weakCompareAndSet") {
            const VmValue cur = stored();
            bool equal = false;
            if (is_long) equal = cur.i64() == arg_long(args, 1);
            else if (is_bool) equal = (cur.lo != 0u) == (arg_int(args, 1) != 0);
            else if (is_int) equal = cur.i32() == arg_int(args, 1);
            else equal = cur.ref == arg_ref(args, 1);
            if (equal && args.size() > 2u) store(args[2]);
            ret_bool(out, equal);
            return true;
        }
        if (is_int || is_long) {
            const std::int64_t cur = is_long ? stored().i64() : stored().i32();
            const auto finish = [&](std::int64_t v, bool return_new) {
                if (is_long) {
                    store(VmValue::wide(v));
                    ret_long(out, return_new ? v : cur);
                } else {
                    store(VmValue::integer(static_cast<std::int32_t>(v)));
                    ret_int(out, static_cast<std::int32_t>(return_new ? v : cur));
                }
            };
            if (name == "getAndIncrement") { finish(cur + 1, false); return true; }
            if (name == "incrementAndGet") { finish(cur + 1, true); return true; }
            if (name == "getAndDecrement") { finish(cur - 1, false); return true; }
            if (name == "decrementAndGet") { finish(cur - 1, true); return true; }
            if (name == "getAndAdd") { finish(cur + arg_int(args, 1), false); return true; }
            if (name == "addAndGet") { finish(cur + arg_int(args, 1), true); return true; }
        }
        return false;
    }

    // ---- java/util/ServiceLoader ----
    // Minimal provider discovery: the only service with a provider in the
    // image is kotlinx-coroutines' MainDispatcherFactory (Android).
    if (cls == "Ljava/util/ServiceLoader;") {
        if (name == "load") {
            const std::string service = vm.string_value_of(
                vm.get_field(arg_ref(args, 0), "__type", "Ljava/lang/String;").ref);
            const std::int32_t ref =
                vm.new_framework_object("Ljava/util/ServiceLoader;", "service-loader");
            if (VmFrameworkObject* fo = vm.framework_get(ref))
                fo->strings["service"] = service;
            ret_ref(out, ref);
            return true;
        }
        VmFrameworkObject* fo = vm.framework_get(receiver);
        if (!fo) return false;
        if (name == "reload") {
            ret_void(out);
            return true;
        }
        if (name == "iterator") {
            const std::string service =
                fo->strings.count("service") ? fo->strings["service"] : std::string();
            const std::int32_t it =
                vm.new_framework_object("Ljava/util/Iterator;", "iterator");
            VmFrameworkObject* itfo = vm.framework_get(it);
            if (itfo) itfo->ints["index"] = 0;
            if (service == "Lkotlinx/coroutines/internal/MainDispatcherFactory;") {
                const std::string prov =
                    "Lkotlinx/coroutines/android/AndroidDispatcherFactory;";
                if (vm.has_class(prov)) {
                    const std::int32_t inst = vm.alloc_object(prov);
                    const VmCallResult r = vm.invoke_virtual(inst, "<init>", "()V", {});
                    (void)r;
                    // Re-fetch after allocation (heap may have moved).
                    if (VmFrameworkObject* itfo2 = vm.framework_get(it))
                        itfo2->refs.push_back(inst);
                }
            }
            ret_ref(out, it);
            return true;
        }
        return false;
    }

    // ---- java/util collections ----
    if (cls == "Ljava/util/ArrayList;" || cls == "Ljava/util/AbstractList;" ||
        cls == "Ljava/util/List;" || cls == "Ljava/util/Collection;" ||
        cls == "Ljava/util/concurrent/CopyOnWriteArrayList;" ||
        cls == "Ljava/util/LinkedList;" ||
        cls == "Ljava/util/Collections$EmptyList;") {
        VmFrameworkObject& fo = ensure_kind(vm, receiver, "array-list");
        if (name == "<init>") {
            fo.refs.clear();
            if (args.size() > 1u) {
                if (const VmHeapObject* arr = vm.heap_get(args[1].ref)) {
                    if (arr->is_array) for (const auto& e : arr->elems) fo.refs.push_back(e.ref);
                } else if (VmFrameworkObject* other = vm.framework_get(args[1].ref)) {
                    fo.refs = other->refs;
                }
            }
            ret_void(out);
            return true;
        }
        if (name == "add") {
            if (sig == "(ILjava/lang/Object;)V") {
                const std::int32_t i = arg_int(args, 1);
                if (i < 0 || static_cast<std::size_t>(i) > fo.refs.size())
                    vm.throw_exception("Ljava/lang/IndexOutOfBoundsException;",
                                       std::to_string(i));
                fo.refs.insert(fo.refs.begin() + i, arg_ref(args, 2));
                ret_void(out);
            } else {
                fo.refs.push_back(arg_ref(args, 1));
                ret_bool(out, true);
            }
            return true;
        }
        if (name == "get") {
            const std::int32_t i = arg_int(args, 1);
            if (i < 0 || static_cast<std::size_t>(i) >= fo.refs.size())
                vm.throw_exception("Ljava/lang/IndexOutOfBoundsException;",
                                   std::to_string(i));
            ret_ref(out, fo.refs[static_cast<std::size_t>(i)]);
            return true;
        }
        if (name == "set") {
            const std::int32_t i = arg_int(args, 1);
            if (i < 0 || static_cast<std::size_t>(i) >= fo.refs.size())
                vm.throw_exception("Ljava/lang/IndexOutOfBoundsException;",
                                   std::to_string(i));
            const std::int32_t old = fo.refs[static_cast<std::size_t>(i)];
            fo.refs[static_cast<std::size_t>(i)] = arg_ref(args, 2);
            ret_ref(out, old);
            return true;
        }
        if (name == "remove") {
            if (sig == "(I)Ljava/lang/Object;") {
                const std::int32_t i = arg_int(args, 1);
                if (i < 0 || static_cast<std::size_t>(i) >= fo.refs.size())
                    vm.throw_exception("Ljava/lang/IndexOutOfBoundsException;",
                                       std::to_string(i));
                const std::int32_t old = fo.refs[static_cast<std::size_t>(i)];
                fo.refs.erase(fo.refs.begin() + i);
                ret_ref(out, old);
            } else {
                const auto it = std::find(fo.refs.begin(), fo.refs.end(), arg_ref(args, 1));
                if (it == fo.refs.end()) ret_bool(out, false);
                else { fo.refs.erase(it); ret_bool(out, true); }
            }
            return true;
        }
        if (name == "contains") {
            ret_bool(out, std::find(fo.refs.begin(), fo.refs.end(), arg_ref(args, 1)) !=
                              fo.refs.end());
            return true;
        }
        if (name == "size") { ret_int(out, static_cast<std::int32_t>(fo.refs.size())); return true; }
        if (name == "isEmpty") { ret_bool(out, fo.refs.empty()); return true; }
        if (name == "clear") { fo.refs.clear(); ret_void(out); return true; }
        if (name == "indexOf") {
            const auto it = std::find(fo.refs.begin(), fo.refs.end(), arg_ref(args, 1));
            ret_int(out, it == fo.refs.end()
                             ? -1
                             : static_cast<std::int32_t>(it - fo.refs.begin()));
            return true;
        }
        if (name == "toArray") {
            // Java semantics: a supplied array that fits is filled and
            // returned (preserving its component type); otherwise a new
            // array of the supplied component type (or Object[]) is made.
            std::int32_t ref = -1;
            VmHeapObject* target =
                args.size() > 1u ? vm.heap_get(arg_ref(args, 1)) : nullptr;
            if (target && target->is_array &&
                target->elems.size() >= fo.refs.size()) {
                ref = arg_ref(args, 1);
                for (std::size_t i = 0; i < fo.refs.size(); ++i)
                    target->elems[i] = VmValue::object(fo.refs[i]);
                if (target->elems.size() > fo.refs.size())
                    target->elems[fo.refs.size()] = VmValue::null_object();
            } else if (target && target->is_array) {
                ref = vm.alloc_array(target->elem_type, fo.refs.size());
                if (VmHeapObject* arr = vm.heap_get(ref))
                    for (std::size_t i = 0; i < fo.refs.size(); ++i)
                        arr->elems[i] = VmValue::object(fo.refs[i]);
            } else {
                ref = vm.alloc_array("Ljava/lang/Object;", fo.refs.size());
                if (VmHeapObject* arr = vm.heap_get(ref))
                    for (std::size_t i = 0; i < fo.refs.size(); ++i)
                        arr->elems[i] = VmValue::object(fo.refs[i]);
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "iterator" || name == "listIterator") {
            const std::int32_t ref =
                vm.new_framework_object("Ljava/util/Iterator;", "iterator");
            if (VmFrameworkObject* itfo = vm.framework_get(ref)) {
                itfo->refs = fo.refs;
                itfo->ints["index"] = 0;
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "addAll") {
            if (VmFrameworkObject* other = vm.framework_get(arg_ref(args, 1))) {
                fo.refs.insert(fo.refs.end(), other->refs.begin(), other->refs.end());
                ret_bool(out, !other->refs.empty());
                return true;
            }
            ret_bool(out, false);
            return true;
        }
        if (name == "subList") {
            const std::int32_t from = arg_int(args, 1), to = arg_int(args, 2);
            const std::int32_t ref = make_arraylist(vm);
            if (VmFrameworkObject* sub = vm.framework_get(ref)) {
                for (std::int32_t i = from; i < to && i < static_cast<std::int32_t>(fo.refs.size()); ++i)
                    if (i >= 0) sub->refs.push_back(fo.refs[static_cast<std::size_t>(i)]);
            }
            ret_ref(out, ref);
            return true;
        }
        return false;
    }
    if (cls == "Ljava/util/Iterator;" || cls == "Ljava/util/ListIterator;") {
        VmFrameworkObject* fo = vm.framework_get(receiver);
        if (!fo) return false;
        if (name == "hasNext") {
            ret_bool(out, fo->ints["index"] < static_cast<std::int64_t>(fo->refs.size()));
            return true;
        }
        if (name == "next") {
            const std::int64_t i = fo->ints["index"];
            if (i < 0 || i >= static_cast<std::int64_t>(fo->refs.size()))
                vm.throw_exception("Ljava/util/NoSuchElementException;", "");
            fo->ints["index"] = i + 1;
            ret_ref(out, fo->refs[static_cast<std::size_t>(i)]);
            return true;
        }
        if (name == "remove") {
            vm.throw_exception("Ljava/lang/UnsupportedOperationException;",
                               "iterator remove not bridged");
        }
        return false;
    }
    if (cls == "Ljava/util/HashMap;" || cls == "Ljava/util/LinkedHashMap;" ||
        cls == "Ljava/util/concurrent/ConcurrentHashMap;" ||
        cls == "Ljava/util/Collections$EmptyMap;" ||
        cls == "Ljava/util/AbstractMap;" || cls == "Ljava/util/Map;") {
        VmHeapObject* map_obj = vm.heap_get(receiver);
        if (name == "<init>") { ret_void(out); return true; }
        if (!map_obj) return false;
        if (name == "put") {
            const std::string key = vm_value_identity(vm, args.size() > 1u ? args[1] : VmValue{});
            const VmValue old = map_obj->fields.count(key)
                                    ? map_obj->fields[key]
                                    : VmValue::null_object();
            if (args.size() > 2u) map_obj->fields[key] = args[2];
            *out = old;
            return true;
        }
        if (name == "putIfAbsent") {
            const std::string key =
                vm_value_identity(vm, args.size() > 1u ? args[1] : VmValue{});
            const auto it = map_obj->fields.find(key);
            if (it != map_obj->fields.end()) {
                *out = it->second;
                return true;
            }
            if (args.size() > 2u) map_obj->fields[key] = args[2];
            ret_null(out);
            return true;
        }
        if (name == "get") {
            const std::string key = vm_value_identity(vm, args.size() > 0u ? args[0] : VmValue{});
            // get's receiver is args[0] itself for instance calls; the key
            // is args[1]. (Handled below by position.)
            (void)key;
            const std::string real_key =
                vm_value_identity(vm, args.size() > 1u ? args[1] : VmValue{});
            const auto it = map_obj->fields.find(real_key);
            if (it == map_obj->fields.end()) ret_null(out);
            else *out = it->second;
            return true;
        }
        if (name == "containsKey") {
            ret_bool(out, map_obj->fields.count(
                              vm_value_identity(vm, args.size() > 1u ? args[1] : VmValue{})) != 0u);
            return true;
        }
        if (name == "containsValue") {
            bool found = false;
            const VmValue want = args.size() > 1u ? args[1] : VmValue{};
            for (const auto& [k, v] : map_obj->fields)
                if (vm_values_equal(vm, v, want)) found = true;
            ret_bool(out, found);
            return true;
        }
        if (name == "remove") {
            const std::string key =
                vm_value_identity(vm, args.size() > 1u ? args[1] : VmValue{});
            const auto it = map_obj->fields.find(key);
            if (it == map_obj->fields.end()) { ret_null(out); return true; }
            *out = it->second;
            map_obj->fields.erase(it);
            return true;
        }
        if (name == "size") { ret_int(out, static_cast<std::int32_t>(map_obj->fields.size())); return true; }
        if (name == "isEmpty") { ret_bool(out, map_obj->fields.empty()); return true; }
        if (name == "clear") { map_obj->fields.clear(); ret_void(out); return true; }
        if (name == "keySet") {
            const std::int32_t ref = make_arraylist(vm);
            // Copy identities first: alloc_string may reallocate the heap
            // vector, invalidating map_obj and its fields iteration.
            std::vector<std::string> identities;
            for (const auto& [k, v] : map_obj->fields) {
                (void)v;
                identities.push_back(k);
            }
            if (VmFrameworkObject* list = vm.framework_get(ref)) {
                for (const auto& k : identities) {
                    if (k.rfind("s:", 0) == 0)
                        list->refs.push_back(vm.alloc_string(k.substr(2)));
                    else if (k.rfind("r:", 0) == 0)
                        list->refs.push_back(std::stoi(k.substr(2)));
                    else
                        list->refs.push_back(vm.alloc_string(k.substr(2)));
                }
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "values") {
            const std::int32_t ref = make_arraylist(vm);
            if (VmFrameworkObject* list = vm.framework_get(ref))
                for (const auto& [k, v] : map_obj->fields) {
                    (void)k;
                    list->refs.push_back(v.ref);
                }
            ret_ref(out, ref);
            return true;
        }
        return false;
    }
    if (cls == "Ljava/util/HashSet;" || cls == "Ljava/util/Set;" ||
        cls == "Ljava/util/concurrent/CopyOnWriteArraySet;" ||
        cls == "Ljava/util/Collections$EmptySet;" ||
        cls == "Ljava/util/LinkedHashSet;") {
        VmHeapObject* set_obj = vm.heap_get(receiver);
        if (name == "<init>") { ret_void(out); return true; }
        if (!set_obj) return false;
        if (name == "add") {
            const std::string key =
                vm_value_identity(vm, args.size() > 1u ? args[1] : VmValue{});
            const bool is_new = set_obj->fields.count(key) == 0u;
            set_obj->fields[key] = args.size() > 1u ? args[1] : VmValue::null_object();
            ret_bool(out, is_new);
            return true;
        }
        if (name == "contains") {
            ret_bool(out, set_obj->fields.count(
                              vm_value_identity(vm, args.size() > 1u ? args[1] : VmValue{})) != 0u);
            return true;
        }
        if (name == "remove") {
            const std::string key =
                vm_value_identity(vm, args.size() > 1u ? args[1] : VmValue{});
            ret_bool(out, set_obj->fields.erase(key) != 0u);
            return true;
        }
        if (name == "size") { ret_int(out, static_cast<std::int32_t>(set_obj->fields.size())); return true; }
        if (name == "isEmpty") { ret_bool(out, set_obj->fields.empty()); return true; }
        if (name == "clear") { set_obj->fields.clear(); ret_void(out); return true; }
        if (name == "iterator") {
            const std::int32_t ref =
                vm.new_framework_object("Ljava/util/Iterator;", "iterator");
            if (VmFrameworkObject* itfo = vm.framework_get(ref)) {
                for (const auto& [k, v] : set_obj->fields) {
                    (void)k;
                    itfo->refs.push_back(v.ref);
                }
                itfo->ints["index"] = 0;
            }
            ret_ref(out, ref);
            return true;
        }
        return false;
    }
    if (cls == "Ljava/util/Arrays;") {
        if (name == "asList") {
            const std::int32_t ref = make_arraylist(vm);
            if (VmFrameworkObject* list = vm.framework_get(ref)) {
                if (const VmHeapObject* arr = vm.heap_get(arg_ref(args, 0)))
                    for (const auto& e : arr->elems) list->refs.push_back(e.ref);
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "toString") {
            const VmHeapObject* arr = vm.heap_get(arg_ref(args, 0));
            std::string s = "[";
            bool first = true;
            if (arr)
                for (const auto& e : arr->elems) {
                    if (!first) s += ", ";
                    first = false;
                    s += vm_value_to_string(vm, e);
                }
            s += "]";
            ret_string(vm, out, s);
            return true;
        }
        if (name == "equals") {
            const VmHeapObject* a = vm.heap_get(arg_ref(args, 0));
            const VmHeapObject* b = vm.heap_get(arg_ref(args, 1));
            if (!a || !b) { ret_bool(out, a == b); return true; }
            if (a->elems.size() != b->elems.size()) { ret_bool(out, false); return true; }
            for (std::size_t i = 0; i < a->elems.size(); ++i)
                if (!vm_values_equal(vm, a->elems[i], b->elems[i])) {
                    ret_bool(out, false);
                    return true;
                }
            ret_bool(out, true);
            return true;
        }
        if (name == "copyOf") {
            const VmHeapObject* src = vm.heap_get(arg_ref(args, 0));
            const std::int32_t len = arg_int(args, 1);
            std::string elem = src ? src->elem_type : "I";
            // copyOf(T[], int, Class<? extends T[]>): the Class argument
            // is the runtime component type of the result.
            if (args.size() > 2u && args[2].ref >= 0) {
                const VmValue type =
                    vm.get_field(args[2].ref, "__type", "Ljava/lang/String;");
                const std::string desc = vm.string_value_of(type.ref);
                if (desc.size() > 1u && desc.front() == '[') elem = desc.substr(1);
                else if (!desc.empty()) elem = desc;
            }
            const std::int32_t ref =
                vm.alloc_array(elem.empty() ? "I" : elem,
                               static_cast<std::size_t>(std::max(0, len)));
            if (VmHeapObject* dst = vm.heap_get(ref); src && dst) {
                for (std::size_t i = 0; i < dst->elems.size() && i < src->elems.size(); ++i)
                    dst->elems[i] = src->elems[i];
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "copyOfRange") {
            const VmHeapObject* src = vm.heap_get(arg_ref(args, 0));
            const std::int32_t from = arg_int(args, 1);
            const std::int32_t to = arg_int(args, 2);
            if (from < 0 || to < from)
                vm.throw_exception("Ljava/lang/ArrayIndexOutOfBoundsException;",
                                   "from=" + std::to_string(from) +
                                       " to=" + std::to_string(to));
            std::string elem = src ? src->elem_type : "Ljava/lang/Object;";
            if (args.size() > 3u && args[3].ref >= 0) {
                const VmValue type =
                    vm.get_field(args[3].ref, "__type", "Ljava/lang/String;");
                const std::string desc = vm.string_value_of(type.ref);
                if (desc.size() > 1u && desc.front() == '[') elem = desc.substr(1);
                else if (!desc.empty()) elem = desc;
            }
            const std::int32_t ref =
                vm.alloc_array(elem.empty() ? "Ljava/lang/Object;" : elem,
                               static_cast<std::size_t>(to - from));
            if (VmHeapObject* dst = vm.heap_get(ref); src && dst) {
                for (std::size_t i = 0; i < dst->elems.size(); ++i) {
                    const std::size_t sidx = static_cast<std::size_t>(from) + i;
                    if (sidx < src->elems.size()) dst->elems[i] = src->elems[sidx];
                }
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "fill") {
            if (VmHeapObject* arr = vm.heap_get(arg_ref(args, 0))) {
                if (args.size() >= 4u) {
                    // fill(T[] a, int fromIndex, int toIndex, T val)
                    const std::int32_t from = arg_int(args, 1);
                    const std::int32_t to = arg_int(args, 2);
                    if (from < 0 || to < from ||
                        to > static_cast<std::int32_t>(arr->elems.size()))
                        vm.throw_exception(
                            "Ljava/lang/ArrayIndexOutOfBoundsException;",
                            "from=" + std::to_string(from) +
                                " to=" + std::to_string(to));
                    for (std::int32_t i = from; i < to; ++i)
                        arr->elems[static_cast<std::size_t>(i)] = args[3];
                } else {
                    for (auto& e : arr->elems)
                        e = args.size() > 1u ? args[1] : VmValue{};
                }
            }
            ret_void(out);
            return true;
        }
        if (name == "sort") {
            if (VmHeapObject* arr = vm.heap_get(arg_ref(args, 0))) {
                std::sort(arr->elems.begin(), arr->elems.end(),
                          [](const VmValue& a, const VmValue& b) {
                              return a.i32() < b.i32();
                          });
            }
            ret_void(out);
            return true;
        }
        return false;
    }
    if (cls == "Ljava/util/Collections;") {
        if (name == "emptyList") {
            ret_ref(out, make_arraylist(vm));
            return true;
        }
        if (name == "emptySet") {
            ret_ref(out, vm.new_framework_object("Ljava/util/HashSet;", "array-list"));
            return true;
        }
        if (name == "emptyMap") {
            ret_ref(out, vm.new_framework_object("Ljava/util/HashMap;", "hash-map"));
            return true;
        }
        if (name == "singletonList") {
            const std::int32_t ref = make_arraylist(vm);
            if (VmFrameworkObject* list = vm.framework_get(ref))
                list->refs.push_back(arg_ref(args, 0));
            ret_ref(out, ref);
            return true;
        }
        if (name == "unmodifiableList" || name == "unmodifiableCollection" ||
            name == "unmodifiableSet" || name == "unmodifiableMap") {
            // Pass-through (mutations are not rejected) — counted so run
            // reports show the gap instead of hiding it.
            vm.note_framework_default(cls);
            ret_ref(out, arg_ref(args, 0));
            return true;
        }
        if (name == "frequency") {
            std::int32_t count = 0;
            if (VmFrameworkObject* list = vm.framework_get(arg_ref(args, 0)))
                for (const std::int32_t r : list->refs)
                    if (r == arg_ref(args, 1)) ++count;
            ret_int(out, count);
            return true;
        }
        return false;
    }
    if (cls == "Ljava/util/Objects;") {
        if (name == "equals") {
            ret_bool(out, vm_values_equal(vm, args[0], args.size() > 1u ? args[1] : VmValue{}));
            return true;
        }
        if (name == "hashCode") {
            if (args[0].ref >= 0 && vm.heap_get(args[0].ref) &&
                vm.heap_get(args[0].ref)->is_string)
                ret_int(out, java_string_hash(vm.string_value_of(args[0].ref)));
            else
                ret_int(out, args[0].ref + 1);
            return true;
        }
        if (name == "toString") {
            if (args[0].ref < 0) ret_string(vm, out, "null");
            else ret_string(vm, out, vm_value_to_string(vm, args[0]));
            return true;
        }
        if (name == "requireNonNull") {
            if (args[0].ref < 0)
                vm.throw_exception("Ljava/lang/NullPointerException;", "");
            ret_ref(out, args[0].ref);
            return true;
        }
        return false;
    }
    if (cls == "Ljava/util/UUID;") {
        if (name == "randomUUID") {
            unsigned char bytes[16] = {};
            std::ifstream rnd("/dev/urandom", std::ios::binary);
            if (rnd) rnd.read(reinterpret_cast<char*>(bytes), 16);
            else {
                static thread_local std::mt19937_64 rng(std::random_device{}());
                const std::uint64_t v = rng();
                std::memcpy(bytes, &v, 8);
                std::memcpy(bytes + 8, &v, 8);
            }
            bytes[6] = static_cast<unsigned char>((bytes[6] & 0x0fu) | 0x40u);
            bytes[8] = static_cast<unsigned char>((bytes[8] & 0x3fu) | 0x80u);
            char buf[64];
            std::snprintf(buf, sizeof(buf),
                          "%02x%02x%02x%02x-%02x%02x-%02x%02x-%02x%02x-%02x%02x%02x%02x%02x%02x",
                          bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5],
                          bytes[6], bytes[7], bytes[8], bytes[9], bytes[10], bytes[11],
                          bytes[12], bytes[13], bytes[14], bytes[15]);
            const std::int32_t ref = vm.new_framework_object("Ljava/util/UUID;", "uuid");
            if (VmFrameworkObject* fo = vm.framework_get(ref)) fo->text = buf;
            ret_ref(out, ref);
            return true;
        }
        if (name == "toString") {
            if (VmFrameworkObject* fo = vm.framework_get(receiver)) {
                ret_string(vm, out, fo->text);
                return true;
            }
        }
        return false;
    }
    if (cls == "Ljava/lang/Runtime;") {
        if (name == "getRuntime") {
            const std::int32_t ref =
                vm.new_framework_object("Ljava/lang/Runtime;", "runtime");
            ret_ref(out, ref);
            return true;
        }
        if (name == "availableProcessors") {
            ret_int(out, static_cast<std::int32_t>(std::thread::hardware_concurrency() ? std::thread::hardware_concurrency() : 1u));
            return true;
        }
        if (name == "totalMemory" || name == "maxMemory" || name == "freeMemory") {
#if defined(__linux__)
            struct sysinfo info {};
            if (::sysinfo(&info) == 0) {
                const std::int64_t unit = info.mem_unit;
                if (name == "freeMemory")
                    ret_long(out, static_cast<std::int64_t>(info.freeram) * unit);
                else
                    ret_long(out, static_cast<std::int64_t>(info.totalram) * unit);
                return true;
            }
#endif
            vm.note_framework_default(cls);
            ret_long(out, 0);
            return true;
        }
        return false;
    }
    if (cls == "Ljava/lang/Process;") {  // android.os.Process also lands here by name? no: android/os/Process handled in android surface
        return false;
    }
    return false;
}

}  // namespace

bool handle_java_surface(AndroidFramework::State& state, DexVm& vm,
                         const std::string& class_name, const std::string& name,
                         const std::string& signature,
                         const std::vector<VmValue>& args, VmValue* out,
                         std::string* error) {
    return handle_java_surface_impl(state, vm, class_name, name, signature, args, out,
                                    error);
}

}  // namespace finn::android
