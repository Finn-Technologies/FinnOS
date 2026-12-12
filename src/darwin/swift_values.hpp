#pragma once

#include <cstddef>
#include <cstdint>
#include <string>
#include <string_view>

namespace finn::darwin {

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
