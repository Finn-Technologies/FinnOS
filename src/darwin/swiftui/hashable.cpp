#include "stdlib_metadata.hpp"

#include "abi_metadata.hpp"
#include "darwin/foundation.hpp"
#include "darwin/swift_runtime.hpp"
#include "darwin/swift_values.hpp"

#include <cstdio>
#include <cstdlib>
#include <cstring>

namespace finn::darwin::swiftui {
namespace {

// A String-backed imported key carries its NSString in one word. Preserve
// its foreign type and conformance. The canonical equality comparison
// uses the raw String across distinct imported key types.
struct Key {
    ObjcId value;
    std::uintptr_t spare[2];
    const void* type;
    const void* hashable;
};
static_assert(sizeof(Key) == 40 && offsetof(Key, type) == 24);

bool equal(const Key* a, const Key* b) {
    if (!a->type || !b->type) return a->type == b->type;
    if (a->value == b->value) return true;
    return swift_nfc(nsstring_to_utf8(a->value)) == swift_nfc(nsstring_to_utf8(b->value));
}

template<std::size_t Count>
void destroy(void* value, const void*) {
    auto* keys = static_cast<Key*>(value);
    for (std::size_t i = 0; i < Count; ++i)
        if (keys[i].type) finn_objc_release(keys[i].value);
}

template<std::size_t Count, bool Copy, bool Assign>
void* transfer(void* dest, const void* src, const void* type) {
    if (dest == src) return dest;
    if constexpr (Copy) {
        auto* keys = static_cast<const Key*>(src);
        for (std::size_t i = 0; i < Count; ++i)
            if (keys[i].type) finn_objc_retain(keys[i].value);
    }
    if constexpr (Assign) destroy<Count>(dest, type);
    return std::memmove(dest, src, Count * sizeof(Key));
}

template<std::size_t Count, unsigned Extra>
unsigned get_tag(const void* buffer, unsigned empty_cases, const void*) {
    auto* bytes = static_cast<const unsigned char*>(buffer);
    if (empty_cases > Extra && bytes[Count * sizeof(Key)]) {
        unsigned index;
        std::memcpy(&index, bytes, sizeof(index));
        return index + Extra + 1;
    }
    return Extra && !static_cast<const Key*>(buffer)->type ? 1 : 0;
}

template<std::size_t Count, unsigned Extra>
void store_tag(void* buffer, unsigned tag, unsigned empty_cases, const void*) {
    if (empty_cases > Extra)
        static_cast<unsigned char*>(buffer)[Count * sizeof(Key)] = tag > Extra;
    if (!tag) return;
    std::memset(buffer, 0, Count * sizeof(Key));
    if (tag > Extra) {
        const auto index = tag - 1 - Extra;
        std::memcpy(buffer, &index, sizeof(index));
    }
}

template<std::size_t Count, unsigned Extra>
constexpr SwiftValueWitnesses witnesses = {
    swift_copy_box_buffer, destroy<Count>,
    transfer<Count, true, false>, transfer<Count, true, true>,
    transfer<Count, false, false>, transfer<Count, false, true>,
    get_tag<Count, Extra>, store_tag<Count, Extra>,
    Count * sizeof(Key), Count * sizeof(Key), 0x2030007u, Extra
};

SwiftMetadataBox key{&witnesses<1, 1>, {}};
SwiftMetadataBox optional{&witnesses<1, 0>, {}};
struct KeyPair {
    const SwiftValueWitnesses* table = &witnesses<2, 0>;
    std::uintptr_t kind = 0x301;
    std::size_t count = 2;
    const char* labels = nullptr;
    struct Element { const void* type; std::size_t offset; };
    Element elements[2] = {{&optional.meta, 0}, {&optional.meta, sizeof(Key)}};
} pair;

extern "C" __attribute__((used)) void finn_hashable_key_impl(
    Key* out, ObjcId* self, const void* type, const void* hashable, const void* raw_hashable) {
    if (!raw_hashable || raw_hashable != find_witness("Swift.String:Swift.Hashable") ||
        !type || !self || !finn_objc_isKindOfClass(*self, finn_objc_getClass("NSString"))) {
        std::fprintf(stderr, "finn-darwin: unsupported Swift AnyHashable wrapper payload\n");
        std::abort();
    }
    // This requirement consumes self. The returned value owns its reference.
    *out = {*self, {}, type, hashable};
}

// Swift passes indirect self and the result buffer outside the normal
// argument list. Preserve the concrete type and both hash witnesses.
#if defined(__APPLE__)
#define BRANCH_KEY "_finn_hashable_key_impl"
#else
#define BRANCH_KEY "finn_hashable_key_impl"
#endif
#if defined(__GNUC__) && !defined(__clang__) && defined(__aarch64__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif
__attribute__((naked)) void make_key() {
#if defined(__aarch64__)
    asm volatile("mov x4, x3\n\tmov x3, x1\n\tmov x2, x0\n\t"
                 "mov x1, x20\n\tmov x0, x8\n\tb " BRANCH_KEY);
#elif defined(__x86_64__)
    asm volatile("movq %rcx, %r8\n\tmovq %rsi, %rcx\n\tmovq %rdi, %rdx\n\t"
                 "movq %r13, %rsi\n\tmovq %rax, %rdi\n\tjmp " BRANCH_KEY);
#endif
}
#if defined(__GNUC__) && !defined(__clang__) && defined(__aarch64__)
#pragma GCC diagnostic pop
#endif
#undef BRANCH_KEY

}  // namespace

void register_swift_hashable(SymbolTable* table) {
    auto desc = table->find("_$ss11AnyHashableVMn");
    auto raw = table->find("_$sSSSHsWP");
    if (desc == table->end() || raw == table->end()) return;
    key.meta.kind = 0x200;
    key.meta.desc = static_cast<const SwiftNominalTypeDescriptor*>(desc->second);
    optional.meta.kind = 0x202;
    optional.meta.genericArgs[0] = &key.meta;
    (*table)["_$ss11AnyHashableVN"] = &key.meta;
    (*table)["_$ss11AnyHashableV2eeoiySbAB_ABtFZ"] = reinterpret_cast<void*>(&equal);
    (*table)["_$ss20_SwiftNewtypeWrapperPsSHRzSH8RawValueSYRpzrlE20_toCustomAnyHashables0hI0VSgyF"] =
        reinterpret_cast<void*>(&make_key);
    register_witness("Swift.String:Swift.Hashable", static_cast<SwiftWitnessTable*>(raw->second));
    register_metadata("s11AnyHashableV", "Swift.AnyHashable", &key.meta);
    register_metadata("s11AnyHashableVSg", "Swift.AnyHashable?", &optional.meta);
    register_metadata("s11AnyHashableVSg_ABt", "(Swift.AnyHashable?, Swift.AnyHashable?)", &pair.kind);
}

}  // namespace finn::darwin::swiftui
