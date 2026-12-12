// Clean-room Swift core runtime ABI shims (libswiftCore) for finn-darwin.
// Implements core Swift HeapObject allocation, ARC reference counting,
// bridged/unknown object retention, exclusivity access markers, swift_once,
// slowAlloc/slowDealloc, and ObjC class interop. Does not fake SwiftUI or
// unimplemented Swift standard library symbols.

#ifndef FINN_DARWIN_SWIFT_RUNTIME_HPP
#define FINN_DARWIN_SWIFT_RUNTIME_HPP

#include <atomic>
#include <cstddef>
#include <cstdint>
#include <string>
#include <unordered_map>

namespace finn::darwin {

struct SwiftHeapObject {
    void* metadata;
    std::atomic<std::uint64_t> ref_counts;
};
static_assert(sizeof(SwiftHeapObject) == 16);

// The Swift standard library projects elements directly at storage + 32.
struct SwiftArrayStorage {
    SwiftHeapObject heap;
    std::size_t count;
    std::size_t capacity_and_flags;

    char* elements() { return reinterpret_cast<char*>(this + 1); }
};
static_assert(sizeof(SwiftArrayStorage) == 32);

SwiftArrayStorage* swift_empty_array();
SwiftArrayStorage* swift_allocate_array(std::size_t capacity, const void* element_type);
bool swift_track_array(SwiftArrayStorage* storage, const void* element_type);

struct SwiftBoxPair {
    SwiftHeapObject* object;
    void* buffer;
};
static_assert(sizeof(SwiftBoxPair) == 16);

void* swift_copy_box_buffer(void* dest, const void* source, const void* type);

// A stored String owns its bridge object across copies of the value.
std::uintptr_t swift_bridge_retain(std::uintptr_t bits);
void swift_bridge_release(std::uintptr_t bits);

// Populates the loader symbol table with core Swift runtime ABI symbols.
void register_swift_runtime_symbols(std::unordered_map<std::string, void*>* table);

// Diagnostic/test helper returning the number of currently live Swift HeapObjects.
std::size_t swift_live_object_count();

}  // namespace finn::darwin

#endif
