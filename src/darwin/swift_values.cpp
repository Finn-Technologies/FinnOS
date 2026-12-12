#include "darwin/swift_values.hpp"

#include "darwin/objc_runtime.hpp"
#include "darwin/swift_runtime.hpp"
#include "darwin/swiftui/abi_metadata.hpp"

#include <algorithm>
#include <charconv>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <limits>

#ifdef FINN_DARWIN_ICU
#include <unicode/normalizer2.h>
#include <unicode/unistr.h>
#endif

namespace finn::darwin {
namespace {

template<typename Float>
std::string decimal(Float value) {
    if (std::isnan(value)) return "nan";
    if (std::isinf(value)) return std::signbit(value) ? "-inf" : "inf";

    // Swift switches to scientific notation beyond consecutive integers.
    // General-format printf would round the value to six significant digits.
    const Float magnitude = std::abs(value);
    constexpr auto limit = std::uint64_t{1} << std::numeric_limits<Float>::digits;
    const bool scientific = (magnitude > 0 && magnitude < Float(1e-4)) || magnitude > limit;
    char bytes[64];
    const auto result = std::to_chars(bytes, bytes + sizeof(bytes), value,
        scientific ? std::chars_format::scientific : std::chars_format::fixed);
    if (result.ec != std::errc{}) return {};
    std::string text(bytes, result.ptr);
    if (!scientific && text.find('.') == std::string::npos) text.append(".0");
    return text;
}

// Any and String have one nontrivial word in the supported representations.
// A copy takes an additional reference. A move transfers the existing one.
template<std::size_t N>
void reference(const void* src, bool retain) {
    if constexpr (N == sizeof(SwiftAny)) {
        SwiftAny value;
        std::memcpy(&value, src, N);
        const auto* witnesses = swift_value_witnesses(value.type);
        if (!witnesses) return;
        if (witnesses->size > sizeof(value.buffer)) {
            if (retain) swift_bridge_retain(value.buffer[0]);
            else swift_bridge_release(value.buffer[0]);
        } else if (retain) {
            // The reference acquired by this copy travels with the inline
            // buffer. URL and String own different words of a 16-byte value.
            std::uintptr_t copy[3];
            witnesses->initialize_copy(copy, value.buffer, value.type);
        } else {
            witnesses->destroy(value.buffer, value.type);
        }
    } else if constexpr (N == 16) {
        std::uintptr_t bits;
        std::memcpy(&bits, static_cast<const char*>(src) + 8, sizeof(bits));
        if (retain) swift_bridge_retain(bits);
        else swift_bridge_release(bits);
    }
}

template<std::size_t N>
void destroy(void* value, const void*) {
    reference<N>(value, false);
}

template<std::size_t N, bool Copy, bool Assign>
void* transfer(void* dst, const void* src, const void*) {
    if constexpr (Copy) reference<N>(src, true);
    if constexpr (Assign) reference<N>(dst, false);
    return std::memmove(dst, src, N);
}

// Optional Bool uses byte values starting at 2. String and Any use invalid
// reference/metadata words. The numeric types need a trailing tag byte.
template<std::size_t N>
constexpr unsigned extra = N == 1 ? 254u : N >= 16 ? 0x7fffffffu : 0u;

template<std::size_t N>
unsigned get_tag(const void* src, unsigned empty_cases, const void*) {
    const auto* bytes = static_cast<const unsigned char*>(src);
    if (empty_cases > extra<N> && bytes[N] != 0) {
        unsigned index = 0;
        std::memcpy(&index, bytes, N < 4 ? N : 4);
        if constexpr (N == 1) index |= (bytes[N] - 1u) << 8;
        return extra<N> + index + 1;
    }
    if constexpr (N == 1) return bytes[0] < 2 ? 0 : bytes[0] - 1;
    if constexpr (N >= 16) {
        std::uintptr_t word;
        std::memcpy(&word, bytes + N - 8, 8);
        return word < extra<N> ? static_cast<unsigned>(word + 1) : 0;
    }
    return 0;
}

template<std::size_t N>
void store_tag(void* dst, unsigned tag, unsigned empty_cases, const void*) {
    auto* bytes = static_cast<unsigned char*>(dst);
    if (empty_cases > extra<N>) bytes[N] = 0;
    if (!tag) return;
    std::memset(bytes, 0, N);
    if (tag > extra<N>) {
        const unsigned index = tag - 1 - extra<N>;
        std::memcpy(bytes, &index, N < 4 ? N : 4);
        bytes[N] = N == 1 ? 1 + (index >> 8) : 1;
    } else if constexpr (N == 1) {
        bytes[0] = static_cast<unsigned char>(tag + 1);
    } else if constexpr (N >= 16) {
        const std::uintptr_t word = tag - 1;
        std::memcpy(bytes + N - 8, &word, 8);
    }
}

template<std::size_t N>
constexpr SwiftValueWitnesses witnesses = {
    N > sizeof(SwiftAny::buffer) ? &swift_copy_box_buffer : &transfer<N, true, false>,
    &destroy<N>,
    &transfer<N, true, false>, &transfer<N, true, true>,
    &transfer<N, false, false>, &transfer<N, false, true>,
    &get_tag<N>, &store_tag<N>, N, N,
    N == 32 ? 0x30007u : N == 16 ? 0x2010007u : static_cast<unsigned>(N - 1), extra<N>
};

struct Builtin {
    std::string_view symbol;
    const SwiftValueWitnesses* table;
};

constexpr Builtin builtins[] = {
    {"_$sSiN", &witnesses<8>}, {"_$sSuN", &witnesses<8>},
    {"_$sSbN", &witnesses<1>}, {"_$sSdN", &witnesses<8>},
    {"_$sSfN", &witnesses<4>}, {"_$sSSN", &witnesses<16>},
};

// The exported ypN symbol includes the witness prefix. Compiled callers
// add one word before passing the existential metadata address point.
struct AnyMetadata {
    const SwiftValueWitnesses* table = &witnesses<32>;
    std::uintptr_t kind = 0x303;
    std::uint32_t flags = 0x80000000;
    std::uint32_t protocol_count = 0;
} any;

}  // namespace

namespace {

constexpr std::uint64_t kSipC0 = 0x736f6d6570736575ull;
constexpr std::uint64_t kSipC1 = 0x646f72616e646f6dull;
constexpr std::uint64_t kSipC2 = 0x6c7967656e657261ull;
constexpr std::uint64_t kSipC3 = 0x7465646279746573ull;

std::uint64_t rotl64(std::uint64_t x, unsigned b) {
    return (x << b) | (x >> (64 - b));
}

void sip_round(std::uint64_t* v) {
    v[0] += v[1]; v[1] = rotl64(v[1], 13); v[1] ^= v[0]; v[0] = rotl64(v[0], 32);
    v[2] += v[3]; v[3] = rotl64(v[3], 16); v[3] ^= v[2];
    v[0] += v[3]; v[3] = rotl64(v[3], 21); v[3] ^= v[0];
    v[2] += v[1]; v[1] = rotl64(v[1], 17); v[1] ^= v[2]; v[2] = rotl64(v[2], 32);
}

void sip_compress(std::uint64_t* v, std::uint64_t m) {
    v[3] ^= m;
    sip_round(v);
    v[0] ^= m;
}

std::uint64_t sip_finalize(std::uint64_t* v, std::uint64_t tail_and_count) {
    sip_compress(v, tail_and_count);
    v[2] ^= 0xff;
    for (int i = 0; i < 3; ++i) sip_round(v);
    return v[0] ^ v[1] ^ v[2] ^ v[3];
}

// The Swift ABI combines one full word per SipHash-1-3 compression.
std::uint64_t tail_append(std::uint64_t* buffer, std::uint64_t bytes) {
    const unsigned shift = (static_cast<unsigned>(*buffer >> 56) & 7u) * 8;
    const auto count = (*buffer + (std::uint64_t{8} << 56)) & (0xffull << 56);
    const auto chunk = (*buffer & ~(0xffull << 56)) | (bytes << shift);
    *buffer = count | (shift ? bytes >> (64 - shift) : 0);
    return chunk;
}

void hasher_byte(SwiftHasher* h, unsigned char value) {
    const auto n = h->buffer >> 56;
    const unsigned shift = (n & 7u) * 8;
    const auto bytes = (h->buffer & ~(0xffull << 56)) | (std::uint64_t{value} << shift);
    if (shift == 56) sip_compress(h->v, bytes);
    h->buffer = ((n + 1) << 56) | (shift == 56 ? 0 : bytes);
}

}  // namespace

void hasher_seed(SwiftHasher* h, std::uint64_t value, std::uint64_t seed0, std::uint64_t seed1) {
    *h = {};
    const std::uint64_t s0 = seed0 ^ value;
    h->v[0] = kSipC0 ^ s0;
    h->v[1] = kSipC1 ^ seed1;
    h->v[2] = kSipC2 ^ s0;
    h->v[3] = kSipC3 ^ seed1;
}

void hasher_combine_u64(SwiftHasher* h, std::uint64_t value) {
    const std::uint64_t chunk = tail_append(&h->buffer, value);
    sip_compress(h->v, chunk);
}

std::intptr_t hasher_finalize(SwiftHasher* h) {
    return static_cast<std::intptr_t>(sip_finalize(h->v, h->buffer));
}

std::string swift_nfc(std::string_view text) {
#ifdef FINN_DARWIN_ICU
    if (text.size() <= INT32_MAX && std::any_of(text.begin(), text.end(),
            [](unsigned char byte) { return byte >= 128; })) {
        UErrorCode status = U_ZERO_ERROR;
        const auto* nfc = icu::Normalizer2::getNFCInstance(status);
        if (U_SUCCESS(status)) {
            auto input = icu::UnicodeString::fromUTF8(
                icu::StringPiece(text.data(), static_cast<int32_t>(text.size())));
            icu::UnicodeString output;
            nfc->normalize(input, output, status);
            if (U_SUCCESS(status)) {
                std::string utf8;
                output.toUTF8String(utf8);
                return utf8;
            }
        }
    }
#endif
    return std::string(text);
}

void hasher_combine_string(SwiftHasher* h, std::string_view value) {
    const auto text = swift_nfc(value);
    std::size_t i = 0;
    for (; i + 8 <= text.size(); i += 8) {
        std::uint64_t word;
        std::memcpy(&word, text.data() + i, sizeof(word));
        hasher_combine_u64(h, word);
    }
    for (; i < text.size(); ++i) hasher_byte(h, static_cast<unsigned char>(text[i]));
    // A byte that cannot occur in UTF-8 separates successive strings.
    hasher_byte(h, 0xff);
}

std::intptr_t swift_hash_string(std::string_view value, std::uint64_t seed) {
    SwiftHasher h;
    hasher_seed(&h, seed);
    hasher_combine_string(&h, value);
    return hasher_finalize(&h);
}

std::string swift_decimal(float value) { return decimal(value); }
std::string swift_decimal(double value) { return decimal(value); }

bool swift_string_bytes(std::uint64_t first, std::uint64_t second, std::string* output) {
    const auto tag = second >> 60;
    if (tag == 0xe || tag == 0xa) {
        const auto count = (second >> 56) & 15;
        const std::uint64_t bytes[] = {first, second};
        if (output) output->assign(reinterpret_cast<const char*>(bytes), count);
        return true;
    }

    // UTF-8 literals share the native-storage flag with ASCII literals.
    // The immortal pointer in a compiled literal precedes its bytes by 32.
    const auto flags = first >> 56;
    if (flags != 0xd0 && flags != 0x90 && flags != 0x10 && flags != 0x50) return false;
    const std::size_t count = first & 0x0000ffffffffffffull;
    if (count > (1u << 24) || !second) return false;
    constexpr std::uintptr_t immortal = std::uintptr_t{1} << 63;
    const auto address = second & immortal ? (second & ~immortal) + 32 : second;
    if (!address || address + count < address) return false;
    for (std::size_t offset = 0; offset < count; offset += 4096) {
        if (!finn_guest_range_is_mapped(reinterpret_cast<const void*>(address + offset),
                                        std::min<std::size_t>(count - offset, 4096)))
            return false;
    }
    if (output) output->assign(reinterpret_cast<const char*>(address), count);
    return true;
}

void* swift_any_symbol() { return &any; }
const void* swift_any_type() { return &any.kind; }

const SwiftValueWitnesses* swift_builtin_witnesses(std::string_view symbol) {
    for (const auto& builtin : builtins)
        if (symbol == builtin.symbol) return builtin.table;
    return nullptr;
}

const SwiftValueWitnesses* swift_value_witnesses(const void* type) {
    if (!type) return nullptr;
    if (type == &any.kind) return any.table;
    if (type == swiftui::find_metadata_by_mangled("$s10Foundation3URLV") ||
        type == swiftui::find_metadata_by_mangled("s11AnyHashableV") ||
        type == swiftui::find_metadata_by_mangled("s11AnyHashableVSg") ||
        type == swiftui::find_metadata_by_mangled("s11AnyHashableVSg_ABt")) {
        const SwiftValueWitnesses* table;
        std::memcpy(&table, static_cast<const char*>(type) - sizeof(table), sizeof(table));
        return table;
    }
    for (const auto& builtin : builtins)
        if (type == swiftui::find_metadata_by_mangled(builtin.symbol)) return builtin.table;
    return nullptr;
}

bool swift_dynamic_cast(void* dest, void* source, const void* source_type,
                        const void* target_type, std::size_t flags) {
    constexpr unsigned unconditional = 1, take_on_success = 2, destroy_on_failure = 4;
    if (source && source_type == &any.kind)
        std::memcpy(&source_type, static_cast<char*>(source) + offsetof(SwiftAny, type),
                    sizeof(source_type));

    const auto* value = swift_value_witnesses(source_type);
    if (dest && source && value && value->size <= sizeof(SwiftAny::buffer) &&
        (source_type == target_type || target_type == &any.kind)) {
        const auto init = (flags & take_on_success) ? value->initialize_take : value->initialize_copy;
        init(dest, source, source_type);
        if (target_type == &any.kind)
            std::memcpy(static_cast<char*>(dest) + offsetof(SwiftAny, type), &source_type,
                        sizeof(source_type));
        return true;
    }
    if ((flags & destroy_on_failure) && source && value) value->destroy(source, source_type);
    if (flags & unconditional) {
        std::fprintf(stderr, "finn-darwin: unconditional Swift value cast failed\n");
        std::abort();
    }
    return false;
}

}  // namespace finn::darwin
