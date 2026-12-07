// Android-specific framework surface (android.*) plus the top-level
// dispatch policy shared with framework.cpp. See framework.hpp.

#include "android/framework_internal.hpp"

#include "android/microg_provider.hpp"

#include <sys/stat.h>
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
#include <filesystem>
#include <fstream>
#include <set>
#include <thread>

namespace fs = std::filesystem;

namespace finn::android {
namespace {

using State = AndroidFramework::State;

std::string data_dir_of(DexVm& vm) { return vm.config().data_dir; }

std::int32_t make_file_object(DexVm& vm, const std::string& path) {
    const std::int32_t ref = vm.new_framework_object("Ljava/io/File;", "file");
    if (VmFrameworkObject* fo = vm.framework_get(ref)) fo->text = path;
    vm.set_field(ref, "path", VmValue::object(vm.alloc_string(path)),
                 "Ljava/lang/String;");
    return ref;
}

std::int32_t make_string_array(DexVm& vm, const std::vector<std::string>& items) {
    const std::int32_t ref = vm.alloc_array("Ljava/lang/String;", items.size());
    if (VmHeapObject* arr = vm.heap_get(ref))
        for (std::size_t i = 0; i < items.size(); ++i)
            arr->elems[i] = VmValue::object(vm.alloc_string(items[i]));
    return ref;
}

std::string prefs_escape(const std::string& s) {
    std::string out;
    for (char c : s) {
        if (c == '\\') out += "\\\\";
        else if (c == '\t') out += "\\t";
        else if (c == '\n') out += "\\n";
        else if (c == '\r') out += "\\r";
        else out.push_back(c);
    }
    return out;
}

std::string prefs_unescape(const std::string& s) {
    std::string out;
    for (std::size_t i = 0; i < s.size(); ++i) {
        if (s[i] == '\\' && i + 1u < s.size()) {
            const char n = s[++i];
            out.push_back(n == 't' ? '\t' : n == 'n' ? '\n' : n == 'r' ? '\r' : n);
        } else {
            out.push_back(s[i]);
        }
    }
    return out;
}

std::string sanitize_prefs_name(const std::string& name) {
    std::string out;
    for (char c : name) {
        const unsigned char uc = static_cast<unsigned char>(c);
        out.push_back((std::isalnum(uc) || c == '.' || c == '_' || c == '-') ? c : '_');
    }
    return out.empty() ? "preferences" : out;
}

// Builds a TypedArray framework object for obtainStyledAttributes calls:
// the styleable attr ids come from the int[] argument; the theme is the
// explicit style id argument when the overload carries one, else the
// activity theme.
std::int32_t make_typed_array(AndroidFramework::State& st, DexVm& vm,
                              const std::vector<VmValue>& args,
                              const std::string& sig) {
    std::uint32_t theme = st.host.activity_theme;
    std::vector<std::uint32_t> attrs;
    for (std::size_t i = 1; i < args.size(); ++i) {
        const VmHeapObject* o = vm.heap_get(args[i].ref);
        if (o && o->is_array) {
            if (sig.rfind("(I", 0) == 0 && i == 1u)
                theme = static_cast<std::uint32_t>(arg_int(args, 1));
            attrs.reserve(o->elems.size());
            for (const auto& e : o->elems)
                attrs.push_back(static_cast<std::uint32_t>(e.i32()));
            break;
        }
    }
    const std::int32_t ref =
        vm.new_framework_object("Landroid/content/res/TypedArray;", "typed-array");
    if (VmFrameworkObject* fo = vm.framework_get(ref)) {
        fo->ints["count"] = static_cast<std::int64_t>(attrs.size());
        fo->ints["theme"] = theme;
        for (std::size_t i = 0; i < attrs.size(); ++i)
            fo->ints["attr" + std::to_string(i)] = attrs[i];
    }
    return ref;
}

fs::path prefs_path(DexVm& vm, const std::string& prefs_name) {
    return fs::path(data_dir_of(vm)) / "shared_prefs" /
           (sanitize_prefs_name(prefs_name) + ".finnprefs");
}

void prefs_load(DexVm& vm, std::int32_t ref) {
    VmFrameworkObject* fo = vm.framework_get(ref);
    if (!fo || fo->ints["loaded"]) return;
    fo->ints["loaded"] = 1;
    std::ifstream in(prefs_path(vm, fo->strings["name"]));
    if (!in) return;
    std::string line;
    if (!vm.heap_get(ref)) return;
    while (std::getline(in, line)) {
        // format: <type>\t<key>\t<value>   type: S string, N numeric "lo,hi"
        const std::size_t t1 = line.find('\t');
        if (t1 == std::string::npos) continue;
        const std::size_t t2 = line.find('\t', t1 + 1u);
        if (t2 == std::string::npos) continue;
        const std::string type = line.substr(0, t1);
        const std::string key = prefs_unescape(line.substr(t1 + 1u, t2 - t1 - 1u));
        const std::string value = line.substr(t2 + 1u);
        // Re-fetch the heap object per entry: alloc_string may reallocate
        // the heap vector and invalidate any cached pointer.
        VmHeapObject* obj = vm.heap_get(ref);
        if (!obj) return;
        if (type == "S") {
            const VmValue sv =
                VmValue::object(vm.alloc_string(prefs_unescape(value)));
            if (VmHeapObject* fresh = vm.heap_get(ref)) fresh->fields[key] = sv;
        } else if (type == "N") {
            const std::size_t comma = value.find(',');
            VmValue v;
            if (comma != std::string::npos) {
                v.lo = static_cast<std::uint32_t>(std::stoul(value.substr(0, comma)));
                v.hi = static_cast<std::uint32_t>(std::stoul(value.substr(comma + 1u)));
            }
            obj->fields[key] = v;
        }
    }
}

bool prefs_flush(DexVm& vm, std::int32_t ref) {
    VmFrameworkObject* fo = vm.framework_get(ref);
    VmHeapObject* obj = vm.heap_get(ref);
    if (!fo || !obj) return false;
    const fs::path path = prefs_path(vm, fo->strings["name"]);
    std::error_code ec;
    fs::create_directories(path.parent_path(), ec);
    std::ofstream out(path, std::ios::trunc);
    if (!out) return false;
    for (const auto& [key, value] : obj->fields) {
        if (value.ref >= 0 && vm.heap_get(value.ref) &&
            vm.heap_get(value.ref)->is_string) {
            out << "S\t" << prefs_escape(key) << "\t"
                << prefs_escape(vm.string_value_of(value.ref)) << "\n";
        } else if (value.ref >= 0) {
            out << "S\t" << prefs_escape(key) << "\t"
                << prefs_escape("@" + std::to_string(value.ref)) << "\n";
        } else {
            out << "N\t" << prefs_escape(key) << "\t" << value.lo << "," << value.hi
                << "\n";
        }
    }
    return static_cast<bool>(out);
}

std::int32_t make_package_info(DexVm& vm, const FrameworkPackage& pkg, bool with_actions) {
    const std::int32_t ref =
        vm.new_framework_object("Landroid/content/pm/PackageInfo;", "package-info");
    vm.set_field(ref, "packageName", VmValue::object(vm.alloc_string(pkg.package_name)),
                 "Ljava/lang/String;");
    vm.set_field(ref, "versionName", VmValue::object(vm.alloc_string(pkg.version_name)),
                 "Ljava/lang/String;");
    vm.set_field(ref, "versionCode", VmValue::integer(
                                         static_cast<std::int32_t>(pkg.version_code)),
                 "I");
    if (with_actions && !pkg.main_activity.empty()) {
        const std::int32_t ai_ref = vm.new_framework_object(
            "Landroid/content/pm/ActivityInfo;", "activity-info");
        vm.set_field(ai_ref, "packageName",
                     VmValue::object(vm.alloc_string(pkg.package_name)),
                     "Ljava/lang/String;");
        vm.set_field(ai_ref, "name",
                     VmValue::object(vm.alloc_string(pkg.main_activity)),
                     "Ljava/lang/String;");
        const std::int32_t arr = vm.alloc_array("Landroid/content/pm/ActivityInfo;", 1);
        if (VmHeapObject* a = vm.heap_get(arr))
            a->elems[0] = VmValue::object(ai_ref);
        vm.set_field(ref, "activities", VmValue::object(arr),
                     "[Landroid/content/pm/ActivityInfo;");
    }
    return ref;
}

std::string join_path(const std::string& a, const std::string& b) {
    if (a.empty()) return b;
    if (!a.empty() && a.back() == '/') return a + b;
    return a + "/" + b;
}

bool handle_context_surface(State& st, DexVm& vm, const std::string& name,
                            const std::string& sig, const std::vector<VmValue>& args,
                            VmValue* out);

bool handle_android_surface_impl(State& st, DexVm& vm, const std::string& cls,
                                 const std::string& name, const std::string& sig,
                                 const std::vector<VmValue>& args, VmValue* out,
                                 std::string* error) {
    (void)error;
    const std::int32_t receiver = args.empty() ? -1 : args[0].ref;
    VmFrameworkObject* rfo = receiver >= 0 ? vm.framework_get(receiver) : nullptr;

    // ---- android/util/Log ----
    if (cls == "Landroid/util/Log;") {
        if (name == "d" || name == "i" || name == "w" || name == "e" || name == "v" ||
            name == "wtf") {
            vm.log_line("Log." + name + "/" + arg_string(vm, args, 0) + ": " +
                        arg_string(vm, args, 1));
            ret_int(out, 0);
            return true;
        }
        if (name == "println") {
            vm.log_line("Log.println/" + arg_string(vm, args, 1) + ": " +
                        arg_string(vm, args, 2));
            ret_int(out, 0);
            return true;
        }
        if (name == "isLoggable") { ret_bool(out, true); return true; }
        if (name == "getStackTraceString") {
            ret_string(vm, out, "");
            return true;
        }
        return false;
    }

    // ---- android/os/Bundle ----
    if (cls == "Landroid/os/Bundle;" || (rfo && rfo->kind == "bundle")) {
        if (name == "<init>") {
            ensure_kind(vm, receiver, "bundle");
            if (args.size() > 1u) {
                if (VmHeapObject* other = vm.heap_get(arg_ref(args, 1))) {
                    if (VmHeapObject* dst = vm.heap_get(receiver))
                        dst->fields = other->fields;
                }
            }
            ret_void(out);
            return true;
        }
        VmHeapObject* obj = vm.heap_get(receiver);
        if (!obj) return false;
        const std::string key = arg_string(vm, args, 1);
        if (name.rfind("put", 0) == 0) {
            if (args.size() > 2u) obj->fields[key] = args[2];
            ret_void(out);
            return true;
        }
        if (name == "getString") {
            const auto it = obj->fields.find(key);
            if (it == obj->fields.end() || it->second.ref < 0) {
                if (args.size() > 2u) *out = args[2];
                else ret_null(out);
            } else {
                *out = it->second;
            }
            return true;
        }
        if (name == "getInt") {
            const auto it = obj->fields.find(key);
            ret_int(out, it == obj->fields.end()
                             ? (args.size() > 2u ? arg_int(args, 2) : 0)
                             : it->second.i32());
            return true;
        }
        if (name == "getLong") {
            const auto it = obj->fields.find(key);
            ret_long(out, it == obj->fields.end()
                              ? (args.size() > 2u ? arg_long(args, 2) : 0)
                              : it->second.i64());
            return true;
        }
        if (name == "getBoolean") {
            const auto it = obj->fields.find(key);
            ret_bool(out, it != obj->fields.end() && it->second.lo != 0u);
            return true;
        }
        if (name == "getDouble" || name == "getFloat") {
            const auto it = obj->fields.find(key);
            if (it == obj->fields.end()) {
                ret_double(out, 0.0);
            } else if (name == "getDouble") {
                ret_double(out, it->second.f64());
            } else {
                ret_float(out, it->second.f32());
            }
            return true;
        }
        if (name == "containsKey") {
            ret_bool(out, obj->fields.count(key) != 0u);
            return true;
        }
        if (name == "remove") {
            const auto it = obj->fields.find(key);
            if (it == obj->fields.end()) ret_null(out);
            else { *out = it->second; obj->fields.erase(it); }
            return true;
        }
        if (name == "size") { ret_int(out, static_cast<std::int32_t>(obj->fields.size())); return true; }
        if (name == "isEmpty") { ret_bool(out, obj->fields.empty()); return true; }
        if (name == "clear") { obj->fields.clear(); ret_void(out); return true; }
        if (name == "keySet") {
            std::vector<std::string> keys;
            for (const auto& [k, v] : obj->fields) { (void)v; keys.push_back(k); }
            const std::int32_t ref = make_string_array(vm, keys);
            // keySet must be a Set; a String[] holder is wrapped below by
            // returning an ArrayList of the same keys.
            const std::int32_t list = vm.new_framework_object("Ljava/util/HashSet;", "array-list");
            if (VmFrameworkObject* fo = vm.framework_get(list))
                for (const auto& k : keys) fo->refs.push_back(vm.alloc_string(k));
            (void)ref;
            ret_ref(out, list);
            return true;
        }
        if (name == "get" || name == "getParcelable" || name == "getSerializable") {
            const auto it = obj->fields.find(key);
            if (it == obj->fields.end()) ret_null(out);
            else *out = it->second;
            return true;
        }
        if (name == "putAll") {
            if (VmHeapObject* other = vm.heap_get(arg_ref(args, 1)))
                for (const auto& [k, v] : other->fields) obj->fields[k] = v;
            ret_void(out);
            return true;
        }
        return false;
    }

    // ---- android/content/Intent ----
    if (cls == "Landroid/content/Intent;" || (rfo && rfo->kind == "intent")) {
        if (name == "<init>") {
            VmFrameworkObject& fo = ensure_kind(vm, receiver, "intent");
            fo.strings.clear();
            fo.ints["flags"] = 0;
            if (fo.refs.empty())
                fo.refs.push_back(
                    vm.new_framework_object("Landroid/os/Bundle;", "bundle"));
            if (sig == "(Ljava/lang/String;)V")
                fo.strings["action"] = arg_string(vm, args, 1);
            else if (sig == "(Ljava/lang/String;Landroid/net/Uri;)V") {
                fo.strings["action"] = arg_string(vm, args, 1);
                fo.strings["data"] = vm_value_to_string(vm, args[2]);
            } else if (sig == "(Landroid/content/Context;Ljava/lang/Class;)V") {
                fo.strings["component_class"] =
                    vm.string_value_of(vm.get_field(arg_ref(args, 2), "__type",
                                                     "Ljava/lang/String;").ref);
            } else if (sig == "(Landroid/content/Intent;)V") {
                if (VmFrameworkObject* other = vm.framework_get(arg_ref(args, 1))) {
                    fo.strings = other->strings;
                    fo.ints = other->ints;
                }
            }
            ret_void(out);
            return true;
        }
        VmFrameworkObject* fo = vm.framework_get(receiver);
        if (!fo) return false;
        auto extras_bundle = [&]() -> VmHeapObject* {
            if (fo->refs.empty())
                fo->refs.push_back(
                    vm.new_framework_object("Landroid/os/Bundle;", "bundle"));
            return vm.heap_get(fo->refs[0]);
        };
        if (name == "getAction") { ret_string(vm, out, fo->strings["action"]); return true; }
        if (name == "setAction") {
            fo->strings["action"] = arg_string(vm, args, 1);
            ret_ref(out, receiver);
            return true;
        }
        if (name == "getPackage") { ret_string(vm, out, fo->strings["package"]); return true; }
        if (name == "setPackage") {
            fo->strings["package"] = arg_string(vm, args, 1);
            ret_ref(out, receiver);
            return true;
        }
        if (name == "getDataString") { ret_string(vm, out, fo->strings["data"]); return true; }
        if (name == "setData") {
            fo->strings["data"] = vm_value_to_string(vm, args[1]);
            ret_ref(out, receiver);
            return true;
        }
        if (name == "setDataAndType") {
            fo->strings["data"] = vm_value_to_string(vm, args[1]);
            fo->strings["type"] = arg_string(vm, args, 2);
            ret_ref(out, receiver);
            return true;
        }
        if (name == "getType") { ret_string(vm, out, fo->strings["type"]); return true; }
        if (name == "setType") {
            fo->strings["type"] = arg_string(vm, args, 1);
            ret_ref(out, receiver);
            return true;
        }
        if (name == "setComponent") {
            fo->refs.resize(2, -1);
            fo->refs[1] = arg_ref(args, 1);
            ret_ref(out, receiver);
            return true;
        }
        if (name == "getComponent") {
            fo->refs.resize(2, -1);
            ret_ref(out, fo->refs[1]);
            return true;
        }
        if (name == "setClassName") {
            fo->strings["package"] = arg_string(vm, args, 1);
            fo->strings["component_class"] = arg_string(vm, args, 2);
            ret_ref(out, receiver);
            return true;
        }
        if (name == "getFlags") { ret_int(out, static_cast<std::int32_t>(fo->ints["flags"])); return true; }
        if (name == "setFlags") {
            fo->ints["flags"] = arg_int(args, 1);
            ret_ref(out, receiver);
            return true;
        }
        if (name == "addFlags") {
            fo->ints["flags"] |= arg_int(args, 1);
            ret_ref(out, receiver);
            return true;
        }
        if (name == "putExtra") {
            if (VmHeapObject* bundle = extras_bundle())
                bundle->fields[arg_string(vm, args, 1)] =
                    args.size() > 2u ? args[2] : VmValue{};
            ret_ref(out, receiver);
            return true;
        }
        if (name == "putExtras") {
            if (VmHeapObject* bundle = extras_bundle())
                if (VmHeapObject* other = vm.heap_get(arg_ref(args, 1)))
                    for (const auto& [k, v] : other->fields) bundle->fields[k] = v;
            ret_ref(out, receiver);
            return true;
        }
        if (name == "getStringExtra") {
            if (VmHeapObject* bundle = extras_bundle()) {
                const auto it = bundle->fields.find(arg_string(vm, args, 1));
                if (it != bundle->fields.end() && it->second.ref >= 0) {
                    *out = it->second;
                    return true;
                }
            }
            ret_null(out);
            return true;
        }
        if (name == "getIntExtra") {
            if (VmHeapObject* bundle = extras_bundle()) {
                const auto it = bundle->fields.find(arg_string(vm, args, 1));
                if (it != bundle->fields.end()) {
                    ret_int(out, it->second.i32());
                    return true;
                }
            }
            ret_int(out, args.size() > 2u ? arg_int(args, 2) : 0);
            return true;
        }
        if (name == "getBooleanExtra") {
            if (VmHeapObject* bundle = extras_bundle()) {
                const auto it = bundle->fields.find(arg_string(vm, args, 1));
                if (it != bundle->fields.end()) {
                    ret_bool(out, it->second.lo != 0u);
                    return true;
                }
            }
            ret_bool(out, args.size() > 2u && arg_int(args, 2) != 0);
            return true;
        }
        if (name == "hasExtra") {
            bool has = false;
            if (VmHeapObject* bundle = extras_bundle())
                has = bundle->fields.count(arg_string(vm, args, 1)) != 0u;
            ret_bool(out, has);
            return true;
        }
        if (name == "removeExtra") {
            if (VmHeapObject* bundle = extras_bundle())
                bundle->fields.erase(arg_string(vm, args, 1));
            ret_ref(out, receiver);
            return true;
        }
        if (name == "getExtras") {
            (void)extras_bundle();
            ret_ref(out, fo->refs[0]);
            return true;
        }
        if (name == "toString") {
            ret_string(vm, out, "Intent{act=" + fo->strings["action"] +
                                    " pkg=" + fo->strings["package"] + "}");
            return true;
        }
        return false;
    }
    if (cls == "Landroid/content/ComponentName;") {
        if (name == "<init>") {
            VmFrameworkObject& fo = ensure_kind(vm, receiver, "component-name");
            if (args.size() > 1u) fo.strings["package"] = arg_string(vm, args, 1);
            if (args.size() > 2u) fo.strings["class"] = arg_string(vm, args, 2);
            ret_void(out);
            return true;
        }
        if (VmFrameworkObject* fo = vm.framework_get(receiver)) {
            if (name == "getPackageName") { ret_string(vm, out, fo->strings["package"]); return true; }
            if (name == "getClassName") { ret_string(vm, out, fo->strings["class"]); return true; }
        }
        return false;
    }

    // ---- Context family (declared class or context-kind receiver) ----
    const bool context_decl =
        cls == "Landroid/content/Context;" || cls == "Landroid/content/ContextWrapper;" ||
        cls == "Landroid/view/ContextThemeWrapper;" ||
        cls == "Landroid/app/Activity;" || cls == "Landroid/app/Service;" ||
        cls == "Landroid/app/Application;";
    const bool context_receiver =
        rfo && (rfo->kind == "activity" || rfo->kind == "application" ||
                rfo->kind == "context" || rfo->kind == "service");
    if (context_decl || context_receiver) {
        if (handle_context_surface(st, vm, name, sig, args, out)) return true;
        // Activity-only surface when the declared class is Activity (or the
        // receiver is an activity): getIntent/setContentView/etc.
        if (cls == "Landroid/app/Activity;" || (rfo && rfo->kind == "activity")) {
            if (name == "attach") {
                // Activity.attach(Context): installs the base context.
                // OnContextAvailableListeners are dispatched later by
                // ComponentActivity.onCreate bytecode (after its
                // SavedStateRegistry restore), not here.
                const std::int32_t ctx_ref = arg_ref(args, 1);
                vm.set_field(receiver, "mBase", VmValue::object(ctx_ref),
                             "Landroid/content/Context;");
                ret_void(out);
                return true;
            }
            if (name == "getIntent") {
                if (rfo && !rfo->refs.empty()) ret_ref(out, rfo->refs[0]);
                else ret_null(out);
                return true;
            }
            if (name == "setIntent") {
                VmFrameworkObject& fo = ensure_kind(vm, receiver, "activity");
                if (fo.refs.empty()) fo.refs.push_back(arg_ref(args, 1));
                else fo.refs[0] = arg_ref(args, 1);
                ret_void(out);
                return true;
            }
            if (name == "setContentView") {
                if (sig == "(I)V") {
                    const std::uint32_t id = static_cast<std::uint32_t>(arg_int(args, 1));
                    std::optional<std::pair<std::string, std::string>> resolved;
                    if (st.host.resolve_resource) resolved = st.host.resolve_resource(id);
                    if (resolved) {
                        const std::string key = resolved->first + "/" + resolved->second;
                        vm.log_line("setContentView(" + key + ")");
                        if (vm.on_set_content_view) vm.on_set_content_view(key);
                    } else {
                        vm.log_line("setContentView: resource 0x" +
                                    std::to_string(id) + " not resolved through resources.arsc");
                    }
                } else {
                    vm.log_line("setContentView(View) in single-window bridge");
                }
                ret_void(out);
                return true;
            }
            if (name == "findViewById") {
                const std::int32_t vid = arg_int(args, 1);
                const std::int32_t ref = vm.new_framework_object(
                    vid == 16908290 ? "Landroid/view/ViewGroup;" : "Landroid/view/View;",
                    "view");
                if (VmFrameworkObject* fo = vm.framework_get(ref)) {
                    fo->ints["id"] = vid;
                    fo->ints["context_ref"] = receiver;
                }
                ret_ref(out, ref);
                return true;
            }
            if (name == "finish") {
                vm.log_line("Activity.finish()");
                vm.request_stop();
                if (vm.on_activity_finish) vm.on_activity_finish();
                ret_void(out);
                return true;
            }
            if (name == "isFinishing") {
                ret_bool(out, rfo && rfo->ints.count("finishing") && rfo->ints["finishing"]);
                return true;
            }
            if (name == "setTitle") {
                const std::string title =
                    sig == "(I)V" ? std::string() : arg_string(vm, args, 1);
                vm.log_line("Activity title: " + title);
                if (rfo) rfo->strings["title"] = title;
                ret_void(out);
                return true;
            }
            if (name == "getTitle") {
                ret_string(vm, out, rfo ? rfo->strings["title"] : std::string());
                return true;
            }
            if (name == "getWindow") {
                const std::int32_t ref =
                    vm.new_framework_object("Landroid/view/Window;", "window");
                ret_ref(out, ref);
                return true;
            }
            if (name == "runOnUiThread") {
                const VmCallResult r = vm.invoke_virtual(arg_ref(args, 1), "run", "()V", {});
                if (!r.ok)
                    vm.log_line("runOnUiThread Runnable failed: " +
                                (r.error.empty() ? r.exception_class : r.error));
                ret_void(out);
                return true;
            }
            if (name == "onBackPressed" || name == "overridePendingTransition" ||
                name == "invalidateOptionsMenu" || name == "recreate") {
                ret_void(out);
                return true;
            }
            if (name == "getCurrentFocus") { ret_null(out); return true; }
            if (name == "registerForActivityResult") {
                ret_null(out);
                return true;
            }
        }
        if (name == "<init>" && context_decl) {
            // Framework <init> for Activity/ContextWrapper/Application:
            // nothing to seed (heap object already allocated); mark kind.
            if (receiver >= 0 && !vm.framework_get(receiver)) {
                const std::string kind =
                    cls == "Landroid/app/Activity;" && receiver >= 0
                        ? "activity"
                        : (cls.find("Application") != std::string::npos ? "application"
                                                                        : "context");
                vm.ensure_framework_object(receiver, kind);
            }
            ret_void(out);
            return true;
        }
        return false;
    }

    // ---- PackageManager ----
    if (cls == "Landroid/content/pm/PackageManager;" || (rfo && rfo->kind == "pm")) {
        if (name == "getPackageInfo") {
            const std::string pkg = arg_string(vm, args, 1);
            const std::int32_t flags = arg_int(args, 2);
            for (const auto& p : (st.host.packages ? st.host.packages()
                                                   : std::vector<FrameworkPackage>{})) {
                if (p.package_name != pkg) continue;
                const std::int32_t ref = make_package_info(vm, p, (flags & 0x1) != 0);
                if ((flags & 0x40) != 0 && !p.signer_fingerprint_sha256.empty()) {
                    const std::int32_t sig_ref = vm.new_framework_object(
                        "Landroid/content/pm/Signature;", "signature");
                    if (VmFrameworkObject* fo = vm.framework_get(sig_ref)) {
                        fo->strings["fingerprint"] = p.signer_fingerprint_sha256;
                        fo->strings["cert_path"] = p.signer_cert_path;
                    }
                    const std::int32_t arr =
                        vm.alloc_array("Landroid/content/pm/Signature;", 1);
                    if (VmHeapObject* a = vm.heap_get(arr))
                        a->elems[0] = VmValue::object(sig_ref);
                    vm.set_field(ref, "signatures", VmValue::object(arr),
                                 "[Landroid/content/pm/Signature;");
                }
                ret_ref(out, ref);
                return true;
            }
            vm.throw_exception(
                "Landroid/content/pm/PackageManager$NameNotFoundException;",
                "Package " + pkg + " not found");
        }
        if (name == "getLaunchIntentForPackage") {
            const std::string pkg = arg_string(vm, args, 1);
            for (const auto& p : (st.host.packages ? st.host.packages()
                                                   : std::vector<FrameworkPackage>{})) {
                if (p.package_name == pkg && !p.main_activity.empty()) {
                    const std::int32_t ref = framework_create_intent(
                        vm, "android.intent.action.MAIN");
                    if (VmFrameworkObject* fo = vm.framework_get(ref)) {
                        fo->strings["package"] = pkg;
                        fo->strings["component_class"] = p.main_activity;
                    }
                    ret_ref(out, ref);
                    return true;
                }
            }
            ret_null(out);
            return true;
        }
        if (name == "queryIntentActivities") {
            // Only MAIN/LAUNCHER resolution is modelled: other actions
            // resolve to an empty list rather than every launchable app.
            std::string action;
            if (VmFrameworkObject* ifo = vm.framework_get(arg_ref(args, 1))) {
                const auto it = ifo->strings.find("action");
                if (it != ifo->strings.end()) action = it->second;
            }
            const std::int32_t list =
                vm.new_framework_object("Ljava/util/ArrayList;", "array-list");
            if (VmFrameworkObject* fo = vm.framework_get(list);
                fo && (action.empty() || action == "android.intent.action.MAIN")) {
                for (const auto& p : (st.host.packages ? st.host.packages()
                                                       : std::vector<FrameworkPackage>{})) {
                    if (p.main_activity.empty()) continue;
                    const std::int32_t ri = vm.new_framework_object(
                        "Landroid/content/pm/ResolveInfo;", "resolve-info");
                    const std::int32_t ai = vm.new_framework_object(
                        "Landroid/content/pm/ActivityInfo;", "activity-info");
                    vm.set_field(ai, "packageName",
                                 VmValue::object(vm.alloc_string(p.package_name)),
                                 "Ljava/lang/String;");
                    vm.set_field(ai, "name",
                                 VmValue::object(vm.alloc_string(p.main_activity)),
                                 "Ljava/lang/String;");
                    vm.set_field(ri, "activityInfo", VmValue::object(ai),
                                 "Landroid/content/pm/ActivityInfo;");
                    fo->refs.push_back(ri);
                }
            }
            ret_ref(out, list);
            return true;
        }
        if (name == "getInstalledPackages") {
            const std::int32_t list =
                vm.new_framework_object("Ljava/util/ArrayList;", "array-list");
            if (VmFrameworkObject* fo = vm.framework_get(list)) {
                for (const auto& p : (st.host.packages ? st.host.packages()
                                                       : std::vector<FrameworkPackage>{}))
                    fo->refs.push_back(make_package_info(vm, p, false));
            }
            ret_ref(out, list);
            return true;
        }
        if (name == "getApplicationInfo") {
            const std::string pkg = arg_string(vm, args, 1);
            for (const auto& p : (st.host.packages ? st.host.packages()
                                                   : std::vector<FrameworkPackage>{})) {
                if (p.package_name != pkg) continue;
                const std::int32_t ref = vm.new_framework_object(
                    "Landroid/content/pm/ApplicationInfo;", "app-info");
                vm.set_field(ref, "packageName",
                             VmValue::object(vm.alloc_string(p.package_name)),
                             "Ljava/lang/String;");
                vm.set_field(ref, "sourceDir",
                             VmValue::object(vm.alloc_string(st.host.apk_path)),
                             "Ljava/lang/String;");
                ret_ref(out, ref);
                return true;
            }
            vm.throw_exception(
                "Landroid/content/pm/PackageManager$NameNotFoundException;",
                "Package " + pkg + " not found");
        }
        if (name == "getApplicationLabel") {
            const VmValue info = args.size() > 1u ? args[1] : VmValue{};
            const VmValue pkg_name =
                vm.get_field(info.ref, "packageName", "Ljava/lang/String;");
            const std::string pkg = vm.string_value_of(pkg_name.ref);
            for (const auto& p : (st.host.packages ? st.host.packages()
                                                   : std::vector<FrameworkPackage>{}))
                if (p.package_name == pkg) {
                    ret_string(vm, out, p.name.empty() ? pkg : p.name);
                    return true;
                }
            ret_string(vm, out, pkg);
            return true;
        }
        if (name == "hasSystemFeature") {
            const std::string feature = arg_string(vm, args, 1);
            // FinnOS desktop host: keyboard/mouse present, no touch,
            // sensors, camera, telephony or location hardware modelled.
            static const std::set<std::string> kYes = {
                "android.hardware.keyboard", "android.hardware.faketouch",
                "android.software.device_admin"};
            ret_bool(out, kYes.count(feature) != 0u);
            return true;
        }
        if (name == "checkPermission") {
            const std::string perm = arg_string(vm, args, 1);
            for (const auto& p : (st.host.packages ? st.host.packages()
                                                   : std::vector<FrameworkPackage>{})) {
                if (p.package_name != st.host.package_name) continue;
                ret_int(out, std::find(p.permissions.begin(), p.permissions.end(), perm) !=
                                 p.permissions.end()
                             ? 0
                             : -1);
                return true;
            }
            ret_int(out, -1);
            return true;
        }
        return false;
    }
    if (cls == "Landroid/content/pm/Signature;") {
        if (name == "toByteArray") {
            // Real DER certificate bytes when the installer recorded them;
            // the SHA-256 fingerprint is only a fallback for packages
            // installed before cert capture existed.
            std::vector<std::uint8_t> bytes;
            std::string hex;
            std::string cert_path;
            if (VmFrameworkObject* fo = vm.framework_get(receiver)) {
                hex = fo->strings["fingerprint"];
                cert_path = fo->strings["cert_path"];
            }
            if (!cert_path.empty()) {
                std::ifstream in(cert_path, std::ios::binary);
                if (in)
                    bytes.assign(std::istreambuf_iterator<char>(in),
                                 std::istreambuf_iterator<char>());
            }
            if (bytes.empty()) {
                for (std::size_t i = 0; i + 1u < hex.size(); i += 2u) {
                    unsigned v = 0;
                    std::sscanf(hex.c_str() + i, "%2x", &v);
                    bytes.push_back(static_cast<std::uint8_t>(v));
                }
                vm.log_line("Signature.toByteArray: only the SHA-256 fingerprint "
                            "is recorded for this package (no certificate bytes)");
            }
            const std::int32_t ref = vm.alloc_array("B", bytes.size());
            if (VmHeapObject* arr = vm.heap_get(ref))
                for (std::size_t i = 0; i < bytes.size(); ++i)
                    arr->elems[i] = VmValue::integer(static_cast<std::int8_t>(bytes[i]));
            ret_ref(out, ref);
            return true;
        }
        if (name == "<init>") { ret_void(out); return true; }
        return false;
    }

    if (cls == "Landroid/content/res/Resources$Theme;" &&
        name == "obtainStyledAttributes") {
        ret_ref(out, make_typed_array(st, vm, args, sig));
        return true;
    }

    // ---- TypedArray (theme attribute resolution) ----
    if (cls == "Landroid/content/res/TypedArray;" ||
        (rfo && rfo->kind == "typed-array")) {
        VmFrameworkObject* fo = vm.framework_get(receiver);
        if (!fo) return false;
        const auto lookup = [&](std::int32_t index) -> std::optional<std::pair<std::uint8_t, std::uint32_t>> {
            const std::int32_t count = static_cast<std::int32_t>(fo->ints["count"]);
            if (index < 0 || index >= count || !st.host.theme_attr) return std::nullopt;
            const std::uint32_t attr = static_cast<std::uint32_t>(
                fo->ints["attr" + std::to_string(index)]);
            const std::uint32_t theme = static_cast<std::uint32_t>(fo->ints["theme"]);
            return st.host.theme_attr(theme, attr);
        };
        if (name == "hasValue") {
            const std::int32_t index = arg_int(args, 1);
            bool present = lookup(index).has_value();
            if (!present && st.host.style_reaches_framework) {
                const std::uint32_t attr = static_cast<std::uint32_t>(
                    fo->ints["attr" + std::to_string(index)]);
                // The app style chain ends in a platform theme we cannot
                // resolve further; platform attributes are defined there.
                present = (attr >> 24) == 0x01u &&
                          st.host.style_reaches_framework(
                              static_cast<std::uint32_t>(fo->ints["theme"]));
            }
            ret_bool(out, present);
            return true;
        }
        if (name == "getBoolean") {
            const auto v = lookup(arg_int(args, 1));
            if (v && v->first == 0x12u) {
                ret_bool(out, v->second != 0u);
                return true;
            }
            if (!v) {
                const std::uint32_t attr = static_cast<std::uint32_t>(
                    fo->ints["attr" + std::to_string(arg_int(args, 1))]);
                // Platform-theme default: the base Material/Holo platform
                // themes define android:windowActionBar=true. App-side
                // NoActionBar styles override it in the app arsc chain
                // above, so reaching here means the platform value applies.
                if (attr == 0x01010057u && st.host.style_reaches_framework &&
                    st.host.style_reaches_framework(
                        static_cast<std::uint32_t>(fo->ints["theme"]))) {
                    ret_bool(out, true);
                    return true;
                }
            }
            ret_bool(out, arg_int(args, 2) != 0);
            return true;
        }
        if (name == "getInt") {
            const auto v = lookup(arg_int(args, 1));
            ret_int(out, v ? static_cast<std::int32_t>(v->second)
                           : arg_int(args, 2));
            return true;
        }
        if (name == "getResourceId") {
            const auto v = lookup(arg_int(args, 1));
            ret_int(out, v && v->first == 0x01u ? static_cast<std::int32_t>(v->second)
                                                : arg_int(args, 2));
            return true;
        }
        if (name == "getColor") {
            const auto v = lookup(arg_int(args, 1));
            ret_int(out, v ? static_cast<std::int32_t>(v->second)
                           : arg_int(args, 2));
            return true;
        }
        if (name == "getFloat" || name == "getDimension" || name == "getFraction") {
            ret_float(out, static_cast<float>(arg_int(args, 2)));
            return true;
        }
        if (name == "getString") {
            ret_null(out);
            return true;
        }
        if (name == "getIndexCount") {
            ret_int(out, static_cast<std::int32_t>(fo->ints["count"]));
            return true;
        }
        if (name == "getIndex") {
            ret_int(out, arg_int(args, 1));
            return true;
        }
        if (name == "recycle") {
            ret_void(out);
            return true;
        }
        return false;
    }

    // ---- Resources / Assets ----
    // Resource *values* are not decoded from resources.arsc yet: every
    // getter below returns a zero/empty stand-in and counts itself as a
    // defaulted framework class so run reports show the gap.
    if (rfo && rfo->kind == "resources") {
        const auto note_default = [&]() {
            vm.note_framework_default("Landroid/content/res/Resources;");
        };
        if (name == "obtainStyledAttributes") {
            ret_ref(out, make_typed_array(st, vm, args, sig));
            return true;
        }
        if (name == "getString") {
            note_default();
            const std::uint32_t id = static_cast<std::uint32_t>(arg_int(args, 1));
            std::optional<std::pair<std::string, std::string>> resolved;
            if (st.host.resolve_resource) resolved = st.host.resolve_resource(id);
            if (resolved && resolved->first == "string") {
                // resources.arsc entry keys resolve, but string values are
                // not decoded by the current arsc reader; return empty
                // rather than inventing text.
                vm.log_line("Resources.getString(" + resolved->second +
                            "): value not decoded from resources.arsc");
                ret_string(vm, out, "");
                return true;
            }
            ret_null(out);
            return true;
        }
        if (name == "getStringArray" || name == "getIntArray") {
            note_default();
            ret_ref(out, vm.alloc_array(name == "getStringArray"
                                               ? "Ljava/lang/String;"
                                               : "I",
                                        0));
            return true;
        }
        if (name == "getInteger" || name == "getDimensionPixelSize" ||
            name == "getDimensionPixelOffset") {
            note_default();
            ret_int(out, 0);
            return true;
        }
        if (name == "getBoolean") { note_default(); ret_bool(out, false); return true; }
        if (name == "getDimension") { note_default(); ret_float(out, 0.0f); return true; }
        if (name == "getColor") { note_default(); ret_int(out, 0); return true; }
        if (name == "getDrawable") {
            note_default();
            ret_ref(out, vm.new_framework_object("Landroid/graphics/drawable/Drawable;",
                                                 "drawable"));
            return true;
        }
        if (name == "getIdentifier") { note_default(); ret_int(out, 0); return true; }
        if (name == "getDisplayMetrics") {
            note_default();
            const std::int32_t ref = vm.new_framework_object(
                "Landroid/util/DisplayMetrics;", "display-metrics");
            int w = 1280, h = 800;
            if (st.host.window_size) {
                const auto sz = st.host.window_size();
                w = sz.first;
                h = sz.second;
            }
            vm.set_field(ref, "widthPixels", VmValue::integer(w), "I");
            vm.set_field(ref, "heightPixels", VmValue::integer(h), "I");
            vm.set_field(ref, "density", VmValue::floating(2.0f), "F");
            vm.set_field(ref, "scaledDensity", VmValue::floating(2.0f), "F");
            vm.set_field(ref, "densityDpi", VmValue::integer(320), "I");
            ret_ref(out, ref);
            return true;
        }
        return false;
    }
    if (rfo && rfo->kind == "assets") {
        if (name == "open") {
            const std::string asset = arg_string(vm, args, 1);
            std::optional<std::vector<std::uint8_t>> bytes;
            if (st.host.read_asset) bytes = st.host.read_asset(asset);
            if (!bytes) {
                vm.throw_exception("Ljava/io/IOException;",
                                   "asset not found in APK: " + asset);
            }
            const std::int32_t ref = vm.new_framework_object(
                "Ljava/io/ByteArrayInputStream;", "input-stream");
            if (VmFrameworkObject* fo = vm.framework_get(ref)) {
                fo->bytes = *bytes;
                fo->ints["pos"] = 0;
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "list") {
            vm.note_framework_default("Landroid/content/res/AssetManager;");
            vm.log_line("AssetManager.list: asset enumeration is not modelled");
            ret_ref(out, vm.alloc_array("Ljava/lang/String;", 0));
            return true;
        }
        return false;
    }

    // ---- Settings provider ----
    if (cls == "Landroid/provider/Settings$Secure;" ||
        cls == "Landroid/provider/Settings$System;" ||
        cls == "Landroid/provider/Settings$Global;") {
        if (name == "getString") {
            const std::string key = arg_string(vm, args, 1);
            if (key == "android_id" && cls.find("Secure") != std::string::npos) {
                const fs::path root =
                    fs::path(data_dir_of(vm)).parent_path().parent_path();
                const fs::path id_path = root / "android_id";
                std::string id;
                std::ifstream in(id_path);
                if (in) std::getline(in, id);
                if (id.empty()) {
                    unsigned char raw[8] = {};
                    std::ifstream rnd("/dev/urandom", std::ios::binary);
                    if (rnd) rnd.read(reinterpret_cast<char*>(raw), 8);
                    char buf[17];
                    for (int i = 0; i < 8; ++i)
                        std::snprintf(buf + i * 2, 3, "%02x", raw[i]);
                    buf[16] = '\0';
                    id = buf;
                    std::ofstream out_file(id_path, std::ios::trunc);
                    out_file << id << "\n";
                }
                ret_string(vm, out, id);
                return true;
            }
            const auto it = st.settings_values.find(key);
            if (it != st.settings_values.end()) {
                ret_string(vm, out, it->second);
                return true;
            }
            ret_null(out);
            return true;
        }
        if (name == "putString") {
            st.settings_values[arg_string(vm, args, 1)] = arg_string(vm, args, 2);
            ret_bool(out, true);
            return true;
        }
        if (name == "getInt" || name == "getLong") {
            if (args.size() > 2u) {  // (resolver, name, default) overload
                if (name == "getInt") ret_int(out, arg_int(args, 2));
                else ret_long(out, arg_long(args, 2));
                return true;
            }
            vm.throw_exception(
                "Landroid/provider/Settings$SettingNotFoundException;",
                "no value for " + arg_string(vm, args, 1));
        }
        return false;
    }

    // ---- Environment ----
    if (cls == "Landroid/os/Environment;") {
        const std::string base = data_dir_of(vm);
        if (name == "getExternalStorageDirectory") {
            const fs::path p = fs::path(base) / "external-storage";
            std::error_code ec;
            fs::create_directories(p, ec);
            ret_ref(out, make_file_object(vm, p.string()));
            return true;
        }
        if (name == "getExternalFilesDir") {
            const fs::path p = fs::path(base) / "external-files";
            std::error_code ec;
            fs::create_directories(p, ec);
            ret_ref(out, make_file_object(vm, p.string()));
            return true;
        }
        if (name == "getDataDirectory") {
            ret_ref(out, make_file_object(
                             vm, fs::path(base).parent_path().parent_path()
                                     .string() +
                                     "/data"));
            return true;
        }
        if (name == "getStorageState") {
            ret_string(vm, out, "mounted");
            return true;
        }
        if (name == "isExternalStorageEmulated" ||
            name == "isExternalStorageRemovable") {
            ret_bool(out, name.find("Removable") == std::string::npos);
            return true;
        }
        return false;
    }

    // ---- Handler / Looper / Message ----
    if (cls == "Landroid/os/Looper;") {
        if (name == "getMainLooper" || name == "myLooper") {
            if (st.looper_ref < 0)
                st.looper_ref =
                    vm.new_framework_object("Landroid/os/Looper;", "looper");
            ret_ref(out, st.looper_ref);
            return true;
        }
        if (name == "getThread") {
            if (st.thread_ref < 0) {
                st.thread_ref =
                    vm.new_framework_object("Ljava/lang/Thread;", "thread-main");
            }
            ret_ref(out, st.thread_ref);
            return true;
        }
        if (name == "quit" || name == "quitSafely") { ret_bool(out, false); return true; }
        return false;
    }
    if (cls == "Landroid/os/Handler;" || (rfo && rfo->kind == "handler")) {
        if (name == "createAsync") {
            const std::int32_t ref =
                vm.new_framework_object("Landroid/os/Handler;", "handler");
            if (VmFrameworkObject* fo = vm.framework_get(ref))
                if (!args.empty()) fo->refs.push_back(arg_ref(args, 0));
            ret_ref(out, ref);
            return true;
        }
        if (name == "<init>") {
            VmFrameworkObject& fo = ensure_kind(vm, receiver, "handler");
            if (args.size() > 1u && args[1].ref >= 0) {
                fo.refs.push_back(args[1].ref);
            } else {
                // Handler() binds to the current thread's looper (the main
                // looper in this single-threaded bridge).
                if (st.looper_ref < 0)
                    st.looper_ref =
                        vm.new_framework_object("Landroid/os/Looper;", "looper");
                fo.refs.push_back(st.looper_ref);
            }
            ret_void(out);
            return true;
        }
        if (name == "getLooper") {
            if (VmFrameworkObject* fo = vm.framework_get(receiver);
                fo && !fo->refs.empty()) {
                ret_ref(out, fo->refs[0]);
                return true;
            }
            if (st.looper_ref < 0)
                st.looper_ref =
                    vm.new_framework_object("Landroid/os/Looper;", "looper");
            ret_ref(out, st.looper_ref);
            return true;
        }
        if (name == "post" || name == "postDelayed") {
            const VmCallResult r = vm.invoke_virtual(arg_ref(args, 1), "run", "()V", {});
            if (!r.ok)
                vm.log_line("Handler runnable failed: " +
                            (r.error.empty() ? r.exception_class : r.error));
            ret_bool(out, true);
            return true;
        }
        if (name == "sendMessage" || name == "sendEmptyMessage" ||
            name == "sendMessageDelayed" || name == "sendEmptyMessageDelayed") {
            std::int32_t msg_ref = arg_ref(args, 1);
            if (name.find("Empty") != std::string::npos) {
                msg_ref = vm.new_framework_object("Landroid/os/Message;", "message");
                vm.set_field(msg_ref, "what", args[1], "I");
            }
            // Deliver synchronously: Callback.handleMessage first, else the
            // receiver's own handleMessage override (Handler subclass).
            std::int32_t callback = -1;
            if (VmFrameworkObject* hfo = vm.framework_get(receiver)) {
                if (!hfo->refs.empty()) callback = hfo->refs[0];
            }
            VmCallResult r;
            if (callback >= 0)
                r = vm.invoke_virtual(callback, "handleMessage",
                                      "(Landroid/os/Message;)V",
                                      {VmValue::object(msg_ref)});
            else
                r = vm.invoke_virtual(receiver, "handleMessage",
                                      "(Landroid/os/Message;)V",
                                      {VmValue::object(msg_ref)});
            if (!r.ok && !r.error.empty() &&
                r.error.find("no such method") != std::string::npos) {
                // Plain Handler with no override: message is dropped, as
                // Android would (base handleMessage is a no-op).
                vm.log_line("Handler message dropped (no handleMessage override)");
                ret_bool(out, true);
                return true;
            }
            if (!r.ok)
                vm.log_line("Handler.handleMessage failed: " +
                            (r.error.empty() ? r.exception_class : r.error));
            ret_bool(out, r.ok);
            return true;
        }
        if (name == "obtainMessage") {
            const std::int32_t ref =
                vm.new_framework_object("Landroid/os/Message;", "message");
            if (args.size() > 1u) vm.set_field(ref, "what", args[1], "I");
            if (args.size() > 2u) vm.set_field(ref, "arg1", args[2], "I");
            if (args.size() > 3u) vm.set_field(ref, "arg2", args[3], "I");
            if (args.size() > 4u) vm.set_field(ref, "obj", args[4], "Ljava/lang/Object;");
            if (VmFrameworkObject* mfo = vm.framework_get(ref)) {
                mfo->refs.push_back(
                    vm.new_framework_object("Landroid/os/Bundle;", "bundle"));
                mfo->refs.push_back(receiver);
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "hasMessages") { ret_bool(out, false); return true; }
        if (name == "removeCallbacks" || name == "removeMessages") {
            ret_void(out);
            return true;
        }
        return false;
    }
    if (cls == "Landroid/os/Message;") {
        if (name == "obtain") {
            const std::int32_t ref =
                vm.new_framework_object("Landroid/os/Message;", "message");
            if (args.size() > 0u && args[0].ref >= 0) {
                // obtain(Handler, int, int, int, Object) static shape.
                if (args.size() > 1u) vm.set_field(ref, "what", args[1], "I");
                if (args.size() > 2u) vm.set_field(ref, "arg1", args[2], "I");
                if (args.size() > 3u) vm.set_field(ref, "arg2", args[3], "I");
                if (args.size() > 4u) vm.set_field(ref, "obj", args[4], "Ljava/lang/Object;");
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "getData") {
            VmFrameworkObject& fo = ensure_kind(vm, receiver, "message");
            if (fo.refs.empty())
                fo.refs.push_back(
                    vm.new_framework_object("Landroid/os/Bundle;", "bundle"));
            ret_ref(out, fo.refs[0]);
            return true;
        }
        if (name == "setData") {
            VmFrameworkObject& fo = ensure_kind(vm, receiver, "message");
            if (fo.refs.empty()) fo.refs.push_back(arg_ref(args, 1));
            else fo.refs[0] = arg_ref(args, 1);
            ret_void(out);
            return true;
        }
        if (name == "getTarget") {
            VmFrameworkObject* fo = vm.framework_get(receiver);
            ret_ref(out, fo && fo->refs.size() > 1u ? fo->refs[1] : -1);
            return true;
        }
        return false;  // what/arg1/arg2/obj are plain heap fields
    }

    // ---- android/os/Process, SystemClock ----
    if (cls == "Landroid/os/Process;") {
        if (name == "myPid") { ret_int(out, static_cast<std::int32_t>(::getpid())); return true; }
        if (name == "myUid") { ret_int(out, static_cast<std::int32_t>(::getuid())); return true; }
        if (name == "myTid") { ret_int(out, static_cast<std::int32_t>(::getpid())); return true; }
        if (name == "killProcess") {
            if (arg_int(args, 0) == static_cast<std::int32_t>(::getpid()))
                vm.request_stop();
            ret_void(out);
            return true;
        }
        if (name == "getThreadPriority") { ret_int(out, 0); return true; }
        if (name == "setThreadPriority") { ret_void(out); return true; }
        return false;
    }
    if (cls == "Landroid/os/SystemClock;") {
        const auto now_ms = []() {
            return std::chrono::duration_cast<std::chrono::milliseconds>(
                       std::chrono::steady_clock::now().time_since_epoch())
                .count();
        };
        if (name == "uptimeMillis" || name == "elapsedRealtime" ||
            name == "currentThreadTimeMillis") {
            ret_long(out, now_ms());
            return true;
        }
        if (name == "sleep") {
            std::this_thread::sleep_for(std::chrono::milliseconds(
                static_cast<long long>(std::min<std::int64_t>(arg_long(args, 0), 2000))));
            ret_void(out);
            return true;
        }
        return false;
    }

    // ---- Toast ----
    if (cls == "Landroid/widget/Toast;") {
        if (name == "makeText") {
            const std::int32_t ref =
                vm.new_framework_object("Landroid/widget/Toast;", "toast");
            if (VmFrameworkObject* fo = vm.framework_get(ref))
                fo->strings["text"] = arg_string(vm, args, 1);
            ret_ref(out, ref);
            return true;
        }
        if (name == "show") {
            if (VmFrameworkObject* fo = vm.framework_get(receiver))
                vm.log_line("Toast: " + fo->strings["text"]);
            ret_void(out);
            return true;
        }
        if (name == "setText") {
            if (VmFrameworkObject* fo = vm.framework_get(receiver))
                fo->strings["text"] = arg_string(vm, args, 1);
            ret_void(out);
            return true;
        }
        if (name == "getText") {
            if (VmFrameworkObject* fo = vm.framework_get(receiver)) {
                ret_string(vm, out, fo->strings["text"]);
                return true;
            }
        }
        if (name == "cancel") { ret_void(out); return true; }
        return false;
    }

    // ---- Window ----
    if (cls == "Landroid/view/Window;") {
        if (name == "getDecorView") {
            VmFrameworkObject& fo = ensure_kind(vm, receiver, "window");
            if (fo.refs.empty()) {
                const std::int32_t decor =
                    vm.new_framework_object("Landroid/view/ViewGroup;", "view");
                if (VmFrameworkObject* dfo = vm.framework_get(decor))
                    dfo->ints["id"] = 16908290;  // android.R.id.content
                fo.refs.push_back(decor);
            }
            ret_ref(out, fo.refs[0]);
            return true;
        }
        return false;
    }

    // ---- View hierarchy (modelled widgets) ----
    const std::string receiver_class = receiver >= 0 ? vm.class_of(receiver) : std::string();
    const bool is_view_family =
        receiver_class == "Landroid/view/View;" ||
        receiver_class.rfind("Landroid/widget/", 0) == 0 ||
        receiver_class.rfind("Landroid/view/", 0) == 0 ||
        (receiver >= 0 && vm.is_instance_of(receiver, "Landroid/view/View;")) ||
        (rfo && rfo->kind == "view");
    if ((cls == "Landroid/view/View;" || cls.rfind("Landroid/widget/", 0) == 0 ||
         cls.rfind("Landroid/view/", 0) == 0) && is_view_family) {
        if (name == "<init>") {
            if (receiver >= 0 && !vm.framework_get(receiver))
                vm.ensure_framework_object(receiver, "view");
            ret_void(out);
            return true;
        }
        VmFrameworkObject& fo = ensure_kind(vm, receiver, "view");
        if (name == "setOnClickListener") {
            fo.refs.resize(1, -1);
            fo.refs[0] = arg_ref(args, 1);
            ret_void(out);
            return true;
        }
        if (name == "performClick") {
            if (!fo.refs.empty() && fo.refs[0] >= 0) {
                const VmCallResult r = vm.invoke_virtual(
                    fo.refs[0], "onClick", "(Landroid/view/View;)V",
                    {VmValue::object(receiver)});
                if (!r.ok)
                    vm.log_line("onClick listener failed: " +
                                (r.error.empty() ? r.exception_class : r.error));
                ret_bool(out, true);
                return true;
            }
            ret_bool(out, false);
            return true;
        }
        if (name == "setVisibility") {
            fo.ints["visibility"] = arg_int(args, 1);
            ret_void(out);
            return true;
        }
        if (name == "getVisibility") {
            ret_int(out, static_cast<std::int32_t>(fo.ints["visibility"]));
            return true;
        }
        if (name == "setEnabled") {
            fo.ints["enabled"] = arg_int(args, 1) != 0 ? 1 : 0;
            ret_void(out);
            return true;
        }
        if (name == "isEnabled") {
            ret_bool(out, !fo.ints.count("enabled") || fo.ints["enabled"] != 0);
            return true;
        }
        if (name == "getContext") {
            ret_ref(out, static_cast<std::int32_t>(fo.ints["context_ref"]));
            return true;
        }
        if (name == "getId") { ret_int(out, static_cast<std::int32_t>(fo.ints["id"])); return true; }
        if (name == "setId") { fo.ints["id"] = arg_int(args, 1); ret_void(out); return true; }
        if (name == "getTag") {
            const std::int32_t key = args.size() > 1u ? arg_int(args, 1) : 0;
            const VmValue tag = vm.get_field(
                receiver, "tag:" + std::to_string(key), "Ljava/lang/Object;");
            ret_ref(out, tag.ref);
            return true;
        }
        if (name == "setTag") {
            const bool keyed = sig.find("(I") == 1u || sig.rfind("(IL", 0) == 0;
            const std::int32_t key = keyed ? arg_int(args, 1) : 0;
            const VmValue value = keyed ? (args.size() > 2u ? args[2] : VmValue{})
                                        : (args.size() > 1u ? args[1] : VmValue{});
            vm.set_field(receiver, "tag:" + std::to_string(key), value,
                         "Ljava/lang/Object;");
            ret_void(out);
            return true;
        }
        if (name == "findViewById") {
            const std::int32_t vid = arg_int(args, 1);
            const std::int32_t ref = vm.new_framework_object(
                vid == 16908290 ? "Landroid/view/ViewGroup;" : "Landroid/view/View;",
                "defaulted");
            if (VmFrameworkObject* vfo = vm.framework_get(ref)) {
                vfo->ints["id"] = vid;
                vfo->ints["context_ref"] = fo.ints["context_ref"];
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "post") {
            const VmCallResult r = vm.invoke_virtual(arg_ref(args, 1), "run", "()V", {});
            if (!r.ok)
                vm.log_line("View.post runnable failed: " +
                            (r.error.empty() ? r.exception_class : r.error));
            ret_bool(out, true);
            return true;
        }
        if (name == "setText" || name == "setHint") {
            fo.strings[name == "setText" ? "text" : "hint"] = arg_string(vm, args, 1);
            ret_void(out);
            return true;
        }
        if (name == "getText") {
            if (receiver_class == "Landroid/widget/EditText;") {
                const std::int32_t ref =
                    vm.new_framework_object("Landroid/text/Editable;", "editable");
                if (VmFrameworkObject* efo = vm.framework_get(ref))
                    efo->text = fo.strings["text"];
                ret_ref(out, ref);
                return true;
            }
            ret_string(vm, out, fo.strings["text"]);
            return true;
        }
        if (name == "setChecked" || name == "setProgress") {
            fo.ints[name == "setChecked" ? "checked" : "progress"] = arg_int(args, 1);
            ret_void(out);
            return true;
        }
        if (name == "isChecked") { ret_bool(out, fo.ints["checked"] != 0); return true; }
        if (name == "toggle") {
            fo.ints["checked"] = fo.ints["checked"] ? 0 : 1;
            ret_void(out);
            return true;
        }
        if (name == "getProgress") { ret_int(out, static_cast<std::int32_t>(fo.ints["progress"])); return true; }
        if (name == "getMax") {
            ret_int(out, static_cast<std::int32_t>(fo.ints.count("max") ? fo.ints["max"] : 100));
            return true;
        }
        if (name == "setMax") { fo.ints["max"] = arg_int(args, 1); ret_void(out); return true; }
        if (name == "setImageResource" || name == "setIndeterminate" ||
            name == "bringToFront" || name == "invalidate" || name == "requestLayout" ||
            name == "setOnLongClickListener" || name == "clearAnimation") {
            ret_void(out);
            return true;
        }
        if (name == "setImageBitmap") {
            fo.refs.resize(2, -1);
            fo.refs[1] = arg_ref(args, 1);
            ret_void(out);
            return true;
        }
        return false;
    }
    if (cls == "Landroid/text/Editable;" || (rfo && rfo->kind == "editable")) {
        if (name == "toString") { ret_string(vm, out, rfo ? rfo->text : ""); return true; }
        if (name == "length") {
            ret_int(out, static_cast<std::int32_t>(
                             rfo ? utf8_codepoints(rfo->text).size() : 0));
            return true;
        }
        return false;
    }

    // ---- SharedPreferences ----
    const bool is_prefs =
        cls == "Landroid/content/SharedPreferences;" ||
        cls == "Landroid/content/SharedPreferences$Editor;" ||
        (rfo && (rfo->kind == "shared-prefs" || rfo->kind == "shared-prefs-editor"));
    if (is_prefs) {
        const bool is_editor = cls.find("$Editor") != std::string::npos ||
                               (rfo && rfo->kind == "shared-prefs-editor");
        if (!is_editor) {
            prefs_load(vm, receiver);
            VmHeapObject* obj = vm.heap_get(receiver);
            if (!obj) return false;
            const std::string key = arg_string(vm, args, 1);
            if (name == "edit") {
                const std::int32_t ref = vm.new_framework_object(
                    "Landroid/content/SharedPreferences$Editor;", "shared-prefs-editor");
                if (VmFrameworkObject* fo = vm.framework_get(ref)) fo->refs.push_back(receiver);
                ret_ref(out, ref);
                return true;
            }
            if (name == "getString") {
                const auto it = obj->fields.find(key);
                if (it == obj->fields.end() || it->second.ref < 0) {
                    if (args.size() > 2u) *out = args[2];
                    else ret_null(out);
                } else *out = it->second;
                return true;
            }
            if (name == "getInt") {
                const auto it = obj->fields.find(key);
                ret_int(out, it == obj->fields.end()
                                 ? (args.size() > 2u ? arg_int(args, 2) : 0)
                                 : it->second.i32());
                return true;
            }
            if (name == "getLong") {
                const auto it = obj->fields.find(key);
                ret_long(out, it == obj->fields.end()
                                  ? (args.size() > 2u ? arg_long(args, 2) : 0)
                                  : it->second.i64());
                return true;
            }
            if (name == "getBoolean") {
                const auto it = obj->fields.find(key);
                ret_bool(out, it == obj->fields.end()
                                  ? (args.size() > 2u && arg_int(args, 2) != 0)
                                  : it->second.lo != 0u);
                return true;
            }
            if (name == "getFloat") {
                const auto it = obj->fields.find(key);
                ret_float(out, it == obj->fields.end() ? 0.0f : it->second.f32());
                return true;
            }
            if (name == "contains") { ret_bool(out, obj->fields.count(key) != 0u); return true; }
            if (name == "getAll") {
                const std::int32_t ref =
                    vm.new_framework_object("Ljava/util/HashMap;", "hash-map");
                if (VmHeapObject* map = vm.heap_get(ref)) map->fields = obj->fields;
                ret_ref(out, ref);
                return true;
            }
            return false;
        }
        // Editor
        VmFrameworkObject* efo = vm.framework_get(receiver);
        VmHeapObject* eobj = vm.heap_get(receiver);
        if (!efo || !eobj) return false;
        const std::string key = args.size() > 1u ? arg_string(vm, args, 1) : std::string();
        if (name == "putString" || name == "putInt" || name == "putLong" ||
            name == "putBoolean" || name == "putFloat" || name == "putStringSet") {
            if (args.size() > 2u) eobj->fields[key] = args[2];
            ret_ref(out, receiver);
            return true;
        }
        if (name == "remove") {
            eobj->fields.erase(key);
            if (efo->strings["removed"].find(key) == std::string::npos) {
                if (!efo->strings["removed"].empty()) efo->strings["removed"] += ";";
                efo->strings["removed"] += key;
            }
            ret_ref(out, receiver);
            return true;
        }
        if (name == "clear") {
            eobj->fields.clear();
            efo->ints["clear"] = 1;
            ret_ref(out, receiver);
            return true;
        }
        auto apply_editor = [&]() {
            if (efo->refs.empty()) return;
            const std::int32_t prefs_ref = efo->refs[0];
            prefs_load(vm, prefs_ref);
            VmHeapObject* prefs = vm.heap_get(prefs_ref);
            if (!prefs) return;
            if (efo->ints["clear"]) prefs->fields.clear();
            std::size_t at = 0;
            const std::string removed = efo->strings["removed"];
            while (at <= removed.size()) {
                const std::size_t semi = removed.find(';', at);
                const std::string k = removed.substr(
                    at, semi == std::string::npos ? std::string::npos : semi - at);
                if (!k.empty()) prefs->fields.erase(k);
                if (semi == std::string::npos) break;
                at = semi + 1u;
            }
            for (const auto& [k, v] : eobj->fields) prefs->fields[k] = v;
            prefs_flush(vm, prefs_ref);
        };
        if (name == "commit") { apply_editor(); ret_bool(out, true); return true; }
        if (name == "apply") { apply_editor(); ret_void(out); return true; }
        return false;
    }

    // ---- java/io/File + streams ----
    if (cls == "Ljava/io/File;" || (rfo && rfo->kind == "file")) {
        if (name == "<init>") {
            ensure_kind(vm, receiver, "file");
            std::string path;
            if (sig.find("(Ljava/lang/String;Ljava/lang/String;)") != std::string::npos)
                path = join_path(arg_string(vm, args, 1), arg_string(vm, args, 2));
            else if (args.size() > 1u) {
                if (const VmFrameworkObject* pf =
                        vm.framework_get(arg_ref(args, 1)))
                    path = join_path(pf->text, arg_string(vm, args, 2));
                else
                    path = arg_string(vm, args, 1);
            }
            if (VmFrameworkObject* fo = vm.framework_get(receiver)) fo->text = path;
            vm.set_field(receiver, "path",
                         VmValue::object(vm.alloc_string(path)),
                         "Ljava/lang/String;");
            ret_void(out);
            return true;
        }
        VmFrameworkObject* fo = vm.framework_get(receiver);
        if (!fo) return false;
        const fs::path p(fo->text);
        std::error_code ec;
        if (name == "getPath") { ret_string(vm, out, fo->text); return true; }
        if (name == "getAbsolutePath") {
            ret_string(vm, out, p.is_absolute() ? fo->text
                                                : (fs::path(data_dir_of(vm)) / p)
                                                      .lexically_normal()
                                                      .string());
            return true;
        }
        if (name == "getName") { ret_string(vm, out, p.filename().string()); return true; }
        if (name == "getParent") {
            const fs::path parent = p.parent_path();
            if (parent.empty()) ret_null(out);
            else ret_string(vm, out, parent.string());
            return true;
        }
        if (name == "exists") { ret_bool(out, fs::exists(p, ec)); return true; }
        if (name == "isDirectory") { ret_bool(out, fs::is_directory(p, ec)); return true; }
        if (name == "isFile") { ret_bool(out, fs::is_regular_file(p, ec)); return true; }
        if (name == "canRead") { ret_bool(out, ::access(p.string().c_str(), R_OK) == 0); return true; }
        if (name == "canWrite") { ret_bool(out, ::access(p.string().c_str(), W_OK) == 0); return true; }
        if (name == "length") {
            ret_long(out, static_cast<std::int64_t>(fs::file_size(p, ec)));
            return true;
        }
        if (name == "mkdirs") {
            fs::create_directories(p, ec);
            ret_bool(out, fs::is_directory(p, ec));
            return true;
        }
        if (name == "mkdir") {
            ret_bool(out, fs::create_directory(p, ec));
            return true;
        }
        if (name == "createNewFile") {
            if (fs::exists(p, ec)) { ret_bool(out, false); return true; }
            std::ofstream created(p);
            ret_bool(out, static_cast<bool>(created));
            return true;
        }
        if (name == "delete") { ret_bool(out, fs::remove(p, ec)); return true; }
        if (name == "list") {
            if (!fs::is_directory(p, ec)) { ret_null(out); return true; }
            std::vector<std::string> names;
            for (const auto& e : fs::directory_iterator(p, ec))
                names.push_back(e.path().filename().string());
            ret_ref(out, make_string_array(vm, names));
            return true;
        }
        if (name == "listFiles") {
            if (!fs::is_directory(p, ec)) { ret_null(out); return true; }
            std::vector<std::int32_t> refs;
            for (const auto& e : fs::directory_iterator(p, ec))
                refs.push_back(make_file_object(vm, e.path().string()));
            const std::int32_t ref = vm.alloc_array("Ljava/io/File;", refs.size());
            if (VmHeapObject* arr = vm.heap_get(ref))
                for (std::size_t i = 0; i < refs.size(); ++i)
                    arr->elems[i] = VmValue::object(refs[i]);
            ret_ref(out, ref);
            return true;
        }
        if (name == "lastModified") {
            const auto t = fs::last_write_time(p, ec);
            if (ec) { ret_long(out, 0); return true; }
            const auto sys = std::chrono::time_point_cast<std::chrono::milliseconds>(
                t - decltype(t)::clock::now() + std::chrono::system_clock::now());
            ret_long(out, sys.time_since_epoch().count());
            return true;
        }
        if (name == "setLastModified") { ret_bool(out, false); return true; }
        if (name == "getCanonicalPath") {
            ret_string(vm, out, fs::absolute(p, ec).lexically_normal().string());
            return true;
        }
        if (name == "toString") { ret_string(vm, out, fo->text); return true; }
        return false;
    }
    const bool is_input_stream =
        cls == "Ljava/io/ByteArrayInputStream;" || cls == "Ljava/io/FileInputStream;" ||
        cls == "Ljava/io/BufferedInputStream;" || cls == "Ljava/io/InputStream;" ||
        (rfo && rfo->kind == "input-stream");
    if (is_input_stream) {
        if (name == "<init>") {
            VmFrameworkObject& fo = ensure_kind(vm, receiver, "input-stream");
            fo.bytes.clear();
            fo.ints["pos"] = 0;
            if (sig.find("([B") != std::string::npos) {
                if (const VmHeapObject* arr = vm.heap_get(arg_ref(args, 1)))
                    for (const auto& e : arr->elems)
                        fo.bytes.push_back(static_cast<std::uint8_t>(e.lo));
            } else if (sig.find("(Ljava/lang/String;)") != std::string::npos ||
                       sig.find("(Ljava/io/File;)") != std::string::npos) {
                std::string path = arg_string(vm, args, 1);
                if (path.empty()) {
                    if (const VmFrameworkObject* pf =
                            vm.framework_get(arg_ref(args, 1)))
                        path = pf->text;
                }
                std::ifstream in(path, std::ios::binary);
                if (!in)
                    vm.throw_exception("Ljava/io/FileNotFoundException;", path);
                fo.bytes.assign(std::istreambuf_iterator<char>(in),
                                std::istreambuf_iterator<char>());
                fo.strings["path"] = path;
            } else if (arg_ref(args, 1) >= 0) {
                fo.refs.push_back(arg_ref(args, 1));
            }
            ret_void(out);
            return true;
        }
        VmFrameworkObject* fo = vm.framework_get(receiver);
        auto delegate_read = [&](const std::string& mname, const std::string& msig,
                                 const std::vector<VmValue>& dargs) {
            if (!fo || fo->refs.empty() || fo->refs[0] < 0) return VmCallResult{};
            return vm.invoke_virtual(fo->refs[0], mname, msig, dargs);
        };
        if (!fo || (!fo->bytes.empty() || fo->ints.count("pos") || fo->refs.empty())) {
            if (fo) {
                auto& bytes = fo->bytes;
                std::int64_t& pos = fo->ints["pos"];
                if (name == "read") {
                    if (sig == "()I") {
                        ret_int(out, pos < static_cast<std::int64_t>(bytes.size())
                                         ? bytes[static_cast<std::size_t>(pos++)]
                                         : -1);
                        return true;
                    }
                    if (VmHeapObject* arr = vm.heap_get(arg_ref(args, 1))) {
                        const std::int32_t off = args.size() > 2u ? arg_int(args, 2) : 0;
                        std::int32_t len = args.size() > 3u
                                               ? arg_int(args, 3)
                                               : static_cast<std::int32_t>(arr->elems.size());
                        const std::int32_t avail = static_cast<std::int32_t>(
                            bytes.size() - static_cast<std::size_t>(pos));
                        if (avail <= 0) { ret_int(out, -1); return true; }
                        len = std::min(len, avail);
                        for (std::int32_t i = 0; i < len; ++i)
                            arr->elems[static_cast<std::size_t>(off + i)] =
                                VmValue::integer(static_cast<std::int8_t>(
                                    bytes[static_cast<std::size_t>(pos + i)]));
                        pos += len;
                        ret_int(out, len);
                        return true;
                    }
                }
                if (name == "available") {
                    ret_int(out, static_cast<std::int32_t>(
                                     bytes.size() - static_cast<std::size_t>(pos)));
                    return true;
                }
                if (name == "skip") {
                    const std::int64_t n = arg_long(args, 1);
                    const std::int64_t skipped =
                        std::min<std::int64_t>(n, static_cast<std::int64_t>(bytes.size()) - pos);
                    pos += skipped;
                    ret_long(out, skipped);
                    return true;
                }
            }
        }
        if (name == "read") {
            const VmCallResult r = delegate_read("read", sig,
                                                 std::vector<VmValue>(args.begin() + 1, args.end()));
            if (r.ok) { *out = r.value; return true; }
        }
        if (name == "close") { ret_void(out); return true; }
        if (name == "markSupported") { ret_bool(out, false); return true; }
        if (name == "available") {
            const VmCallResult r = delegate_read("available", "()I", {});
            if (r.ok) { *out = r.value; return true; }
            ret_int(out, 0);
            return true;
        }
        return false;
    }
    const bool is_output_stream =
        cls == "Ljava/io/ByteArrayOutputStream;" ||
        cls == "Ljava/io/FileOutputStream;" || cls == "Ljava/io/BufferedOutputStream;" ||
        cls == "Ljava/io/OutputStream;" || cls == "Ljava/io/PrintStream;" ||
        cls == "Ljava/io/PrintWriter;" || (rfo && rfo->kind == "output-stream") ||
        (rfo && rfo->kind == "print-stream");
    if (is_output_stream) {
        const bool is_print = rfo && rfo->kind == "print-stream";
        if (name == "<init>") {
            VmFrameworkObject& fo = ensure_kind(
                vm, receiver, is_print ? "print-stream" : "output-stream");
            fo.bytes.clear();
            if (sig.find("Ljava/lang/String;") != std::string::npos ||
                sig.find("Ljava/io/File;") != std::string::npos) {
                std::string path = arg_string(vm, args, 1);
                if (path.empty()) {
                    if (const VmFrameworkObject* pf = vm.framework_get(arg_ref(args, 1)))
                        path = pf->text;
                }
                fo.strings["path"] = path;
                // (String|File, boolean append) overloads: the boolean is
                // the last parameter, so the signature ends in "Z)V".
                const std::size_t close_paren = sig.rfind(')');
                if (close_paren >= 1u && sig[close_paren - 1u] == 'Z' &&
                    args.size() > 2u)
                    fo.ints["append"] = args[2].lo != 0u ? 1 : 0;
            } else if (arg_ref(args, 1) >= 0) {
                fo.refs.push_back(arg_ref(args, 1));
            }
            ret_void(out);
            return true;
        }
        VmFrameworkObject* fo = vm.framework_get(receiver);
        auto flush_to_file = [&]() {
            if (!fo || fo->strings["path"].empty()) return;
            std::ios::openmode mode = std::ios::binary |
                                      (fo->ints["append"] ? std::ios::app : std::ios::trunc);
            std::ofstream out_file(fo->strings["path"], mode);
            out_file.write(reinterpret_cast<const char*>(fo->bytes.data()),
                           static_cast<std::streamsize>(fo->bytes.size()));
        };
        const bool delegate_mode =
            fo && !fo->refs.empty() && fo->refs[0] >= 0 && fo->strings["path"].empty();
        auto emit_text = [&](const std::string& text) {
            if (delegate_mode) {
                const std::int32_t arr = vm.alloc_array("B", text.size());
                if (VmHeapObject* a = vm.heap_get(arr))
                    for (std::size_t i = 0; i < text.size(); ++i)
                        a->elems[i] =
                            VmValue::integer(static_cast<std::int8_t>(text[i]));
                const VmCallResult r = vm.invoke_virtual(
                    fo->refs[0], "write", "([B)V", {VmValue::object(arr)});
                if (!r.ok)
                    vm.log_line("delegate stream write failed: " +
                                (r.error.empty() ? r.exception_class : r.error));
            } else if (is_print && fo) {
                const bool stderr_stream = fo->text == "stderr";
                std::fprintf(stderr_stream ? stderr : stdout, "%s", text.c_str());
                std::fflush(stderr_stream ? stderr : stdout);
                vm.log_line((stderr_stream ? "stderr: " : "stdout: ") + text);
            } else if (fo) {
                fo->bytes.insert(fo->bytes.end(), text.begin(), text.end());
            }
        };
        auto delegate_write = [&](const std::vector<VmValue>& tail) {
            if (!delegate_mode) return false;
            const VmCallResult r =
                vm.invoke_virtual(fo->refs[0], "write", sig, tail);
            if (!r.ok)
                vm.log_line("delegate stream write failed: " +
                            (r.error.empty() ? r.exception_class : r.error));
            return true;
        };
        if (name == "println" || name == "print" || name == "write" ||
            name == "printf" || name == "format") {
            std::string text;
            if (name == "write") {
                if (sig == "(I)V") {
                    if (delegate_mode) {
                        delegate_write({args[1]});
                        ret_void(out);
                        return true;
                    }
                    if (fo) fo->bytes.push_back(static_cast<std::uint8_t>(arg_int(args, 1)));
                    ret_void(out);
                    return true;
                }
                if (delegate_mode) {
                    delegate_write(
                        std::vector<VmValue>(args.begin() + 1, args.end()));
                    ret_void(out);
                    return true;
                }
                if (VmHeapObject* arr = vm.heap_get(arg_ref(args, 1))) {
                    const std::int32_t off = args.size() > 2u ? arg_int(args, 2) : 0;
                    const std::int32_t len = args.size() > 3u
                                                 ? arg_int(args, 3)
                                                 : static_cast<std::int32_t>(arr->elems.size());
                    if (fo)
                        for (std::int32_t i = 0; i < len; ++i)
                            fo->bytes.push_back(static_cast<std::uint8_t>(
                                arr->elems[static_cast<std::size_t>(off + i)].lo));
                }
                ret_void(out);
                return true;
            }
            if ((name == "printf" || name == "format") && args.size() > 1u) {
                std::string fmt = arg_string(vm, args, 1);
                const VmHeapObject* arr =
                    args.size() > 2u ? vm.heap_get(args[2].ref) : nullptr;
                std::size_t ai = 0;
                for (std::size_t i = 0; i < fmt.size(); ++i) {
                    if (fmt[i] == '%' && i + 1u < fmt.size() && fmt[i + 1u] != '%') {
                        ++i;
                        VmValue v;
                        if (arr && ai < arr->elems.size()) v = arr->elems[ai++];
                        text += vm_value_to_string(vm, v);
                    } else {
                        text.push_back(fmt[i]);
                    }
                }
            } else if (args.size() > 1u) {
                const VmValue v = args[1];
                if (sig.find("(J)") != std::string::npos ||
                    sig.find("(I)") != std::string::npos) {
                    text = (sig.find("(J)") != std::string::npos)
                               ? std::to_string(v.i64())
                               : std::to_string(v.i32());
                } else if (sig.find("(Z)") != std::string::npos) {
                    text = v.lo != 0u ? "true" : "false";
                } else if (sig.find("(F)") != std::string::npos) {
                    char buf[64];
                    std::snprintf(buf, sizeof(buf), "%g", static_cast<double>(v.f32()));
                    text = buf;
                } else if (sig.find("(D)") != std::string::npos) {
                    char buf[64];
                    std::snprintf(buf, sizeof(buf), "%g", v.f64());
                    text = buf;
                } else {
                    text = vm_value_to_string(vm, v);
                }
            }
            emit_text(text + (name == "println" ? "\n" : ""));
            if (is_print || cls.find("Writer") != std::string::npos)
                ret_ref(out, receiver);
            else
                ret_void(out);
            return true;
        }
        if (name == "flush") {
            if (delegate_mode) {
                const VmCallResult r =
                    vm.invoke_virtual(fo->refs[0], "flush", "()V", {});
                if (!r.ok)
                    vm.log_line("delegate flush failed: " +
                                (r.error.empty() ? r.exception_class : r.error));
            }
            flush_to_file();
            ret_void(out);
            return true;
        }
        if (name == "close") {
            if (delegate_mode) {
                const VmCallResult r =
                    vm.invoke_virtual(fo->refs[0], "close", "()V", {});
                if (!r.ok)
                    vm.log_line("delegate close failed: " +
                                (r.error.empty() ? r.exception_class : r.error));
            }
            flush_to_file();
            ret_void(out);
            return true;
        }
        if (name == "toByteArray") {
            const std::int32_t ref = vm.alloc_array("B", fo ? fo->bytes.size() : 0);
            if (VmHeapObject* arr = vm.heap_get(ref); fo)
                for (std::size_t i = 0; i < fo->bytes.size(); ++i)
                    arr->elems[i] = VmValue::integer(static_cast<std::int8_t>(fo->bytes[i]));
            ret_ref(out, ref);
            return true;
        }
        if (name == "size") { ret_int(out, fo ? static_cast<std::int32_t>(fo->bytes.size()) : 0); return true; }
        if (name == "reset") { if (fo) fo->bytes.clear(); ret_void(out); return true; }
        if (name == "toString" && fo) {
            ret_string(vm, out,
                       std::string(reinterpret_cast<const char*>(fo->bytes.data()),
                                   fo->bytes.size()));
            return true;
        }
        return false;
    }

    // ---- android/net/Uri + java/net codecs ----
    if (cls == "Landroid/net/Uri;" || (rfo && rfo->kind == "uri")) {
        auto split_uri = [&](VmFrameworkObject* ufo) {
            const std::string& s = ufo->text;
            std::string scheme, rest = s;
            const std::size_t colon = s.find(':');
            if (colon != std::string::npos) {
                scheme = s.substr(0, colon);
                rest = s.substr(colon + 1u);
            }
            ufo->strings["scheme"] = scheme;
            std::string host, path = rest, query, fragment;
            if (rest.rfind("//", 0) == 0) {
                const std::size_t slash = rest.find('/', 2);
                host = rest.substr(2, slash == std::string::npos ? std::string::npos
                                                                  : slash - 2u);
                path = slash == std::string::npos ? "/" : rest.substr(slash);
            }
            const std::size_t q = path.find('?');
            if (q != std::string::npos) {
                query = path.substr(q + 1u);
                path = path.substr(0, q);
            }
            const std::size_t f = path.find('#');
            if (f != std::string::npos) {
                fragment = path.substr(f + 1u);
                path = path.substr(0, f);
            }
            const std::size_t fq = query.find('#');
            if (fq != std::string::npos) {
                fragment = query.substr(fq + 1u);
                query = query.substr(0, fq);
            }
            ufo->strings["host"] = host;
            ufo->strings["path"] = path;
            ufo->strings["query"] = query;
            ufo->strings["fragment"] = fragment;
        };
        if (name == "parse") {
            const std::int32_t ref =
                vm.new_framework_object("Landroid/net/Uri;", "uri");
            if (VmFrameworkObject* ufo = vm.framework_get(ref)) {
                ufo->text = arg_string(vm, args, 0);
                split_uri(ufo);
            }
            ret_ref(out, ref);
            return true;
        }
        if (name == "<init>") {
            VmFrameworkObject& ufo = ensure_kind(vm, receiver, "uri");
            ufo.text = arg_string(vm, args, 1);
            split_uri(&ufo);
            ret_void(out);
            return true;
        }
        if (name == "encode") {
            const std::string s = arg_string(vm, args, 0);
            std::string encoded;
            for (char c : s) {
                const unsigned char uc = static_cast<unsigned char>(c);
                if (std::isalnum(uc) || c == '-' || c == '_' || c == '.' || c == '~')
                    encoded.push_back(c);
                else {
                    char buf[4];
                    std::snprintf(buf, sizeof(buf), "%%%02X", uc);
                    encoded += buf;
                }
            }
            ret_string(vm, out, encoded);
            return true;
        }
        if (name == "decode") {
            const std::string s = arg_string(vm, args, 0);
            std::string decoded;
            for (std::size_t i = 0; i < s.size(); ++i) {
                if (s[i] == '%' && i + 2u < s.size()) {
                    unsigned v = 0;
                    if (std::sscanf(s.c_str() + i + 1u, "%2x", &v) == 1) {
                        decoded.push_back(static_cast<char>(v));
                        i += 2u;
                        continue;
                    }
                }
                decoded.push_back(s[i]);
            }
            ret_string(vm, out, decoded);
            return true;
        }
        VmFrameworkObject* ufo = vm.framework_get(receiver);
        if (!ufo) return false;
        if (name == "getScheme") { ret_string(vm, out, ufo->strings["scheme"]); return true; }
        if (name == "getHost") { ret_string(vm, out, ufo->strings["host"]); return true; }
        if (name == "getPath") { ret_string(vm, out, ufo->strings["path"]); return true; }
        if (name == "getQuery") { ret_string(vm, out, ufo->strings["query"]); return true; }
        if (name == "getFragment") { ret_string(vm, out, ufo->strings["fragment"]); return true; }
        if (name == "getLastPathSegment") {
            const std::string path = ufo->strings["path"];
            const std::size_t slash = path.rfind('/');
            ret_string(vm, out, slash == std::string::npos ? path : path.substr(slash + 1u));
            return true;
        }
        if (name == "getQueryParameter") {
            const std::string wanted = arg_string(vm, args, 1);
            const std::string query = ufo->strings["query"];
            std::size_t at = 0;
            while (at <= query.size()) {
                const std::size_t amp = query.find('&', at);
                const std::string pair = query.substr(
                    at, amp == std::string::npos ? std::string::npos : amp - at);
                const std::size_t eq = pair.find('=');
                if (eq != std::string::npos && pair.substr(0, eq) == wanted) {
                    ret_string(vm, out, pair.substr(eq + 1u));
                    return true;
                }
                if (amp == std::string::npos) break;
                at = amp + 1u;
            }
            ret_null(out);
            return true;
        }
        if (name == "toString") { ret_string(vm, out, ufo->text); return true; }
        return false;
    }
    if (cls == "Ljava/net/URLDecoder;" && name == "decode") {
        const std::string s = arg_string(vm, args, 0);
        std::string decoded;
        for (std::size_t i = 0; i < s.size(); ++i) {
            if (s[i] == '+') decoded.push_back(' ');
            else if (s[i] == '%' && i + 2u < s.size()) {
                unsigned v = 0;
                if (std::sscanf(s.c_str() + i + 1u, "%2x", &v) == 1) {
                    decoded.push_back(static_cast<char>(v));
                    i += 2u;
                } else decoded.push_back(s[i]);
            } else decoded.push_back(s[i]);
        }
        ret_string(vm, out, decoded);
        return true;
    }
    if (cls == "Ljava/net/URLEncoder;" && name == "encode") {
        const std::string s = arg_string(vm, args, 0);
        std::string encoded;
        for (char c : s) {
            const unsigned char uc = static_cast<unsigned char>(c);
            if (c == ' ') encoded.push_back('+');
            else if (std::isalnum(uc) || c == '-' || c == '_' || c == '.' || c == '*')
                encoded.push_back(c);
            else {
                char buf[4];
                std::snprintf(buf, sizeof(buf), "%%%02X", uc);
                encoded += buf;
            }
        }
        ret_string(vm, out, encoded);
        return true;
    }

    // ---- TextUtils ----
    if (cls == "Landroid/text/TextUtils;") {
        if (name == "isEmpty") {
            ret_bool(out, arg_ref(args, 0) < 0 ||
                              (vm.heap_get(arg_ref(args, 0)) &&
                               vm.heap_get(arg_ref(args, 0))->is_string &&
                               vm.string_value_of(arg_ref(args, 0)).empty()));
            return true;
        }
        if (name == "join") {
            const std::string sep = arg_string(vm, args, 0);
            std::string joined;
            bool first = true;
            if (VmFrameworkObject* fo = vm.framework_get(arg_ref(args, 1))) {
                for (const std::int32_t r : fo->refs) {
                    if (!first) joined += sep;
                    first = false;
                    joined += vm.string_value_of(r);
                }
            }
            ret_string(vm, out, joined);
            return true;
        }
        if (name == "equals") {
            ret_bool(out, vm_values_equal(vm, args[0], args.size() > 1u ? args[1] : VmValue{}));
            return true;
        }
        return false;
    }

    return false;
}

bool handle_context_surface(State& st, DexVm& vm, const std::string& name,
                            const std::string& sig, const std::vector<VmValue>& args,
                            VmValue* out) {
    (void)sig;
    const std::int32_t receiver = args.empty() ? -1 : args[0].ref;
    VmFrameworkObject* rfo = receiver >= 0 ? vm.framework_get(receiver) : nullptr;
    const std::string base = data_dir_of(vm);
    const auto ensure_dir = [&](const fs::path& p) {
        std::error_code ec;
        fs::create_directories(p, ec);
        return make_file_object(vm, p.string());
    };

    if (name == "getPackageName") {
        ret_string(vm, out, vm.config().package_name);
        return true;
    }
    if (name == "getApplicationContext" || name == "getApplication") {
        // The installer's real Application instance (its class carries the
        // app's own type, e.g. a Hilt @HiltAndroidApp class); only fall back
        // to a bare framework stub when the APK declares no Application.
        if (vm.application_ref() >= 0) {
            ret_ref(out, vm.application_ref());
            return true;
        }
        if (st.app_context_ref < 0) {
            st.app_context_ref =
                vm.new_framework_object("Landroid/app/Application;", "application");
        }
        ret_ref(out, st.app_context_ref);
        return true;
    }
    if (name == "getFilesDir") { ret_ref(out, ensure_dir(fs::path(base) / "files")); return true; }
    if (name == "getCacheDir") { ret_ref(out, ensure_dir(fs::path(base) / "cache")); return true; }
    if (name == "getCodeCacheDir") { ret_ref(out, ensure_dir(fs::path(base) / "code-cache")); return true; }
    if (name == "getDir") {
        ret_ref(out, ensure_dir(fs::path(base) / "app_data" /
                                sanitize_prefs_name(arg_string(vm, args, 1))));
        return true;
    }
    if (name == "getExternalFilesDir") {
        std::string sub = arg_string(vm, args, 1);
        fs::path p = fs::path(base) / "external-files";
        if (!sub.empty()) p /= sub;
        ret_ref(out, ensure_dir(p));
        return true;
    }
    if (name == "getExternalCacheDir") {
        ret_ref(out, ensure_dir(fs::path(base) / "external-cache"));
        return true;
    }
    if (name == "getSharedPreferences") {
        const std::int32_t ref = vm.new_framework_object(
            "Landroid/content/SharedPreferences;", "shared-prefs");
        if (VmFrameworkObject* fo = vm.framework_get(ref))
            fo->strings["name"] = arg_string(vm, args, 1);
        ret_ref(out, ref);
        return true;
    }
    if (name == "getPackageManager") {
        if (st.pm_ref < 0)
            st.pm_ref = vm.new_framework_object(
                "Landroid/content/pm/PackageManager;", "pm");
        ret_ref(out, st.pm_ref);
        return true;
    }
    if (name == "getResources") {
        if (st.resources_ref < 0)
            st.resources_ref =
                vm.new_framework_object("Landroid/content/res/Resources;", "resources");
        ret_ref(out, st.resources_ref);
        return true;
    }
    if (name == "obtainStyledAttributes") {
        ret_ref(out, make_typed_array(st, vm, args, sig));
        return true;
    }
    if (name == "getAssets") {
        if (st.assets_ref < 0)
            st.assets_ref =
                vm.new_framework_object("Landroid/content/res/AssetManager;", "assets");
        ret_ref(out, st.assets_ref);
        return true;
    }
    if (name == "getContentResolver") {
        if (st.resolver_ref < 0)
            st.resolver_ref = vm.new_framework_object(
                "Landroid/content/ContentResolver;", "content-resolver");
        ret_ref(out, st.resolver_ref);
        return true;
    }
    if (name == "checkSelfPermission" || name == "checkPermission") {
        const std::string perm = arg_string(vm, args, 1);
        for (const auto& p : (st.host.packages ? st.host.packages()
                                               : std::vector<FrameworkPackage>{})) {
            if (p.package_name != vm.config().package_name) continue;
            ret_int(out, std::find(p.permissions.begin(), p.permissions.end(), perm) !=
                             p.permissions.end()
                         ? 0
                         : -1);
            return true;
        }
        ret_int(out, -1);
        return true;
    }
    if (name == "getApplicationInfo") {
        const std::int32_t ref = vm.new_framework_object(
            "Landroid/content/pm/ApplicationInfo;", "app-info");
        vm.set_field(ref, "packageName",
                     VmValue::object(vm.alloc_string(vm.config().package_name)),
                     "Ljava/lang/String;");
        vm.set_field(ref, "sourceDir",
                     VmValue::object(vm.alloc_string(st.host.apk_path)),
                     "Ljava/lang/String;");
        ret_ref(out, ref);
        return true;
    }
    if (name == "startActivity" || name == "startActivityForResult") {
        std::string desc = "startActivity";
        if (VmFrameworkObject* fo = vm.framework_get(arg_ref(args, 1)))
            desc += " action=" + fo->strings["action"] + " package=" + fo->strings["package"];
        vm.log_line(desc + " (single-window bridge: not navigated)");
        ret_void(out);
        return true;
    }
    if (name == "bindService") { ret_bool(out, false); return true; }
    if (name == "unbindService" || name == "sendBroadcast" ||
        name == "sendOrderedBroadcast") {
        ret_void(out);
        return true;
    }
    if (name == "registerReceiver") { ret_null(out); return true; }
    if (name == "unregisterReceiver") { ret_void(out); return true; }
    if (name == "getMainLooper") {
        if (st.looper_ref < 0)
            st.looper_ref =
                vm.new_framework_object("Landroid/os/Looper;", "looper");
        ret_ref(out, st.looper_ref);
        return true;
    }
    if (name == "getSystemService") {
        std::string svc = arg_string(vm, args, 1);
        if (svc.empty() && args.size() > 1u && args[1].ref >= 0 &&
            vm.class_of(args[1].ref) == "Ljava/lang/Class;") {
            // getSystemService(Class) overload: map the service class
            // descriptor back to its service name.
            const std::string desc = vm.string_value_of(
                vm.get_field(args[1].ref, "__type", "Ljava/lang/String;").ref);
            static const std::pair<const char*, const char*> kByClass[] = {
                {"Landroid/app/NotificationManager;", "notification"},
                {"Landroid/view/WindowManager;", "window"},
                {"Landroid/content/ClipboardManager;", "clipboard"},
                {"Landroid/app/ActivityManager;", "activity"},
                {"Landroid/app/AlarmManager;", "alarm"},
                {"Landroid/os/PowerManager;", "power"},
                {"Landroid/hardware/display/DisplayManager;", "display"},
                {"Landroid/view/inputmethod/InputMethodManager;", "input_method"},
                {"Landroid/os/Vibrator;", "vibrator"},
                {"Landroid/view/accessibility/AccessibilityManager;", "accessibility"},
                {"Landroid/app/AppOpsManager;", "appops"},
                {"Landroid/app/admin/DevicePolicyManager;", "device_policy"},
                {"Landroid/app/SearchManager;", "search"},
                {"Landroid/app/UiModeManager;", "ui_mode"},
                {"Landroid/accounts/AccountManager;", "account"},
                {"Landroid/app/DownloadManager;", "download"},
                {"Landroid/app/job/JobScheduler;", "jobscheduler"},
                {"Landroid/media/session/MediaSessionManager;", "media_session"},
                {"Landroid/print/PrintManager;", "print"},
                {"Landroid/content/pm/ShortcutManager;", "shortcut"},
                {"Landroid/app/WallpaperManager;", "wallpaper"},
                {"Landroid/hardware/display/DisplayManager;", "display"},
                {"Landroid/hardware/sensor/SensorManager;", "sensor"},
                {"Landroid/location/LocationManager;", "location"},
                {"Landroid/telephony/TelephonyManager;", "telephony"},
                {"Landroid/net/wifi/WifiManager;", "wifi"},
                {"Landroid/net/ConnectivityManager;", "connectivity"},
                {"Landroid/media/AudioManager;", "audio"},
                {"Landroid/hardware/fingerprint/FingerprintManager;", "fingerprint"},
                {"Landroid/hardware/usb/UsbManager;", "usb"},
                {"Landroid/hardware/camera2/CameraManager;", "camera"},
            };
            for (const auto& [cls, svc_name] : kByClass) {
                if (desc == cls) {
                    svc = svc_name;
                    break;
                }
            }
            if (svc.empty() && !desc.empty() && desc.front() == 'L') {
                vm.log_line("getSystemService(" + desc +
                            "): modelled stub; its methods are counted defaults");
                ret_ref(out, vm.new_framework_object(desc, "system-service"));
                return true;
            }
        }
        struct Svc {
            const char* name;
            const char* cls;
            const char* kind;
        };
        // Hardware-backed services with no FinnOS host source return null
        // (and say so), exactly as Android does for an absent service.
        static const std::set<std::string> kUnavailable = {
            "sensor", "location", "telephony", "wifi", "connectivity", "audio",
            "fingerprint", "usb", "camera", "companion_device_manager"};
        if (kUnavailable.count(svc) != 0u) {
            vm.log_line("getSystemService(" + svc +
                        "): no host hardware modelled; returning null");
            ret_null(out);
            return true;
        }
        // Services whose methods are defaulted+counted when called; the
        // creation itself is logged so the stub is never silent.
        static const Svc kServices[] = {
            {"window", "Landroid/view/WindowManager;", "window-manager"},
            {"input_method", "Landroid/view/inputmethod/InputMethodManager;", "input-method"},
            {"notification", "Landroid/app/NotificationManager;", "notification-manager"},
            {"clipboard", "Landroid/content/ClipboardManager;", "clipboard"},
            {"activity", "Landroid/app/ActivityManager;", "activity-manager"},
            {"accessibility", "Landroid/view/accessibility/AccessibilityManager;", "accessibility-manager"},
            {"appops", "Landroid/app/AppOpsManager;", "appops-manager"},
            {"device_policy", "Landroid/app/admin/DevicePolicyManager;", "device-policy"},
            {"vibrator", "Landroid/os/Vibrator;", "vibrator"},
            {"power", "Landroid/os/PowerManager;", "power-manager"},
            {"display", "Landroid/hardware/display/DisplayManager;", "display-manager"},
            {"search", "Landroid/app/SearchManager;", "search-manager"},
            {"ui_mode", "Landroid/app/UiModeManager;", "ui-mode-manager"},
            {"account", "Landroid/accounts/AccountManager;", "account-manager"},
            {"alarm", "Landroid/app/AlarmManager;", "alarm-manager"},
            {"download", "Landroid/app/DownloadManager;", "download-manager"},
            {"jobscheduler", "Landroid/app/job/JobScheduler;", "job-scheduler"},
            {"media_session", "Landroid/media/session/MediaSessionManager;", "media-session-manager"},
            {"print", "Landroid/print/PrintManager;", "print-manager"},
            {"shortcut", "Landroid/content/pm/ShortcutManager;", "shortcut-manager"},
            {"text_services", "Landroid/view/textservice/TextServicesManager;", "text-services"},
            {"wallpaper", "Landroid/app/WallpaperManager;", "wallpaper-manager"},
            {"window_freeform", "Landroid/view/WindowManager;", "window-manager"},
        };
        for (const auto& s : kServices) {
            if (svc != s.name) continue;
            vm.log_line("getSystemService(" + svc +
                        "): modelled stub; its methods are counted defaults");
            ret_ref(out, vm.new_framework_object(s.cls, s.kind));
            return true;
        }
        vm.log_line("getSystemService(" + svc + "): not modelled; returning null");
        ret_null(out);
        return true;
    }
    if (name == "getLifecycle") {
        // android.app.Activity.getLifecycle() returns the registry that
        // androidx.core.app.ComponentActivity.<init> stored in its
        // mLifecycleRegistry field; surface it rather than stubbing.
        for (const char* fname : {"lifecycleRegistry", "mLifecycleRegistry"}) {
            for (const char* declaring :
                 {"Landroidx/core/app/ComponentActivity;",
                  "Landroidx/activity/ComponentActivity;"}) {
                const VmValue reg =
                    vm.get_field(receiver, fname,
                                 "Landroidx/lifecycle/Lifecycle;", declaring);
                if (reg.ref >= 0) {
                    ret_ref(out, reg.ref);
                    return true;
                }
            }
        }
        // No registry stored yet (framework-created activity): hand back a
        // fresh framework LifecycleRegistry stub and remember it on the
        // receiver so later calls see the same instance.
        const std::int32_t ref = vm.new_framework_object(
            "Landroidx/lifecycle/LifecycleRegistry;", "lifecycle-registry");
        vm.set_field(receiver, "lifecycleRegistry", VmValue::object(ref),
                     "Landroidx/lifecycle/Lifecycle;",
                     "Landroidx/core/app/ComponentActivity;");
        vm.set_field(receiver, "mLifecycleRegistry", VmValue::object(ref),
                     "Landroidx/lifecycle/Lifecycle;",
                     "Landroidx/core/app/ComponentActivity;");
        ret_ref(out, ref);
        return true;
    }
    (void)rfo;
    return false;
}

bool defaulted_framework_call(DexVm& vm, const std::string& cls,
                              const std::string& name, const std::string& sig,
                              const std::vector<VmValue>& args, VmValue* out) {
    vm.note_framework_default(cls);
    const std::string ret = return_type_of(sig);
    if (name == "<init>") {
        if (!args.empty() && args[0].ref >= 0 && !vm.framework_get(args[0].ref))
            vm.ensure_framework_object(args[0].ref, "defaulted");
        ret_ref(out, args.empty() ? -1 : args[0].ref);
        return true;
    }
    if (ret == "V") { ret_void(out); return true; }
    if (ret == "J") { ret_long(out, 0); return true; }
    if (ret == "F") { ret_float(out, 0.0f); return true; }
    if (ret == "D") { ret_double(out, 0.0); return true; }
    if (ret.size() == 1u) { ret_int(out, 0); return true; }
    if (!ret.empty() && ret.front() == '[') {
        const std::string elem = ret.substr(1);
        ret_ref(out, vm.alloc_array(elem, 0));
        return true;
    }
    ret_ref(out, vm.new_framework_object(ret, "defaulted"));
    return true;
}

}  // namespace

bool handle_android_surface(AndroidFramework::State& state, DexVm& vm,
                            const std::string& class_name, const std::string& name,
                            const std::string& signature,
                            const std::vector<VmValue>& args, VmValue* out,
                            std::string* error) {
    return handle_android_surface_impl(state, vm, class_name, name, signature, args, out,
                                       error);
}

bool AndroidFramework::dispatch(DexVm& vm, const std::string& class_name,
                                const std::string& name, const std::string& signature,
                                const std::vector<VmValue>& args, VmValue* out,
                                std::string* error) {
    State& st = *state_;
    vm.note_framework_call();
    try {
        if (microg_is_provider_class(class_name) &&
            microg_dispatch(vm, class_name, name, signature, args, out, error)) {
            return true;
        }
        if (handle_java_surface(st, vm, class_name, name, signature, args, out, error))
            return true;
        if (handle_android_surface(st, vm, class_name, name, signature, args, out, error))
            return true;
        // Declared class may be a supertype (e.g. Context methods invoked
        // on an Activity): retry keyed by the receiver's actual class.
        if (!args.empty() && args[0].ref >= 0) {
            const std::string rc = vm.class_of(args[0].ref);
            if (!rc.empty() && rc != class_name) {
                if (handle_java_surface(st, vm, rc, name, signature, args, out, error))
                    return true;
                if (handle_android_surface(st, vm, rc, name, signature, args, out, error))
                    return true;
            }
        }
        if (is_framework_class(class_name)) {
            return defaulted_framework_call(vm, class_name, name, signature, args, out);
        }
        if (!args.empty() && args[0].ref >= 0 && vm.framework_get(args[0].ref) &&
            vm.framework_get(args[0].ref)->kind == "defaulted") {
            return defaulted_framework_call(vm, class_name, name, signature, args, out);
        }
    } catch (const VmThrow&) {
        throw;
    }
    return false;
}

std::int32_t framework_create_intent(DexVm& vm, const std::string& action) {
    const std::int32_t ref =
        vm.new_framework_object("Landroid/content/Intent;", "intent");
    if (VmFrameworkObject* fo = vm.framework_get(ref)) {
        fo->strings["action"] = action;
        fo->refs.push_back(vm.new_framework_object("Landroid/os/Bundle;", "bundle"));
    }
    return ref;
}

void framework_seed_activity_intent(DexVm& vm, std::int32_t activity_ref,
                                    std::int32_t intent_ref) {
    VmFrameworkObject& fo = vm.ensure_framework_object(activity_ref, "activity");
    if (fo.refs.empty()) fo.refs.push_back(intent_ref);
    else fo.refs[0] = intent_ref;
}

}  // namespace finn::android
