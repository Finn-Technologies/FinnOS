#pragma once

#include <cstddef>
#include <cstdint>
#include <string>
#include <string_view>

namespace finn::darwin {

struct SwiftHasher {
    std::uint64_t buffer;      // _TailBuffer.value
    std::uint64_t v[8];        // _State.v0 .. v7
};
static_assert(sizeof(SwiftHasher) == 72);

constexpr std::uint64_t kExecSeed0 = 0x9e3779b97f4a7c15ull;
constexpr std::uint64_t kExecSeed1 = 0xbf58476d1ce4e5b9ull;
void hasher_seed(SwiftHasher* h, std::uint64_t value, std::uint64_t seed0 = kExecSeed0,
                 std::uint64_t seed1 = kExecSeed1);
void hasher_combine_u64(SwiftHasher* h, std::uint64_t value);
void hasher_combine_string(SwiftHasher* h, std::string_view value);
std::intptr_t hasher_finalize(SwiftHasher* h);
std::intptr_t swift_hash_string(std::string_view value, std::uint64_t seed);
std::string swift_nfc(std::string_view text);

// The compiler calls these slots directly for values held inside Any.
struct SwiftValueWitnesses {
    using Transfer = void* (*)(void*, const void*, const void*);
    Transfer initialize_buffer;
    void (*destroy)(void*, const void*);
    Transfer initialize_copy;
    Transfer assign_copy;
    Transfer initialize_take;
    Transfer assign_take;
    unsigned (*get_tag)(const void*, unsigned, const void*);
    void (*store_tag)(void*, unsigned, unsigned, const void*);
    std::size_t size;
    std::size_t stride;
    std::uint32_t flags;
    std::uint32_t extra_inhabitants;
};
static_assert(sizeof(SwiftValueWitnesses) == 88);

struct SwiftAny {
    std::uintptr_t buffer[3];
    const void* type;
};
static_assert(sizeof(SwiftAny) == 32);

bool swift_string_bytes(std::uint64_t first, std::uint64_t second, std::string* output);
std::string swift_decimal(float value);
std::string swift_decimal(double value);

const SwiftValueWitnesses* swift_builtin_witnesses(std::string_view symbol);
const SwiftValueWitnesses* swift_value_witnesses(const void* type);
void* swift_any_symbol();
const void* swift_any_type();
bool swift_dynamic_cast(void* dest, void* source, const void* source_type,
                        const void* target_type, std::size_t flags);

}  // namespace finn::darwin
