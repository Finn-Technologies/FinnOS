// Clean-room Objective-C 2.0 runtime (libobjc.A.dylib) for FinnOS finn-darwin.
// Supports Mach-O ABI v2 class/metaclass/category/selector/cfstring realization,
// ARC reference counting, blocks, and dynamic objc_msgSend$<sel> stubs.

#ifndef FINN_DARWIN_OBJC_RUNTIME_HPP
#define FINN_DARWIN_OBJC_RUNTIME_HPP

#include <cstddef>
#include <cstdint>
#include <functional>
#include <memory>
#include <string>
#include <string_view>
#include <type_traits>
#include <unordered_map>

namespace finn::darwin {

struct ObjcClass;
struct ObjcObject;

using ObjcId = ObjcObject*;
using ObjcSel = const char*;
using ObjcImp = void (*)();

// All Objective-C instances start with an isa pointer (matches Darwin ABI).
struct ObjcObject {
    ObjcClass* isa = nullptr;
};

// Matches Darwin's struct objc_super passed to objc_msgSendSuper2.
struct ObjcSuper {
    ObjcId receiver = nullptr;
    ObjcClass* current_class = nullptr;
};

// Matches Darwin's __DATA,__cfstring constant NSString binary layout (32 bytes on 64-bit).
struct DarwinCFStringLiteral {
    void* isa;
    std::uintptr_t flags;
    const char* data;
    std::intptr_t length;
};

// Matches Darwin's Block_layout header.
struct DarwinBlockLayout {
    void* isa;
    int flags;
    int reserved;
    void (*invoke)(void*, ...);
    void* descriptor;
};

// Runtime class record. The first field is `isa` (metaclass pointer) so a Class
// is itself a valid ObjcObject for class-method dispatch `[MyClass alloc]`.
struct ObjcClass {
    ObjcClass* isa = nullptr;          // Metaclass
    ObjcClass* superclass = nullptr;
    std::string name;
    std::size_t instance_size = sizeof(ObjcObject);
    bool is_meta = false;
    std::unordered_map<const char*, ObjcImp> methods;
    std::unordered_map<const char*, char> property_types;
    void (*cpp_destructor)(ObjcId) = nullptr;
    void* mach_class_ptr = nullptr;    // Original Mach-O class_t pointer when realized from image
    std::unordered_map<std::string, std::size_t> object_ivars;
    std::uint32_t mach_instance_size = 0;  // Guest ro.instance_size (0 for bridge classes)
    std::string framework_path;
};

// Assembly trampolines in objc_msgsend.S
extern "C" {
void finn_objc_msgSend();
void finn_objc_msgSendSuper2();
#if defined(__x86_64__)
void finn_objc_msgSend_fpret();
void finn_objc_msgSend_stret();
void finn_objc_msgSendSuper2_stret();
ObjcImp finn_objc_lookup_stret_imp(void* receiver, ObjcSel sel, int super);
#endif
ObjcImp finn_objc_lookup_imp(ObjcId self, ObjcSel sel);
ObjcImp finn_objc_lookup_super_imp(ObjcSuper* super_info, ObjcSel sel);
}

// Runtime initialization & symbol registration
void init_objc_runtime();
void register_objc_symbols(std::unordered_map<std::string, void*>* table);

// Core ObjC C API used by Foundation, AppKit, and loaded Mach-O binaries
ObjcSel finn_sel_registerName(const char* name);
const char* finn_sel_getName(ObjcSel sel);
ObjcClass* finn_objc_allocateClassPair(ObjcClass* super_cls, const char* name,
                                       std::size_t extra_bytes = 0);
void finn_objc_registerClassPair(ObjcClass* cls);
ObjcClass* finn_objc_getClass(const char* name);
std::string finn_class_framework_path(ObjcClass* cls);
ObjcClass* finn_objc_getMetaClass(const char* name);
bool finn_class_addMethod(ObjcClass* cls, ObjcSel sel, ObjcImp imp, const char* types = "");
bool finn_class_addClassMethod(ObjcClass* cls, ObjcSel sel, ObjcImp imp, const char* types = "");
ObjcClass* finn_object_getClass(ObjcId obj);
bool finn_objc_isKindOfClass(ObjcId obj, ObjcClass* cls);
bool finn_objc_respondsToSelector(ObjcId obj, ObjcSel sel);
char finn_objc_property_type(ObjcId obj, ObjcSel sel);
// True when instances of `cls` respond to `sel` (walks the class chain
// itself rather than a metaclass chain, for +instancesRespondToSelector:).
bool finn_class_instances_respond_to_selector(ObjcClass* cls, ObjcSel sel);

// Object allocation and ARC memory management
ObjcId finn_objc_alloc_object(ObjcClass* cls, std::size_t total_size = 0);
ObjcId* finn_objc_property_slot(ObjcId obj, std::ptrdiff_t offset);
// An escaping block may still occupy a guest stack frame. The returned
// block owns its captures until the last finn_objc_release.
ObjcId finn_block_copy(const void* block);
ObjcId finn_objc_retain(ObjcId obj);
// Caller holds a lock the destructor must acquire before freeing the object.
ObjcId finn_objc_try_retain(ObjcId obj);
void finn_objc_release(ObjcId obj);
using DarwinBlockPtr = std::shared_ptr<DarwinBlockLayout>;
inline DarwinBlockPtr own_block(const void* block) {
    if (auto copy = finn_block_copy(block)) {
        return DarwinBlockPtr(reinterpret_cast<DarwinBlockLayout*>(copy),
                              [](DarwinBlockLayout* b) { finn_objc_release(reinterpret_cast<ObjcId>(b)); });
    }
    return {};
}

// Marks a heap object immortal (refcount pinned so release never reaches
// zero), for process-lifetime singletons guests may release repeatedly
// (Foundation's empty-collection singletons behave this way).
void finn_objc_make_immortal(ObjcId obj);
ObjcId finn_objc_autorelease(ObjcId obj);
void* finn_objc_autoreleasePoolPush();
void finn_objc_autoreleasePoolPop(void* token);

// Typed helper for invoking Objective-C methods from C++ framework code
template <typename Ret, typename... Args>
Ret objc_send(ObjcId self, ObjcSel sel, Args... args) {
    using Fn = Ret (*)(ObjcId, ObjcSel, Args...);
    auto fn = reinterpret_cast<Fn>(&finn_objc_msgSend);
#if defined(__x86_64__)
    // The bridge uses plain aggregates for Cocoa rectangles and edge
    // insets. Two eightbytes still fit in registers (points and sizes).
    if constexpr (std::is_class_v<Ret> || std::is_union_v<Ret>) {
        if constexpr (sizeof(Ret) > 16) {
            if (!self) return Ret{};
            fn = reinterpret_cast<Fn>(&finn_objc_msgSend_stret);
        }
    }
#endif
    return fn(self, sel, args...);
}

template <typename Ret, typename... Args>
Ret objc_send_name(ObjcId self, const char* sel_name, Args... args) {
    return objc_send<Ret>(self, finn_sel_registerName(sel_name), args...);
}

// Synthesizes a native executable trampoline for Clang 14+ `_objc_msgSend$<selector>` symbols.
void* get_or_create_msgsend_stub(std::string_view selector_name);

// Realizes Objective-C ABI v2 sections mapped from a Mach-O image in memory.
struct ObjcSectionSpan {
    std::uint8_t* addr = nullptr;
    std::size_t size = 0;
};

struct ObjcImageSections {
    ObjcSectionSpan selrefs;
    ObjcSectionSpan classlist;
    ObjcSectionSpan classrefs;
    ObjcSectionSpan superrefs;
    ObjcSectionSpan catlist;
    ObjcSectionSpan cfstring;
    std::uintptr_t image_slide = 0;
    std::string framework_path;
};

void realize_objc_sections(const ObjcImageSections& sections,
                           const std::unordered_map<std::string, void*>& symbols);

// Records a mapped guest image so unrebased guest VAs found in superclass
// slots (bind fixups to same-image classes the loader left in preferred
// base space) can be translated to host addresses during realization.
void finn_register_guest_image(std::uintptr_t host_base, std::uintptr_t preferred_base);

// True when every page covering [ptr, ptr+len) is mapped. Probes with
// msync so unreadable/unmapped guest pointers are never dereferenced.
bool finn_guest_range_is_mapped(const void* ptr, std::size_t len);

// True when ptr lies inside a registered guest image mapping.
bool finn_guest_pointer_in_image(const void* ptr);

// Registers the NSConstantString class pointer used by __DATA,__cfstring literals.
void set_cfstring_constant_class(ObjcClass* cls);
ObjcClass* get_cfstring_constant_class();

// Helper for resolving external class symbols like `OBJC_CLASS_$_NSObject`.
void* resolve_objc_dynamic_symbol(std::string_view sym_name);

}  // namespace finn::darwin

#endif
