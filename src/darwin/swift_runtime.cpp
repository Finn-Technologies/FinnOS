#include "darwin/swift_runtime.hpp"

#include "darwin/objc_runtime.hpp"

#include <atomic>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <thread>
#include <unistd.h>
#include <unordered_set>

namespace finn::darwin {
namespace {

template <typename Fn>
void* to_ptr(Fn fn) {
    void* out = nullptr;
    static_assert(sizeof(out) == sizeof(fn));
    std::memcpy(&out, &fn, sizeof(out));
    return out;
}

// Matches Swift 5.x 64-bit HeapObject header layout (16 bytes).
struct SwiftHeapObject {
    void* metadata;
    std::atomic<std::uint64_t> ref_counts;
};
static_assert(sizeof(SwiftHeapObject) == 16);

struct SwiftAccessBuffer {
    void* pointer;
    std::uintptr_t flags;
    void* pc;
};

struct SwiftRuntimeState {
    std::mutex mu;
    std::unordered_set<void*> live_objects;
};

SwiftRuntimeState& swift_rt() {
    static SwiftRuntimeState state;
    return state;
}

std::size_t normalize_alignment(std::size_t align_mask) {
    std::size_t req = align_mask + 1;
    if (req < alignof(void*)) req = alignof(void*);
    // Round up to a power of two required by posix_memalign
    std::size_t pow2 = alignof(void*);
    while (pow2 < req && pow2 < (std::size_t{1} << 20)) pow2 <<= 1;
    return pow2;
}

bool is_live_swift_object(void* ptr) {
    if (!ptr) return false;
    auto& st = swift_rt();
    std::lock_guard<std::mutex> lk(st.mu);
    return st.live_objects.find(ptr) != st.live_objects.end();
}

void* shim_swift_slowAlloc(std::size_t bytes, std::size_t align_mask) {
    const std::size_t sz = (bytes == 0) ? 1 : bytes;
    const std::size_t align = normalize_alignment(align_mask);
    void* ptr = nullptr;
    if (::posix_memalign(&ptr, align, sz) != 0) return nullptr;
    return ptr;
}

void shim_swift_slowDealloc(void* ptr, std::size_t, std::size_t) {
    std::free(ptr);
}

SwiftHeapObject* shim_swift_allocObject(void* metadata, std::size_t required_size,
                                        std::size_t required_align_mask) {
    const std::size_t sz = std::max(required_size, sizeof(SwiftHeapObject));
    const std::size_t align = normalize_alignment(required_align_mask);
    void* raw = nullptr;
    if (::posix_memalign(&raw, align, sz) != 0 || !raw) return nullptr;
    std::memset(raw, 0, sz);

    auto* obj = static_cast<SwiftHeapObject*>(raw);
    obj->metadata = metadata;
    obj->ref_counts.store(1, std::memory_order_relaxed);

    auto& st = swift_rt();
    std::lock_guard<std::mutex> lk(st.mu);
    st.live_objects.insert(obj);
    return obj;
}

void shim_swift_deallocObject(SwiftHeapObject* obj, std::size_t, std::size_t) {
    if (!obj) return;
    bool owned = false;
    {
        auto& st = swift_rt();
        std::lock_guard<std::mutex> lk(st.mu);
        owned = (st.live_objects.erase(obj) > 0);
    }
    if (owned) {
        obj->metadata = nullptr;
        obj->ref_counts.store(0, std::memory_order_relaxed);
        std::free(obj);
    }
}

void shim_swift_deallocClassInstance(SwiftHeapObject* obj, std::size_t size,
                                     std::size_t align_mask) {
    shim_swift_deallocObject(obj, size, align_mask);
}

SwiftHeapObject* shim_swift_retain_n(SwiftHeapObject* obj, std::uint32_t n) {
    if (!obj || n == 0) return obj;
    if (is_live_swift_object(obj)) {
        obj->ref_counts.fetch_add(n, std::memory_order_relaxed);
    } else {
        for (std::uint32_t i = 0; i < n; ++i) {
            finn_objc_retain(reinterpret_cast<ObjcId>(obj));
        }
    }
    return obj;
}

SwiftHeapObject* shim_swift_retain(SwiftHeapObject* obj) {
    return shim_swift_retain_n(obj, 1);
}

void shim_swift_release_n(SwiftHeapObject* obj, std::uint32_t n) {
    if (!obj || n == 0) return;
    if (is_live_swift_object(obj)) {
        const std::uint64_t cur = obj->ref_counts.load(std::memory_order_acquire);
        // swift_setDeallocating marked the object: the next release frees
        // it regardless of the remaining count (real runtime semantics).
        if (cur & (std::uint64_t{1} << 63)) {
            shim_swift_deallocObject(obj, 0, 0);
            return;
        }
        const std::uint64_t prev = obj->ref_counts.fetch_sub(n, std::memory_order_acq_rel);
        if (prev <= n) {
            shim_swift_deallocObject(obj, 0, 0);
        }
    } else {
        for (std::uint32_t i = 0; i < n; ++i) {
            finn_objc_release(reinterpret_cast<ObjcId>(obj));
        }
    }
}

void shim_swift_release(SwiftHeapObject* obj) {
    shim_swift_release_n(obj, 1);
}

std::size_t shim_swift_retainCount(SwiftHeapObject* obj) {
    if (!obj || !is_live_swift_object(obj)) return 0;
    return static_cast<std::size_t>(obj->ref_counts.load(std::memory_order_acquire));
}

bool shim_swift_isUniquelyReferenced_nonNull_native(SwiftHeapObject* obj) {
    if (!obj || !is_live_swift_object(obj)) return false;
    return obj->ref_counts.load(std::memory_order_acquire) == 1;
}

void* shim_swift_unknownObjectRetain_n(void* obj, std::uint32_t n) {
    if (!obj || n == 0) return obj;
    if (is_live_swift_object(obj)) {
        return shim_swift_retain_n(static_cast<SwiftHeapObject*>(obj), n);
    }
    for (std::uint32_t i = 0; i < n; ++i) {
        finn_objc_retain(static_cast<ObjcId>(obj));
    }
    return obj;
}

void* shim_swift_unknownObjectRetain(void* obj) {
    return shim_swift_unknownObjectRetain_n(obj, 1);
}

void shim_swift_unknownObjectRelease_n(void* obj, std::uint32_t n) {
    if (!obj || n == 0) return;
    if (is_live_swift_object(obj)) {
        shim_swift_release_n(static_cast<SwiftHeapObject*>(obj), n);
        return;
    }
    for (std::uint32_t i = 0; i < n; ++i) {
        finn_objc_release(static_cast<ObjcId>(obj));
    }
}

void shim_swift_unknownObjectRelease(void* obj) {
    shim_swift_unknownObjectRelease_n(obj, 1);
}

// Swift 64-bit BridgeObject tagged pointer handling
constexpr std::uintptr_t kSwiftBridgeImmortalBit = std::uintptr_t{1} << 63;
constexpr std::uintptr_t kSwiftBridgePtrMask = std::uintptr_t{0x0000fffffffffff8ull};

std::uintptr_t shim_swift_bridgeObjectRetain_n(std::uintptr_t bits, std::uint32_t n) {
    if (bits == 0 || n == 0 || (bits & kSwiftBridgeImmortalBit) != 0) return bits;
    void* ptr = reinterpret_cast<void*>(bits & kSwiftBridgePtrMask);
    if (ptr) shim_swift_unknownObjectRetain_n(ptr, n);
    return bits;
}

std::uintptr_t shim_swift_bridgeObjectRetain(std::uintptr_t bits) {
    return shim_swift_bridgeObjectRetain_n(bits, 1);
}

void shim_swift_bridgeObjectRelease_n(std::uintptr_t bits, std::uint32_t n) {
    if (bits == 0 || n == 0 || (bits & kSwiftBridgeImmortalBit) != 0) return;
    void* ptr = reinterpret_cast<void*>(bits & kSwiftBridgePtrMask);
    if (ptr) shim_swift_unknownObjectRelease_n(ptr, n);
}

void shim_swift_bridgeObjectRelease(std::uintptr_t bits) {
    shim_swift_bridgeObjectRelease_n(bits, 1);
}

bool shim_swift_isUniquelyReferenced_nonNull_bridgeObject(std::uintptr_t bits) {
    if (bits == 0 || (bits & kSwiftBridgeImmortalBit) != 0) return false;
    void* ptr = reinterpret_cast<void*>(bits & kSwiftBridgePtrMask);
    return shim_swift_isUniquelyReferenced_nonNull_native(static_cast<SwiftHeapObject*>(ptr));
}

void shim_swift_beginAccess(void* pointer, void* buffer, std::uintptr_t flags, void* pc) {
    if (!buffer) return;
    auto* rec = static_cast<SwiftAccessBuffer*>(buffer);
    rec->pointer = pointer;
    rec->flags = flags;
    rec->pc = pc;
}

void shim_swift_endAccess(void* buffer) {
    if (!buffer) return;
    auto* rec = static_cast<SwiftAccessBuffer*>(buffer);
    rec->pointer = nullptr;
    rec->flags = 0;
    rec->pc = nullptr;
}

void shim_swift_once(std::intptr_t* predicate, void (*fn)(void*), void* context) {
    if (!predicate || !fn) return;
    auto* pred = reinterpret_cast<std::atomic<std::intptr_t>*>(predicate);
    if (pred->load(std::memory_order_acquire) == -1) return;

    std::intptr_t expected = 0;
    if (pred->compare_exchange_strong(expected, 1, std::memory_order_acq_rel)) {
        fn(context);
        pred->store(-1, std::memory_order_release);
        return;
    }
    while (pred->load(std::memory_order_acquire) != -1) {
        std::this_thread::yield();
    }
}

void* shim_swift_getInitializedObjCClass(void* c) {
    return c;
}

// libswift traps when generated code calls a method that was deleted from
// the type (e.g. an overridden method removed in a newer SDK). Reproduce
// the trap rather than returning a plausible-looking value.
[[noreturn]] void shim_swift_deletedMethodError(void*) {
    std::fprintf(stderr,
                 "finn-darwin: swift_deletedMethodError: guest called a "
                 "deleted Swift method (trapping, as libswift does)\n");
    std::abort();
}

// libswift calls this when reflection instantiates a type through an
// initializer that does not exist; it prints and aborts.  Mirror that
// instead of fabricating an instance.
[[noreturn]] void shim_swift_report_unimplemented_initializer() {
    std::fprintf(stderr,
                 "finn-darwin: __swift_stdlib_reportUnimplementedInitializer: "
                 "guest called an unimplemented initializer (trapping, as "
                 "libswift does)\n");
    std::abort();
}

// --- Verified-ABI runtime entries (call sites checked in guest binaries) ---
// Metadata layout used here is this runtime's own (see
// swiftui/abi_metadata.hpp): kind word at +0, descriptor pointer at +8,
// parent as a relative pointer at descriptor+4.

bool swift_meta_kind_valid(const void* meta) {
    if (!meta) return false;
    const std::uintptr_t kind = *reinterpret_cast<const std::uintptr_t*>(meta);
    return kind == 0x200 || kind == 0x201 || kind == 0x202 || kind == 0x203 ||
           kind == 0x204 || kind == 0x205;
}

const void* swift_meta_parent(const void* meta) {
    if (!swift_meta_kind_valid(meta)) return nullptr;
    const void* desc = reinterpret_cast<const void* const*>(meta)[1];
    if (!desc) return nullptr;
    const std::int32_t rel = reinterpret_cast<const std::int32_t*>(desc)[1];
    if (rel == 0) return nullptr;
    return reinterpret_cast<const std::int8_t*>(desc) + 4 + rel;
}

bool swift_meta_is_a(const void* meta, const void* target) {
    for (const void* cur = meta; cur;) {
        if (cur == target) return true;
        cur = swift_meta_parent(cur);
    }
    return false;
}

// swift_allocBox(value): call sites pass exactly one pointer argument and
// use the result as a heap object. Box payload here is that one pointer.
SwiftHeapObject* shim_swift_allocBox(void* value) {
    auto* obj = shim_swift_allocObject(nullptr, sizeof(SwiftHeapObject) + 8,
                                       alignof(void*));
    if (obj) {
        reinterpret_cast<void**>(obj)[2] = value;
    }
    return obj;
}

void* shim_swift_allocateGenericMetadata(void* template_meta) {
    const std::size_t size = 64;
    void* ptr = shim_swift_slowAlloc(size, alignof(void*));
    if (!ptr) return nullptr;
    std::memset(ptr, 0, size);
    if (swift_meta_kind_valid(template_meta)) {
        // Our generic instances are the template layout itself (no
        // specialization state is modelled): copy kind + descriptor.
        reinterpret_cast<std::uintptr_t*>(ptr)[0] =
            reinterpret_cast<const std::uintptr_t*>(template_meta)[0];
        reinterpret_cast<void**>(ptr)[1] =
            reinterpret_cast<void* const*>(template_meta)[1];
    } else {
        reinterpret_cast<std::uintptr_t*>(ptr)[0] = 0x200;  // Struct kind
    }
    return ptr;
}

void* shim_swift_getGenericMetadata(void* template_meta, ...) {
    if (swift_meta_kind_valid(template_meta)) return template_meta;
    return shim_swift_allocateGenericMetadata(template_meta);
}

void* shim_swift_dynamicCast(void* obj, void* target, const void* type = nullptr,
                             std::int64_t /*flags*/ = 0) {
    if (!obj || !target) return nullptr;
    // Existential-container cast (modern 4-arg form): src is a container
    // whose metadata word at +24 is a valid Swift metadata pointer, dst
    // (the "target" register) is the result buffer, and the result is a
    // bool in w0.  Detected by the metadata word so legacy 2-arg heap
    //object casts (target in the same register) keep working.
    if (finn_guest_range_is_mapped(obj, 40)) {
        const void* container_meta = reinterpret_cast<const void* const*>(obj)[3];
        if (container_meta && finn_guest_range_is_mapped(container_meta, 8) &&
            swift_meta_kind_valid(container_meta)) {
            auto* object = reinterpret_cast<ObjcId*>(obj)[0];
            bool ok = false;
            ObjcClass* want = nullptr;
            if (type && finn_guest_range_is_mapped(type, 8)) {
                want = const_cast<ObjcClass*>(reinterpret_cast<const ObjcClass*>(type));
                // type may point 8 bytes into a metadata object; the
                // ObjC-class check below validates via the owned/mach
                // registries through isa-chain comparison only when the
                // pointer is a known class (checked by pointer identity
                // against the chain, which is safe for arbitrary bits).
            }
            if (!object) {
                ok = false;
            } else if (!want) {
                ok = true;  // cast to Any (or unknown target form): object exists
            } else {
                for (ObjcClass* cur = reinterpret_cast<ObjcObject*>(object)->isa; cur;
                     cur = cur->superclass) {
                    if (cur == want) {
                        ok = true;
                        break;
                    }
                }
            }
            if (ok) {
                if (target != obj) {
                    std::memcpy(target, obj, 40);
                    reinterpret_cast<ObjcId*>(target)[0] = object;
                }
                return reinterpret_cast<void*>(std::uintptr_t{1});
            }
            return nullptr;
        }
    }
    if (is_live_swift_object(obj)) {
        const void* meta = reinterpret_cast<SwiftHeapObject*>(obj)->metadata;
        return swift_meta_is_a(meta, target) ? obj : nullptr;
    }
    // Objective-C object: target is the ObjC class the cast names.
    auto* want = reinterpret_cast<ObjcClass*>(target);
    for (ObjcClass* cur = reinterpret_cast<ObjcObject*>(obj)->isa; cur;
         cur = cur->superclass) {
        if (cur == want) return obj;
    }
    return nullptr;
}

void* shim_swift_dynamicCastUnconditional(void* obj, void* target) {
    void* result = shim_swift_dynamicCast(obj, target);
    if (obj && !result) {
        std::fprintf(stderr, "finn-darwin: unconditional dynamic cast failed (trapping, as libswift does)\n");
        std::abort();
    }
    return result;
}

void* shim_swift_dynamicCastMetatype(void* meta, void* target) {
    if (!meta || !target) return nullptr;
    return swift_meta_is_a(meta, target) ? meta : nullptr;
}

void* shim_swift_dynamicCastObjCProtocolConditional(void* obj, void*) {
    (void)obj;
    // No ObjC protocol conformance registry exists in this runtime, so no
    // conditional protocol cast can succeed honestly.
    return nullptr;
}

bool shim_swift_conformsToProtocol(void*, const void*) {
    // No Swift protocol conformances are registered for guest types in
    // this runtime; reporting true would fabricate witness tables.
    return false;
}

void* shim_swift_getObjectType(void* obj) {
    if (obj && is_live_swift_object(obj)) {
        return reinterpret_cast<SwiftHeapObject*>(obj)->metadata;
    }
    return nullptr;
}

bool shim_swift_isClassType(const void* meta) {
    return meta && *reinterpret_cast<const std::uintptr_t*>(meta) == 0x202;
}

void shim_swift_deallocPartialClassInstance(SwiftHeapObject* obj, std::size_t, std::size_t) {
    shim_swift_deallocObject(obj, 0, 0);
}

void shim_swift_setDeallocating(SwiftHeapObject* obj) {
    if (obj && is_live_swift_object(obj)) {
        obj->ref_counts.store((std::uint64_t{1} << 63) | 1, std::memory_order_relaxed);
    }
}

SwiftHeapObject* shim_swift_initStackObject(void* metadata, std::size_t size,
                                            std::size_t align_mask) {
    // Stack lifetime is not modelled; a heap allocation with the guest's
    // layout is the observable equivalent for our callers.
    return shim_swift_allocObject(metadata, size, align_mask);
}

SwiftHeapObject* shim_swift_initStaticObject(void* metadata, std::size_t size) {
    return shim_swift_allocObject(metadata, size, alignof(void*));
}

void* shim_swift_unownedRetain(void* obj) { return obj; }
void shim_swift_unownedRelease(void*) {}
void* shim_swift_unownedRetainStrong(void* obj) {
    return shim_swift_unknownObjectRetain(obj);
}

std::uint64_t shim_swift_stdlib_random() {
    static std::atomic<std::uint64_t> state{0};
    std::uint64_t x = state.load(std::memory_order_relaxed);
    if (x == 0) {
        x = static_cast<std::uint64_t>(::getpid()) * 0x9e3779b97f4a7c15ull + 0x2545f4914f6cdd1dull;
    }
    // splitmix64 step
    x += 0x9e3779b97f4a7c15ull;
    std::uint64_t z = x;
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ull;
    z = (z ^ (z >> 27)) * 0x94d049bb133111ebull;
    state.store(x, std::memory_order_relaxed);
    return z ^ (z >> 31);
}

// --- Metadata constructors (cache-slot pattern verified at guest call
// sites: first arg is the address of the caller's metadata cache slot,
// a size hint follows, and args[1] carries the nominal descriptor). ---
void* swift_init_metadata_common(void* cache_slot, std::size_t size_hint,
                                 std::uintptr_t kind, void** args) {
    if (cache_slot) {
        void* cached = *reinterpret_cast<void**>(cache_slot);
        if (swift_meta_kind_valid(cached)) return cached;
    }
    std::size_t size = (size_hint >= 32 && size_hint <= 4096) ? size_hint : 64;
    void* base = shim_swift_slowAlloc(size + 8, alignof(void*));
    if (!base) return nullptr;
    std::memset(base, 0, size + 8);
    void* meta = static_cast<std::uint8_t*>(base) + 8;
    auto* words = reinterpret_cast<std::uintptr_t*>(meta);
    words[0] = kind;
    if (args) {
        // args[0] is the value-witness-table area in our layout (stored
        // in the 8-byte prefix); args[1] is the nominal descriptor.
        reinterpret_cast<void**>(base)[0] = args[0];
        reinterpret_cast<void**>(meta)[1] = args[1];
    }
    if (cache_slot) *reinterpret_cast<void**>(cache_slot) = meta;
    return meta;
}

void* shim_swift_initStructMetadata(void* cache, int metadata_size, int,
                                    void** args, const std::int32_t*) {
    return swift_init_metadata_common(cache, static_cast<std::size_t>(metadata_size),
                                      0x200, args);
}

void* shim_swift_initClassMetadata2(void* cache, std::size_t size_hint, ...) {
    return swift_init_metadata_common(cache, size_hint, 0x202, nullptr);
}

void* shim_swift_updateClassMetadata2(void* meta) {
    return meta;
}

void* shim_swift_initEnumMetadataSinglePayload(void* cache, int, std::uintptr_t, ...) {
    return swift_init_metadata_common(cache, 64, 0x201, nullptr);
}

void* shim_swift_getTupleTypeMetadata(const void* desc, ...) {
    void* args[2] = {nullptr, const_cast<void*>(desc)};
    return swift_init_metadata_common(nullptr, 64, 0x204, args);
}

void* shim_swift_getFunctionTypeMetadata(const void* desc, ...) {
    void* args[2] = {nullptr, const_cast<void*>(desc)};
    return swift_init_metadata_common(nullptr, 64, 0x205, args);
}

void* shim_swift_getExistentialTypeMetadata(const void* desc) {
    void* args[2] = {nullptr, const_cast<void*>(desc)};
    return swift_init_metadata_common(nullptr, 64, 0x203, args);
}

// Error existentials are boxed like allocBox payloads: the error object
// itself lives at +16 in a heap box with a null metadata word.
SwiftHeapObject* shim_swift_allocError(void* error) {
    auto* box = shim_swift_allocObject(nullptr, sizeof(SwiftHeapObject) + 8,
                                       alignof(void*));
    if (box) reinterpret_cast<void**>(box)[2] = error;
    return box;
}
void* shim_swift_willThrow(void* error_box) { return error_box; }
void* shim_swift_errorRetain(void* box) {
    return shim_swift_unknownObjectRetain(box);
}
void shim_swift_errorRelease(void* box) {
    shim_swift_unknownObjectRelease(box);
}
void* shim_swift_getErrorValue(void* box) {
    if (!box || !is_live_swift_object(box)) return nullptr;
    return reinterpret_cast<void**>(box)[2];
}

bool shim_swift_isEscapingClosureAtFileLocation(void*, const char*, std::uint32_t) {
    // No escape analysis exists here; closures are heap/stack blocks as
    // the guest made them. Report local (the conservative answer).
    return false;
}

// Weak slots are SwiftWeakRef { ObjcObject *heapref } in this runtime's
// use; assignment stores without retaining, take releases the old value.
void shim_swift_weakCopyInit(void* slot, void* object) {
    if (slot) *reinterpret_cast<void**>(slot) = object;
}
void shim_swift_weakTakeInit(void* slot, void* object) {
    if (slot) *reinterpret_cast<void**>(slot) = object;
}
void shim_swift_weakCopyAssign(void* slot, void* object) {
    if (slot) *reinterpret_cast<void**>(slot) = object;
}
void shim_swift_weakTakeAssign(void* slot, void* object) {
    if (!slot) return;
    auto** slotp = reinterpret_cast<void**>(slot);
    void* old = *slotp;
    *slotp = object;
    if (old && old != object) shim_swift_unknownObjectRelease(old);
}

SwiftHeapObject* shim_swift_makeBoxUnique(SwiftHeapObject* box) {
    if (!box) return nullptr;
    if (!is_live_swift_object(box)) return box;
    if (box->ref_counts.load(std::memory_order_acquire) == 1) return box;
    std::size_t payload = 8;
    const void* meta = box->metadata;
    if (swift_meta_kind_valid(meta)) {
        const void* vwt = reinterpret_cast<void* const*>(meta)[-1];
        if (vwt) {
            const std::uintptr_t size =
                reinterpret_cast<const std::uintptr_t*>(vwt)[6];  // size slot
            if (size >= 8 && size <= 4096) payload = static_cast<std::size_t>(size);
        }
    }
    auto* copy = shim_swift_allocObject(box->metadata,
                                        sizeof(SwiftHeapObject) + payload,
                                        alignof(void*));
    if (!copy) return box;
    std::memcpy(reinterpret_cast<std::uint8_t*>(copy) + sizeof(SwiftHeapObject),
                reinterpret_cast<std::uint8_t*>(box) + sizeof(SwiftHeapObject), payload);
    shim_swift_release(box);
    return copy;
}

}  // namespace

std::size_t swift_live_object_count() {
    auto& st = swift_rt();
    std::lock_guard<std::mutex> lk(st.mu);
    return st.live_objects.size();
}

void register_swift_runtime_symbols(std::unordered_map<std::string, void*>* table) {
    (*table)["_swift_allocObject"] = to_ptr(&shim_swift_allocObject);
    (*table)["_swift_deallocObject"] = to_ptr(&shim_swift_deallocObject);
    (*table)["_swift_deallocClassInstance"] = to_ptr(&shim_swift_deallocClassInstance);
    (*table)["_swift_retain"] = to_ptr(&shim_swift_retain);
    (*table)["_swift_release"] = to_ptr(&shim_swift_release);
    (*table)["_swift_retain_n"] = to_ptr(&shim_swift_retain_n);
    (*table)["_swift_release_n"] = to_ptr(&shim_swift_release_n);
    (*table)["_swift_retainCount"] = to_ptr(&shim_swift_retainCount);
    (*table)["_swift_bridgeObjectRetain"] = to_ptr(&shim_swift_bridgeObjectRetain);
    (*table)["_swift_bridgeObjectRelease"] = to_ptr(&shim_swift_bridgeObjectRelease);
    (*table)["_swift_bridgeObjectRetain_n"] = to_ptr(&shim_swift_bridgeObjectRetain_n);
    (*table)["_swift_bridgeObjectRelease_n"] = to_ptr(&shim_swift_bridgeObjectRelease_n);
    (*table)["_swift_unknownObjectRetain"] = to_ptr(&shim_swift_unknownObjectRetain);
    (*table)["_swift_unknownObjectRelease"] = to_ptr(&shim_swift_unknownObjectRelease);
    (*table)["_swift_unknownObjectRetain_n"] = to_ptr(&shim_swift_unknownObjectRetain_n);
    (*table)["_swift_unknownObjectRelease_n"] = to_ptr(&shim_swift_unknownObjectRelease_n);
    (*table)["_swift_beginAccess"] = to_ptr(&shim_swift_beginAccess);
    (*table)["_swift_endAccess"] = to_ptr(&shim_swift_endAccess);
    (*table)["_swift_once"] = to_ptr(&shim_swift_once);
    (*table)["_swift_slowAlloc"] = to_ptr(&shim_swift_slowAlloc);
    (*table)["_swift_slowDealloc"] = to_ptr(&shim_swift_slowDealloc);
    (*table)["_swift_isUniquelyReferenced_nonNull_native"] =
        to_ptr(&shim_swift_isUniquelyReferenced_nonNull_native);
    (*table)["_swift_isUniquelyReferenced_nonNull_bridgeObject"] =
        to_ptr(&shim_swift_isUniquelyReferenced_nonNull_bridgeObject);
    (*table)["_swift_getInitializedObjCClass"] = to_ptr(&shim_swift_getInitializedObjCClass);
    (*table)["_swift_deletedMethodError"] = to_ptr(&shim_swift_deletedMethodError);
    (*table)["__swift_stdlib_reportUnimplementedInitializer"] =
        to_ptr(&shim_swift_report_unimplemented_initializer);
    (*table)["_swift_allocBox"] = to_ptr(&shim_swift_allocBox);
    (*table)["_swift_allocateGenericClassMetadata"] =
        to_ptr(&shim_swift_allocateGenericMetadata);
    (*table)["_swift_allocateGenericValueMetadata"] =
        to_ptr(&shim_swift_allocateGenericMetadata);
    (*table)["_swift_getGenericMetadata"] = to_ptr(&shim_swift_getGenericMetadata);
    (*table)["_swift_dynamicCast"] = to_ptr(&shim_swift_dynamicCast);
    (*table)["_swift_dynamicCastClass"] = to_ptr(&shim_swift_dynamicCast);
    (*table)["_swift_dynamicCastClassUnconditional"] =
        to_ptr(&shim_swift_dynamicCastUnconditional);
    (*table)["_swift_dynamicCastUnknownClassUnconditional"] =
        to_ptr(&shim_swift_dynamicCastUnconditional);
    (*table)["_swift_dynamicCastUnknownClass"] = to_ptr(&shim_swift_dynamicCast);
    (*table)["_swift_dynamicCastObjCClass"] = to_ptr(&shim_swift_dynamicCast);
    (*table)["_swift_dynamicCastMetatype"] = to_ptr(&shim_swift_dynamicCastMetatype);
    (*table)["_swift_dynamicCastObjCProtocolConditional"] =
        to_ptr(&shim_swift_dynamicCastObjCProtocolConditional);
    (*table)["_swift_conformsToProtocol"] = to_ptr(&shim_swift_conformsToProtocol);
    (*table)["_swift_getObjectType"] = to_ptr(&shim_swift_getObjectType);
    (*table)["_swift_getDynamicType"] = to_ptr(&shim_swift_getObjectType);
    (*table)["_swift_isClassType"] = to_ptr(&shim_swift_isClassType);
    (*table)["_swift_deallocPartialClassInstance"] =
        to_ptr(&shim_swift_deallocPartialClassInstance);
    (*table)["_swift_setDeallocating"] = to_ptr(&shim_swift_setDeallocating);
    (*table)["_swift_initStackObject"] = to_ptr(&shim_swift_initStackObject);
    (*table)["_swift_initStaticObject"] = to_ptr(&shim_swift_initStaticObject);
    (*table)["_swift_unownedRetain"] = to_ptr(&shim_swift_unownedRetain);
    (*table)["_swift_unownedRelease"] = to_ptr(&shim_swift_unownedRelease);
    (*table)["_swift_unownedRetainStrong"] = to_ptr(&shim_swift_unownedRetainStrong);
    (*table)["_swift_stdlib_random"] = to_ptr(&shim_swift_stdlib_random);
    (*table)["_swift_isUniquelyReferencedNonObjC_nonNull_bridgeObject"] =
        to_ptr(&shim_swift_isUniquelyReferenced_nonNull_bridgeObject);
    (*table)["_swift_initStructMetadata"] = to_ptr(&shim_swift_initStructMetadata);
    (*table)["_swift_initClassMetadata2"] = to_ptr(&shim_swift_initClassMetadata2);
    (*table)["_swift_updateClassMetadata2"] = to_ptr(&shim_swift_updateClassMetadata2);
    (*table)["_swift_initEnumMetadataSinglePayload"] =
        to_ptr(&shim_swift_initEnumMetadataSinglePayload);
    (*table)["_swift_getTupleTypeMetadata"] = to_ptr(&shim_swift_getTupleTypeMetadata);
    (*table)["_swift_getTupleTypeMetadata2"] = to_ptr(&shim_swift_getTupleTypeMetadata);
    (*table)["_swift_getTupleTypeMetadata3"] = to_ptr(&shim_swift_getTupleTypeMetadata);
    (*table)["_swift_getFunctionTypeMetadata"] = to_ptr(&shim_swift_getFunctionTypeMetadata);
    (*table)["_swift_getExistentialTypeMetadata"] =
        to_ptr(&shim_swift_getExistentialTypeMetadata);
    (*table)["_swift_allocError"] = to_ptr(&shim_swift_allocError);
    (*table)["_swift_willThrow"] = to_ptr(&shim_swift_willThrow);
    (*table)["_swift_errorRetain"] = to_ptr(&shim_swift_errorRetain);
    (*table)["_swift_errorRelease"] = to_ptr(&shim_swift_errorRelease);
    (*table)["_swift_getErrorValue"] = to_ptr(&shim_swift_getErrorValue);
    (*table)["_swift_isEscapingClosureAtFileLocation"] =
        to_ptr(&shim_swift_isEscapingClosureAtFileLocation);
    (*table)["_swift_weakCopyInit"] = to_ptr(&shim_swift_weakCopyInit);
    (*table)["_swift_weakTakeInit"] = to_ptr(&shim_swift_weakTakeInit);
    (*table)["_swift_weakCopyAssign"] = to_ptr(&shim_swift_weakCopyAssign);
    (*table)["_swift_weakTakeAssign"] = to_ptr(&shim_swift_weakTakeAssign);
    (*table)["_swift_makeBoxUnique"] = to_ptr(&shim_swift_makeBoxUnique);
}

}  // namespace finn::darwin
