// Dalvik VM execution core. See dex_vm.hpp for the model. The executor
// implements the full Dalvik instruction set over the predecoded streams
// from dex_runtime.cpp (moves, constants, arithmetic on int/long/float/
// double, branches and switches incl. payloads, fields, arrays, objects,
// invocation kinds, monitors and try/catch). Anything outside the managed
// heap model (invoke-polymorphic/custom) fails loudly rather than guessing.

#include "android/dex_vm.hpp"

#include <algorithm>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <limits>

namespace finn::android {
namespace {

struct FatalVm {
    std::string message;
};

bool is_wide_descriptor(std::string_view d) { return d == "J" || d == "D"; }
bool is_object_descriptor(std::string_view d) {
    return !d.empty() && (d.front() == 'L' || d.front() == '[');
}

std::int32_t float_to_int(float v) {
    if (std::isnan(v)) return 0;
    if (v >= 2147483648.0f) return std::numeric_limits<std::int32_t>::max();
    if (v <= -2147483649.0f) return std::numeric_limits<std::int32_t>::min();
    return static_cast<std::int32_t>(v);
}
std::int64_t float_to_long(float v) {
    if (std::isnan(v)) return 0;
    if (v >= 9223372036854775808.0f) return std::numeric_limits<std::int64_t>::max();
    if (v <= -9223372036854775809.0f) return std::numeric_limits<std::int64_t>::min();
    return static_cast<std::int64_t>(v);
}
std::int32_t double_to_int(double v) {
    if (std::isnan(v)) return 0;
    if (v >= 2147483648.0) return std::numeric_limits<std::int32_t>::max();
    if (v <= -2147483649.0) return std::numeric_limits<std::int32_t>::min();
    return static_cast<std::int32_t>(v);
}
std::int64_t double_to_long(double v) {
    if (std::isnan(v)) return 0;
    if (v >= 9223372036854775808.0) return std::numeric_limits<std::int64_t>::max();
    if (v <= -9223372036854775809.0) return std::numeric_limits<std::int64_t>::min();
    return static_cast<std::int64_t>(v);
}

int compare_double(double a, double b, bool nan_high) {
    if (std::isnan(a) || std::isnan(b)) return nan_high ? 1 : -1;
    if (a < b) return -1;
    if (a > b) return 1;
    return 0;
}

// Framework superclass chain for the classes most apps reference while
// starting up. Anything not listed and not loaded from a DEX bottoms out
// at Ljava/lang/Object; (every reference type does).
std::string framework_superclass(std::string_view descriptor) {
    static const std::unordered_map<std::string, std::string> kChain = {
        {"Landroidx/appcompat/app/AppCompatActivity;", "Landroidx/fragment/app/FragmentActivity;"},
        {"Landroidx/fragment/app/FragmentActivity;", "Landroidx/activity/ComponentActivity;"},
        {"Landroidx/activity/ComponentActivity;", "Landroidx/core/app/ComponentActivity;"},
        {"Landroidx/core/app/ComponentActivity;", "Landroid/app/Activity;"},
        {"Landroid/app/Activity;", "Landroid/view/ContextThemeWrapper;"},
        {"Landroid/app/Application;", "Landroid/content/ContextWrapper;"},
        {"Landroid/view/ContextThemeWrapper;", "Landroid/content/ContextWrapper;"},
        {"Landroid/content/ContextWrapper;", "Landroid/content/Context;"},
        {"Landroid/app/Service;", "Landroid/content/ContextWrapper;"},
        {"Landroid/content/BroadcastReceiver;", "Ljava/lang/Object;"},
        {"Landroid/content/ContentProvider;", "Ljava/lang/Object;"},
        {"Landroid/widget/TextView;", "Landroid/view/View;"},
        {"Landroid/widget/Button;", "Landroid/widget/TextView;"},
        {"Landroid/widget/EditText;", "Landroid/widget/TextView;"},
        {"Landroid/widget/ImageView;", "Landroid/view/View;"},
        {"Landroid/widget/CheckBox;", "Landroid/widget/Button;"},
        {"Landroid/widget/Switch;", "Landroid/widget/CompoundButton;"},
        {"Landroid/widget/CompoundButton;", "Landroid/widget/Button;"},
        {"Landroid/widget/ProgressBar;", "Landroid/view/View;"},
        {"Landroid/widget/SeekBar;", "Landroid/widget/AbsSeekBar;"},
        {"Landroid/widget/AbsSeekBar;", "Landroid/widget/ProgressBar;"},
        {"Landroid/widget/LinearLayout;", "Landroid/view/ViewGroup;"},
        {"Landroid/widget/FrameLayout;", "Landroid/view/ViewGroup;"},
        {"Landroid/widget/RelativeLayout;", "Landroid/view/ViewGroup;"},
        {"Landroid/widget/ScrollView;", "Landroid/widget/FrameLayout;"},
        {"Landroid/view/ViewGroup;", "Landroid/view/View;"},
        {"Landroid/view/View;", "Ljava/lang/Object;"},
        {"Ljava/lang/String;", "Ljava/lang/Object;"},
        {"Ljava/lang/Integer;", "Ljava/lang/Number;"},
        {"Ljava/lang/Long;", "Ljava/lang/Number;"},
        {"Ljava/lang/Double;", "Ljava/lang/Number;"},
        {"Ljava/lang/Float;", "Ljava/lang/Number;"},
        {"Ljava/lang/Byte;", "Ljava/lang/Number;"},
        {"Ljava/lang/Short;", "Ljava/lang/Number;"},
        {"Ljava/lang/Number;", "Ljava/lang/Object;"},
        {"Ljava/lang/StringBuilder;", "Ljava/lang/Object;"},
        /* Sibling of StringBuilder. Linking it as a subclass made
           instanceof StringBuilder succeed for every StringBuffer. */
        {"Ljava/lang/StringBuffer;", "Ljava/lang/Object;"},
        {"Ljava/util/ArrayList;", "Ljava/util/AbstractList;"},
        {"Ljava/util/AbstractList;", "Ljava/util/AbstractCollection;"},
        {"Ljava/util/AbstractCollection;", "Ljava/lang/Object;"},
        {"Ljava/util/HashMap;", "Ljava/util/AbstractMap;"},
        {"Ljava/util/AbstractMap;", "Ljava/lang/Object;"},
        {"Ljava/util/HashSet;", "Ljava/lang/Object;"},
        {"Ljava/lang/Throwable;", "Ljava/lang/Object;"},
        {"Ljava/lang/Exception;", "Ljava/lang/Throwable;"},
        {"Ljava/lang/RuntimeException;", "Ljava/lang/Exception;"},
        {"Ljava/io/IOException;", "Ljava/lang/Exception;"},
        {"Ljava/lang/ClassNotFoundException;", "Ljava/lang/Exception;"},
        {"Ljava/lang/NoSuchMethodError;", "Ljava/lang/IncompatibleClassChangeError;"},
        {"Ljava/lang/IncompatibleClassChangeError;", "Ljava/lang/LinkageError;"},
        {"Ljava/lang/LinkageError;", "Ljava/lang/Error;"},
        {"Ljava/lang/Error;", "Ljava/lang/Throwable;"},
        {"Ljava/lang/UnsatisfiedLinkError;", "Ljava/lang/LinkageError;"},
        {"Ljava/lang/ArithmeticException;", "Ljava/lang/RuntimeException;"},
        {"Ljava/lang/NullPointerException;", "Ljava/lang/RuntimeException;"},
        {"Ljava/lang/ClassCastException;", "Ljava/lang/RuntimeException;"},
        {"Ljava/lang/IllegalMonitorStateException;", "Ljava/lang/RuntimeException;"},
        {"Ljava/lang/ArrayIndexOutOfBoundsException;", "Ljava/lang/IndexOutOfBoundsException;"},
        {"Ljava/lang/IndexOutOfBoundsException;", "Ljava/lang/RuntimeException;"},
        {"Ljava/lang/NegativeArraySizeException;", "Ljava/lang/RuntimeException;"},
        {"Ljava/lang/NumberFormatException;", "Ljava/lang/IllegalArgumentException;"},
        {"Ljava/lang/IllegalArgumentException;", "Ljava/lang/RuntimeException;"},
        {"Ljava/lang/IllegalStateException;", "Ljava/lang/RuntimeException;"},
        {"Ljava/lang/UnsupportedOperationException;", "Ljava/lang/RuntimeException;"},
        {"Landroid/content/pm/PackageManager$NameNotFoundException;", "Ljava/lang/Exception;"},
        {"Landroid/database/SQLException;", "Ljava/lang/RuntimeException;"},
        {"Landroid/os/RemoteException;", "Ljava/lang/Exception;"},
        {"Landroid/util/AndroidRuntimeException;", "Ljava/lang/RuntimeException;"},
        {"Landroid/net/ParseException;", "Ljava/lang/Exception;"},
        {"Lorg/json/JSONException;", "Ljava/lang/Exception;"},
        {"Landroid/app/ServiceStartNotFoundException;", "Ljava/lang/IllegalStateException;"},
        {"Landroid/security/KeyStoreException;", "Ljava/lang/Exception;"},
        {"Landroid/security/keystore/KeyPermanentlyInvalidatedException;", "Ljava/security/cert/CertificateException;"},
        {"Ljava/security/cert/CertificateException;", "Ljava/lang/Exception;"},
        {"Ljava/sql/SQLException;", "Ljava/lang/Exception;"},
        {"Landroid/os/BinderTransactionException;", "Ljava/lang/RuntimeException;"},
        {"Landroid/os/DeadSystemException;", "Ljava/lang/RuntimeException;"},
        {"Landroid/view/WindowManager$BadTokenException;", "Ljava/lang/RuntimeException;"},
        {"Landroid/telephony/TelephonyNetworkService$ServiceNotAvailableException;", "Ljava/lang/Exception;"},
    };
    const auto it = kChain.find(std::string(descriptor));
    return it == kChain.end() ? std::string("Ljava/lang/Object;") : it->second;
}

// Direct interfaces of modelled framework classes (transitively closed by
// the caller). Classes not listed have none modelled.
const std::vector<std::string>& framework_interfaces(std::string_view descriptor) {
    static const std::unordered_map<std::string, std::vector<std::string>> kMap = {
        {"Ljava/util/ArrayList;",
         {"Ljava/util/List;", "Ljava/util/Collection;", "Ljava/lang/Iterable;",
          "Ljava/util/RandomAccess;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"}},
        {"Ljava/util/LinkedList;",
         {"Ljava/util/List;", "Ljava/util/Deque;", "Ljava/util/Collection;",
          "Ljava/lang/Iterable;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"}},
        {"Ljava/util/Vector;",
         {"Ljava/util/List;", "Ljava/util/Collection;", "Ljava/lang/Iterable;",
          "Ljava/util/RandomAccess;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"}},
        {"Ljava/util/Stack;",
         {"Ljava/util/List;", "Ljava/util/Collection;", "Ljava/lang/Iterable;",
          "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"}},
        {"Ljava/util/HashMap;",
         {"Ljava/util/Map;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"}},
        {"Ljava/util/LinkedHashMap;",
         {"Ljava/util/Map;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"}},
        {"Ljava/util/TreeMap;",
         {"Ljava/util/Map;", "Ljava/util/NavigableMap;", "Ljava/util/SortedMap;",
          "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"}},
        {"Ljava/util/WeakHashMap;", {"Ljava/util/Map;", "Ljava/io/Serializable;"}},
        {"Ljava/util/HashSet;",
         {"Ljava/util/Set;", "Ljava/util/Collection;", "Ljava/lang/Cloneable;",
          "Ljava/io/Serializable;"}},
        {"Ljava/util/LinkedHashSet;",
         {"Ljava/util/Set;", "Ljava/util/Collection;", "Ljava/lang/Cloneable;",
          "Ljava/io/Serializable;"}},
        {"Ljava/util/TreeSet;",
         {"Ljava/util/Set;", "Ljava/util/NavigableSet;", "Ljava/util/SortedSet;",
          "Ljava/util/Collection;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"}},
        {"Ljava/util/concurrent/CopyOnWriteArrayList;",
         {"Ljava/util/List;", "Ljava/util/Collection;", "Ljava/lang/Iterable;",
          "Ljava/util/RandomAccess;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"}},
        {"Ljava/util/concurrent/CopyOnWriteArraySet;",
         {"Ljava/util/Set;", "Ljava/util/Collection;", "Ljava/lang/Cloneable;",
          "Ljava/io/Serializable;"}},
        {"Ljava/util/concurrent/ConcurrentHashMap;",
         {"Ljava/util/Map;", "Ljava/io/Serializable;"}},
        {"Ljava/lang/String;",
         {"Ljava/lang/CharSequence;", "Ljava/lang/Comparable;", "Ljava/io/Serializable;"}},
        {"Ljava/lang/StringBuilder;",
         {"Ljava/lang/CharSequence;", "Ljava/lang/Appendable;", "Ljava/io/Serializable;"}},
        {"Ljava/lang/StringBuffer;",
         {"Ljava/lang/CharSequence;", "Ljava/lang/Appendable;", "Ljava/io/Serializable;"}},
        {"Ljava/lang/Integer;",
         {"Ljava/lang/Comparable;", "Ljava/io/Serializable;"}},
        {"Ljava/lang/Long;", {"Ljava/lang/Comparable;", "Ljava/io/Serializable;"}},
        {"Ljava/lang/Double;", {"Ljava/lang/Comparable;", "Ljava/io/Serializable;"}},
        {"Ljava/lang/Float;", {"Ljava/lang/Comparable;", "Ljava/io/Serializable;"}},
        {"Ljava/lang/Boolean;", {"Ljava/lang/Comparable;", "Ljava/io/Serializable;"}},
        {"Ljava/lang/Character;", {"Ljava/lang/Comparable;", "Ljava/io/Serializable;"}},
        {"Ljava/lang/Byte;", {"Ljava/lang/Comparable;", "Ljava/io/Serializable;"}},
        {"Ljava/lang/Short;", {"Ljava/lang/Comparable;", "Ljava/io/Serializable;"}},
        {"Ljava/util/List;",
         {"Ljava/util/Collection;", "Ljava/lang/Iterable;"}},
        {"Ljava/util/Set;", {"Ljava/util/Collection;", "Ljava/lang/Iterable;"}},
        {"Ljava/util/Map;", {}},
        {"Ljava/util/Collection;", {"Ljava/lang/Iterable;"}},
        {"Ljava/util/Deque;", {"Ljava/util/Queue;"}},
        {"Ljava/util/Queue;", {"Ljava/util/Collection;"}},
        {"Ljava/lang/Thread;", {"Ljava/lang/Runnable;"}},
        {"Ljava/io/File;", {"Ljava/lang/Comparable;", "Ljava/io/Serializable;"}},
        {"Ljava/util/UUID;", {"Ljava/lang/Comparable;", "Ljava/io/Serializable;"}},
        {"Ljava/util/Date;",
         {"Ljava/lang/Comparable;", "Ljava/lang/Cloneable;", "Ljava/io/Serializable;"}},
        {"Landroid/os/Bundle;",
         {"Landroid/os/Parcelable;", "Ljava/lang/Cloneable;"}},
        {"Landroid/content/Intent;",
         {"Landroid/os/Parcelable;", "Ljava/lang/Cloneable;"}},
        {"Landroid/content/ComponentName;",
         {"Landroid/os/Parcelable;", "Ljava/lang/Cloneable;"}},
        {"Landroid/os/Parcelable;", {}},
        {"Landroid/window/OnBackAnimationCallback;",
         {"Landroid/window/OnBackInvokedCallback;"}},
        {"Landroid/window/OnBackInvokedCallback;", {}},
        {"Ljava/lang/Runnable;", {}},
        {"Ljava/lang/CharSequence;", {}},
        {"Ljava/lang/Appendable;", {}},
        {"Ljava/lang/Iterable;", {}},
        {"Ljava/lang/Comparable;", {}},
        {"Ljava/io/Serializable;", {}},
        {"Ljava/lang/Cloneable;", {}},
    };
    const auto it = kMap.find(std::string(descriptor));
    static const std::vector<std::string> kEmpty;
    return it == kMap.end() ? kEmpty : it->second;
}

bool looks_framework(std::string_view descriptor) {
    return descriptor.rfind("Ljava/", 0) == 0 || descriptor.rfind("Landroid/", 0) == 0 ||
           descriptor.rfind("Landroidx/", 0) == 0 ||
           descriptor.rfind("Lcom/google/android/gms/", 0) == 0 ||
           descriptor.rfind("Lcom/google/firebase/", 0) == 0 ||
           descriptor.rfind("Lorg/json", 0) == 0 || descriptor.rfind("Lorg/w3c", 0) == 0 ||
           descriptor.rfind("Lorg/xmlpull", 0) == 0;
}

}  // namespace

DexVm::DexVm() = default;

DexVm::DexVm(Config config) : config_(std::move(config)) {}

bool DexVm::load_dex(DexFile dex, std::string* error) {
    if (!dex.valid) {
        if (error) *error = dex.error.empty() ? "invalid DEX" : dex.error;
        return false;
    }
    const int index = static_cast<int>(dexes_.size());
    dexes_.push_back(std::move(dex));
    const DexFile& stored = dexes_.back();
    for (const auto& cls : stored.classes) {
        classes_[cls.name] = &cls;
        dex_index_of_class_[cls.name] = index;
    }
    return true;
}

bool DexVm::has_class(std::string_view descriptor) const {
    return classes_.find(std::string(descriptor)) != classes_.end();
}

bool DexVm::type_known(std::string_view descriptor) const {
    if (descriptor.size() == 1u) return true;  // primitive
    if (descriptor.empty()) return false;
    if (descriptor.front() == '[') return true;  // element checked at use sites
    if (has_class(descriptor)) return true;
    return looks_framework(descriptor);
}

std::string DexVm::superclass_of(const std::string& descriptor) const {
    const auto it = classes_.find(descriptor);
    if (it != classes_.end()) {
        if (!it->second->superclass.empty()) return it->second->superclass;
        return descriptor == "Ljava/lang/Object;" ? std::string()
                                                  : std::string("Ljava/lang/Object;");
    }
    if (descriptor == "Ljava/lang/Object;") return {};
    return framework_superclass(descriptor);
}

// ------------------------------------------------------------- heap ----
std::int32_t DexVm::alloc_object(std::string class_descriptor) {
    VmHeapObject obj;
    obj.class_name = std::move(class_descriptor);
    heap_.push_back(std::move(obj));
    return static_cast<std::int32_t>(heap_.size() - 1u);
}

std::int32_t DexVm::alloc_string(const std::string& value) {
    const auto it = interned_strings_.find(value);
    if (it != interned_strings_.end()) return it->second;
    VmHeapObject obj;
    obj.class_name = "Ljava/lang/String;";
    obj.is_string = true;
    obj.string_value = value;
    heap_.push_back(std::move(obj));
    const std::int32_t ref = static_cast<std::int32_t>(heap_.size() - 1u);
    interned_strings_[value] = ref;
    return ref;
}

std::int32_t DexVm::alloc_array(std::string elem_descriptor, std::size_t length) {
    VmHeapObject obj;
    obj.class_name = "[" + elem_descriptor;
    // Array-of-array element descriptors already start with '['; the class
    // name of a 2-D array is the element descriptor with one more '['.
    if (!elem_descriptor.empty() && elem_descriptor.front() == '[')
        obj.class_name = elem_descriptor;
    obj.is_array = true;
    obj.elem_type = std::move(elem_descriptor);
    obj.elems.assign(length, VmValue{});
    heap_.push_back(std::move(obj));
    return static_cast<std::int32_t>(heap_.size() - 1u);
}

std::int32_t DexVm::alloc_class_object(const std::string& type_descriptor) {
    // Class objects are unique per type: intern them so identity (==) and
    // equals() on Class values behave as they do on a real VM.
    const auto it = interned_classes_.find(type_descriptor);
    if (it != interned_classes_.end()) return it->second;
    const std::int32_t ref = alloc_object("Ljava/lang/Class;");
    const std::int32_t type_ref = alloc_string(type_descriptor);
    if (VmHeapObject* obj = heap_get(ref))
        obj->fields["__type"] = VmValue::object(type_ref);
    interned_classes_[type_descriptor] = ref;
    return ref;
}

std::int32_t DexVm::new_framework_object(const std::string& class_descriptor,
                                         const std::string& kind) {
    const std::int32_t ref = alloc_object(class_descriptor);
    VmFrameworkObject fo;
    fo.kind = kind;
    fo.ref = ref;
    framework_objects_[ref] = std::move(fo);
    return ref;
}

VmHeapObject* DexVm::heap_get(std::int32_t ref) {
    if (ref < 0 || static_cast<std::size_t>(ref) >= heap_.size()) return nullptr;
    return &heap_[static_cast<std::size_t>(ref)];
}

const VmHeapObject* DexVm::heap_get(std::int32_t ref) const {
    if (ref < 0 || static_cast<std::size_t>(ref) >= heap_.size()) return nullptr;
    return &heap_[static_cast<std::size_t>(ref)];
}

VmFrameworkObject* DexVm::framework_get(std::int32_t ref) {
    const auto it = framework_objects_.find(ref);
    return it == framework_objects_.end() ? nullptr : &it->second;
}

VmFrameworkObject& DexVm::ensure_framework_object(std::int32_t ref,
                                                  const std::string& kind) {
    auto it = framework_objects_.find(ref);
    if (it == framework_objects_.end()) {
        VmFrameworkObject fo;
        fo.kind = kind;
        fo.ref = ref;
        it = framework_objects_.emplace(ref, std::move(fo)).first;
    }
    return it->second;
}

std::string DexVm::class_of(std::int32_t ref) const {
    const VmHeapObject* obj = heap_get(ref);
    return obj ? obj->class_name : std::string();
}

std::string DexVm::string_value_of(std::int32_t ref) const {
    const VmHeapObject* obj = heap_get(ref);
    return (obj && obj->is_string) ? obj->string_value : std::string();
}

bool DexVm::string_from_value(const VmValue& v, std::string* out) const {
    if (v.ref < 0) return false;
    const VmHeapObject* obj = heap_get(v.ref);
    if (!obj || !obj->is_string) return false;
    if (out) *out = obj->string_value;
    return true;
}

VmValue DexVm::default_value_for(const std::string& type_descriptor) const {
    if (is_object_descriptor(type_descriptor)) return VmValue::null_object();
    return VmValue{};
}

VmValue DexVm::coerce_for_type(const VmValue& v, const std::string& type) {
    if (type == "Z") return VmValue::integer(v.lo != 0u ? 1 : 0);
    if (type == "B") return VmValue::integer(static_cast<std::int32_t>(
        static_cast<std::int8_t>(v.lo)));
    if (type == "C") return VmValue::integer(static_cast<std::int32_t>(
        static_cast<std::uint16_t>(v.lo)));
    if (type == "S") return VmValue::integer(static_cast<std::int32_t>(
        static_cast<std::int16_t>(v.lo)));
    if (is_object_descriptor(type)) return VmValue::object(v.ref);
    return v;
}

VmValue DexVm::get_field(std::int32_t ref, const std::string& name,
                         const std::string& type_descriptor,
                         const std::string& declaring_class) {
    VmHeapObject* obj = heap_get(ref);
    if (!obj) return default_value_for(type_descriptor);
    if (!declaring_class.empty()) {
        const auto qit = obj->fields.find(declaring_class + "#" + name);
        if (qit != obj->fields.end())
            return coerce_for_type(qit->second, type_descriptor);
    }
    const auto it = obj->fields.find(name);
    if (it == obj->fields.end()) {
        // Synthetic accessors sometimes reference a field through a
        // subclass while the store used the declaring superclass; fall
        // back to any qualified key for this field name.
        const std::string suffix = "#" + name;
        for (const auto& [key, value] : obj->fields) {
            if (key.size() > suffix.size() &&
                key.compare(key.size() - suffix.size(), suffix.size(), suffix) == 0)
                return coerce_for_type(value, type_descriptor);
        }
        return default_value_for(type_descriptor);
    }
    return coerce_for_type(it->second, type_descriptor);
}

void DexVm::set_field(std::int32_t ref, const std::string& name, const VmValue& value,
                      const std::string& type_descriptor,
                      const std::string& declaring_class) {
    VmHeapObject* obj = heap_get(ref);
    if (!obj) return;
    const std::string key =
        declaring_class.empty() ? name : declaring_class + "#" + name;
    obj->fields[key] = coerce_for_type(value, type_descriptor);
}

VmValue DexVm::get_static(const std::string& class_descriptor, const std::string& name,
                          const std::string& type_descriptor) {
    const auto ci = static_fields_.find(class_descriptor);
    if (ci != static_fields_.end()) {
        const auto it = ci->second.find(name);
        if (it != ci->second.end()) return coerce_for_type(it->second, type_descriptor);
    }
    return default_value_for(type_descriptor);
}

void DexVm::set_static(const std::string& class_descriptor, const std::string& name,
                       const VmValue& value, const std::string& type_descriptor) {
    static_fields_[class_descriptor][name] = coerce_for_type(value, type_descriptor);
}

bool DexVm::is_instance_of(std::int32_t ref, std::string_view type_descriptor) const {
    if (ref < 0) return false;
    const VmHeapObject* obj = heap_get(ref);
    if (!obj) return false;
    const std::string target(type_descriptor);
    if (target == "Ljava/lang/Object;") return true;
    if (!target.empty() && target.front() == '[') {
        if (!obj->is_array) return false;
        if (obj->class_name == target) return true;
        // Array covariance for reference element types: [X extends [Y when
        // X's element is assignable to Y's element (one level is enough for
        // the casts real bytecode performs; deeper chains use Object).
        const std::string src_elem = obj->class_name.substr(1);
        const std::string tgt_elem = target.substr(1);
        if (src_elem == tgt_elem) return true;
        if (tgt_elem == "Ljava/lang/Object;") return true;
        // Covariance through the element superclass chain (e.g. an
        // Enum-subclass array cast to Enum[]).
        std::string cur = src_elem;
        for (int hops = 0; hops < 128 && !cur.empty(); ++hops) {
            if (cur == tgt_elem) return true;
            cur = superclass_of(cur);
        }
        return false;
    }
    if (obj->is_array) return false;
    std::string current = obj->class_name;
    for (int hops = 0; hops < 128 && !current.empty(); ++hops) {
        if (current == target) return true;
        current = superclass_of(current);
    }
    // Interfaces: walk every superclass's direct interfaces (and their
    // own super-interfaces) — check-cast to an implemented interface is
    // the common AndroidX pattern (e.g. SavedStateRegistryOwner).
    std::vector<std::string> pending;
    current = obj->class_name;
    std::vector<std::string> chain;
    for (int hops = 0; hops < 128 && !current.empty(); ++hops) {
        chain.push_back(current);
        current = superclass_of(current);
    }
    for (const auto& c : chain) {
        const auto it = classes_.find(c);
        if (it != classes_.end())
            pending.insert(pending.end(), it->second->interfaces.begin(),
                           it->second->interfaces.end());
        const auto& fw = framework_interfaces(c);
        pending.insert(pending.end(), fw.begin(), fw.end());
        // Framework superclasses of wrappers (Number) etc.
        if (c == "Ljava/lang/Integer;" || c == "Ljava/lang/Long;" ||
            c == "Ljava/lang/Double;" || c == "Ljava/lang/Float;" ||
            c == "Ljava/lang/Byte;" || c == "Ljava/lang/Short;") {
            if (target == "Ljava/lang/Number;") return true;
        }
    }
    for (std::size_t qi = 0; qi < pending.size() && qi < 512u; ++qi) {
        const std::string& iface = pending[qi];
        if (iface == target) return true;
        const auto it = classes_.find(iface);
        if (it != classes_.end())
            pending.insert(pending.end(), it->second->interfaces.begin(),
                           it->second->interfaces.end());
        const auto& fw = framework_interfaces(iface);
        pending.insert(pending.end(), fw.begin(), fw.end());
    }
    return false;
}

std::int32_t DexVm::make_exception(const std::string& class_descriptor,
                                   const std::string& message) {
    const std::int32_t ref = alloc_object(class_descriptor);
    const std::int32_t msg_ref = alloc_string(message);
    if (VmHeapObject* obj = heap_get(ref))
        obj->fields["message"] = VmValue::object(msg_ref);
    return ref;
}

void DexVm::throw_exception(const std::string& class_descriptor,
                            const std::string& message) {
    const std::int32_t ref = make_exception(class_descriptor, message);
    throw VmThrow{ref, class_descriptor, message};
}

// --------------------------------------------------------- resolution ----
const DexMethod* DexVm::method_ref(const DexFile* dex, std::uint32_t idx) const {
    if (!dex || idx >= dex->methods.size()) return nullptr;
    return &dex->methods[idx];
}

bool DexVm::find_encoded(const std::string& class_descriptor, const std::string& name,
                         const std::string& signature, LoadedMethod* out) const {
    const auto it = classes_.find(class_descriptor);
    if (it == classes_.end()) return false;
    const DexClass& cls = *it->second;
    const DexFile& dex = dexes_[static_cast<std::size_t>(dex_index_of_class_.at(class_descriptor))];
    const auto matches = [&](const DexEncodedMethod& em) {
        if (!em.has_code) return false;
        if (em.method_idx >= dex.methods.size()) return false;
        const DexMethod& m = dex.methods[em.method_idx];
        return m.name == name && m.signature == signature;
    };
    for (const auto& em : cls.direct_methods)
        if (matches(em)) { *out = {&dex, &em}; return true; }
    for (const auto& em : cls.virtual_methods)
        if (matches(em)) { *out = {&dex, &em}; return true; }
    // Declared but codeless (native/abstract): report via encoded==nullptr
    // success so dispatch can route to JNI instead of NoSuchMethodError.
    for (const auto& em : cls.direct_methods)
        if (em.method_idx < dex.methods.size() && dex.methods[em.method_idx].name == name &&
            dex.methods[em.method_idx].signature == signature) {
            *out = {&dex, &em};
            return true;
        }
    for (const auto& em : cls.virtual_methods)
        if (em.method_idx < dex.methods.size() && dex.methods[em.method_idx].name == name &&
            dex.methods[em.method_idx].signature == signature) {
            *out = {&dex, &em};
            return true;
        }
    return false;
}

bool DexVm::find_encoded_in_hierarchy(const std::string& class_descriptor,
                                      const std::string& name,
                                      const std::string& signature,
                                      LoadedMethod* out) const {
    std::string current = class_descriptor;
    for (int hops = 0; hops < 128 && !current.empty(); ++hops) {
        if (find_encoded(current, name, signature, out)) return true;
        current = superclass_of(current);
    }
    return false;
}

// First framework (non-DEX) class on the superclass chain starting at
// `start` (inclusive), or empty. Invoke dispatch falls back to it so
// super-calls into the framework (e.g. Application.onCreate) reach the
// framework layer instead of dying as NoSuchMethodError on the app class.
std::string DexVm::framework_boundary_class(const std::string& start) const {
    std::string current = start;
    for (int hops = 0; hops < 128 && !current.empty(); ++hops) {
        if (!has_class(current) && looks_framework(current)) return current;
        current = superclass_of(current);
    }
    return {};
}

std::shared_ptr<const DexVm::Predecoded> DexVm::predecode(
    const DexFile* dex, const DexEncodedMethod* encoded) {
    (void)dex;
    const auto it = predecoded_.find(encoded);
    if (it != predecoded_.end()) return it->second;
    auto pre = std::make_shared<Predecoded>();
    DexDisassembly dis = disassemble_dex_code(encoded->code);
    pre->insns = std::move(dis.instructions);
    for (std::size_t i = 0; i < pre->insns.size(); ++i)
        pre->by_offset[pre->insns[i].offset] = i;
    if (!dis.complete) {
        // Keep the partial stream; execute() reports the error with the
        // method identity attached.
        pre->insns.push_back(DexInstruction{});
        pre->insns.back().mnemonic = "__unsupported__";
        pre->insns.back().reason = dis.error;
        pre->insns.back().offset = dis.unsupported.empty()
                                       ? encoded->code.insns_size
                                       : dis.unsupported.front().first;
        pre->by_offset[pre->insns.back().offset] = pre->insns.size() - 1u;
    }
    predecoded_[encoded] = pre;
    return pre;
}

int DexVm::method_access_flags(const std::string& class_descriptor,
                               const std::string& name,
                               const std::string& signature) const {
    LoadedMethod target;
    if (find_encoded_in_hierarchy(class_descriptor, name, signature, &target) &&
        target.encoded) {
        return static_cast<int>(target.encoded->access_flags);
    }
    return -1;
}

bool DexVm::has_method_named(const std::string& class_descriptor,
                             const std::string& name) const {
    std::string current = class_descriptor;
    for (int hops = 0; hops < 128 && !current.empty(); ++hops) {
        const auto it = classes_.find(current);
        if (it != classes_.end()) {
            for (const auto* list : {&it->second->direct_methods,
                                     &it->second->virtual_methods}) {
                for (const auto& em : *list)
                    if (em.name == name) return true;
            }
        }
        current = superclass_of(current);
    }
    return false;
}

bool DexVm::has_field(const std::string& class_descriptor, const std::string& name,
                      const std::string& type_descriptor) const {
    std::string current = class_descriptor;
    for (int hops = 0; hops < 128 && !current.empty(); ++hops) {
        const auto it = classes_.find(current);
        if (it != classes_.end()) {
            const DexFile& dex =
                dexes_[static_cast<std::size_t>(dex_index_of_class_.at(current))];
            const auto check = [&](const std::vector<DexEncodedField>& fields) {
                for (const auto& ef : fields) {
                    if (ef.field_idx >= dex.fields.size()) continue;
                    const DexField& f = dex.fields[ef.field_idx];
                    if (f.name == name &&
                        (type_descriptor.empty() || f.type_name == type_descriptor))
                        return true;
                }
                return false;
            };
            if (check(it->second->static_fields) || check(it->second->instance_fields))
                return true;
        }
        current = superclass_of(current);
    }
    return false;
}

void DexVm::ensure_class_initialized(const std::string& class_descriptor) {
    const auto it = initialized_.find(class_descriptor);
    if (it != initialized_.end()) return;
    initialized_[class_descriptor] = true;  // mark first: clinit may recurse
    LoadedMethod clinit;
    if (!class_descriptor.empty() && class_descriptor.front() == 'L' &&
        find_encoded(class_descriptor, "<clinit>", "()V", &clinit) &&
        clinit.encoded && clinit.encoded->has_code) {
        const VmCallResult r = execute(clinit, {});
        if (!r.ok) {
            if (!r.error.empty()) throw FatalVm{r.error};
            throw_exception("Ljava/lang/ExceptionInInitializerError;",
                            r.exception_class + ": " + r.exception_message);
        }
    }
}

// ---------------------------------------------------------- dispatch ----
VmCallResult DexVm::dispatch_external(const std::string& class_descriptor,
                                      const std::string& name,
                                      const std::string& signature,
                                      const std::vector<VmValue>& args, bool is_static) {
    (void)is_static;
    VmCallResult result;
    VmValue out;
    std::string err;
    if (framework_dispatch_ &&
        framework_dispatch_(*this, class_descriptor, name, signature, args, &out, &err)) {
        result.ok = true;
        result.value = out;
        return result;
    }
    if (native_dispatch_ &&
        native_dispatch_(*this, class_descriptor, name, signature, args, &out, &err)) {
        result.ok = true;
        result.value = out;
        return result;
    }
    throw_exception("Ljava/lang/NoSuchMethodError;",
                    class_descriptor + "->" + name + signature +
                        (err.empty() ? "" : (" (" + err + ")")));
}

VmCallResult DexVm::invoke_ref(const DexFile* dex, std::uint32_t method_idx,
                               const std::vector<VmValue>& args, int kind) {
    VmCallResult result;
    const DexMethod* m = method_ref(dex, method_idx);
    if (!m) {
        result.error = "invoke with out-of-range method index " +
                       std::to_string(method_idx);
        return result;
    }
    const std::string class_name = m->class_name;
    const std::string name = m->name;
    const std::string sig = m->signature;
    try {
        LoadedMethod target;
        bool found = false;
        if (kind == 0 || kind == 4) {  // virtual / interface
            if (!args.empty() && args[0].ref < 0) {
                throw_exception("Ljava/lang/NullPointerException;",
                                class_name + "->" + name + sig + " on null receiver");
            }
            const std::string recv_class =
                args.empty() ? class_name : class_of(args[0].ref);
            found = find_encoded_in_hierarchy(
                recv_class.empty() ? class_name : recv_class, name, sig, &target);
            if (!found)
                found = find_encoded_in_hierarchy(class_name, name, sig, &target);
        } else if (kind == 1) {  // super: the reference class names the
            // direct superclass to start from (skipping it would bypass
            // overrides such as ComponentActivity.onCreate).
            found = find_encoded_in_hierarchy(class_name, name, sig, &target);
        } else if (kind == 2) {  // direct
            found = find_encoded(class_name, name, sig, &target);
        } else {                 // static
            ensure_class_initialized(class_name);
            // Static lookup walks superclasses (Kotlin file facades like
            // LazyKt delegate to LazyKt__LazyKt for exactly this reason).
            found = find_encoded_in_hierarchy(class_name, name, sig, &target);
        }
        if (found && target.encoded && target.encoded->has_code) {
            return execute(target, args);
        }
        if (found && target.encoded && !target.encoded->has_code &&
            (target.encoded->access_flags & 0x0400u) == 0u) {
            // Declared native in an app class: JNI layer only. (Abstract
            // declarations fall through to external dispatch instead: a
            // concrete receiver would have matched an override first.)
            VmValue out;
            std::string err;
            if (native_dispatch_ &&
                native_dispatch_(*this, class_name, name, sig, args, &out, &err)) {
                result.ok = true;
                result.value = out;
                return result;
            }
            throw_exception("Ljava/lang/UnsatisfiedLinkError;",
                            class_name + "->" + name + sig +
                                " (native method not registered by any loaded "
                                "host-ABI library)");
        }
        {
            // Super/virtual targets may live in a framework superclass
            // (Application.onCreate, Activity.onResume, …): dispatch there
            // instead of failing on the app-side reference class.
            std::string external_class = class_name;
            if (kind == 1) {
                const std::string boundary = framework_boundary_class(class_name);
                if (!boundary.empty()) external_class = boundary;
            } else if (kind == 0 || kind == 4) {
                const std::string start =
                    args.empty() ? class_name : class_of(args[0].ref);
                const std::string boundary = framework_boundary_class(
                    start.empty() ? class_name : start);
                if (!boundary.empty()) external_class = boundary;
            }
            return dispatch_external(external_class, name, sig, args, kind == 3);
        }
    } catch (const VmThrow& e) {
        result.exception_class = e.class_name;
        result.exception_message = e.message;
        result.exception_ref = e.ref;
        return result;
    } catch (const FatalVm& f) {
        result.error = f.message;
        return result;
    }
}

VmCallResult DexVm::invoke_static(const std::string& class_descriptor,
                                  const std::string& name, const std::string& signature,
                                  const std::vector<VmValue>& args) {
    VmCallResult result;
    try {
        ensure_class_initialized(class_descriptor);
        LoadedMethod target;
        if (find_encoded(class_descriptor, name, signature, &target) &&
            target.encoded && target.encoded->has_code) {
            return execute(target, args);
        }
        if (find_encoded(class_descriptor, name, signature, &target) &&
            target.encoded && !target.encoded->has_code) {
            VmValue out;
            std::string err;
            if (native_dispatch_ &&
                native_dispatch_(*this, class_descriptor, name, signature, args, &out,
                                 &err)) {
                result.ok = true;
                result.value = out;
                return result;
            }
            throw_exception("Ljava/lang/UnsatisfiedLinkError;",
                            class_descriptor + "->" + name + signature +
                                " (native method not registered)");
        }
        return dispatch_external(class_descriptor, name, signature, args, true);
    } catch (const VmThrow& e) {
        result.exception_class = e.class_name;
        result.exception_message = e.message;
        result.exception_ref = e.ref;
        return result;
    } catch (const FatalVm& f) {
        result.error = f.message;
        return result;
    }
}

VmCallResult DexVm::invoke_virtual(std::int32_t receiver, const std::string& name,
                                   const std::string& signature,
                                   const std::vector<VmValue>& args) {
    std::vector<VmValue> full;
    full.reserve(args.size() + 1u);
    full.push_back(VmValue::object(receiver));
    full.insert(full.end(), args.begin(), args.end());
    const std::string recv_class = class_of(receiver);
    LoadedMethod target;
    if (!recv_class.empty() &&
        find_encoded_in_hierarchy(recv_class, name, signature, &target) &&
        target.encoded && target.encoded->has_code) {
        return execute(target, full);
    }
    VmCallResult result;
    VmValue out;
    std::string err;
    const std::string declared = target.encoded ? std::string() : recv_class;
    try {
        if (framework_dispatch_ &&
            framework_dispatch_(*this, declared.empty() ? recv_class : declared, name,
                                signature, full, &out, &err)) {
            result.ok = true;
            result.value = out;
            return result;
        }
        if (native_dispatch_ &&
            native_dispatch_(*this, recv_class, name, signature, full, &out, &err)) {
            result.ok = true;
            result.value = out;
            return result;
        }
    } catch (const VmThrow& e) {
        result.exception_class = e.class_name;
        result.exception_message = e.message;
        result.exception_ref = e.ref;
        return result;
    } catch (const FatalVm& f) {
        result.error = f.message;
        return result;
    }
    result.error = "no such method " + recv_class + "->" + name + signature;
    return result;
}

VmCallResult DexVm::execute_ins_args(const std::string& class_descriptor,
                                     const std::string& name,
                                     const std::string& signature,
                                     const std::vector<VmValue>& args) {
    LoadedMethod target;
    if (!find_encoded(class_descriptor, name, signature, &target) || !target.encoded ||
        !target.encoded->has_code) {
        VmCallResult r;
        r.error = "no encoded method " + class_descriptor + "->" + name + signature;
        return r;
    }
    return execute(target, args, true);
}

// ---------------------------------------------------------- executor ----
VmCallResult DexVm::execute(const LoadedMethod& target,
                            const std::vector<VmValue>& args,
                            bool force_static_placement) {
    VmCallResult result;
    const DexEncodedMethod* em = target.encoded;
    const DexFile* dex = target.dex;
    if (!em || !em->has_code || !dex) {
        result.error = "execute called on a method without bytecode";
        return result;
    }
    if (depth_ >= config_.max_call_depth) {
        result.error = "call depth limit exceeded (" +
                       std::to_string(config_.max_call_depth) + ")";
        return result;
    }
    const auto pre = predecode(dex, em);
    const DexCodeItem& code = em->code;
    std::vector<VmValue> regs(std::max<std::size_t>(code.registers_size, 1u));
    const std::size_t first_ins =
        regs.size() >= code.ins_size ? regs.size() - code.ins_size : 0u;
    // Place semantic args into the trailing ins registers.
    {
        std::size_t slot = first_ins;
        const DexMethod* mref = method_ref(dex, em->method_idx);
        std::vector<std::string> params;
        bool is_static = true;
        if (mref && mref->proto_idx < dex->protos.size()) {
            params = dex->protos[mref->proto_idx].parameters;
            is_static = force_static_placement ||
                        (em->access_flags & 0x0008u) != 0u || em->name == "<clinit>";
            // <init> and instance methods carry `this` as args[0]; static
            // methods (and host-called statics) do not. Heuristic: access
            // flag ACC_STATIC=0x0008; when absent, args[0] is the receiver.
            // Direct calls from bytecode always pass the receiver that way.
        }
        std::size_t ai = 0;
        if (!is_static && !args.empty()) {
            if (slot < regs.size()) regs[slot] = args[0];
            ++slot;
            ai = 1;
        }
        for (std::size_t pi = ai; pi < args.size(); ++pi) {
            const std::string ptype =
                (pi - ai) < params.size() ? params[pi - ai] : std::string();
            if (is_wide_descriptor(ptype)) {
                // Wide values occupy a register pair: lo, then hi.
                if (slot < regs.size()) {
                    regs[slot] = VmValue{};
                    regs[slot].lo = args[pi].lo;
                }
                if (slot + 1u < regs.size()) {
                    regs[slot + 1u] = VmValue{};
                    regs[slot + 1u].lo = args[pi].hi;
                }
                slot += 2u;
            } else {
                if (slot < regs.size()) regs[slot] = args[pi];
                ++slot;
            }
        }
    }

    struct Frame {
        VmValue last_result;
        std::int32_t pending_exception = -1;
    };
    Frame frame;
    std::uint32_t pc = 0;
    ++depth_;
    ++stats_.invocations;
    call_stack_.push_back({em->class_name, em->name});
    const auto finish_error = [&](VmCallResult r) {
        --depth_;
        if (!call_stack_.empty()) call_stack_.pop_back();
        return r;
    };
    try {
        while (true) {
            if (stop_) {
                VmCallResult r;
                r.ok = true;
                return finish_error(r);
            }
            const auto off_it = pre->by_offset.find(pc);
            if (off_it == pre->by_offset.end()) {
                throw FatalVm{"execution reached non-instruction offset " +
                              std::to_string(pc) + " in " + em->class_name + "->" +
                              em->name};
            }
            const DexInstruction& ins = pre->insns[off_it->second];
            if (ins.mnemonic == "__unsupported__") {
                throw FatalVm{"method " + em->class_name + "->" + em->name +
                              " is not decodable: " + ins.reason};
            }
            if (++stats_.instructions > config_.max_steps) {
                throw FatalVm{"instruction budget exceeded (" +
                              std::to_string(config_.max_steps) + " steps)"};
            }
            std::uint32_t next = pc + ins.width;
            const auto regv = [&](std::size_t i) -> VmValue& {
                static VmValue sink;
                if (i >= ins.registers.size() || ins.registers[i] >= regs.size())
                    return sink;
                return regs[ins.registers[i]];
            };
            const auto set_reg = [&](std::size_t i, const VmValue& v) { regv(i) = v; };
            // Wide (long/double) values live in a register pair: slot k
            // holds the low 32 bits, slot k+1 the high 32 bits.
            const auto reg_num = [&](std::size_t i) -> std::size_t {
                return i < ins.registers.size() ? ins.registers[i] : 0u;
            };
            const auto get_pair = [&](std::size_t i) -> VmValue {
                const std::size_t n = reg_num(i);
                VmValue v;
                if (n < regs.size()) v.lo = regs[n].lo;
                if (n + 1u < regs.size()) v.hi = regs[n + 1u].lo;
                return v;
            };
            const auto put_pair = [&](std::size_t i, const VmValue& v) {
                const std::size_t n = reg_num(i);
                if (n < regs.size()) {
                    regs[n].lo = v.lo;
                    regs[n].hi = 0;
                    regs[n].ref = -1;
                }
                if (n + 1u < regs.size()) {
                    regs[n + 1u].lo = v.hi;
                    regs[n + 1u].hi = 0;
                    regs[n + 1u].ref = -1;
                }
            };
            bool returned = false;
            VmValue return_value;
            try {
                switch (ins.opcode) {
                    case 0x00: break;  // nop (and payload pseudo-insns)
                    case 0x01: case 0x02: case 0x03: {  // move
                        VmValue dst;
                        dst.lo = regv(1).lo;
                        set_reg(0, dst);
                        break;
                    }
                    case 0x04: case 0x05: case 0x06:  // move-wide
                        put_pair(0, get_pair(1));
                        break;
                    case 0x07: case 0x08: case 0x09:  // move-object
                        set_reg(0, VmValue::object(regv(1).ref));
                        break;
                    case 0x0a: {  // move-result
                        VmValue v;
                        v.lo = frame.last_result.lo;
                        v.ref = frame.last_result.ref;
                        set_reg(0, v);
                        break;
                    }
                    case 0x0b:  // move-result-wide
                        put_pair(0, frame.last_result);
                        break;
                    case 0x0c:  // move-result-object
                        set_reg(0, VmValue::object(frame.last_result.ref));
                        break;
                    case 0x0d:  // move-exception
                        set_reg(0, VmValue::object(frame.pending_exception));
                        break;
                    case 0x0e:  // return-void
                        returned = true;
                        break;
                    case 0x0f:  // return
                        return_value = regv(0);
                        returned = true;
                        break;
                    case 0x10:  // return-wide
                        return_value = get_pair(0);
                        returned = true;
                        break;
                    case 0x11:  // return-object
                        return_value = VmValue::object(regv(0).ref);
                        returned = true;
                        break;
                    case 0x12: case 0x13: case 0x14: case 0x15:  // const*
                        if (ins.opcode == 0x15u) {
                            set_reg(0, VmValue::integer(
                                           static_cast<std::int32_t>(ins.literal)));
                        } else {
                            set_reg(0, VmValue::integer(
                                           static_cast<std::int32_t>(ins.literal)));
                        }
                        break;
                    case 0x16: case 0x17: case 0x18: case 0x19:  // const-wide*
                        put_pair(0, VmValue::wide(ins.literal));
                        break;
                    case 0x1a: case 0x1b: {  // const-string(/jumbo)
                        const std::string s = dex->string_at(ins.index);
                        set_reg(0, VmValue::object(alloc_string(s)));
                        break;
                    }
                    case 0x1c: {  // const-class
                        const std::string t = dex->type_at(ins.index);
                        set_reg(0, VmValue::object(alloc_class_object(t)));
                        break;
                    }
                    case 0x1d: {  // monitor-enter
                        const std::int32_t r = regv(0).ref;
                        if (r < 0)
                            throw_exception("Ljava/lang/NullPointerException;",
                                            "monitor-enter on null");
                        ++monitor_depth_[r];
                        break;
                    }
                    case 0x1e: {  // monitor-exit
                        const std::int32_t r = regv(0).ref;
                        if (r < 0)
                            throw_exception("Ljava/lang/NullPointerException;",
                                            "monitor-exit on null");
                        auto it = monitor_depth_.find(r);
                        if (it == monitor_depth_.end() || it->second <= 0)
                            throw_exception(
                                "Ljava/lang/IllegalMonitorStateException;",
                                "monitor-exit without monitor-enter");
                        --it->second;
                        break;
                    }
                    case 0x1f: {  // check-cast
                        const std::string t = dex->type_at(ins.index);
                        const std::int32_t r = regv(0).ref;
                        if (r >= 0) {
                            if (!type_known(t))
                                throw FatalVm{"check-cast to unknown type " + t};
                            if (!is_instance_of(r, t)) {
                                // Framework stub objects (created by the
                                // counted-default paths) adopt the cast
                                // target type: they stand in for exactly
                                // such framework values. Real app objects
                                // still fail the cast.
                                VmFrameworkObject* fo = framework_get(r);
                                const bool is_stub =
                                    fo && (fo->kind == "defaulted" ||
                                           fo->kind == "gms-default" ||
                                           class_of(r) == "Ljava/lang/Object;");
                                if (is_stub &&
                                    (looks_framework(t) ||
                                     fo->kind == "defaulted" ||
                                     fo->kind == "gms-default")) {
                                    if (VmHeapObject* obj = heap_get(r))
                                        obj->class_name = t;
                                    // Run the adopted class's constructor so
                                    // its fields are initialized the way real
                                    // inflation/construction would have done
                                    // (e.g. ContentFrameLayout's Rects).
                                    const std::int32_t ctx_ref =
                                        fo->ints.count("context_ref") != 0
                                            ? static_cast<std::int32_t>(
                                                  fo->ints["context_ref"])
                                            : -1;
                                    const VmValue ctx =
                                        ctx_ref >= 0 ? VmValue::object(ctx_ref)
                                                   : VmValue::null_object();
                                    const VmValue attrs = VmValue::null_object();
                                    for (const char* sig :
                                         {"()V", "(Landroid/content/Context;)V",
                                          "(Landroid/content/Context;Landroid/util/AttributeSet;)V"}) {
                                        if (method_access_flags(t, "<init>", sig) < 0)
                                            continue;
                                        std::vector<VmValue> iargs;
                                        if (std::string(sig).find("Context") !=
                                            std::string::npos)
                                            iargs.push_back(ctx);
                                        if (std::string(sig).find("AttributeSet") !=
                                            std::string::npos)
                                            iargs.push_back(attrs);
                                        (void)invoke_virtual(r, "<init>", sig, iargs);
                                        break;
                                    }
                                } else {
                                    throw_exception(
                                        "Ljava/lang/ClassCastException;",
                                        class_of(r) + " cannot be cast to " + t);
                                }
                            }
                        }
                        break;
                    }
                    case 0x20: {  // instance-of
                        const std::string t = dex->type_at(ins.index);
                        if (!type_known(t))
                            throw FatalVm{"instance-of unknown type " + t};
                        set_reg(0, VmValue::integer(
                                       is_instance_of(regv(1).ref, t) ? 1 : 0));
                        break;
                    }
                    case 0x21: {  // array-length
                        const VmHeapObject* arr = heap_get(regv(1).ref);
                        if (!arr || !arr->is_array)
                            throw_exception(regv(1).ref < 0
                                                ? "Ljava/lang/NullPointerException;"
                                                : "Ljava/lang/ClassCastException;",
                                            "array-length on non-array");
                        set_reg(0, VmValue::integer(
                                       static_cast<std::int32_t>(arr->elems.size())));
                        break;
                    }
                    case 0x22: {  // new-instance
                        const std::string t = dex->type_at(ins.index);
                        if (!type_known(t))
                            throw FatalVm{"new-instance of unknown type " + t};
                        ensure_class_initialized(t);
                        set_reg(0, VmValue::object(alloc_object(t)));
                        break;
                    }
                    case 0x23: {  // new-array
                        const std::string t = dex->type_at(ins.index);
                        const std::int32_t len = regv(1).i32();
                        if (len < 0)
                            throw_exception("Ljava/lang/NegativeArraySizeException;",
                                            std::to_string(len));
                        const std::string elem =
                            (!t.empty() && t.front() == '[') ? t.substr(1) : t;
                        set_reg(0, VmValue::object(
                                       alloc_array(elem, static_cast<std::size_t>(len))));
                        break;
                    }
                    case 0x24: case 0x25: {  // filled-new-array(/range)
                        const std::string t = dex->type_at(ins.index);
                        const std::string elem =
                            (!t.empty() && t.front() == '[') ? t.substr(1) : t;
                        const bool wide_elem = is_wide_descriptor(elem);
                        std::vector<VmValue> values;
                        for (std::size_t i = 0; i < ins.registers.size();) {
                            if (wide_elem && i + 1u < ins.registers.size()) {
                                VmValue v;
                                v.lo = regv(i).lo;
                                v.hi = regv(i + 1u).lo;
                                values.push_back(v);
                                i += 2u;
                            } else {
                                values.push_back(regv(i));
                                ++i;
                            }
                        }
                        const std::int32_t ref =
                            alloc_array(elem, values.size());
                        VmHeapObject* arr = heap_get(ref);
                        for (std::size_t i = 0; i < values.size() && arr; ++i)
                            arr->elems[i] = values[i];
                        frame.last_result = VmValue::object(ref);
                        break;
                    }
                    case 0x26: {  // fill-array-data
                        const std::int32_t ref = regv(0).ref;
                        VmHeapObject* arr = heap_get(ref);
                        if (!arr || !arr->is_array)
                            throw_exception("Ljava/lang/ArrayStoreException;",
                                            "fill-array-data on non-array");
                        const std::int64_t target =
                            static_cast<std::int64_t>(pc) + ins.target_offset;
                        if (target < 0 ||
                            static_cast<std::size_t>(target) + 4u > code.insns.size())
                            throw FatalVm{"fill-array-data payload out of range"};
                        const std::size_t base = static_cast<std::size_t>(target);
                        const std::uint32_t width = code.insns[base + 1u];
                        const std::uint64_t count =
                            std::uint64_t(code.insns[base + 2u]) |
                            (std::uint64_t(code.insns[base + 3u]) << 16);
                        // Payload data bytes are little-endian across the
                        // code-unit stream starting right after the header.
                        const auto data_byte = [&](std::size_t k) -> std::uint8_t {
                            const std::size_t unit_index = base + 4u + k / 2u;
                            if (unit_index >= code.insns.size()) return 0;
                            const std::uint16_t unit = code.insns[unit_index];
                            return (k % 2u == 0u)
                                       ? static_cast<std::uint8_t>(unit & 0xffu)
                                       : static_cast<std::uint8_t>(unit >> 8);
                        };
                        for (std::uint64_t i = 0; i < count; ++i) {
                            if (i >= arr->elems.size())
                                throw_exception(
                                    "Ljava/lang/ArrayIndexOutOfBoundsException;",
                                    "fill-array-data overruns array");
                            std::uint64_t bits = 0;
                            for (std::uint32_t b = 0; b < width; ++b) {
                                bits |= std::uint64_t(
                                            data_byte(static_cast<std::size_t>(i) * width + b))
                                        << (8u * b);
                            }
                            VmValue v;
                            v.lo = static_cast<std::uint32_t>(bits);
                            v.hi = static_cast<std::uint32_t>(bits >> 32);
                            if (width == 1u)
                                v = VmValue::integer(static_cast<std::int8_t>(bits));
                            else if (width == 2u)
                                v = VmValue::integer(static_cast<std::int16_t>(bits));
                            else if (width == 4u)
                                v = VmValue::integer(static_cast<std::int32_t>(bits));
                            arr->elems[static_cast<std::size_t>(i)] = v;
                        }
                        break;
                    }
                    case 0x27: {  // throw
                        const std::int32_t r = regv(0).ref;
                        if (r < 0)
                            throw_exception("Ljava/lang/NullPointerException;", "throw null");
                        VmThrow e;
                        e.ref = r;
                        e.class_name = class_of(r);
                        const VmValue msg = get_field(r, "message", "Ljava/lang/String;");
                        e.message = string_value_of(msg.ref);
                        throw e;
                    }
                    case 0x28: case 0x29: case 0x2a: {  // goto*
                        const std::int64_t at =
                            static_cast<std::int64_t>(pc) + ins.target_offset;
                        if (at < 0 || at >= static_cast<std::int64_t>(code.insns_size))
                            throw FatalVm{"goto target outside method"};
                        next = static_cast<std::uint32_t>(at);
                        break;
                    }
                    case 0x2b: case 0x2c: {  // packed/sparse-switch
                        const std::int32_t key = regv(0).i32();
                        const std::int64_t payload_at =
                            static_cast<std::int64_t>(pc) + ins.target_offset;
                        bool taken = false;
                        if (payload_at >= 0 &&
                            static_cast<std::size_t>(payload_at) + 2u <= code.insns.size()) {
                            const std::size_t base = static_cast<std::size_t>(payload_at);
                            if (ins.opcode == 0x2bu) {
                                const auto first_key = static_cast<std::int32_t>(
                                    std::uint32_t(code.insns[base + 2u]) |
                                    (std::uint32_t(code.insns[base + 3u]) << 16));
                                const std::uint32_t size = code.insns[base + 1u];
                                const std::int64_t rel =
                                    static_cast<std::int64_t>(key) - first_key;
                                if (rel >= 0 && rel < size) {
                                    const std::size_t toff =
                                        base + 4u + static_cast<std::size_t>(rel) * 2u;
                                    if (toff + 2u <= code.insns.size()) {
                                        const auto t = static_cast<std::int32_t>(
                                            std::uint32_t(code.insns[toff]) |
                                            (std::uint32_t(code.insns[toff + 1u]) << 16));
                                        const std::int64_t at =
                                            static_cast<std::int64_t>(pc) + t;
                                        if (at >= 0 && at < static_cast<std::int64_t>(code.insns_size)) {
                                            next = static_cast<std::uint32_t>(at);
                                            taken = true;
                                        }
                                    }
                                }
                            } else {
                                const std::uint32_t size = code.insns[base + 1u];
                                for (std::uint32_t i = 0; i < size; ++i) {
                                    const std::size_t koff = base + 2u + i * 2u;
                                    if (koff + 2u > code.insns.size()) break;
                                    const auto k = static_cast<std::int32_t>(
                                        std::uint32_t(code.insns[koff]) |
                                        (std::uint32_t(code.insns[koff + 1u]) << 16));
                                    if (k != key) continue;
                                    const std::size_t toff =
                                        base + 2u + 2u * size + i * 2u;
                                    if (toff + 2u > code.insns.size()) break;
                                    const auto t = static_cast<std::int32_t>(
                                        std::uint32_t(code.insns[toff]) |
                                        (std::uint32_t(code.insns[toff + 1u]) << 16));
                                    const std::int64_t at =
                                        static_cast<std::int64_t>(pc) + t;
                                    if (at >= 0 && at < static_cast<std::int64_t>(code.insns_size)) {
                                        next = static_cast<std::uint32_t>(at);
                                        taken = true;
                                    }
                                    break;
                                }
                            }
                        }
                        (void)taken;
                        break;
                    }
                    case 0x2d: case 0x2e: {  // cmpl/cmpg-float
                        const float a = regv(1).f32(), b = regv(2).f32();
                        set_reg(0, VmValue::integer(
                                       compare_double(a, b, ins.opcode == 0x2eu)));
                        break;
                    }
                    case 0x2f: case 0x30: {  // cmpl/cmpg-double
                        const double a = get_pair(1).f64(), b = get_pair(2).f64();
                        set_reg(0, VmValue::integer(
                                       compare_double(a, b, ins.opcode == 0x30u)));
                        break;
                    }
                    case 0x31: {  // cmp-long
                        const std::int64_t a = get_pair(1).i64(), b = get_pair(2).i64();
                        set_reg(0, VmValue::integer(a < b ? -1 : (a > b ? 1 : 0)));
                        break;
                    }
                    case 0x32: case 0x33: case 0x34: case 0x35: case 0x36: case 0x37: {
                        const std::int32_t a = regv(0).i32(), b = regv(1).i32();
                        bool take = false;
                        switch (ins.opcode) {
                            case 0x32: take = a == b; break;
                            case 0x33: take = a != b; break;
                            case 0x34: take = a < b; break;
                            case 0x35: take = a >= b; break;
                            case 0x36: take = a > b; break;
                            default: take = a <= b; break;
                        }
                        if (take) {
                            const std::int64_t at =
                                static_cast<std::int64_t>(pc) + ins.target_offset;
                            if (at < 0 || at >= static_cast<std::int64_t>(code.insns_size))
                                throw FatalVm{"branch target outside method"};
                            next = static_cast<std::uint32_t>(at);
                        }
                        break;
                    }
                    case 0x38: case 0x39: case 0x3a: case 0x3b: case 0x3c: case 0x3d: {
                        const std::int32_t a = regv(0).i32();
                        bool take = false;
                        switch (ins.opcode) {
                            case 0x38: take = a == 0; break;
                            case 0x39: take = a != 0; break;
                            case 0x3a: take = a < 0; break;
                            case 0x3b: take = a >= 0; break;
                            case 0x3c: take = a > 0; break;
                            default: take = a <= 0; break;
                        }
                        if (take) {
                            const std::int64_t at =
                                static_cast<std::int64_t>(pc) + ins.target_offset;
                            if (at < 0 || at >= static_cast<std::int64_t>(code.insns_size))
                                throw FatalVm{"branch target outside method"};
                            next = static_cast<std::uint32_t>(at);
                        }
                        break;
                    }
                    case 0x44: case 0x45: case 0x46: case 0x47: case 0x48: case 0x49: case 0x4a:
                    case 0x4b: case 0x4c: case 0x4d: case 0x4e: case 0x4f: case 0x50: case 0x51: {
                        const bool is_get = ins.opcode < 0x4bu;
                        VmHeapObject* arr = heap_get(regv(1).ref);
                        const std::int32_t idx = regv(2).i32();
                        if (!arr || !arr->is_array)
                            throw_exception(regv(1).ref < 0
                                                ? "Ljava/lang/NullPointerException;"
                                                : "Ljava/lang/ClassCastException;",
                                            "array access on non-array");
                        if (idx < 0 || static_cast<std::size_t>(idx) >= arr->elems.size()) {
                            throw_exception(
                                "Ljava/lang/ArrayIndexOutOfBoundsException;",
                                "index " + std::to_string(idx) + " length " +
                                    std::to_string(arr->elems.size()));
                        }
                        const unsigned kind = (ins.opcode - (is_get ? 0x44u : 0x4bu)) % 7u;
                        if (is_get) {
                            VmValue v = arr->elems[static_cast<std::size_t>(idx)];
                            if (kind == 3u) v = VmValue::integer(v.lo != 0u ? 1 : 0);
                            else if (kind == 4u)
                                v = VmValue::integer(static_cast<std::int32_t>(
                                    static_cast<std::int8_t>(v.lo)));
                            else if (kind == 5u)
                                v = VmValue::integer(static_cast<std::int32_t>(
                                    static_cast<std::uint16_t>(v.lo)));
                            else if (kind == 6u)
                                v = VmValue::integer(static_cast<std::int32_t>(
                                    static_cast<std::int16_t>(v.lo)));
                            else if (kind == 2u)
                                v = VmValue::object(v.ref);
                            if (kind == 1u) put_pair(0, v);  // aget-wide
                            else set_reg(0, v);
                        } else {
                            VmValue v = (kind == 1u) ? get_pair(0) : regv(0);
                            if (kind == 3u) v = VmValue::integer(v.lo != 0u ? 1 : 0);
                            else if (kind == 4u)
                                v = VmValue::integer(static_cast<std::int32_t>(
                                    static_cast<std::int8_t>(v.lo)));
                            else if (kind == 5u)
                                v = VmValue::integer(static_cast<std::int32_t>(
                                    static_cast<std::uint16_t>(v.lo)));
                            else if (kind == 6u)
                                v = VmValue::integer(static_cast<std::int32_t>(
                                    static_cast<std::int16_t>(v.lo)));
                            else if (kind == 2u)
                                v = VmValue::object(v.ref);
                            else if (kind == 1u)
                                v = VmValue::wide(v.i64());
                            arr->elems[static_cast<std::size_t>(idx)] = v;
                        }
                        break;
                    }
                    case 0x52: case 0x53: case 0x54: case 0x55: case 0x56: case 0x57: case 0x58:
                    case 0x59: case 0x5a: case 0x5b: case 0x5c: case 0x5d: case 0x5e: case 0x5f: {
                        const bool is_get = ins.opcode < 0x59u;
                        const DexField* f =
                            ins.has_index && ins.index < dex->fields.size()
                                ? &dex->fields[ins.index]
                                : nullptr;
                        const std::string type = f ? f->type_name : std::string("I");
                        const std::string fname = f ? f->name : std::string();
                        const std::string decl = f ? f->class_name : std::string();
                        const bool wide_field = is_wide_descriptor(type);
                        if (is_get) {
                            if (regv(1).ref < 0)
                                throw_exception("Ljava/lang/NullPointerException;",
                                                "iget on null");
                            const VmValue v =
                                get_field(regv(1).ref, fname, type, decl);
                            if (wide_field) put_pair(0, v);
                            else set_reg(0, v);
                        } else {
                            if (regv(1).ref < 0)
                                throw_exception("Ljava/lang/NullPointerException;",
                                                "iput on null");
                            set_field(regv(1).ref, fname,
                                      wide_field ? get_pair(0) : regv(0), type, decl);
                        }
                        break;
                    }
                    case 0x60: case 0x61: case 0x62: case 0x63: case 0x64: case 0x65: case 0x66:
                    case 0x67: case 0x68: case 0x69: case 0x6a: case 0x6b: case 0x6c: case 0x6d: {
                        const bool is_get = ins.opcode < 0x67u;
                        const DexField* f =
                            ins.has_index && ins.index < dex->fields.size()
                                ? &dex->fields[ins.index]
                                : nullptr;
                        const std::string type = f ? f->type_name : std::string("I");
                        const std::string cls = f ? f->class_name : std::string();
                        const std::string fname = f ? f->name : std::string();
                        const bool wide_field = is_wide_descriptor(type);
                        if (!cls.empty()) ensure_class_initialized(cls);
                        if (is_get) {
                            const VmValue v = get_static(cls, fname, type);
                            if (wide_field) put_pair(0, v);
                            else set_reg(0, v);
                        } else {
                            set_static(cls, fname,
                                       wide_field ? get_pair(0) : regv(0), type);
                        }
                        break;
                    }
                    case 0x6e: case 0x6f: case 0x70: case 0x71: case 0x72:
                    case 0x74: case 0x75: case 0x76: case 0x77: case 0x78: {
                        const int kind = static_cast<int>(
                            (ins.opcode >= 0x74u ? ins.opcode - 0x74u
                                                 : ins.opcode - 0x6eu));
                        const DexMethod* m =
                            ins.has_index && ins.index < dex->methods.size()
                                ? &dex->methods[ins.index]
                                : nullptr;
                        if (!m) throw FatalVm{"invoke with invalid method index"};
                        std::vector<std::string> params;
                        std::string ret = "V";
                        if (m->proto_idx < dex->protos.size()) {
                            params = dex->protos[m->proto_idx].parameters;
                            ret = dex->protos[m->proto_idx].return_type;
                        }
                        std::vector<VmValue> call_args;
                        std::size_t ri = 0;
                        const auto take_arg = [&](bool wide) {
                            VmValue v;
                            if (ri < ins.registers.size()) {
                                const VmValue s = regs[ins.registers[ri]];
                                v.lo = s.lo;
                                v.ref = s.ref;
                                ++ri;
                            }
                            if (wide && ri < ins.registers.size()) {
                                v.hi = regs[ins.registers[ri]].lo;
                                ++ri;
                            }
                            return v;
                        };
                        if (kind != 3) call_args.push_back(take_arg(false));  // receiver
                        for (const auto& p : params)
                            call_args.push_back(take_arg(is_wide_descriptor(p)));
                        const VmCallResult r =
                            invoke_ref(dex, ins.index, call_args, kind);
                        if (!r.ok) {
                            if (!r.error.empty()) throw FatalVm{r.error};
                            throw VmThrow{r.exception_ref, r.exception_class,
                                          r.exception_message};
                        }
                        frame.last_result = r.value;
                        (void)ret;
                        break;
                    }
                    case 0x7b: set_reg(0, VmValue::integer(-regv(1).i32())); break;
                    case 0x7c: set_reg(0, VmValue::integer(~regv(1).i32())); break;
                    case 0x7d: put_pair(0, VmValue::wide(-get_pair(1).i64())); break;
                    case 0x7e: put_pair(0, VmValue::wide(~get_pair(1).i64())); break;
                    case 0x7f: set_reg(0, VmValue::floating(-regv(1).f32())); break;
                    case 0x80: put_pair(0, VmValue::doubling(-get_pair(1).f64())); break;
                    case 0x81: put_pair(0, VmValue::wide(regv(1).i32())); break;
                    case 0x82: set_reg(0, VmValue::floating(static_cast<float>(regv(1).i32()))); break;
                    case 0x83: put_pair(0, VmValue::doubling(static_cast<double>(regv(1).i32()))); break;
                    case 0x84: set_reg(0, VmValue::integer(static_cast<std::int32_t>(get_pair(1).i64()))); break;
                    case 0x85: set_reg(0, VmValue::floating(static_cast<float>(get_pair(1).i64()))); break;
                    case 0x86: put_pair(0, VmValue::doubling(static_cast<double>(get_pair(1).i64()))); break;
                    case 0x87: set_reg(0, VmValue::integer(float_to_int(regv(1).f32()))); break;
                    case 0x88: put_pair(0, VmValue::doubling(static_cast<double>(regv(1).f32()))); break;
                    case 0x89: put_pair(0, VmValue::wide(float_to_long(regv(1).f32()))); break;
                    case 0x8a: set_reg(0, VmValue::integer(double_to_int(get_pair(1).f64()))); break;
                    case 0x8b: put_pair(0, VmValue::wide(double_to_long(get_pair(1).f64()))); break;
                    case 0x8c: set_reg(0, VmValue::floating(static_cast<float>(get_pair(1).f64()))); break;
                    case 0x8d: set_reg(0, VmValue::integer(static_cast<std::int32_t>(static_cast<std::int8_t>(regv(1).lo)))); break;
                    case 0x8e: set_reg(0, VmValue::integer(static_cast<std::int32_t>(static_cast<std::uint16_t>(regv(1).lo)))); break;
                    case 0x8f: set_reg(0, VmValue::integer(static_cast<std::int32_t>(static_cast<std::int16_t>(regv(1).lo)))); break;
                    case 0x90: case 0x91: case 0x92: case 0x93: case 0x94: case 0x95:
                    case 0x96: case 0x97: case 0x98: case 0x99: case 0x9a: {
                        const std::int32_t a = regv(1).i32(), b = regv(2).i32();
                        std::int32_t v = 0;
                        switch (ins.opcode) {
                            case 0x90: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) + static_cast<std::uint32_t>(b)); break;
                            case 0x91: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) - static_cast<std::uint32_t>(b)); break;
                            case 0x92: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) * static_cast<std::uint32_t>(b)); break;
                            case 0x93:
                                if (b == 0) throw_exception("Ljava/lang/ArithmeticException;", "/ by zero");
                                v = (a == std::numeric_limits<std::int32_t>::min() && b == -1) ? a : a / b;
                                break;
                            case 0x94:
                                if (b == 0) throw_exception("Ljava/lang/ArithmeticException;", "/ by zero");
                                v = (a == std::numeric_limits<std::int32_t>::min() && b == -1) ? 0 : a % b;
                                break;
                            case 0x95: v = a & b; break;
                            case 0x96: v = a | b; break;
                            case 0x97: v = a ^ b; break;
                            case 0x98: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) << (b & 31)); break;
                            case 0x99: v = a >> (b & 31); break;
                            default: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) >> (b & 31)); break;
                        }
                        set_reg(0, VmValue::integer(v));
                        break;
                    }
                    case 0x9b: case 0x9c: case 0x9d: case 0x9e: case 0x9f: case 0xa0:
                    case 0xa1: case 0xa2: case 0xa3: case 0xa4: case 0xa5: {
                        const std::int64_t a = get_pair(1).i64(), b = get_pair(2).i64();
                        std::int64_t v = 0;
                        switch (ins.opcode) {
                            case 0x9b: v = static_cast<std::int64_t>(static_cast<std::uint64_t>(a) + static_cast<std::uint64_t>(b)); break;
                            case 0x9c: v = static_cast<std::int64_t>(static_cast<std::uint64_t>(a) - static_cast<std::uint64_t>(b)); break;
                            case 0x9d: v = static_cast<std::int64_t>(static_cast<std::uint64_t>(a) * static_cast<std::uint64_t>(b)); break;
                            case 0x9e:
                                if (b == 0) throw_exception("Ljava/lang/ArithmeticException;", "/ by zero");
                                v = (a == std::numeric_limits<std::int64_t>::min() && b == -1) ? a : a / b;
                                break;
                            case 0x9f:
                                if (b == 0) throw_exception("Ljava/lang/ArithmeticException;", "/ by zero");
                                v = (a == std::numeric_limits<std::int64_t>::min() && b == -1) ? 0 : a % b;
                                break;
                            case 0xa0: v = a & b; break;
                            case 0xa1: v = a | b; break;
                            case 0xa2: v = a ^ b; break;
                            case 0xa3: v = static_cast<std::int64_t>(static_cast<std::uint64_t>(a) << (b & 63)); break;
                            case 0xa4: v = a >> (b & 63); break;
                            default: v = static_cast<std::int64_t>(static_cast<std::uint64_t>(a) >> (b & 63)); break;
                        }
                        put_pair(0, VmValue::wide(v));
                        break;
                    }
                    case 0xa6: case 0xa7: case 0xa8: case 0xa9: case 0xaa: {
                        const float a = regv(1).f32(), b = regv(2).f32();
                        float v = 0;
                        switch (ins.opcode) {
                            case 0xa6: v = a + b; break;
                            case 0xa7: v = a - b; break;
                            case 0xa8: v = a * b; break;
                            case 0xa9: v = a / b; break;
                            default: v = std::fmod(a, b); break;
                        }
                        set_reg(0, VmValue::floating(v));
                        break;
                    }
                    case 0xab: case 0xac: case 0xad: case 0xae: case 0xaf: {
                        const double a = get_pair(1).f64(), b = get_pair(2).f64();
                        double v = 0;
                        switch (ins.opcode) {
                            case 0xab: v = a + b; break;
                            case 0xac: v = a - b; break;
                            case 0xad: v = a * b; break;
                            case 0xae: v = a / b; break;
                            default: v = std::fmod(a, b); break;
                        }
                        put_pair(0, VmValue::doubling(v));
                        break;
                    }
                    case 0xb0: case 0xb1: case 0xb2: case 0xb3: case 0xb4: case 0xb5:
                    case 0xb6: case 0xb7: case 0xb8: case 0xb9: case 0xba: {
                        const unsigned op = ins.opcode - 0xb0u;
                        std::int32_t b = regv(1).i32();
                        std::int32_t a = regv(0).i32();
                        std::int32_t v = 0;
                        switch (op) {
                            case 0: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) + static_cast<std::uint32_t>(b)); break;
                            case 1: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) - static_cast<std::uint32_t>(b)); break;
                            case 2: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) * static_cast<std::uint32_t>(b)); break;
                            case 3:
                                if (b == 0) throw_exception("Ljava/lang/ArithmeticException;", "/ by zero");
                                v = (a == std::numeric_limits<std::int32_t>::min() && b == -1) ? a : a / b;
                                break;
                            case 4:
                                if (b == 0) throw_exception("Ljava/lang/ArithmeticException;", "/ by zero");
                                v = (a == std::numeric_limits<std::int32_t>::min() && b == -1) ? 0 : a % b;
                                break;
                            case 5: v = a & b; break;
                            case 6: v = a | b; break;
                            case 7: v = a ^ b; break;
                            case 8: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) << (b & 31)); break;
                            case 9: v = a >> (b & 31); break;
                            default: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) >> (b & 31)); break;
                        }
                        set_reg(0, VmValue::integer(v));
                        (void)op;
                        break;
                    }
                    case 0xbb: case 0xbc: case 0xbd: case 0xbe: case 0xbf: case 0xc0:
                    case 0xc1: case 0xc2: case 0xc3: case 0xc4: case 0xc5: {
                        const unsigned op = ins.opcode - 0xbbu;
                        const std::int64_t a = get_pair(0).i64(), b = get_pair(1).i64();
                        std::int64_t v = 0;
                        switch (op) {
                            case 0: v = static_cast<std::int64_t>(static_cast<std::uint64_t>(a) + static_cast<std::uint64_t>(b)); break;
                            case 1: v = static_cast<std::int64_t>(static_cast<std::uint64_t>(a) - static_cast<std::uint64_t>(b)); break;
                            case 2: v = static_cast<std::int64_t>(static_cast<std::uint64_t>(a) * static_cast<std::uint64_t>(b)); break;
                            case 3:
                                if (b == 0) throw_exception("Ljava/lang/ArithmeticException;", "/ by zero");
                                v = (a == std::numeric_limits<std::int64_t>::min() && b == -1) ? a : a / b;
                                break;
                            case 4:
                                if (b == 0) throw_exception("Ljava/lang/ArithmeticException;", "/ by zero");
                                v = (a == std::numeric_limits<std::int64_t>::min() && b == -1) ? 0 : a % b;
                                break;
                            case 5: v = a & b; break;
                            case 6: v = a | b; break;
                            case 7: v = a ^ b; break;
                            case 8: v = static_cast<std::int64_t>(static_cast<std::uint64_t>(a) << (b & 63)); break;
                            case 9: v = a >> (b & 63); break;
                            default: v = static_cast<std::int64_t>(static_cast<std::uint64_t>(a) >> (b & 63)); break;
                        }
                        put_pair(0, VmValue::wide(v));
                        break;
                    }
                    case 0xc6: case 0xc7: case 0xc8: case 0xc9: case 0xca: {
                        const unsigned op = ins.opcode - 0xc6u;
                        const float a = regv(0).f32(), b = regv(1).f32();
                        float v = 0;
                        switch (op) {
                            case 0: v = a + b; break;
                            case 1: v = a - b; break;
                            case 2: v = a * b; break;
                            case 3: v = a / b; break;
                            default: v = std::fmod(a, b); break;
                        }
                        set_reg(0, VmValue::floating(v));
                        break;
                    }
                    case 0xcb: case 0xcc: case 0xcd: case 0xce: case 0xcf: {
                        const unsigned op = ins.opcode - 0xcbu;
                        const double a = get_pair(0).f64(), b = get_pair(1).f64();
                        double v = 0;
                        switch (op) {
                            case 0: v = a + b; break;
                            case 1: v = a - b; break;
                            case 2: v = a * b; break;
                            case 3: v = a / b; break;
                            default: v = std::fmod(a, b); break;
                        }
                        put_pair(0, VmValue::doubling(v));
                        break;
                    }
                    case 0xd8: case 0xd9: case 0xda: case 0xdb: case 0xdc: case 0xdd:
                    case 0xde: case 0xdf: case 0xe0: case 0xe1: case 0xe2: {
                        // lit8 ops (22b): add,rsub,mul,div,rem,and,or,xor,shl,shr,ushr
                        const unsigned op = ins.opcode - 0xd8u;
                        const std::int32_t a = regv(1).i32();
                        const std::int32_t lit = static_cast<std::int32_t>(ins.literal);
                        std::int32_t v = 0;
                        switch (op) {
                            case 0: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) + static_cast<std::uint32_t>(lit)); break;
                            case 1: v = lit - a; break;
                            case 2: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) * static_cast<std::uint32_t>(lit)); break;
                            case 3:
                                if (lit == 0) throw_exception("Ljava/lang/ArithmeticException;", "/ by zero");
                                v = (a == std::numeric_limits<std::int32_t>::min() && lit == -1) ? a : a / lit;
                                break;
                            case 4:
                                if (lit == 0) throw_exception("Ljava/lang/ArithmeticException;", "/ by zero");
                                v = (a == std::numeric_limits<std::int32_t>::min() && lit == -1) ? 0 : a % lit;
                                break;
                            case 5: v = a & lit; break;
                            case 6: v = a | lit; break;
                            case 7: v = a ^ lit; break;
                            case 8: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) << (lit & 31)); break;
                            case 9: v = a >> (lit & 31); break;
                            default: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) >> (lit & 31)); break;
                        }
                        set_reg(0, VmValue::integer(v));
                        break;
                    }
                    case 0xd0: case 0xd1: case 0xd2: case 0xd3: case 0xd4: case 0xd5:
                    case 0xd6: case 0xd7: {
                        // lit16 ops (22s): add,rsub,mul,div,rem,and,or,xor
                        const unsigned op = ins.opcode - 0xd0u;
                        const std::int32_t a = regv(1).i32();
                        const std::int32_t lit = static_cast<std::int32_t>(ins.literal);
                        std::int32_t v = 0;
                        switch (op) {
                            case 0: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) + static_cast<std::uint32_t>(lit)); break;
                            case 1: v = lit - a; break;
                            case 2: v = static_cast<std::int32_t>(static_cast<std::uint32_t>(a) * static_cast<std::uint32_t>(lit)); break;
                            case 3:
                                if (lit == 0) throw_exception("Ljava/lang/ArithmeticException;", "/ by zero");
                                v = (a == std::numeric_limits<std::int32_t>::min() && lit == -1) ? a : a / lit;
                                break;
                            case 4:
                                if (lit == 0)
                                    throw_exception("Ljava/lang/ArithmeticException;", "/ by zero");
                                v = (a == std::numeric_limits<std::int32_t>::min() && lit == -1) ? 0 : a % lit;
                                break;
                            case 5: v = a & lit; break;
                            case 6: v = a | lit; break;
                            default: v = a ^ lit; break;
                        }
                        set_reg(0, VmValue::integer(v));
                        break;
                    }
                    case 0xfa: case 0xfb: case 0xfc: case 0xfd:
                        throw FatalVm{"invoke-polymorphic/invoke-custom is not "
                                      "implemented by the FinnOS DEX VM"};
                    case 0xfe: {  // const-method-handle
                        const std::int32_t ref =
                            new_framework_object("Ljava/lang/invoke/MethodHandle;",
                                                 "method-handle");
                        if (VmFrameworkObject* fo = framework_get(ref))
                            fo->ints["index"] = ins.index;
                        set_reg(0, VmValue::object(ref));
                        break;
                    }
                    case 0xff: {  // const-method-type
                        const std::int32_t ref =
                            new_framework_object("Ljava/lang/invoke/MethodType;", "method-type");
                        if (VmFrameworkObject* fo = framework_get(ref))
                            fo->ints["index"] = ins.index;
                        set_reg(0, VmValue::object(ref));
                        break;
                    }
                    default:
                        throw FatalVm{"unimplemented opcode " +
                                      std::to_string(ins.opcode) + " (" + ins.mnemonic +
                                      ") in " + em->class_name + "->" + em->name};
                }
            } catch (const VmThrow& e) {
                // Search this frame's try table for a matching handler.
                bool handled = false;
                for (const auto& try_item : code.tries) {
                    if (pc < try_item.start_addr ||
                        pc >= try_item.start_addr + try_item.insn_count)
                        continue;
                    if (try_item.handler_index >= code.catch_handlers.size()) continue;
                    const DexCatchHandler& handler =
                        code.catch_handlers[try_item.handler_index];
                    std::uint32_t handler_pc = 0;
                    bool match = false;
                    for (const auto& entry : handler.entries) {
                        const std::string t = dex->type_at(entry.type_idx);
                        if (is_instance_of(e.ref, t) ||
                            e.class_name == t ||
                            (e.ref < 0 && t.empty())) {
                            handler_pc = entry.addr;
                            match = true;
                            break;
                        }
                    }
                    if (!match && handler.has_catch_all) {
                        handler_pc = handler.catch_all_addr;
                        match = true;
                    }
                    if (match) {
                        frame.pending_exception = e.ref;
                        next = handler_pc;
                        handled = true;
                        break;
                    }
                }
                if (!handled) throw;
            }
            if (returned) {
                result.ok = true;
                result.value = return_value;
                return finish_error(result);
            }
            pc = next;
        }
    } catch (const VmThrow& e) {
        result.exception_class = e.class_name;
        result.exception_message = e.message;
        result.value = VmValue::object(e.ref);
        return finish_error(result);
    } catch (const FatalVm& f) {
        result.error = f.message;
        return finish_error(result);
    }
}

}  // namespace finn::android
