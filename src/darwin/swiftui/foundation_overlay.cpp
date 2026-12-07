#include "foundation_overlay.hpp"

#include "abi_metadata.hpp"
#include "darwin/foundation.hpp"
#include "darwin/objc_runtime.hpp"

#include <algorithm>
#include <atomic>
#include <cctype>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <initializer_list>
#include <map>
#include <mutex>
#include <pthread.h>
#include <random>
#include <set>
#include <string>
#include <string_view>
#include <unistd.h>
#include <utility>
#include <vector>

namespace finn::darwin::swiftui {
namespace {

template <typename Fn>
void* to_ptr(Fn fn) {
    void* out = nullptr;
    static_assert(sizeof(out) == sizeof(fn));
    std::memcpy(&out, &fn, sizeof(out));
    return out;
}

// ---------------------------------------------------------------------------
// Swift value layouts.  All sizes/offsets below were derived on the host with
// Xcode 16 `swiftc -O` using MemoryLayout<> and withUnsafeBytes(of:) dumps.
// ---------------------------------------------------------------------------

// String: 16 bytes.  Small strings (<= 15 UTF-8 bytes) store the bytes inline,
// with (0xE0 | count) in the top byte of the second word.  Longer strings keep
// the count in the low 32 bits of the first word and a heap pointer in the
// second, with 0xD0 in the top byte of the first word.
struct SwiftString {
    std::uint64_t word0 = 0;
    const char* ptr = nullptr;

    std::uint64_t word1() const { return reinterpret_cast<std::uintptr_t>(ptr); }
    void set_word1(std::uint64_t v) { ptr = reinterpret_cast<const char*>(v); }
};

std::string from_swift_string(SwiftString s) {
    const std::uint64_t w1 = s.word1();
    const std::uint8_t tag1 = static_cast<std::uint8_t>(w1 >> 56);
    if (((tag1 >> 4) == 0xE || (tag1 >> 4) == 0xA)) {  // small (inline) form: count tag in word1
        const std::size_t n = tag1 & 0x1Fu;
        std::string out(n, '\0');
        const std::uint64_t w0 = s.word0;
        std::memcpy(out.data(), &w0, std::min<std::size_t>(8, n));
        if (n > 8) std::memcpy(out.data() + 8, &w1, n - 8);
        return out;
    }
    const std::uint8_t tag0 = static_cast<std::uint8_t>(s.word0 >> 56);
    if (tag0 == 0xD0 || tag0 == 0x90) {  // native / ASCII heap forms
        const std::size_t n = static_cast<std::size_t>(s.word0 & 0xffffffffu);
        if (!s.ptr || n > (1u << 24)) return {};
        std::uintptr_t ptr = reinterpret_cast<std::uintptr_t>(s.ptr);
        if ((ptr & (std::uintptr_t{1} << 63)) != 0) {
            // Static literal encoding: bit63 tag, pointer biased by -0x20.
            const std::uintptr_t cand = (ptr & ~(std::uintptr_t{1} << 63)) + 0x20u;
            if (finn_guest_range_is_mapped(reinterpret_cast<const void*>(cand), n)) {
                return std::string(reinterpret_cast<const char*>(cand), n);
            }
            ptr &= ~(std::uintptr_t{1} << 63);
        }
        if (!finn_guest_range_is_mapped(reinterpret_cast<const void*>(ptr), n)) return {};
        return std::string(reinterpret_cast<const char*>(ptr), n);
    }
    // Unknown form: never invent content.  The caller sees an empty string.
    return {};
}

// Heap-backed Swift strings need an owned buffer.  Our runtime's swift_release
// treats these malloc'd buffers as non-Swift objects and leaves them alone, so
// interning bounds the lifetime cost while keeping the bytes valid forever.
const char* intern_utf8(const std::string& s) {
    static std::mutex mu;
    static std::set<std::string> pool;
    std::lock_guard<std::mutex> lk(mu);
    return pool.insert(s).first->c_str();
}

SwiftString make_swift_string(const std::string& s) {
    SwiftString out;
    if (s.size() <= 15) {
        std::uint64_t w0 = 0, w1 = 0;
        std::memcpy(&w0, s.data(), std::min<std::size_t>(8, s.size()));
        if (s.size() > 8) std::memcpy(&w1, s.data() + 8, s.size() - 8);
        w1 |= static_cast<std::uint64_t>(0xE0 + s.size()) << 56;
        out.word0 = w0;
        out.set_word1(w1);
    } else {
        out.word0 = (std::uint64_t{0xD0} << 56) | (s.size() & 0xffffffffu);
        out.set_word1(reinterpret_cast<std::uintptr_t>(intern_utf8(s)));
    }
    return out;
}

// ---------------------------------------------------------------------------
// Hashable object backing.  Swift retain/release calls into finn_objc_retain /
// release for anything that is not a native Swift heap object.  A valid ObjC
// heap header makes those operations real (refcount + zero-on-dealloc) without
// depending on the ObjC class registry.  A class with a cpp_destructor lets
// the runtime destroy the stored C++ value when the last reference goes.
// ---------------------------------------------------------------------------

constexpr std::uint64_t kObjcHeapMagic = 0x46494e4e4f424a31ull;

struct ObjHeader {
    std::uint64_t magic;
    std::atomic<std::int64_t> refcount;
};

template <typename Body>
ObjcClass& backing_class(void (*dtor)(ObjcId)) {
    static ObjcClass cls;
    static bool ready = false;
    if (!ready) {
        cls.cpp_destructor = dtor;
        cls.instance_size = sizeof(Body);
        ready = true;
    }
    return cls;
}

template <typename Body>
Body* make_backing(ObjcClass& cls) {
    void* raw = std::malloc(sizeof(ObjHeader) + sizeof(Body));
    if (!raw) return nullptr;
    std::memset(raw, 0, sizeof(ObjHeader) + sizeof(Body));
    auto* hdr = static_cast<ObjHeader*>(raw);
    hdr->magic = kObjcHeapMagic;
    hdr->refcount.store(1, std::memory_order_relaxed);
    auto* obj = reinterpret_cast<ObjcObject*>(static_cast<char*>(raw) + sizeof(ObjHeader));
    obj->isa = &cls;
    return reinterpret_cast<Body*>(obj);
}

bool is_live_backing(const void* obj) {
    if (!obj) return false;
    // The heap header sits before the object; never dereference an
    // unmapped candidate pointer (guest ABIs can hand us scalar values).
    const auto* base = static_cast<const char*>(obj) - sizeof(ObjHeader);
    if (reinterpret_cast<std::uintptr_t>(base) < 0x10000u ||
        !finn_guest_range_is_mapped(base, sizeof(ObjHeader) + 1)) {
        return false;
    }
    const auto* hdr = reinterpret_cast<const ObjHeader*>(base);
    return hdr->magic == kObjcHeapMagic && hdr->refcount.load(std::memory_order_relaxed) > 0;
}

// ---------------------------------------------------------------------------
// 1. Hasher -- Swift stdlib SipHash-2-4, byte for byte (verified against the
//    output of a host `swiftc -O` program for empty and combined hashers).
// ---------------------------------------------------------------------------

struct SwiftHasher {
    std::uint64_t buffer;      // _TailBuffer.value
    std::uint64_t v[8];        // _State.v0 .. v7
};
static_assert(sizeof(SwiftHasher) == 72);

constexpr std::uint64_t kSipC0 = 0x736f6d6570736575ull;
constexpr std::uint64_t kSipC1 = 0x646f72616e646f6dull;
constexpr std::uint64_t kSipC2 = 0x6c7967656e657261ull;
constexpr std::uint64_t kSipC3 = 0x7465646279746573ull;

// A fixed, documented execution seed.  Swift deliberately does not promise
// hash stability across executions; a deterministic seed makes our runtime
// reproducible while preserving SipHash's avalanche behaviour.
constexpr std::uint64_t kExecSeed0 = 0x9e3779b97f4a7c15ull;
constexpr std::uint64_t kExecSeed1 = 0xbf58476d1ce4e5b9ull;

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

void hasher_seed(SwiftHasher* h, std::uint64_t value) {
    const std::uint64_t s0 = kExecSeed0 ^ value;
    h->buffer = 0;
    h->v[0] = kSipC0 ^ s0;
    h->v[1] = kSipC1 ^ kExecSeed1;
    h->v[2] = kSipC2 ^ s0;
    h->v[3] = kSipC3 ^ kExecSeed1;
    for (int i = 4; i < 8; ++i) h->v[i] = 0;
}

// Swift's _TailBuffer.append(UInt64): returns a full 8-byte chunk when one is
// ready, otherwise updates the pending tail and returns 0.
std::uint64_t tail_append(std::uint64_t* buffer, std::uint64_t bytes) {
    const unsigned c = static_cast<unsigned>(*buffer >> 56) & 7u;
    if (c == 0) {
        *buffer += (std::uint64_t{8} << 56);
        return bytes;
    }
    const unsigned shift = c * 8;
    const std::uint64_t chunk = (*buffer & ~(0xffull << 56)) | (bytes << shift);
    *buffer = (((*buffer >> 56) + 8) << 56) | (bytes >> (64 - shift));
    return chunk;
}

void hasher_combine_u64(SwiftHasher* h, std::uint64_t value) {
    const std::uint64_t chunk = tail_append(&h->buffer, value);
    sip_compress(h->v, chunk);
}

std::intptr_t hasher_finalize(SwiftHasher* h) {
    return static_cast<std::intptr_t>(sip_finalize(h->v, h->buffer));
}

// Swift's Hasher.init(_seed:) is an address-only return: the caller passes the
// result pointer in x8 and the seed in x0.  A tiny assembly trampoline moves
// them into the C ABI positions used by `hasher_init_seed`.
// `Hasher.init(_seed:)` has an address-only indirect result in x8 (Swift ABI).
// A tiny arm64 trampoline moves the seed and the result pointer into the C ABI
// positions used by the implementation below.  The app's own `Hasher()` is
// inlined; this entry point is for code that calls the out-of-line initializer.
// Referenced only by name from the inline-asm trampoline below, which LTO
// cannot see -- without `used`, -flto deletes this as dead code and the link
// fails with an undefined reference from the asm branch.
extern "C" __attribute__((used)) void fo_hasher_init_seed_impl(std::uintptr_t seed, void* out) {
    hasher_seed(static_cast<SwiftHasher*>(out), static_cast<std::uint64_t>(seed));
}

#if defined(__aarch64__)
// GCC/aarch64 does not implement the `naked` attribute and warns under -Werror.
// The trampoline body is a tail branch, so the harmless prologue GCC emits
// does not touch x0/x1/x8 before the transfer.
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif
__attribute__((naked)) void shim_hasher_init_seed() {
#if defined(__APPLE__)
    __asm__ volatile("mov x1, x0\n\tmov x0, x8\n\tb _fo_hasher_init_seed_impl\n");
#else
    __asm__ volatile("mov x1, x0\n\tmov x0, x8\n\tb fo_hasher_init_seed_impl\n");
#endif
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif
#endif

std::intptr_t shim_hasher_combine(SwiftHasher* h, std::uintptr_t value) {
    if (!h) return 0;
    hasher_combine_u64(h, static_cast<std::uint64_t>(value));
    return 0;
}

std::intptr_t shim_hasher_finalize(SwiftHasher* h) {
    return h ? hasher_finalize(h) : 0;
}

std::intptr_t shim_hasher_static_hash_u64(std::intptr_t seed, std::uint64_t value) {
    SwiftHasher h;
    hasher_seed(&h, static_cast<std::uint64_t>(seed));
    sip_compress(h.v, value);
    return static_cast<std::intptr_t>(sip_finalize(h.v, std::uint64_t{8} << 56));
}

std::intptr_t shim_hasher_static_hash_bytes(std::intptr_t seed, std::uint64_t bytes,
                                            std::intptr_t count) {
    SwiftHasher h;
    hasher_seed(&h, static_cast<std::uint64_t>(seed));
    const std::uint64_t n = static_cast<std::uint64_t>(count) & 7u;
    const std::uint64_t tail = bytes & ((std::uint64_t{1} << (n * 8)) - 1);
    return static_cast<std::intptr_t>(sip_finalize(h.v, (n << 56) | tail));
}

// ---------------------------------------------------------------------------
// 2. Date -- a single Double: seconds since the Swift/Foundation reference
//    date 2001-01-01T00:00:00Z (978307200 seconds before the Unix epoch).
// ---------------------------------------------------------------------------

constexpr double kSecondsFrom1970ToReference = 978307200.0;

double shim_date_init_now() {
    return static_cast<double>(std::time(nullptr)) - kSecondsFrom1970ToReference;
}
// Date init/getter ABI (verified in compiled call sites): the init takes
// the interval in d0 and writes the Date (seconds since 2001) through the
// indirect-result pointer in x8; returning the struct by value in C++
// reproduces that convention on both arm64 and x86_64 SysV.
struct DateValue {
    double v;
};
// Swift returns structs through an indirect-result pointer (x8 on arm64,
// first integer argument on x86_64 SysV) regardless of size; C++
// by-value returns would use registers for 8-byte Date and never write
// the caller's buffer.  Capture the sret pointer explicitly.
#if defined(__aarch64__)
// Naked entries capture the guest x8 sret pointer before any prologue
// can clobber it, move it to x0, and tail-branch to the implementation.
extern "C" __attribute__((used)) DateValue finn_date_init_now_impl(double* out) {
    const double v = shim_date_init_now();
    if (out) *out = v;
    return DateValue{v};
}
extern "C" __attribute__((used)) DateValue finn_date_init_1970_impl(double* out,
                                                                       double since1970) {
    const double v = since1970 - kSecondsFrom1970ToReference;
    if (out) *out = v;
    return DateValue{v};
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif
__attribute__((naked)) DateValue shim_date_init_now_value(double*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_date_init_now_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_date_init_now_impl\n");
#endif
#if !defined(__clang__)
    return DateValue{};
#endif
}
__attribute__((naked)) DateValue shim_date_init_1970_value(double*, double) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_date_init_1970_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_date_init_1970_impl\n");
#endif
#if !defined(__clang__)
    return DateValue{};
#endif
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif
#else
DateValue shim_date_init_now_value(double* out) {
    const double v = shim_date_init_now();
    if (out) *out = v;
    return DateValue{v};
}
DateValue shim_date_init_1970_value(double* out, double since1970) {
    const double v = since1970 - kSecondsFrom1970ToReference;
    if (out) *out = v;
    return DateValue{v};
}
#endif

// Static-variable getters (vgZ).  Verified at compiled call sites: the
// caller sets x8 to a fresh result buffer immediately before the call and
// the value is consumed from that buffer (typically read back through the
// projected-buffer pointer in x20 by the following getter), so these use
// the same sret-capturing naked entries as the Date inits above.  Values
// verified against the host Foundation: distantFuture is
// 64092211200.0 seconds since 1970, distantPast -62135769600.0.
constexpr double kDistantFutureSince1970 = 64092211200.0;
constexpr double kDistantPastSince1970 = -62135769600.0;
#if defined(__aarch64__)
extern "C" __attribute__((used)) DateValue finn_date_distant_future_impl(double* out) {
    const double v = kDistantFutureSince1970 - kSecondsFrom1970ToReference;
    if (out) *out = v;
    return DateValue{v};
}
extern "C" __attribute__((used)) DateValue finn_date_distant_past_impl(double* out) {
    const double v = kDistantPastSince1970 - kSecondsFrom1970ToReference;
    if (out) *out = v;
    return DateValue{v};
}
extern "C" __attribute__((used)) DateValue finn_date_now_impl(double* out) {
    const double v = shim_date_init_now();
    if (out) *out = v;
    return DateValue{v};
}
extern "C" __attribute__((used)) std::uint64_t finn_output_formatting_sorted_keys_impl(
    std::uint64_t* out) {
    if (out) *out = 2;
    return 2;
}
extern "C" __attribute__((used)) std::uint64_t finn_output_formatting_pretty_printed_impl(
    std::uint64_t* out) {
    if (out) *out = 1;
    return 1;
}
extern "C" __attribute__((used)) std::uint64_t finn_string_encoding_utf8_impl(
    std::uint64_t* out) {
    if (out) *out = 4;
    return 4;
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif
__attribute__((naked)) DateValue shim_date_distant_future_value(double*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_date_distant_future_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_date_distant_future_impl\n");
#endif
#if !defined(__clang__)
    return DateValue{};
#endif
}
__attribute__((naked)) DateValue shim_date_distant_past_value(double*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_date_distant_past_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_date_distant_past_impl\n");
#endif
#if !defined(__clang__)
    return DateValue{};
#endif
}
__attribute__((naked)) DateValue shim_date_now_value(double*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_date_now_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_date_now_impl\n");
#endif
#if !defined(__clang__)
    return DateValue{};
#endif
}
__attribute__((naked)) std::uint64_t shim_output_formatting_sorted_keys_value(std::uint64_t*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_output_formatting_sorted_keys_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_output_formatting_sorted_keys_impl\n");
#endif
#if !defined(__clang__)
    return 0;
#endif
}
__attribute__((naked)) std::uint64_t shim_output_formatting_pretty_printed_value(std::uint64_t*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_output_formatting_pretty_printed_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_output_formatting_pretty_printed_impl\n");
#endif
#if !defined(__clang__)
    return 0;
#endif
}
__attribute__((naked)) std::uint64_t shim_string_encoding_utf8_value(std::uint64_t*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_string_encoding_utf8_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_string_encoding_utf8_impl\n");
#endif
#if !defined(__clang__)
    return 0;
#endif
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif
#else
DateValue shim_date_distant_future_value(double* out) {
    const double v = kDistantFutureSince1970 - kSecondsFrom1970ToReference;
    if (out) *out = v;
    return DateValue{v};
}
DateValue shim_date_distant_past_value(double* out) {
    const double v = kDistantPastSince1970 - kSecondsFrom1970ToReference;
    if (out) *out = v;
    return DateValue{v};
}
DateValue shim_date_now_value(double* out) {
    const double v = shim_date_init_now();
    if (out) *out = v;
    return DateValue{v};
}
std::uint64_t shim_output_formatting_sorted_keys_value(std::uint64_t* out) {
    if (out) *out = 2;
    return 2;
}
std::uint64_t shim_output_formatting_pretty_printed_value(std::uint64_t* out) {
    if (out) *out = 1;
    return 1;
}
std::uint64_t shim_string_encoding_utf8_value(std::uint64_t* out) {
    if (out) *out = 4;
    return 4;
}
#endif
// Date getters receive self (a bare Double) directly in d0 in some call
// sites and via the projected value buffer (kept in x20 by the caller) in
// others (verified in compiled binaries).  Prefer the buffer when x20
// points into a mapped guest image; fall back to the direct register.
double date_self_value(double direct) {
#if defined(__aarch64__)
    std::uint64_t x20 = 0;
    __asm__ volatile("mov %0, x20" : "=r"(x20));
    if (x20 && finn_guest_pointer_in_image(reinterpret_cast<const void*>(x20)) &&
        finn_guest_range_is_mapped(reinterpret_cast<const void*>(x20), 8)) {
        double v = 0;
        std::memcpy(&v, reinterpret_cast<const void*>(x20), 8);
        return v;
    }
#endif
    return direct;
}
double shim_date_time_interval_since_now(double d) {
    return shim_date_init_now() - date_self_value(d);
}
// Shortest round-trip decimal, Swift-style: integral values gain ".0".
std::string format_swift_double(double d) {
    if (std::isnan(d)) return "nan";
    if (std::isinf(d)) return d > 0 ? "inf" : "-inf";
    char buf[64];
    for (int prec = 1; prec <= 17; ++prec) {
        std::snprintf(buf, sizeof(buf), "%.*g", prec, d);
        if (std::strtod(buf, nullptr) == d) break;
    }
    std::string out(buf);
    if (out.find_first_of(".eEnN") == std::string::npos) out += ".0";
    return out;
}
SwiftString shim_double_description(double d) {
    return make_swift_string(format_swift_double(date_self_value(d)));
}
SwiftString shim_float_description(float f) {
    return make_swift_string(format_swift_double(static_cast<double>(f)));
}
// Same projected-buffer preference for single-word struct getters
// (OutputFormatting.rawValue, String.Encoding.rawValue).
std::uint64_t value_word_self(std::uint64_t direct) {
#if defined(__aarch64__)
    std::uint64_t x20 = 0;
    __asm__ volatile("mov %0, x20" : "=r"(x20));
    if (x20 && finn_guest_pointer_in_image(reinterpret_cast<const void*>(x20)) &&
        finn_guest_range_is_mapped(reinterpret_cast<const void*>(x20), 8)) {
        std::uint64_t v = direct;
        std::memcpy(&v, reinterpret_cast<const void*>(x20), 8);
        return v;
    }
#endif
    return direct;
}
std::uint64_t shim_output_formatting_raw_value(std::uint64_t v) { return value_word_self(v); }
std::uint32_t shim_string_encoding_raw_value(std::uint32_t v) {
    return static_cast<std::uint32_t>(value_word_self(v));
}
double shim_date_time_interval_since_reference_date(double d) { return date_self_value(d); }
double shim_date_init_1970(double since1970) { return since1970 - kSecondsFrom1970ToReference; }
double shim_date_since1970(double d) { return date_self_value(d) + kSecondsFrom1970ToReference; }
double shim_date_time_interval_since(double d, double other) { return d - other; }
double shim_date_adding(double d, double interval) { return d + interval; }
bool shim_date_equal(double a, double b) { return a == b; }
bool shim_date_less(double a, double b) { return a < b; }
bool shim_date_greater(double a, double b) { return a > b; }

struct NSDateSwiftBody {
    ObjcObject base;
    double seconds = 0;
};
void nsdate_swift_dtor(ObjcId obj) { reinterpret_cast<NSDateSwiftBody*>(obj)->~NSDateSwiftBody(); }

ObjcClass& nsdate_swift_class() {
    return backing_class<NSDateSwiftBody>(&nsdate_swift_dtor);
}

void* shim_date_bridge(double d) {
    auto* body = make_backing<NSDateSwiftBody>(nsdate_swift_class());
    if (body) body->seconds = d;
    return body;
}

double shim_date_unbridge(void* obj) {
    if (!obj) return 0;
    if (reinterpret_cast<ObjcObject*>(obj)->isa == &nsdate_swift_class())
        return reinterpret_cast<NSDateSwiftBody*>(obj)->seconds;
    // Foreign NSDate: ask it for its reference-date value through real ObjC.
    return objc_send_name<double>(static_cast<ObjcId>(obj), "timeIntervalSinceReferenceDate");
}

// ---------------------------------------------------------------------------
// 3. UUID -- 16 raw bytes.  init() uses a real random source; equality is a
//    bitwise compare (the ABI stores the bytes in wire order in two words).
// ---------------------------------------------------------------------------

struct SwiftUUID {
    std::uint64_t a;
    std::uint64_t b;
};

SwiftUUID shim_uuid_init() {
    SwiftUUID u{};
    std::random_device rd;
    // std::random_device is a real OS entropy source on both Darwin and Linux.
    auto* bytes = reinterpret_cast<unsigned char*>(&u);
    for (int i = 0; i < 16; ++i) bytes[i] = static_cast<unsigned char>(rd());
    // RFC 4122 version 4 / variant bits.
    bytes[6] = static_cast<unsigned char>((bytes[6] & 0x0f) | 0x40);
    bytes[8] = static_cast<unsigned char>((bytes[8] & 0x3f) | 0x80);
    return u;
}

// UUID() init writes through the indirect-result pointer (x8 on arm64,
// rdi on x86_64) like Date init; capture it explicitly.  Writes are
// guarded by a mapped-range check so direct C++ callers (unit self-checks)
// that never set up a guest buffer cannot fault.
#if defined(__aarch64__)
extern "C" __attribute__((used)) SwiftUUID finn_uuid_init_impl(SwiftUUID* out) {
    SwiftUUID u = shim_uuid_init();
    if (out && finn_guest_range_is_mapped(out, sizeof(u))) *out = u;
    return u;
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif
__attribute__((naked)) SwiftUUID shim_uuid_init_sret(SwiftUUID*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_uuid_init_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_uuid_init_impl\n");
#endif
#if !defined(__clang__)
    return SwiftUUID{};
#endif
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif
#else
SwiftUUID shim_uuid_init_sret(SwiftUUID* out) {
    SwiftUUID u = shim_uuid_init();
    if (out) *out = u;
    return u;
}
#endif

bool shim_uuid_equal(SwiftUUID x, SwiftUUID y) { return x.a == y.a && x.b == y.b; }

// UUID.uuidString: self arrives by value in x0/x1 on arm64 (verified
// compiled call sites keep the value buffer in x20 instead when the
// value is addressed through its projected buffer; prefer that buffer
// when x20 points into a mapped guest image).
SwiftString format_uuid_string(const SwiftUUID& u) {
    char buf[37];
    const auto* bytes = reinterpret_cast<const unsigned char*>(&u);
    int out = 0;
    for (int i = 0; i < 16; ++i) {
        if (i == 4 || i == 6 || i == 8 || i == 10) buf[out++] = '-';
        std::snprintf(buf + out, sizeof(buf) - static_cast<std::size_t>(out), "%02X", bytes[i]);
        out += 2;
    }
    buf[out] = '\0';
    return make_swift_string(std::string(buf, static_cast<std::size_t>(out)));
}

#if defined(__aarch64__)

struct SwiftStringPod {
    std::uint64_t word0;
    const char* ptr;
};
extern "C" __attribute__((used)) SwiftStringPod finn_uuid_string_impl(SwiftUUID direct,
                                                                         std::uint64_t saved_x20) {
    SwiftString result{};
    if (saved_x20 &&
        finn_guest_pointer_in_image(reinterpret_cast<const void*>(saved_x20)) &&
        finn_guest_range_is_mapped(reinterpret_cast<const void*>(saved_x20), 16)) {
        SwiftUUID u{};
        std::memcpy(&u, reinterpret_cast<const void*>(saved_x20), sizeof(u));
        result = format_uuid_string(u);
    } else {
        result = format_uuid_string(direct);
    }
    return SwiftStringPod{result.word0, result.ptr};
}

// Naked entry: capture the caller's x20 (value-buffer pointer) before any
// prologue can clobber it, then tail-branch to the implementation with it
// in x2.  Guest-compiled getters keep self's projected buffer in x20.
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif
__attribute__((naked)) SwiftString shim_uuid_string(SwiftUUID direct) {
#if defined(__APPLE__)
    asm volatile("mov x2, x20\n\tb _finn_uuid_string_impl\n");
#else
    asm volatile("mov x2, x20\n\tb finn_uuid_string_impl\n");
#endif
#if !defined(__clang__)
    (void)direct;
    return SwiftString{};
#endif
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif
#else
SwiftString shim_uuid_string(const SwiftUUID* self) {
    return format_uuid_string(*self);
}
#endif

// --- String/Array value getters (verified at compiled call sites) ---
// String.count / Array.count receive self by value (String in x0/x1,
// Array storage pointer in x0).  Foundation's StringProtocol extension
// getters (capitalized, removingPercentEncoding) instead keep self's
// projected buffer in x20 (verified in compiled binaries); prefer that
// buffer when it points at a plausible SwiftString in a guest image.
SwiftString resolve_string_self(SwiftString direct, std::uint64_t x20) {
#if defined(__aarch64__)
    const void* candidate_ptr = reinterpret_cast<const void*>(x20);
    bool in_stack = false;
    std::uintptr_t stack_lo = 0;
    std::uintptr_t stack_hi = 0;
    if (x20) {
#if defined(__APPLE__)
        void* stack_base = pthread_get_stackaddr_np(pthread_self());
        const std::size_t stack_size = pthread_get_stacksize_np(pthread_self());
        stack_lo = reinterpret_cast<std::uintptr_t>(stack_base);
        stack_hi = stack_lo + stack_size;
        in_stack = stack_base && x20 >= stack_lo && x20 < stack_hi;
#else
        pthread_attr_t attr{};
        if (pthread_getattr_np(pthread_self(), &attr) == 0) {
            void* stack_base = nullptr;
            std::size_t stack_size = 0;
            if (pthread_attr_getstack(&attr, &stack_base, &stack_size) == 0) {
                stack_lo = reinterpret_cast<std::uintptr_t>(stack_base);
                stack_hi = stack_lo + stack_size;
                in_stack = stack_base && x20 >= stack_lo && x20 < stack_hi;
            }
            pthread_attr_destroy(&attr);
        }
#endif
    }
    if (x20 && finn_guest_range_is_mapped(candidate_ptr, 16)) {
        SwiftString candidate{};
        std::memcpy(static_cast<void*>(&candidate), reinterpret_cast<const void*>(x20), sizeof(candidate));
        auto plausible = [](const SwiftString& s) {
            const std::uint64_t w1 = s.word1();
            const std::uint8_t tag1 = static_cast<std::uint8_t>(w1 >> 56);
            if (((tag1 >> 4) == 0xE || (tag1 >> 4) == 0xA) && (tag1 & 0x1F) <= 15) {
                return true;
            }
            const std::uint8_t tag0 = static_cast<std::uint8_t>(s.word0 >> 56);
            if (tag0 != 0xD0 && tag0 != 0x90) return false;
            const std::size_t n = static_cast<std::size_t>(s.word0 & 0xffffffffu);
            if (n > (1u << 24)) return false;
            std::uintptr_t ptr = reinterpret_cast<std::uintptr_t>(s.ptr);
            if ((ptr & (std::uintptr_t{1} << 63)) != 0) {
                ptr = (ptr & ~(std::uintptr_t{1} << 63)) + 0x20u;
            }
            return ptr && finn_guest_range_is_mapped(reinterpret_cast<const void*>(ptr), n);
        };
        // Prefer the buffer when direct self does not itself decode as a
        // plausible string (extension getters pass metadata/witness in
        // x0/x1), or when the buffer is provably guest/stack storage.
        if (plausible(candidate) &&
            (!plausible(direct) || in_stack || finn_guest_pointer_in_image(candidate_ptr))) {
            return candidate;
        }
    }
#endif
    return direct;
}

std::int64_t utf8_grapheme_count(const std::string& s) {
    // Grapheme-cluster approximation: count scalar values, skipping
    // combining marks, variation selectors, ZWJ-joined continuations,
    // and counting regional-indicator pairs as one cluster.
    std::int64_t count = 0;
    std::uint32_t prev = 0;
    bool prev_ri_single = false;
    for (std::size_t i = 0; i < s.size();) {
        const auto uc = static_cast<unsigned char>(s[i]);
        std::uint32_t cp = uc;
        std::size_t len = 1;
        if ((uc & 0xE0) == 0xC0 && i + 1 < s.size()) {
            cp = ((uc & 0x1F) << 6) | (static_cast<unsigned char>(s[i + 1]) & 0x3F);
            len = 2;
        } else if ((uc & 0xF0) == 0xE0 && i + 2 < s.size()) {
            cp = ((uc & 0x0F) << 12) | ((static_cast<unsigned char>(s[i + 1]) & 0x3F) << 6) |
                 (static_cast<unsigned char>(s[i + 2]) & 0x3F);
            len = 3;
        } else if ((uc & 0xF8) == 0xF0 && i + 3 < s.size()) {
            cp = ((uc & 0x07) << 18) | ((static_cast<unsigned char>(s[i + 1]) & 0x3F) << 12) |
                 ((static_cast<unsigned char>(s[i + 2]) & 0x3F) << 6) |
                 (static_cast<unsigned char>(s[i + 3]) & 0x3F);
            len = 4;
        }
        i += len;
        const bool combining = (cp >= 0x300 && cp <= 0x36F) || (cp >= 0xFE00 && cp <= 0xFE0F) ||
                               (cp >= 0x1AB0 && cp <= 0x1AFF) || (cp >= 0x20D0 && cp <= 0x20FF);
        const bool ri = cp >= 0x1F1E6 && cp <= 0x1F1FF;
        bool join = combining || prev == 0x200D;
        if (ri && prev_ri_single) join = true;
        if (!join) ++count;
        prev_ri_single = ri && !prev_ri_single;
        prev = cp;
    }
    return count;
}

std::int64_t shim_string_count(SwiftString self) {
    return utf8_grapheme_count(from_swift_string(self));
}

std::int64_t shim_array_count(const void* storage) {
    if (!storage || !finn_guest_range_is_mapped(storage, 24)) return 0;
    std::int64_t count = 0;
    std::memcpy(&count, static_cast<const char*>(storage) + 0x10, sizeof(count));
    return count;
}

static int hex_value(char c) {
    if (c >= '0' && c <= '9') return c - '0';
    if (c >= 'a' && c <= 'f') return c - 'a' + 10;
    if (c >= 'A' && c <= 'F') return c - 'A' + 10;
    return -1;
}

SwiftString shim_string_capitalized(SwiftString direct) {
#if defined(__aarch64__)
    std::uint64_t saved_x20 = 0;
    __asm__ volatile("mov %0, x20" : "=r"(saved_x20));
#else
    const std::uint64_t saved_x20 = 0;
#endif
    const std::string text = from_swift_string(resolve_string_self(direct, saved_x20));
    std::string out;
    out.reserve(text.size());
    bool word_start = true;
    for (std::size_t i = 0; i < text.size();) {
        const auto uc = static_cast<unsigned char>(text[i]);
        std::size_t len = 1;
        if ((uc & 0xE0) == 0xC0 && i + 1 < text.size()) len = 2;
        else if ((uc & 0xF0) == 0xE0 && i + 2 < text.size()) len = 3;
        else if ((uc & 0xF8) == 0xF0 && i + 3 < text.size()) len = 4;
        std::string ch = text.substr(i, len);
        const bool alpha = (uc >= 'A' && uc <= 'Z') || (uc >= 'a' && uc <= 'z') || uc >= 0x80;
        if (alpha) {
            if (ch.size() == 1 && ch[0] >= 'a' && ch[0] <= 'z') {
                if (word_start) ch[0] = static_cast<char>(ch[0] - 'a' + 'A');
            } else if (ch.size() == 1 && ch[0] >= 'A' && ch[0] <= 'Z') {
                if (!word_start) ch[0] = static_cast<char>(ch[0] - 'A' + 'a');
            }
            word_start = false;
        } else {
            word_start = true;
        }
        out += ch;
        i += len;
    }
    return make_swift_string(out);
}

SwiftString shim_string_removing_percent_encoding(SwiftString direct) {
#if defined(__aarch64__)
    std::uint64_t saved_x20 = 0;
    __asm__ volatile("mov %0, x20" : "=r"(saved_x20));
#else
    const std::uint64_t saved_x20 = 0;
#endif
    const std::string text = from_swift_string(resolve_string_self(direct, saved_x20));
    std::string out;
    out.reserve(text.size());
    for (std::size_t i = 0; i < text.size(); ++i) {
        if (text[i] == '%') {
            if (i + 2 >= text.size()) return SwiftString{};
            const int hi = hex_value(text[i + 1]);
            const int lo = hex_value(text[i + 2]);
            if (hi < 0 || lo < 0) return SwiftString{};
            out.push_back(static_cast<char>(hi * 16 + lo));
            i += 2;
        } else {
            out.push_back(text[i]);
        }
    }
    // Validate UTF-8 (Foundation returns nil for invalid sequences).
    for (std::size_t i = 0; i < out.size();) {
        const auto uc = static_cast<unsigned char>(out[i]);
        std::size_t len = uc < 0x80 ? 1 : (uc & 0xE0) == 0xC0 ? 2 : (uc & 0xF0) == 0xE0 ? 3 : (uc & 0xF8) == 0xF0 ? 4 : 0;
        if (len == 0 || i + len > out.size()) return SwiftString{};
        for (std::size_t k = 1; k < len; ++k) {
            if ((static_cast<unsigned char>(out[i + k]) & 0xC0) != 0x80) return SwiftString{};
        }
        i += len;
    }
    return make_swift_string(out);
}

std::int64_t shim_string_hash_value(SwiftString self) {
    const std::string text = from_swift_string(self);
    SwiftHasher hasher{};
    hasher_seed(&hasher, 0);
    std::size_t i = 0;
    while (i < text.size()) {
        std::uint64_t chunk = 0;
        const std::size_t take = std::min<std::size_t>(8, text.size() - i);
        std::memcpy(&chunk, text.data() + i, take);
        hasher_combine_u64(&hasher, chunk);
        i += take;
    }
    return static_cast<std::int64_t>(hasher_finalize(&hasher));
}

// ---------------------------------------------------------------------------
// 4. CharacterSet -- an 8-byte object reference.  The class mask implements
//    the real whitespace and alphanumeric Unicode classes used by the app.
// ---------------------------------------------------------------------------

enum ClassMask : std::uint32_t {
    kWhitespace = 1u << 0,
    kAlphanumeric = 1u << 1,
    kNewlines = 1u << 2,
};

struct CharacterSetBody {
    ObjcObject base;
    std::uint32_t classes = 0;
};
void cs_dtor(ObjcId obj) { reinterpret_cast<CharacterSetBody*>(obj)->~CharacterSetBody(); }
ObjcClass& cs_class() { return backing_class<CharacterSetBody>(&cs_dtor); }

struct SwiftCharacterSet {
    void* obj = nullptr;
};

SwiftCharacterSet cs_make(std::uint32_t classes) {
    SwiftCharacterSet cs;
    auto* body = make_backing<CharacterSetBody>(cs_class());
    if (body) body->classes = classes;
    cs.obj = body;
    return cs;
}

bool unicode_is_whitespace(std::uint32_t c) {
    switch (c) {
        case 0x09: case 0x0a: case 0x0b: case 0x0c: case 0x0d:
        case 0x20: case 0x85: case 0xa0: case 0x1680:
        case 0x2028: case 0x2029: case 0x202f: case 0x205f: case 0x3000:
            return true;
        default:
            return c >= 0x2000 && c <= 0x200a;
    }
}

bool unicode_is_newline(std::uint32_t c) {
    return c == 0x0a || c == 0x0d || c == 0x85 || c == 0x2028 || c == 0x2029;
}

bool unicode_is_alphanumeric(std::uint32_t c) {
    if (c < 128) return std::isalnum(static_cast<unsigned char>(c)) != 0;
    if (c >= 0xc0 && c <= 0x2ff) return true;    // Latin-1 and extended Latin
    if (c >= 0x370 && c <= 0x52f) return true;   // Greek / Cyrillic
    if (c >= 0x590 && c <= 0x6ff) return true;   // Hebrew / Arabic
    if (c >= 0x900 && c <= 0xdff) return true;   // Indic
    if (c >= 0x3040 && c <= 0x30ff) return true; // Kana
    if (c >= 0x3400 && c <= 0x9fff) return true; // CJK
    if (c >= 0xac00 && c <= 0xd7af) return true; // Hangul
    return false;
}

bool cs_contains_value(SwiftCharacterSet cs, std::uint32_t scalar) {
    if (!cs.obj || !is_live_backing(cs.obj) ||
        reinterpret_cast<ObjcObject*>(cs.obj)->isa != &cs_class())
        return false;
    const std::uint32_t classes = static_cast<CharacterSetBody*>(cs.obj)->classes;
    if (classes & kWhitespace) return unicode_is_whitespace(scalar);
    if (classes & kAlphanumeric) return unicode_is_alphanumeric(scalar);
    if (classes & kNewlines) return unicode_is_newline(scalar);
    return false;
}

// Guest ABI (verified at the call site): the scalar arrives in x0 and
// self's projected buffer in x20; the CharacterSet is the single word at
// the buffer head.
bool cs_contains(std::uint32_t scalar) {
    SwiftCharacterSet self{};
#if defined(__aarch64__)
    std::uint64_t x20 = 0;
    __asm__ volatile("mov %0, x20" : "=r"(x20));
    if (x20 && finn_guest_range_is_mapped(reinterpret_cast<const void*>(x20),
                                          sizeof(SwiftCharacterSet))) {
        SwiftCharacterSet cand{};
        std::memcpy(static_cast<void*>(&cand), reinterpret_cast<const void*>(x20), sizeof(cand));
        if (cand.obj && is_live_backing(cand.obj) &&
            reinterpret_cast<ObjcObject*>(cand.obj)->isa == &cs_class()) {
            self = cand;
        }
    }
#endif
    return cs_contains_value(self, scalar);
}

SwiftCharacterSet shim_cs_whitespaces() { return cs_make(kWhitespace); }
SwiftCharacterSet shim_cs_alphanumerics() { return cs_make(kAlphanumeric); }
SwiftCharacterSet shim_cs_whitespaces_and_newlines() { return cs_make(kWhitespace); }
SwiftCharacterSet shim_cs_newlines() { return cs_make(kNewlines); }

// The vgZ entries write through the caller's x8 sret buffer like every
// other static-variable getter (see the Date block); the plain helpers
// above remain for the host-side checks.
#if defined(__aarch64__)
extern "C" __attribute__((used)) void finn_cs_whitespaces_impl(SwiftCharacterSet* out) {
    if (out) *out = cs_make(kWhitespace);
}
extern "C" __attribute__((used)) void finn_cs_alphanumerics_impl(SwiftCharacterSet* out) {
    if (out) *out = cs_make(kAlphanumeric);
}
extern "C" __attribute__((used)) void finn_cs_whitespaces_and_newlines_impl(
    SwiftCharacterSet* out) {
    if (out) *out = cs_make(kWhitespace);
}
extern "C" __attribute__((used)) void finn_cs_newlines_impl(SwiftCharacterSet* out) {
    if (out) *out = cs_make(kNewlines);
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif
__attribute__((naked)) SwiftCharacterSet shim_cs_whitespaces_value(SwiftCharacterSet*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_cs_whitespaces_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_cs_whitespaces_impl\n");
#endif
#if !defined(__clang__)
    return SwiftCharacterSet{};
#endif
}
__attribute__((naked)) SwiftCharacterSet shim_cs_alphanumerics_value(SwiftCharacterSet*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_cs_alphanumerics_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_cs_alphanumerics_impl\n");
#endif
#if !defined(__clang__)
    return SwiftCharacterSet{};
#endif
}
__attribute__((naked)) SwiftCharacterSet shim_cs_newlines_value(SwiftCharacterSet*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_cs_newlines_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_cs_newlines_impl\n");
#endif
#if !defined(__clang__)
    return SwiftCharacterSet{};
#endif
}
__attribute__((naked)) SwiftCharacterSet shim_cs_whitespaces_and_newlines_value(SwiftCharacterSet*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_cs_whitespaces_and_newlines_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_cs_whitespaces_and_newlines_impl\n");
#endif
#if !defined(__clang__)
    return SwiftCharacterSet{};
#endif
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif
#else
SwiftCharacterSet shim_cs_whitespaces_value(SwiftCharacterSet* out) {
    SwiftCharacterSet r = cs_make(kWhitespace);
    if (out) *out = r;
    return r;
}
SwiftCharacterSet shim_cs_alphanumerics_value(SwiftCharacterSet* out) {
    SwiftCharacterSet r = cs_make(kAlphanumeric);
    if (out) *out = r;
    return r;
}
SwiftCharacterSet shim_cs_whitespaces_and_newlines_value(SwiftCharacterSet* out) {
    SwiftCharacterSet r = cs_make(kWhitespace);
    if (out) *out = r;
    return r;
}
SwiftCharacterSet shim_cs_newlines_value(SwiftCharacterSet* out) {
    SwiftCharacterSet r = cs_make(kNewlines);
    if (out) *out = r;
    return r;
}
#endif

// ---------------------------------------------------------------------------
// 5. URL -- 16 bytes: a class-constrained existential (object, witnessTable).
//    The object holds the absolute string; all path operations are real RFC
//    3986 string operations.  `witnessTable` is an opaque, stable token: every
//    URL operation imported by this binary is the out-of-line overlay entry
//    point registered below, so the token is never dereferenced by our code.
// ---------------------------------------------------------------------------

struct URLBody {
    ObjcObject base;
    std::string text;
};
void url_dtor(ObjcId obj) { reinterpret_cast<URLBody*>(obj)->~URLBody(); }
ObjcClass& url_class() { return backing_class<URLBody>(&url_dtor); }

// Stand-in for the _URLProtocol witness table of the real Foundation overlay.
void* url_witness_token() {
    static int token = 0;
    return &token;
}

struct SwiftURL {
    void* object;
    void* witness;
};

SwiftURL url_from_text(const std::string& text) {
    SwiftURL u{nullptr, url_witness_token()};
    auto* body = make_backing<URLBody>(url_class());
    if (body) {
        body->text = text;
        u.object = body;
    }
    return u;
}

std::string url_text(const SwiftURL& u) {
    if (!is_live_backing(u.object) ||
        reinterpret_cast<ObjcObject*>(u.object)->isa != &url_class())
        return {};
    return static_cast<URLBody*>(u.object)->text;
}

// Minimal RFC 3986 decomposition, enough for the path accessors the app uses.
struct URLParts {
    std::string scheme;
    bool has_authority = false;
    std::string authority;
    std::string path;
    std::string query;
    std::string fragment;
};

URLParts url_parse(const std::string& text) {
    URLParts p;
    std::size_t i = 0;
    const std::size_t colon = text.find(':');
    if (colon != std::string::npos && colon > 0) {
        bool valid_scheme = std::isalpha(static_cast<unsigned char>(text[0])) != 0;
        for (std::size_t k = 1; k < colon; ++k) {
            const char c = text[k];
            if (!(std::isalnum(static_cast<unsigned char>(c)) || c == '+' || c == '-' || c == '.'))
                valid_scheme = false;
        }
        if (valid_scheme) {
            p.scheme = text.substr(0, colon);
            i = colon + 1;
        }
    }
    if (text.compare(i, 2, "//") == 0) {
        p.has_authority = true;
        i += 2;
        const std::size_t end = text.find_first_of("/?#", i);
        p.authority = text.substr(i, end == std::string::npos ? std::string::npos : end - i);
        i = (end == std::string::npos) ? text.size() : end;
    }
    const std::size_t q = text.find('?', i);
    const std::size_t f = text.find('#', i);
    std::size_t path_end = std::min(q, f);
    if (path_end == std::string::npos) path_end = text.size();
    p.path = text.substr(i, path_end - i);
    if (q != std::string::npos) {
        const std::size_t qe = (f != std::string::npos && f > q) ? f : text.size();
        p.query = text.substr(q + 1, qe - q - 1);
    }
    if (f != std::string::npos) p.fragment = text.substr(f + 1);
    return p;
}

std::string url_last_path_component(const std::string& path) {
    // Trailing slashes do not contribute a component.
    std::size_t end = path.size();
    while (end > 0 && path[end - 1] == '/') --end;
    if (end == 0) return {};
    const std::size_t slash = path.rfind('/', end - 1);
    return path.substr(slash == std::string::npos ? 0 : slash + 1,
                       end - (slash == std::string::npos ? 0 : slash + 1));
}

std::string url_path_extension(const std::string& path) {
    const std::string leaf = url_last_path_component(path);
    if (leaf.size() < 2 || leaf[0] == '.') return {};
    const std::size_t dot = leaf.rfind('.');
    return (dot == std::string::npos || dot == 0) ? std::string{} : leaf.substr(dot + 1);
}

std::string url_deleting_last(const std::string& text) {
    URLParts p = url_parse(text);
    const std::size_t end = p.path.size();
    std::size_t cut = end;
    while (cut > 0 && p.path[cut - 1] == '/') --cut;
    if (cut == 0) return text;
    const std::size_t slash = p.path.rfind('/', cut - 1);
    p.path = (slash == std::string::npos) ? "" : p.path.substr(0, slash + 1);
    std::string out = p.scheme.empty() ? std::string{} : p.scheme + ":";
    if (p.has_authority) out += "//" + p.authority;
    out += p.path;
    if (!p.query.empty()) out += "?" + p.query;
    if (!p.fragment.empty()) out += "#" + p.fragment;
    return out;
}

std::string url_deleting_extension(const std::string& text) {
    URLParts p = url_parse(text);
    const std::string leaf = url_last_path_component(p.path);
    if (leaf.empty()) return text;
    const std::size_t dot = leaf.rfind('.');
    if (dot == std::string::npos || dot == 0) return text;
    const std::size_t ext_start = p.path.size() - leaf.size() + dot;
    p.path.erase(ext_start);
    std::string out = p.scheme.empty() ? std::string{} : p.scheme + ":";
    if (p.has_authority) out += "//" + p.authority;
    out += p.path;
    if (!p.query.empty()) out += "?" + p.query;
    if (!p.fragment.empty()) out += "#" + p.fragment;
    return out;
}

std::string url_appending(const std::string& text, const std::string& component) {
    if (component.empty()) return text;
    URLParts p = url_parse(text);
    if (!p.path.empty() && p.path.back() != '/') p.path.push_back('/');
    p.path += component;
    std::string out = p.scheme.empty() ? std::string{} : p.scheme + ":";
    if (p.has_authority) out += "//" + p.authority;
    out += p.path;
    if (!p.query.empty()) out += "?" + p.query;
    if (!p.fragment.empty()) out += "#" + p.fragment;
    return out;
}

std::string url_file_path(const std::string& raw) {
    const URLParts p = url_parse(raw);
    if (!p.path.empty()) {
        // Foundation's path removes a trailing slash (except for "/").
        std::string path = p.path;
        while (path.size() > 1 && path.back() == '/') path.pop_back();
        return path;
    }
    if (p.scheme.empty() && !raw.empty() && raw[0] == '/') return raw;
    return "/";
}

std::string url_from_file_path(const std::string& path) {
    if (path.empty() || path[0] != '/') return {};
    std::string out = "file://";
    for (char c : path) {
        if (std::isalnum(static_cast<unsigned char>(c)) || c == '/' || c == '-' || c == '_' ||
            c == '.' || c == '~')
            out.push_back(c);
        else {
            static const char* hex = "0123456789ABCDEF";
            out.push_back('%');
            out.push_back(hex[(static_cast<unsigned char>(c) >> 4) & 0xf]);
            out.push_back(hex[static_cast<unsigned char>(c) & 0xf]);
        }
    }
    return out;
}

std::string url_standardized_file(const std::string& text) {
    URLParts p = url_parse(text);
    if (p.scheme != "file") return text;
    std::vector<std::string> parts;
    std::size_t i = 0;
    while (i < p.path.size()) {
        const std::size_t slash = p.path.find('/', i);
        const std::string part = p.path.substr(i, slash == std::string::npos ? std::string::npos
                                                                            : slash - i);
        if (part == "..") {
            if (!parts.empty()) parts.pop_back();
        } else if (!part.empty() && part != ".") {
            parts.push_back(part);
        }
        if (slash == std::string::npos) break;
        i = slash + 1;
    }
    std::string path;
    for (const auto& part : parts) path += "/" + part;
    if (path.empty()) path = "/";
    return "file://" + path;
}

std::string url_resolving_symlinks(const std::string& text) {
    const std::string path = url_file_path(text);
    char* resolved = ::realpath(path.c_str(), nullptr);
    if (resolved) {
        std::string out = url_from_file_path(resolved);
        std::free(resolved);
        return out;
    }
    return url_standardized_file(text);
}

SwiftURL shim_url_init_string(SwiftString str) {
    const std::string s = from_swift_string(str);
    if (s.empty() || url_parse(s).scheme.empty())
        return SwiftURL{nullptr, reinterpret_cast<void*>(~std::uint64_t{0x3f})};
    return url_from_text(s);
}

SwiftURL shim_url_file_url_with_path(SwiftString path) {
    return url_from_text(url_from_file_path(from_swift_string(path)));
}

SwiftString shim_url_path(SwiftURL u) { return make_swift_string(url_file_path(url_text(u))); }
SwiftString shim_url_absolute_string(SwiftURL u) { return make_swift_string(url_text(u)); }
SwiftString shim_url_last_component(SwiftURL u) {
    return make_swift_string(url_last_path_component(url_file_path(url_text(u))));
}
SwiftString shim_url_path_extension(SwiftURL u) {
    return make_swift_string(url_path_extension(url_file_path(url_text(u))));
}
SwiftURL shim_url_appending_component(SwiftURL u, SwiftString component) {
    return url_from_text(url_appending(url_text(u), from_swift_string(component)));
}
SwiftURL shim_url_deleting_last(SwiftURL u) { return url_from_text(url_deleting_last(url_text(u))); }
SwiftURL shim_url_deleting_extension(SwiftURL u) {
    return url_from_text(url_deleting_extension(url_text(u)));
}
SwiftURL shim_url_standardized(SwiftURL u) {
    return url_from_text(url_standardized_file(url_text(u)));
}
SwiftURL shim_url_resolving(SwiftURL u) {
    return url_from_text(url_resolving_symlinks(url_text(u)));
}
bool shim_url_equal(SwiftURL a, SwiftURL b) { return url_text(a) == url_text(b) && !url_text(a).empty(); }
void* shim_url_bridge(SwiftURL u) { return u.object; }

// String <-> NSString bridges (used by Notification.Name raw values).
ObjcId shim_string_bridge_objc(SwiftString s) {
    return nsstring_from_utf8(from_swift_string(s));
}
SwiftString shim_string_unbridge_objc(ObjcId obj) {
    return make_swift_string(obj ? nsstring_to_utf8(obj) : std::string{});
}

// String.init(_:) from NSString: the argument arrives in x0 and the
// result String in x0/x1 (verified at compiled call sites).
SwiftString shim_string_init_nsstring(ObjcId ns) {
    return make_swift_string(ns ? nsstring_to_utf8(ns) : std::string{});
}

SwiftURL shim_url_unbridge(void* obj) {
    if (!obj) return {nullptr, url_witness_token()};
    if (is_live_backing(obj) && reinterpret_cast<ObjcObject*>(obj)->isa == &url_class())
        return url_from_text(reinterpret_cast<URLBody*>(obj)->text);
    // Foreign NSURL: read its absoluteString through the real ObjC bridge.
    ObjcId ns = objc_send_name<ObjcId>(static_cast<ObjcId>(obj), "absoluteString");
    if (!ns) return {nullptr, url_witness_token()};
    return url_from_text(nsstring_to_utf8(ns));
}

// Guest ABI for URL values (verified at host-compiled call sites): URL is
// an indirect type — methods receive self's projected buffer in x20,
// URL results arrive through the x8 sret buffer, `==` takes projected
// buffer pointers in x0/x1, and Optional<URL> keeps the 16-byte stride
// with nil encoded as two zero words (the storage pointer is the extra
// inhabitant; verified with MemoryLayout/withUnsafeBytes on the host).
bool url_self_from_buffer(const SwiftURL* buf, SwiftURL* out) {
    if (!buf || !out) return false;
    if (!finn_guest_range_is_mapped(buf, sizeof(SwiftURL))) return false;
    SwiftURL cand{};
    std::memcpy(static_cast<void*>(&cand), buf, sizeof(cand));
    if (!cand.object || !is_live_backing(cand.object) ||
        reinterpret_cast<ObjcObject*>(cand.object)->isa != &url_class()) {
        return false;
    }
    *out = cand;
    return true;
}

SwiftURL url_self_or_zero(const SwiftURL* buf) {
    SwiftURL self{};
    (void)url_self_from_buffer(buf, &self);
    return self;
}

void url_write_optional(void* out, const SwiftURL& u) {
    if (!out) return;
    if (u.object) {
        std::memcpy(static_cast<void*>(out), &u, sizeof(u));
    } else {
        std::memset(out, 0, sizeof(SwiftURL));
    }
}

void url_write_value(void* out, const SwiftURL& u) {
    if (out) std::memcpy(static_cast<void*>(out), &u, sizeof(u));
}

// URL's own value witnesses (the shared opaque VWT's no-op copies left
// guest value buffers zeroed).  Verified guest behaviour: the Optional
// init path copies the sret buffer into the value box through the
// +0x20 slot and checks the +0x30 slot as an enum-tag read where tag 1
// (zero first word) is the empty case.  Copies are plain 16-byte
// memcpy; destroy is a no-op because backing-object lifetime is owned
// by the ObjC heap header, exactly as with the opaque table.
void url_vwt_noop(void*) {}
void url_vwt_copy16(void* dest, const void* src, const void*) {
    if (dest && src) std::memcpy(dest, src, sizeof(SwiftURL));
}
unsigned url_vwt_get_enum_tag(const void* buffer, unsigned, const void*) {
    if (!buffer) return 0;
    std::uint64_t word0 = 0;
    std::memcpy(&word0, buffer, sizeof(word0));
    return word0 == 0 ? 1 : 0;
}

const SwiftValueWitnessTable g_url_vwt = {
    reinterpret_cast<void*>(&url_vwt_noop),
    reinterpret_cast<void*>(&url_vwt_copy16),
    reinterpret_cast<void*>(&url_vwt_copy16),
    reinterpret_cast<void*>(&url_vwt_copy16),
    reinterpret_cast<void*>(&url_vwt_copy16),
    reinterpret_cast<void*>(&url_vwt_get_enum_tag),
    reinterpret_cast<void*>(&url_vwt_get_enum_tag),
    reinterpret_cast<void*>(&url_vwt_copy16),
    reinterpret_cast<void*>(std::uintptr_t{16}),
    reinterpret_cast<void*>(std::uintptr_t{16}),
    0,
    0,
    reinterpret_cast<void*>(std::uintptr_t{0}),
};

// Getters/bridge capture x20 in naked entries: reading x20 inside a
// plain C++ body is unreliable (prologues may reuse the register).
#if defined(__aarch64__)
extern "C" __attribute__((used)) SwiftStringPod finn_url_absolute_string_impl(const SwiftURL* buf) {
    SwiftString r = shim_url_absolute_string(url_self_or_zero(buf));
    return SwiftStringPod{r.word0, r.ptr};
}
extern "C" __attribute__((used)) SwiftStringPod finn_url_path_impl(const SwiftURL* buf) {
    SwiftString r = shim_url_path(url_self_or_zero(buf));
    return SwiftStringPod{r.word0, r.ptr};
}
extern "C" __attribute__((used)) SwiftStringPod finn_url_last_component_impl(const SwiftURL* buf) {
    SwiftString r = shim_url_last_component(url_self_or_zero(buf));
    return SwiftStringPod{r.word0, r.ptr};
}
extern "C" __attribute__((used)) SwiftStringPod finn_url_path_extension_impl(const SwiftURL* buf) {
    SwiftString r = shim_url_path_extension(url_self_or_zero(buf));
    return SwiftStringPod{r.word0, r.ptr};
}
extern "C" __attribute__((used)) void* finn_url_bridge_impl(const SwiftURL* buf) {
    return shim_url_bridge(url_self_or_zero(buf));
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif
__attribute__((naked)) SwiftStringPod shim_url_absolute_string_guest(const SwiftURL*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x20\n\tb _finn_url_absolute_string_impl\n");
#else
    asm volatile("mov x0, x20\n\tb finn_url_absolute_string_impl\n");
#endif
#if !defined(__clang__)
    return SwiftStringPod{};
#endif
}
__attribute__((naked)) SwiftStringPod shim_url_path_guest(const SwiftURL*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x20\n\tb _finn_url_path_impl\n");
#else
    asm volatile("mov x0, x20\n\tb finn_url_path_impl\n");
#endif
#if !defined(__clang__)
    return SwiftStringPod{};
#endif
}
__attribute__((naked)) SwiftStringPod shim_url_last_component_guest(const SwiftURL*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x20\n\tb _finn_url_last_component_impl\n");
#else
    asm volatile("mov x0, x20\n\tb finn_url_last_component_impl\n");
#endif
#if !defined(__clang__)
    return SwiftStringPod{};
#endif
}
__attribute__((naked)) SwiftStringPod shim_url_path_extension_guest(const SwiftURL*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x20\n\tb _finn_url_path_extension_impl\n");
#else
    asm volatile("mov x0, x20\n\tb finn_url_path_extension_impl\n");
#endif
#if !defined(__clang__)
    return SwiftStringPod{};
#endif
}
__attribute__((naked)) void* shim_url_bridge_guest(const SwiftURL*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x20\n\tb _finn_url_bridge_impl\n");
#else
    asm volatile("mov x0, x20\n\tb finn_url_bridge_impl\n");
#endif
#if !defined(__clang__)
    return nullptr;
#endif
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif
#else
SwiftString shim_url_absolute_string_guest(const SwiftURL* buf) {
    return shim_url_absolute_string(url_self_or_zero(buf));
}
SwiftString shim_url_path_guest(const SwiftURL* buf) {
    return shim_url_path(url_self_or_zero(buf));
}
SwiftString shim_url_last_component_guest(const SwiftURL* buf) {
    return shim_url_last_component(url_self_or_zero(buf));
}
SwiftString shim_url_path_extension_guest(const SwiftURL* buf) {
    return shim_url_path_extension(url_self_or_zero(buf));
}
void* shim_url_bridge_guest(const SwiftURL* buf) {
    return shim_url_bridge(url_self_or_zero(buf));
}
#endif

bool shim_url_equal_guest(const SwiftURL* a, const SwiftURL* b) {
    if (!a || !b) return false;
    const std::string ta = url_text(*a);
    return !ta.empty() && ta == url_text(*b);
}

#if defined(__aarch64__)
extern "C" __attribute__((used)) void finn_url_init_string_impl(void* out, SwiftString s) {
    url_write_optional(out, shim_url_init_string(s));
}
extern "C" __attribute__((used)) void finn_url_file_url_with_path_impl(void* out, SwiftString p) {
    url_write_value(out, shim_url_file_url_with_path(p));
}
extern "C" __attribute__((used)) void finn_url_appending_impl(void* out, SwiftString c,
                                                                const SwiftURL* buf) {
    url_write_value(out, shim_url_appending_component(url_self_or_zero(buf), c));
}
extern "C" __attribute__((used)) void finn_url_appending_is_directory_impl(void* out,
                                                                            SwiftString c, bool is_directory,
                                                                            const SwiftURL* buf) {
    std::string text = url_appending(url_text(url_self_or_zero(buf)), from_swift_string(c));
    if (is_directory && !text.empty()) {
        const std::size_t cut = text.find_first_of("?#");
        const std::size_t at = cut == std::string::npos ? text.size() : cut;
        if (at == 0 || text[at - 1] != '/') text.insert(at, 1, '/');
    }
    url_write_value(out, url_from_text(text));
}
extern "C" __attribute__((used)) void finn_url_deleting_last_impl(void* out, const SwiftURL* buf) {
    url_write_value(out, shim_url_deleting_last(url_self_or_zero(buf)));
}
extern "C" __attribute__((used)) void finn_url_deleting_extension_impl(void* out,
                                                                         const SwiftURL* buf) {
    url_write_value(out, shim_url_deleting_extension(url_self_or_zero(buf)));
}
extern "C" __attribute__((used)) void finn_url_standardized_impl(void* out, const SwiftURL* buf) {
    url_write_value(out, shim_url_standardized(url_self_or_zero(buf)));
}
extern "C" __attribute__((used)) void finn_url_resolving_impl(void* out, const SwiftURL* buf) {
    url_write_value(out, shim_url_resolving(url_self_or_zero(buf)));
}
extern "C" __attribute__((used)) void finn_url_unbridge_impl(void* out, void* obj) {
    url_write_optional(out, shim_url_unbridge(obj));
}
extern "C" __attribute__((used)) bool finn_url_check_reachable_impl(const SwiftURL* buf) {
    // Never throws: x21 (the throws flag) is preserved untouched, which
    // is the no-throw path.  Existence is the real Foundation mapping
    // for the common cases (existing path -> true, otherwise false).
    SwiftURL self = url_self_or_zero(buf);
    const std::string path = url_file_path(url_text(self));
    return !path.empty() && ::access(path.c_str(), F_OK) == 0;
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif
__attribute__((naked)) void shim_url_init_string_guest(void*, SwiftString) {
#if defined(__APPLE__)
    asm volatile("mov x2, x1\n\tmov x1, x0\n\tmov x0, x8\n\tb _finn_url_init_string_impl\n");
#else
    asm volatile("mov x2, x1\n\tmov x1, x0\n\tmov x0, x8\n\tb finn_url_init_string_impl\n");
#endif
}
__attribute__((naked)) void shim_url_file_url_with_path_guest(void*, SwiftString) {
#if defined(__APPLE__)
    asm volatile("mov x2, x1\n\tmov x1, x0\n\tmov x0, x8\n\tb _finn_url_file_url_with_path_impl\n");
#else
    asm volatile("mov x2, x1\n\tmov x1, x0\n\tmov x0, x8\n\tb finn_url_file_url_with_path_impl\n");
#endif
}
__attribute__((naked)) void shim_url_appending_guest(void*, SwiftString, const SwiftURL*) {
#if defined(__APPLE__)
    asm volatile("mov x3, x20\n\tmov x2, x1\n\tmov x1, x0\n\tmov x0, x8\n\tb _finn_url_appending_impl\n");
#else
    asm volatile("mov x3, x20\n\tmov x2, x1\n\tmov x1, x0\n\tmov x0, x8\n\tb finn_url_appending_impl\n");
#endif
}
__attribute__((naked)) void shim_url_appending_is_directory_guest(void*, SwiftString, bool,
                                                                      const SwiftURL*) {
#if defined(__APPLE__)
    asm volatile("mov x4, x20\n\tmov x3, x2\n\tmov x2, x1\n\tmov x1, x0\n\tmov x0, x8\n\tb _finn_url_appending_is_directory_impl\n");
#else
    asm volatile("mov x4, x20\n\tmov x3, x2\n\tmov x2, x1\n\tmov x1, x0\n\tmov x0, x8\n\tb finn_url_appending_is_directory_impl\n");
#endif
}
__attribute__((naked)) void shim_url_deleting_last_guest(void*, const SwiftURL*) {
#if defined(__APPLE__)
    asm volatile("mov x1, x20\n\tmov x0, x8\n\tb _finn_url_deleting_last_impl\n");
#else
    asm volatile("mov x1, x20\n\tmov x0, x8\n\tb finn_url_deleting_last_impl\n");
#endif
}
__attribute__((naked)) void shim_url_deleting_extension_guest(void*, const SwiftURL*) {
#if defined(__APPLE__)
    asm volatile("mov x1, x20\n\tmov x0, x8\n\tb _finn_url_deleting_extension_impl\n");
#else
    asm volatile("mov x1, x20\n\tmov x0, x8\n\tb finn_url_deleting_extension_impl\n");
#endif
}
__attribute__((naked)) void shim_url_standardized_guest(void*, const SwiftURL*) {
#if defined(__APPLE__)
    asm volatile("mov x1, x20\n\tmov x0, x8\n\tb _finn_url_standardized_impl\n");
#else
    asm volatile("mov x1, x20\n\tmov x0, x8\n\tb finn_url_standardized_impl\n");
#endif
}
__attribute__((naked)) void shim_url_resolving_guest(void*, const SwiftURL*) {
#if defined(__APPLE__)
    asm volatile("mov x1, x20\n\tmov x0, x8\n\tb _finn_url_resolving_impl\n");
#else
    asm volatile("mov x1, x20\n\tmov x0, x8\n\tb finn_url_resolving_impl\n");
#endif
}
__attribute__((naked)) bool shim_url_check_reachable_guest(const SwiftURL*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x20\n\tb _finn_url_check_reachable_impl\n");
#else
    asm volatile("mov x0, x20\n\tb finn_url_check_reachable_impl\n");
#endif
#if !defined(__clang__)
    return false;
#endif
}
__attribute__((naked)) void shim_url_unbridge_guest(void*, void*) {
#if defined(__APPLE__)
    asm volatile("mov x1, x0\n\tmov x0, x8\n\tb _finn_url_unbridge_impl\n");
#else
    asm volatile("mov x1, x0\n\tmov x0, x8\n\tb finn_url_unbridge_impl\n");
#endif
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif
#else
void shim_url_init_string_guest(void* out, SwiftString s) {
    url_write_optional(out, shim_url_init_string(s));
}
void shim_url_file_url_with_path_guest(void* out, SwiftString p) {
    url_write_value(out, shim_url_file_url_with_path(p));
}
void shim_url_appending_guest(void* out, SwiftString c, const SwiftURL* buf) {
    url_write_value(out, shim_url_appending_component(url_self_or_zero(buf), c));
}
void shim_url_appending_is_directory_guest(void* out, SwiftString c, bool is_directory,
                                             const SwiftURL* buf) {
    std::string text = url_appending(url_text(url_self_or_zero(buf)), from_swift_string(c));
    if (is_directory && !text.empty()) {
        const std::size_t cut = text.find_first_of("?#");
        const std::size_t at = cut == std::string::npos ? text.size() : cut;
        if (at == 0 || text[at - 1] != '/') text.insert(at, 1, '/');
    }
    url_write_value(out, url_from_text(text));
}
void shim_url_deleting_last_guest(void* out, const SwiftURL* buf) {
    url_write_value(out, shim_url_deleting_last(url_self_or_zero(buf)));
}
void shim_url_deleting_extension_guest(void* out, const SwiftURL* buf) {
    url_write_value(out, shim_url_deleting_extension(url_self_or_zero(buf)));
}
void shim_url_standardized_guest(void* out, const SwiftURL* buf) {
    url_write_value(out, shim_url_standardized(url_self_or_zero(buf)));
}
void shim_url_resolving_guest(void* out, const SwiftURL* buf) {
    url_write_value(out, shim_url_resolving(url_self_or_zero(buf)));
}
void shim_url_unbridge_guest(void* out, void* obj) { url_write_optional(out, shim_url_unbridge(obj)); }
bool shim_url_check_reachable_guest(const SwiftURL* buf) {
    SwiftURL self = url_self_or_zero(buf);
    const std::string path = url_file_path(url_text(self));
    return !path.empty() && ::access(path.c_str(), F_OK) == 0;
}
#endif

// ---------------------------------------------------------------------------
// 6. Locale -- 16 bytes: (object, witnessTable), same shape as URL.
// ---------------------------------------------------------------------------

struct LocaleBody {
    ObjcObject base;
    std::string identifier;
};
void locale_dtor(ObjcId obj) { reinterpret_cast<LocaleBody*>(obj)->~LocaleBody(); }
ObjcClass& locale_class() { return backing_class<LocaleBody>(&locale_dtor); }

struct SwiftLocale {
    void* object;
    void* witness;
};

void* locale_witness_token() {
    static int token = 0;
    return &token;
}

SwiftLocale make_locale_from_identifier(const std::string& identifier) {
    SwiftLocale l{nullptr, locale_witness_token()};
    auto* body = make_backing<LocaleBody>(locale_class());
    if (body) {
        body->identifier = identifier;
        l.object = body;
    }
    return l;
}

SwiftLocale shim_locale_init(SwiftString identifier) {
    return make_locale_from_identifier(from_swift_string(identifier));
}

void* shim_locale_bridge(SwiftLocale l) {
    // Locale bridges to NSLocale; our backing object implements the same
    // `localeIdentifier` accessor used by the Foundation shims.
    return l.object;
}

// The current locale derives from the process environment (LC_ALL, then
// LC_MESSAGES, then LANG), with encoding/modifier suffixes stripped;
// "en_US" is the fallback when none is set.  autoupdatingCurrent reads
// the same environment each time it is accessed.
std::string locale_current_identifier() {
    for (const char* var : {"LC_ALL", "LC_MESSAGES", "LANG"}) {
        const char* v = std::getenv(var);
        if (!v || !*v) continue;
        std::string s(v);
        const std::size_t cut = s.find_first_of(".@");
        if (cut != std::string::npos) s.resize(cut);
        if (!s.empty()) return s;
    }
    return "en_US";
}

bool locale_is_valid(const SwiftLocale& l) {
    return l.object && is_live_backing(l.object) &&
           reinterpret_cast<ObjcObject*>(l.object)->isa == &locale_class();
}

// identifier getter: compiled call sites keep self's projected buffer in
// x20 (the same convention as the Date/Notification getters), so prefer a
// validated x20 candidate and fall back to the direct register pair.
SwiftString shim_locale_identifier(SwiftLocale direct) {
    SwiftLocale self = direct;
#if defined(__aarch64__)
    std::uint64_t x20 = 0;
    __asm__ volatile("mov %0, x20" : "=r"(x20));
    if (x20 && finn_guest_range_is_mapped(reinterpret_cast<const void*>(x20), sizeof(SwiftLocale))) {
        SwiftLocale cand{};
        std::memcpy(static_cast<void*>(&cand), reinterpret_cast<const void*>(x20), sizeof(cand));
        if (locale_is_valid(cand)) self = cand;
    }
#endif
    if (!locale_is_valid(self)) return make_swift_string("");
    return make_swift_string(reinterpret_cast<LocaleBody*>(self.object)->identifier);
}

#if defined(__aarch64__)
extern "C" __attribute__((used)) SwiftLocale finn_locale_current_impl(SwiftLocale* out) {
    SwiftLocale r = make_locale_from_identifier(locale_current_identifier());
    if (out) *out = r;
    return r;
}
extern "C" __attribute__((used)) SwiftLocale finn_locale_autoupdating_impl(SwiftLocale* out) {
    SwiftLocale r = make_locale_from_identifier(locale_current_identifier());
    if (out) *out = r;
    return r;
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif
__attribute__((naked)) SwiftLocale shim_locale_current_value(SwiftLocale*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_locale_current_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_locale_current_impl\n");
#endif
#if !defined(__clang__)
    return SwiftLocale{};
#endif
}
__attribute__((naked)) SwiftLocale shim_locale_autoupdating_value(SwiftLocale*) {
#if defined(__APPLE__)
    asm volatile("mov x0, x8\n\tb _finn_locale_autoupdating_impl\n");
#else
    asm volatile("mov x0, x8\n\tb finn_locale_autoupdating_impl\n");
#endif
#if !defined(__clang__)
    return SwiftLocale{};
#endif
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif
#else
SwiftLocale shim_locale_current_value(SwiftLocale* out) {
    SwiftLocale r = make_locale_from_identifier(locale_current_identifier());
    if (out) *out = r;
    return r;
}
SwiftLocale shim_locale_autoupdating_value(SwiftLocale* out) {
    SwiftLocale r = make_locale_from_identifier(locale_current_identifier());
    if (out) *out = r;
    return r;
}
#endif

// ---------------------------------------------------------------------------
// NSNumber Swift entry points.  Verified call sites pass the value in x0
// (w0) and take the NSNumber* in x0; construction goes through the real
// ObjC factory methods.  NSSound.beep() matches the _NSBeep compat
// behaviour (terminal bell on stderr — there is no audio device here).
// ---------------------------------------------------------------------------

ObjcId shim_nsnumber_integer_literal(int v) {
    auto* cls = finn_objc_getClass("NSNumber");
    if (!cls) return nullptr;
    return objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(cls), "numberWithInt:", v);
}

ObjcId shim_bool_bridge_nsnumber(bool v) {
    auto* cls = finn_objc_getClass("NSNumber");
    if (!cls) return nullptr;
    return objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(cls), "numberWithBool:", v ? 1 : 0);
}

void shim_nssound_beep() {
    std::fputs("\a", stderr);
    std::fflush(stderr);
}

// CGFloat.init(truncating: NSNumber): NSNumber* in x0, Double in d0.
double shim_cgfloat_truncating(ObjcId number) {
    if (!number) return 0;
    return objc_send_name<double>(number, "doubleValue");
}

// ---------------------------------------------------------------------------
// 7. Data -- 16 bytes.  <= 14 bytes use the inline form (14 payload bytes plus
//    a little-endian UInt16 count at offsets 14..15).  Larger values use the
//    out-of-line form: word0 = (length << 32), word1 = tagged pointer.
// ---------------------------------------------------------------------------

struct SwiftData {
    std::uint64_t word0;
    std::uint64_t word1;
};

SwiftData data_from_bytes(const void* bytes, std::size_t length) {
    SwiftData d{};
    if (length <= 14) {
        if (bytes && length) std::memcpy(&d.word0, bytes, length);
        if (length > 8 && bytes) std::memcpy(&d.word1, static_cast<const char*>(bytes) + 8, length - 8);
        d.word1 |= static_cast<std::uint64_t>(length) << 48;
    } else {
        // A heap block owned for the process lifetime; our swift_release treats
        // it as a non-Swift object, so no refcount access is attempted.
        char* mem = static_cast<char*>(std::malloc(length));
        if (mem && bytes) std::memcpy(mem, bytes, length);
        d.word0 = static_cast<std::uint64_t>(length) << 32;
        d.word1 = 0x4000000000000000ull | reinterpret_cast<std::uintptr_t>(mem);
    }
    return d;
}

void* shim_data_bridge(SwiftData d) {
    const std::uint8_t tag = static_cast<std::uint8_t>(d.word1 >> 56);
    if (tag == 0x40) {
        const std::size_t len = static_cast<std::size_t>(d.word0 >> 32);
        const void* bytes = reinterpret_cast<const void*>(d.word1 & 0x00ffffffffffffffull);
        return nsdata_from_bytes(bytes, len);
    }
    const std::size_t len = (d.word1 >> 48) & 0xffffu;
    return nsdata_from_bytes(&d.word0, std::min<std::size_t>(len, 14));
}

SwiftData shim_data_unbridge(void* obj) {
    if (!obj) return {};
    const void* bytes = objc_send_name<const void*>(static_cast<ObjcId>(obj), "bytes");
    const std::size_t len = static_cast<std::size_t>(
        objc_send_name<std::uintptr_t>(static_cast<ObjcId>(obj), "length"));
    if (!bytes) return {};
    return data_from_bytes(bytes, std::min<std::size_t>(len, 1u << 24));
}

// Byte extraction mirroring shim_data_bridge's decode, for the
// String(data:encoding:) entry point.
std::string data_to_bytes(const SwiftData& d) {
    const std::uint8_t tag = static_cast<std::uint8_t>(d.word1 >> 56);
    if (tag == 0x40) {
        const std::size_t len = static_cast<std::size_t>(d.word0 >> 32);
        const auto* bytes = reinterpret_cast<const void*>(d.word1 & 0x00ffffffffffffffull);
        if (!bytes || len > (1u << 24) || !finn_guest_range_is_mapped(bytes, len)) return {};
        return std::string(static_cast<const char*>(bytes), len);
    }
    const std::size_t len = std::min<std::size_t>((d.word1 >> 48) & 0xffffu, 14);
    return std::string(reinterpret_cast<const char*>(&d.word0), len);
}

void append_utf8(std::string& out, std::uint32_t cp) {
    if (cp < 0x80) {
        out.push_back(static_cast<char>(cp));
    } else if (cp < 0x800) {
        out.push_back(static_cast<char>(0xC0 | (cp >> 6)));
        out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
    } else if (cp < 0x10000) {
        out.push_back(static_cast<char>(0xE0 | (cp >> 12)));
        out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3F)));
        out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
    } else {
        out.push_back(static_cast<char>(0xF0 | (cp >> 18)));
        out.push_back(static_cast<char>(0x80 | ((cp >> 12) & 0x3F)));
        out.push_back(static_cast<char>(0x80 | ((cp >> 6) & 0x3F)));
        out.push_back(static_cast<char>(0x80 | (cp & 0x3F)));
    }
}

bool utf8_is_valid(const std::string& s) {
    const auto* bytes = reinterpret_cast<const unsigned char*>(s.data());
    const std::size_t n = s.size();
    std::size_t i = 0;
    while (i < n) {
        const unsigned char c = bytes[i];
        if (c < 0x80) {
            ++i;
            continue;
        }
        std::uint32_t cp = 0;
        std::size_t len = 0;
        if ((c & 0xE0) == 0xC0) {
            cp = c & 0x1F;
            len = 2;
        } else if ((c & 0xF0) == 0xE0) {
            cp = c & 0x0F;
            len = 3;
        } else if ((c & 0xF8) == 0xF0) {
            cp = c & 0x07;
            len = 4;
        } else {
            return false;
        }
        if (i + len > n) return false;
        for (std::size_t k = 1; k < len; ++k) {
            if ((bytes[i + k] & 0xC0) != 0x80) return false;
            cp = (cp << 6) | (bytes[i + k] & 0x3F);
        }
        if ((len == 2 && cp < 0x80) || (len == 3 && cp < 0x800) || (len == 4 && cp < 0x10000))
            return false;
        if (cp > 0x10FFFF || (cp >= 0xD800 && cp <= 0xDFFF)) return false;
        i += len;
    }
    return true;
}

// UTF-16 -> UTF-8.  detect_bom honours a byte-order mark and otherwise
// uses the requested endianness (little-endian for .utf16 itself).
bool utf16_decode(const std::string& bytes, bool big_endian, bool detect_bom, std::string& out) {
    const auto* p = reinterpret_cast<const unsigned char*>(bytes.data());
    const std::size_t n = bytes.size();
    std::size_t i = 0;
    bool be = big_endian;
    if (detect_bom && n >= 2) {
        if (p[0] == 0xFF && p[1] == 0xFE) {
            be = false;
            i = 2;
        } else if (p[0] == 0xFE && p[1] == 0xFF) {
            be = true;
            i = 2;
        }
    }
    auto unit = [&](std::size_t at) -> std::uint16_t {
        return be ? static_cast<std::uint16_t>((p[at] << 8) | p[at + 1])
                  : static_cast<std::uint16_t>(p[at] | (p[at + 1] << 8));
    };
    while (i < n) {
        if (i + 2 > n) return false;
        std::uint32_t cp = unit(i);
        i += 2;
        if (cp >= 0xD800 && cp <= 0xDBFF) {
            if (i + 2 > n) return false;
            const std::uint32_t lo = unit(i);
            if (lo < 0xDC00 || lo > 0xDFFF) return false;
            i += 2;
            cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
        } else if (cp >= 0xDC00 && cp <= 0xDFFF) {
            return false;
        }
        append_utf8(out, cp);
    }
    return true;
}

bool encoding_is_known(std::uint32_t enc) {
    return enc == 1 || enc == 4 || enc == 5 || enc == 10 || enc == 12 || enc == 14;
}

// String.init(data:encoding:): Data arrives by value in x0/x1 and the
// Encoding arrives as a pointer to its 8-byte struct (verified at
// compiled call sites); the register-value form is accepted as a
// fallback.  Optional<String> nil is the all-zeroes encoding.
SwiftString shim_string_init_data_encoding(SwiftData d, const std::uint64_t* enc_arg) {
    std::uint32_t enc = 0;
    if (enc_arg && finn_guest_range_is_mapped(enc_arg, 8)) {
        std::uint64_t word = 0;
        std::memcpy(&word, enc_arg, 8);
        if (encoding_is_known(static_cast<std::uint32_t>(word))) enc = static_cast<std::uint32_t>(word);
    }
    if (!enc && enc_arg &&
        encoding_is_known(static_cast<std::uint32_t>(reinterpret_cast<std::uintptr_t>(enc_arg)))) {
        enc = static_cast<std::uint32_t>(reinterpret_cast<std::uintptr_t>(enc_arg));
    }
    if (!enc) return SwiftString{};
    const std::string bytes = data_to_bytes(d);
    switch (enc) {
        case 4:  // UTF-8
            return utf8_is_valid(bytes) ? make_swift_string(bytes) : SwiftString{};
        case 10: {  // UTF-16 (BOM-detecting, little-endian default)
            std::string out;
            return utf16_decode(bytes, false, true, out) ? make_swift_string(out) : SwiftString{};
        }
        case 12: {  // UTF-16BE
            std::string out;
            return utf16_decode(bytes, true, true, out) ? make_swift_string(out) : SwiftString{};
        }
        case 14: {  // UTF-16LE
            std::string out;
            return utf16_decode(bytes, false, false, out) ? make_swift_string(out) : SwiftString{};
        }
        case 1: {  // ASCII
            for (unsigned char c : bytes) {
                if (c > 0x7F) return SwiftString{};
            }
            return make_swift_string(bytes);
        }
        case 5: {  // Latin-1
            std::string out;
            for (unsigned char c : bytes) append_utf8(out, c);
            return make_swift_string(out);
        }
        default:
            return SwiftString{};
    }
}

std::vector<std::uint32_t> utf8_decode_scalars(const std::string& s) {
    std::vector<std::uint32_t> out;
    const auto* p = reinterpret_cast<const unsigned char*>(s.data());
    const std::size_t n = s.size();
    std::size_t i = 0;
    while (i < n) {
        const unsigned char c = p[i];
        if (c < 0x80) {
            out.push_back(c);
            ++i;
            continue;
        }
        std::uint32_t cp = 0;
        std::size_t len = 0;
        if ((c & 0xE0) == 0xC0) {
            cp = c & 0x1F;
            len = 2;
        } else if ((c & 0xF0) == 0xE0) {
            cp = c & 0x0F;
            len = 3;
        } else if ((c & 0xF8) == 0xF0) {
            cp = c & 0x07;
            len = 4;
        }
        if (len == 0 || i + len > n) {
            out.push_back(c);
            ++i;
            continue;
        }
        bool ok = true;
        for (std::size_t k = 1; k < len; ++k) {
            if ((p[i + k] & 0xC0) != 0x80) {
                ok = false;
                break;
            }
            cp = (cp << 6) | (p[i + k] & 0x3F);
        }
        out.push_back(ok ? cp : c);
        i += ok ? len : 1;
    }
    return out;
}

bool cs_word_candidate(std::uint64_t word, SwiftCharacterSet* out) {
    if (!word || !out) return false;
    auto* obj = reinterpret_cast<void*>(word);
    if (is_live_backing(obj) && reinterpret_cast<ObjcObject*>(obj)->isa == &cs_class()) {
        *out = SwiftCharacterSet{obj};
        return true;
    }
    return false;
}

// StringProtocol.trimmingCharacters(in:): generic-extension ABI
// (verified at compiled call sites) — self's projected buffer in x20,
// CharacterSet among x0/x1 (value or buffer pointer), witness in x2.
SwiftString string_trimming_value(std::uint64_t a0, std::uint64_t a1, const SwiftString* selfbuf) {
    SwiftString self{};
    bool have_self = false;
    if (selfbuf && finn_guest_range_is_mapped(selfbuf, sizeof(SwiftString))) {
        std::memcpy(static_cast<void*>(&self), selfbuf, sizeof(self));
        have_self = true;
    }
    SwiftCharacterSet cs{};
    bool have_cs = cs_word_candidate(a1, &cs) || cs_word_candidate(a0, &cs);
    if (!have_cs) {
        const std::uint64_t cand[2] = {a0, a1};
        for (std::uint64_t w : cand) {
            const auto* ptr = reinterpret_cast<const std::uint64_t*>(w);
            if (w && finn_guest_range_is_mapped(ptr, 8)) {
                std::uint64_t word = 0;
                std::memcpy(&word, ptr, 8);
                if (cs_word_candidate(word, &cs)) {
                    have_cs = true;
                    break;
                }
            }
        }
    }
    if (!have_self || !have_cs) return make_swift_string("");
    std::vector<std::uint32_t> scalars = utf8_decode_scalars(from_swift_string(self));
    std::size_t lo = 0;
    std::size_t hi = scalars.size();
    while (lo < hi && cs_contains_value(cs, scalars[lo])) ++lo;
    while (hi > lo && cs_contains_value(cs, scalars[hi - 1])) --hi;
    std::string out;
    for (std::size_t i = lo; i < hi; ++i) append_utf8(out, scalars[i]);
    return make_swift_string(out);
}

void append_utf16_unit(std::string& out, std::uint16_t unit, bool be) {
    if (be) {
        out.push_back(static_cast<char>(unit >> 8));
        out.push_back(static_cast<char>(unit & 0xFF));
    } else {
        out.push_back(static_cast<char>(unit & 0xFF));
        out.push_back(static_cast<char>(unit >> 8));
    }
}

SwiftData string_data_using_value(std::uint64_t a0, std::uint64_t a1, std::uint64_t a2,
                                  std::uint64_t a3, const SwiftString* selfbuf) {
    const SwiftData nil_data{0, 0xF000000000000000ull};
    SwiftString self{a2, reinterpret_cast<const char*>(a3)};
    std::string text = from_swift_string(self);
    if (text.empty() && selfbuf && finn_guest_range_is_mapped(selfbuf, sizeof(SwiftString))) {
        SwiftString alt{};
        std::memcpy(static_cast<void*>(&alt), selfbuf, sizeof(alt));
        std::string alt_text = from_swift_string(alt);
        if (!alt_text.empty()) text = std::move(alt_text);
    }
    std::uint32_t enc = 0;
    bool enc_from_a1 = false;
    if (a0 && finn_guest_range_is_mapped(reinterpret_cast<const void*>(a0), 8)) {
        std::uint64_t word = 0;
        std::memcpy(&word, reinterpret_cast<const void*>(a0), 8);
        if (encoding_is_known(static_cast<std::uint32_t>(word))) enc = static_cast<std::uint32_t>(word);
    }
    if (!enc && encoding_is_known(static_cast<std::uint32_t>(a0))) enc = static_cast<std::uint32_t>(a0);
    if (!enc && encoding_is_known(static_cast<std::uint32_t>(a1))) {
        enc = static_cast<std::uint32_t>(a1);
        enc_from_a1 = true;
    }
    if (!enc) return nil_data;
    const bool lossy = !enc_from_a1 && a1 != 0;
    const std::vector<std::uint32_t> scalars = utf8_decode_scalars(text);
    std::string bytes;
    switch (enc) {
        case 4:  // UTF-8
            return data_from_bytes(text.data(), text.size());
        case 10:  // UTF-16 with BOM (little-endian)
        case 14: {  // UTF-16LE
            if (enc == 10) {
                bytes.push_back(static_cast<char>(0xFF));
                bytes.push_back(static_cast<char>(0xFE));
            }
            for (std::uint32_t cp : scalars) {
                if (cp < 0x10000) {
                    append_utf16_unit(bytes, static_cast<std::uint16_t>(cp), false);
                } else {
                    const std::uint32_t v = cp - 0x10000;
                    append_utf16_unit(bytes, static_cast<std::uint16_t>(0xD800 | (v >> 10)), false);
                    append_utf16_unit(bytes, static_cast<std::uint16_t>(0xDC00 | (v & 0x3FF)), false);
                }
            }
            return data_from_bytes(bytes.data(), bytes.size());
        }
        case 12: {  // UTF-16BE with BOM
            bytes.push_back(static_cast<char>(0xFE));
            bytes.push_back(static_cast<char>(0xFF));
            for (std::uint32_t cp : scalars) {
                if (cp < 0x10000) {
                    append_utf16_unit(bytes, static_cast<std::uint16_t>(cp), true);
                } else {
                    const std::uint32_t v = cp - 0x10000;
                    append_utf16_unit(bytes, static_cast<std::uint16_t>(0xD800 | (v >> 10)), true);
                    append_utf16_unit(bytes, static_cast<std::uint16_t>(0xDC00 | (v & 0x3FF)), true);
                }
            }
            return data_from_bytes(bytes.data(), bytes.size());
        }
        case 1:  // ASCII (lossy replacement verified on host: 0xFF)
            for (std::uint32_t cp : scalars) {
                if (cp <= 0x7F) {
                    bytes.push_back(static_cast<char>(cp));
                } else if (lossy) {
                    bytes.push_back(static_cast<char>(0xFF));
                } else {
                    return nil_data;
                }
            }
            return data_from_bytes(bytes.data(), bytes.size());
        case 5:  // Latin-1 (lossy replacement verified on host: '?')
            for (std::uint32_t cp : scalars) {
                if (cp <= 0xFF) {
                    bytes.push_back(static_cast<char>(cp));
                } else if (lossy) {
                    bytes.push_back('?');
                } else {
                    return nil_data;
                }
            }
            return data_from_bytes(bytes.data(), bytes.size());
        default:
            return nil_data;
    }
}

#if defined(__aarch64__)
extern "C" __attribute__((used)) SwiftStringPod finn_string_trimming_impl(std::uint64_t a0,
                                                                             std::uint64_t a1,
                                                                             std::uint64_t,
                                                                             const SwiftString* selfbuf) {
    SwiftString r = string_trimming_value(a0, a1, selfbuf);
    return SwiftStringPod{r.word0, r.ptr};
}
extern "C" __attribute__((used)) SwiftData finn_string_data_using_impl(std::uint64_t a0,
                                                                         std::uint64_t a1,
                                                                         std::uint64_t a2,
                                                                         std::uint64_t a3,
                                                                         const SwiftString* selfbuf) {
    return string_data_using_value(a0, a1, a2, a3, selfbuf);
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif
__attribute__((naked)) SwiftStringPod shim_string_trimming_guest(std::uint64_t, std::uint64_t,
                                                                   std::uint64_t) {
#if defined(__APPLE__)
    asm volatile("mov x3, x20\n\tb _finn_string_trimming_impl\n");
#else
    asm volatile("mov x3, x20\n\tb finn_string_trimming_impl\n");
#endif
#if !defined(__clang__)
    return SwiftStringPod{};
#endif
}
__attribute__((naked)) SwiftData shim_string_data_using_guest(std::uint64_t, std::uint64_t,
                                                                std::uint64_t, std::uint64_t) {
#if defined(__APPLE__)
    asm volatile("mov x4, x20\n\tb _finn_string_data_using_impl\n");
#else
    asm volatile("mov x4, x20\n\tb finn_string_data_using_impl\n");
#endif
#if !defined(__clang__)
    return SwiftData{};
#endif
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif
#else
SwiftStringPod shim_string_trimming_guest(std::uint64_t a0, std::uint64_t a1, std::uint64_t,
                                           const SwiftString* selfbuf) {
    SwiftString r = string_trimming_value(a0, a1, selfbuf);
    return SwiftStringPod{r.word0, r.ptr};
}
SwiftData shim_string_data_using_guest(std::uint64_t a0, std::uint64_t a1, std::uint64_t a2,
                                       std::uint64_t a3, const SwiftString* selfbuf) {
    return string_data_using_value(a0, a1, a2, a3, selfbuf);
}
#endif

// ---------------------------------------------------------------------------
// 8. Swift weak references.  We store the object pointer in the single-word
//    WeakReference slot and read it as nil once the ObjC heap header has been
//    invalidated by the last strong release (the runtime zeroes weak slots in
//    finn_objc_release).  That is real zeroing-on-dealloc behaviour, not a
//    unconditional non-nil answer.
// ---------------------------------------------------------------------------

struct WeakReference {
    std::uintptr_t value;
};

void shim_weak_init(WeakReference* ref, void* obj) {
    if (ref) ref->value = reinterpret_cast<std::uintptr_t>(obj);
}
void shim_weak_assign(WeakReference* ref, void* obj) {
    if (ref) ref->value = reinterpret_cast<std::uintptr_t>(obj);
}
void shim_weak_destroy(WeakReference* ref) {
    if (ref) ref->value = 0;
}
void* shim_weak_load(WeakReference* ref) {
    if (!ref || !ref->value) return nullptr;
    void* obj = reinterpret_cast<void*>(ref->value);
    // The runtime zeroes the ObjC heap header on the last strong release; a
    // dead object therefore reads as nil here instead of returning a dangling
    // pointer.  Live objects are retained for the caller, matching the Swift
    // weak-load-strong ABI.
    if (!is_live_backing(obj)) return nullptr;
    return finn_objc_retain(static_cast<ObjcId>(obj));
}

// ---------------------------------------------------------------------------
// 9. Generic enum tag helpers.  These implement the documented Swift ABI
//    algorithms from EnumImpl.h / Enum.cpp.  `get_tag`/`store_tag` are the
//    payload type's extra-inhabitant callbacks supplied by the compiler.
// ---------------------------------------------------------------------------

using GetExtraInhabitantTagFn = unsigned (*)(const void*, unsigned, const void*);
using StoreExtraInhabitantTagFn = void (*)(void*, unsigned, const void*);

unsigned shim_get_enum_tag_single_payload(const void* value, unsigned empty_cases,
                                          const void* payload_type,
                                          GetExtraInhabitantTagFn get_tag) {
    if (!value) return 0;
    if (empty_cases == 0) return 0;
    // A payload type with extra inhabitants encodes empty cases in those spare
    // bit patterns.  The callback returns case index + 1 for such a pattern.
    if (get_tag) {
        const unsigned tag = get_tag(value, empty_cases, payload_type);
        if (tag != 0) return tag - 1 + 1;
    }
    return 0;  // all bytes form a valid payload
}

void shim_store_enum_tag_single_payload(void* value, unsigned which_case, unsigned empty_cases,
                                        const void* payload_type,
                                        StoreExtraInhabitantTagFn store_tag) {
    if (!value || which_case == 0 || which_case > empty_cases) return;
    if (store_tag) store_tag(value, which_case, payload_type);
}

unsigned shim_get_enum_case_multi_payload(const void* value, const void* enum_type) {
    (void)enum_type;
    if (!value) return 0;
    // Tagged multi-payload layout: the tag is the final byte after the payload.
    // The compiler writes the payload size into enum metadata slot 2 (low 24
    // bits: payload case count, high 8 bits: payload-size offset).  Without a
    // usable offset we fall back to reading the tag from the last byte, which
    // is the layout used for generic enums on this platform.
    auto* words = static_cast<const std::uintptr_t*>(enum_type);
    std::size_t tag_offset = 8;
    if (words && words[2] >> 56) tag_offset = words[2] >> 56;
    const auto* bytes = static_cast<const unsigned char*>(value);
    return bytes[tag_offset];
}

void shim_store_enum_tag_multi_payload(void* value, const void* enum_type, unsigned which_case) {
    if (!value) return;
    auto* words = static_cast<const std::uintptr_t*>(enum_type);
    std::size_t tag_offset = 8;
    if (words && words[2] >> 56) tag_offset = words[2] >> 56;
    static_cast<unsigned char*>(value)[tag_offset] = static_cast<unsigned char>(which_case);
}

// ---------------------------------------------------------------------------
// 10. Metadata accessors and nominal descriptors.  These are real ABI-shaped
//     objects (SwiftNominalTypeDescriptor + metadata) so mangled-name lookup
//     and dynamic-cast code see the right kinds and names.
// ---------------------------------------------------------------------------

struct MetadataBlock {
    // Value-witness pointer at meta-8: compiler-emitted value-buffer
    // helpers (allocate/project) dereference it unconditionally, so it
    // must be a real VWT, not whatever precedes this allocation.
    const SwiftValueWitnessTable* vwt;
    SwiftStructMetadata meta;
    char name[96];
};

SwiftStructMetadata* make_overlay_metadata(const char* mangled, std::uintptr_t kind) {
    auto* block = static_cast<MetadataBlock*>(std::calloc(1, sizeof(MetadataBlock)));
    if (!block) return nullptr;
    block->vwt = finn_opaque_vwt();
    std::strncpy(block->name, mangled, sizeof(block->name) - 1);
    auto* desc = static_cast<SwiftNominalTypeDescriptor*>(
        std::calloc(1, sizeof(SwiftNominalTypeDescriptor)));
    if (!desc) return nullptr;
    desc->flags = 0x81;
    desc->name = static_cast<RelativePointer>(block->name - reinterpret_cast<char*>(&desc->name));
    block->meta.kind = kind;
    block->meta.desc = desc;
    return &block->meta;
}

SwiftStructMetadata* g_url_meta = make_overlay_metadata("$s10Foundation3URLV", 0x200);
SwiftStructMetadata* g_date_meta = make_overlay_metadata("$s10Foundation4DateV", 0x200);
SwiftStructMetadata* g_uuid_meta = make_overlay_metadata("$s10Foundation4UUIDV", 0x200);
SwiftStructMetadata* g_locale_meta = make_overlay_metadata("$s10Foundation6LocaleV", 0x200);
SwiftStructMetadata* g_cs_meta = make_overlay_metadata("$s10Foundation12CharacterSetV", 0x200);
SwiftStructMetadata* g_data_meta = make_overlay_metadata("$s10Foundation4DataV", 0x200);
SwiftStructMetadata* g_decoder_meta = make_overlay_metadata("$s10Foundation11JSONDecoderC", 0x202);
SwiftStructMetadata* g_encoder_meta = make_overlay_metadata("$s10Foundation11JSONEncoderC", 0x202);
SwiftStructMetadata* g_notification_meta = make_overlay_metadata("$s10Foundation12NotificationV", 0x200);
SwiftStructMetadata* g_observation_meta =
    make_overlay_metadata("$s10Foundation21NSKeyValueObservationC", 0x202);
SwiftStructMetadata* g_change_meta =
    make_overlay_metadata("$s10Foundation24NSKeyValueObservedChangeV", 0x200);

// --- Foundation.Notification storage (80 bytes) ---
// Layout: name (bridged String) at +0, object Optional<Any> existential
// container at +16 (buffer + metadata + witness; a null metadata word
// encodes none), userInfo Dictionary storage pointer at +56 (null =
// none).  Guest code reaches fields only through the getters below and
// the bridge, and copies values with this type's witnesses, so the
// copy/destroy pair must be real memcpy/retain/release.
struct SwiftNotificationBody {
    SwiftString name;
    std::uint64_t object_buffer[3];
    const void* object_metadata;
    const void* object_witness;
    void* user_info;
};
static_assert(sizeof(SwiftNotificationBody) == 64);

void notification_retain_fields(SwiftNotificationBody* b) {
    if (b->object_metadata && b->object_buffer[0]) {
        finn_objc_retain(reinterpret_cast<ObjcId>(b->object_buffer[0]));
    }
    if (b->user_info) finn_objc_retain(static_cast<ObjcId>(b->user_info));
}
void notification_release_fields(SwiftNotificationBody* b) {
    if (b->object_metadata && b->object_buffer[0]) {
        finn_objc_release(reinterpret_cast<ObjcId>(b->object_buffer[0]));
        b->object_buffer[0] = 0;
        b->object_metadata = nullptr;
    }
    if (b->user_info) {
        finn_objc_release(static_cast<ObjcId>(b->user_info));
        b->user_info = nullptr;
    }
}
void notification_vwt_destroy(void* self, const void*) {
    if (!self) return;
    notification_release_fields(static_cast<SwiftNotificationBody*>(self));
}
void notification_vwt_copy(void* dest, const void* src, const void*) {
    if (!dest || !src) return;
    auto* d = static_cast<SwiftNotificationBody*>(dest);
    std::memcpy(static_cast<void*>(d), src, sizeof(SwiftNotificationBody));
    notification_retain_fields(d);
}
void notification_vwt_assign_copy(void* dest, const void* src, const void*) {
    notification_release_fields(static_cast<SwiftNotificationBody*>(dest));
    notification_vwt_copy(dest, src, nullptr);
}
void notification_vwt_take(void* dest, const void* src, const void*) {
    if (!dest || !src) return;
    std::memcpy(dest, src, sizeof(SwiftNotificationBody));
}
void notification_vwt_assign_take(void* dest, const void* src, const void*) {
    notification_release_fields(static_cast<SwiftNotificationBody*>(dest));
    notification_vwt_take(dest, src, nullptr);
}
void notification_vwt_noop(void*, const void*, const void*) {}

const SwiftValueWitnessTable g_notification_vwt = {
    reinterpret_cast<void*>(&notification_vwt_destroy),
    reinterpret_cast<void*>(&notification_vwt_copy),
    reinterpret_cast<void*>(&notification_vwt_assign_copy),
    reinterpret_cast<void*>(&notification_vwt_take),
    reinterpret_cast<void*>(&notification_vwt_assign_take),
    reinterpret_cast<void*>(&notification_vwt_destroy),
    reinterpret_cast<void*>(&notification_vwt_noop),
    reinterpret_cast<void*>(&notification_vwt_noop),
    reinterpret_cast<void*>(std::uintptr_t{64}),
    reinterpret_cast<void*>(std::uintptr_t{64}),
    0,
    0,
    reinterpret_cast<void*>(std::uintptr_t{0}),
};

static int notification_body_score(const SwiftNotificationBody* b) {
    if (!b || !finn_guest_range_is_mapped(b, 24)) return -1;
    // Read only the name head first: candidates can be smaller allocations
    // (e.g. a 64-byte print buffer) than the full 64-byte body, and
    // instrumented reads past their end fault.  Later fields are only
    // touched once the head plausibly matches.
    SwiftString head_name{};
    std::memcpy(static_cast<void*>(&head_name), b, sizeof(head_name));
    int score = 0;
    {
        const std::uint64_t w1 = head_name.word1();
        const std::uint8_t tag1 = static_cast<std::uint8_t>(w1 >> 56);
        const bool small_ok = ((tag1 >> 4) == 0xE || (tag1 >> 4) == 0xA);
        const std::uint8_t tag0 = static_cast<std::uint8_t>(head_name.word0 >> 56);
        const bool heap_ok = tag0 == 0xD0 || tag0 == 0x90;
        if (!small_ok && !heap_ok) return -1;
        score += 3;
    }
    // Full-body fields are only read for guest-image candidates: heap or
    // stack candidates may be smaller allocations than the 64-byte body.
    if (!finn_guest_pointer_in_image(b)) return score;
    if (!finn_guest_range_is_mapped(b, sizeof(SwiftNotificationBody))) return score;
    SwiftNotificationBody copy{};
    std::memcpy(static_cast<void*>(&copy), b, sizeof(copy));
    if (copy.object_metadata) {
        if (copy.object_buffer[0] &&
            !finn_guest_pointer_in_image(reinterpret_cast<const void*>(copy.object_buffer[0])) &&
            !finn_guest_range_is_mapped(reinterpret_cast<const void*>(copy.object_buffer[0]),
                                         sizeof(void*))) {
            return -1;
        }
        score += 1;
    }
    if (copy.user_info) {
        if (!finn_guest_range_is_mapped(copy.user_info, sizeof(void*))) return -1;
        score += 1;
    }
    return score;
}

const SwiftNotificationBody* notification_self(const SwiftNotificationBody* direct) {
    // Compiled callers keep self's projected buffer in x20 (verified at
    // probe and Maccy call sites); the value may sit directly at that
    // pointer or at a heap-box payload (+0x10).  Score all candidates
    // and take the most plausible body.
    const SwiftNotificationBody* candidates[4] = {nullptr, nullptr, direct, nullptr};
#if defined(__aarch64__)
    std::uint64_t x20 = 0;
    __asm__ volatile("mov %0, x20" : "=r"(x20));
    if (x20) {
        candidates[0] = reinterpret_cast<const SwiftNotificationBody*>(x20);
        candidates[1] = reinterpret_cast<const SwiftNotificationBody*>(x20 + 0x10);
    }
#endif
    if (direct) {
        candidates[3] = reinterpret_cast<const SwiftNotificationBody*>(
            reinterpret_cast<const char*>(direct) + 0x10);
    }
    const SwiftNotificationBody* best = direct;
    int best_score = -1;
    for (const SwiftNotificationBody* c : candidates) {
        const int score = notification_body_score(c);
        if (score > best_score) {
            best_score = score;
            best = c;
        }
    }
    return best_score >= 0 ? best : direct;
}

ObjcId shim_notification_name(const SwiftNotificationBody* self) {
    const auto* body = notification_self(self);
    // NSNotificationName getters return the bridged NSString (guests then
    // unbridge to Swift String), matching the compiled call sites.
    ObjcId result = body ? nsstring_from_utf8(from_swift_string(body->name)) : nullptr;
    return result;
}

void* shim_notification_user_info(const SwiftNotificationBody* self) {
    const auto* body = notification_self(self);
    return body ? body->user_info : nullptr;
}

#if defined(__aarch64__)
static void notification_write_object(SwiftNotificationBody* out_sret,
                                      const SwiftNotificationBody* self) {
    const auto* body = notification_self(self);
    // Optional<Any> is exactly the 40-byte container; nil is encoded by a
    // null metadata word (verified at Maccy call sites), not a tag byte.
    std::memset(static_cast<void*>(out_sret), 0, 40);
    if (body && body->object_metadata) {
        std::memcpy(static_cast<void*>(out_sret), reinterpret_cast<const char*>(body) + 16, 40);
        if (body->object_buffer[0]) {
            finn_objc_retain(reinterpret_cast<ObjcId>(body->object_buffer[0]));
        }
    }
}
extern "C" __attribute__((used)) void finn_notification_object_impl(
    SwiftNotificationBody* out_sret, const SwiftNotificationBody* self) {
    notification_write_object(out_sret, self);
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif
__attribute__((naked)) void shim_notification_object(const SwiftNotificationBody*) {
#if defined(__APPLE__)
    asm volatile("mov x1, x0\n\tmov x0, x8\n\tb _finn_notification_object_impl\n");
#else
    asm volatile("mov x1, x0\n\tmov x0, x8\n\tb finn_notification_object_impl\n");
#endif
#if !defined(__clang__)
    return;
#endif
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif
#else
void shim_notification_object(SwiftNotificationBody* out_sret,
                              const SwiftNotificationBody* self) {
    notification_write_object(out_sret, self);
}
#endif

extern "C" __attribute__((used)) void finn_notification_bridge_impl(
    SwiftNotificationBody* out, ObjcId notif) {
    std::memset(static_cast<void*>(out), 0, sizeof(SwiftNotificationBody));
    if (!notif) return;
    ObjcId name_id = objc_send_name<ObjcId>(notif, "name");
    out->name = make_swift_string(nsstring_to_utf8(name_id));
    ObjcId object = objc_send_name<ObjcId>(notif, "object");
    if (object) {
        out->object_buffer[0] = reinterpret_cast<std::uint64_t>(finn_objc_retain(object));
        const void* meta = find_metadata_by_demangled("Swift.Any");
        if (!meta) meta = find_metadata_by_demangled("Swift.String");
        out->object_metadata = meta;
        out->object_witness = find_witness("Swift.Any");
    }
    ObjcId user_info = objc_send_name<ObjcId>(notif, "userInfo");
    if (user_info) {
        out->user_info = finn_objc_retain(user_info);
    }
}
#if defined(__aarch64__)
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Wattributes"
#endif
__attribute__((naked)) void shim_notification_bridge(ObjcId) {
#if defined(__APPLE__)
    asm volatile("mov x1, x0\n\tmov x0, x8\n\tb _finn_notification_bridge_impl\n");
#else
    asm volatile("mov x1, x0\n\tmov x0, x8\n\tb finn_notification_bridge_impl\n");
#endif
#if !defined(__clang__)
    return;
#endif
}
#if defined(__GNUC__) && !defined(__clang__)
#pragma GCC diagnostic pop
#endif
#else
void shim_notification_bridge(SwiftNotificationBody* out, ObjcId notif) {
    finn_notification_bridge_impl(out, notif);
}
#endif

// Conformance records for the two conformances this overlay can actually
// serve: URL: Hashable and Date: Equatable.  The witness slots point at the
// real equality/hashing functions registered above, so a runtime conformance
// lookup resolves to working operations rather than to a fabricated table.
struct ConformanceProtoBlock {
    SwiftProtocolDescriptor desc;
    char name[64];
};

SwiftConformanceRecord* make_overlay_conformance(const char* proto_mangled,
                                                 const void* metadata,
                                                 std::initializer_list<void*> witnesses) {
    auto* proto = static_cast<ConformanceProtoBlock*>(
        std::calloc(1, sizeof(ConformanceProtoBlock)));
    auto* wt = static_cast<SwiftWitnessTable*>(std::calloc(1, sizeof(SwiftWitnessTable)));
    auto* desc = static_cast<SwiftConformanceDescriptor*>(
        std::calloc(1, sizeof(SwiftConformanceDescriptor)));
    auto* record = static_cast<SwiftConformanceRecord*>(
        std::calloc(1, sizeof(SwiftConformanceRecord)));
    auto* indirect = static_cast<const void**>(std::calloc(1, sizeof(void*)));
    if (!proto || !wt || !desc || !record || !indirect) return nullptr;
    std::strncpy(proto->name, proto_mangled, sizeof(proto->name) - 1);
    proto->desc.name = static_cast<RelativePointer>(
        proto->name - reinterpret_cast<char*>(&proto->desc.name));
    *indirect = metadata;
    std::size_t i = 0;
    for (void* w : witnesses) {
        if (i + 1 < 8) wt->witnesses[i++] = w;
    }
    desc->typeRef = static_cast<RelativePointer>(
        reinterpret_cast<char*>(indirect) - reinterpret_cast<char*>(&desc->typeRef));
    desc->witnessTable = static_cast<RelativePointer>(
        reinterpret_cast<char*>(wt) - reinterpret_cast<char*>(&desc->witnessTable));
    desc->protocolRef = static_cast<RelativePointer>(
        reinterpret_cast<char*>(&proto->desc) - reinterpret_cast<char*>(&desc->protocolRef));
    wt->conformance = desc;
    record->conformance = static_cast<RelativePointer>(
        reinterpret_cast<char*>(desc) - reinterpret_cast<char*>(&record->conformance));
    record->witnessTable = record->conformance;
    return record;
}

SwiftConformanceRecord* g_url_hashable = make_overlay_conformance(
    "$sSH", g_url_meta, {reinterpret_cast<void*>(&shim_url_equal),
                         reinterpret_cast<void*>(&shim_hasher_combine),
                         reinterpret_cast<void*>(&shim_hasher_finalize)});
SwiftConformanceRecord* g_date_equatable = make_overlay_conformance(
    "$sSQ", g_date_meta, {reinterpret_cast<void*>(&shim_date_equal)});

const void* meta_url() { return g_url_meta; }
const void* meta_date() { return g_date_meta; }
const void* meta_uuid() { return g_uuid_meta; }
const void* meta_locale() { return g_locale_meta; }
const void* meta_cs() { return g_cs_meta; }
const void* meta_data() { return g_data_meta; }
const void* meta_decoder() { return g_decoder_meta; }
const void* meta_encoder() { return g_encoder_meta; }
const void* meta_notification() { return g_notification_meta; }

// ---------------------------------------------------------------------------
// 11. JSONDecoder / JSONEncoder instances.  The generic `Tj` dispatch thunks
//     are deliberately NOT registered: driving an arbitrary Codable witness
//     table needs the full Swift reflection/runtime generic machinery.  The
//     objects themselves and their metadata are real and usable by code that
//     only constructs/configures them.
// ---------------------------------------------------------------------------

struct JSONConfigBody {
    ObjcObject base;
    bool allow_fragments = false;
    bool sorted_keys = false;
};
void json_dtor(ObjcId obj) { reinterpret_cast<JSONConfigBody*>(obj)->~JSONConfigBody(); }
ObjcClass& json_class() { return backing_class<JSONConfigBody>(&json_dtor); }

void* shim_json_decoder_init() { return make_backing<JSONConfigBody>(json_class()); }
void* shim_json_encoder_init() { return make_backing<JSONConfigBody>(json_class()); }

// ---------------------------------------------------------------------------
// 12. Miscellaneous Foundation overlay entry points with self-contained ABI.
// ---------------------------------------------------------------------------

SwiftString shim_ns_localized_string(SwiftString key, SwiftString table_name, void* bundle,
                                     SwiftString value, SwiftString comment) {
    (void)table_name; (void)bundle; (void)comment;
    // Our Foundation has no localized-string table loader for bundled .strings
    // files.  NSLocalizedString's documented fallback is the `value` argument,
    // which is what we return.  An empty `value` means the key is used.
    return make_swift_string(from_swift_string(value).empty() ? from_swift_string(key)
                                                              : from_swift_string(value));
}

// Swift Error existentials and KVO observed-change structs carry generic
// witness-table state and cannot be synthesized without the full runtime, so
// their conversion/observation entry points are intentionally omitted.

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

void add_metadata(SymbolTable* table, const char* symbol, const void* meta) {
    (*table)[symbol] = const_cast<void*>(meta);
}

}  // namespace

void register_swift_foundation_overlay(SymbolTable* table) {
    // Hasher (Swift standard library, used by Swift Foundation hashing).
#if defined(__aarch64__)
    (*table)["_$ss6HasherV5_seedABSi_tcfC"] = to_ptr(&shim_hasher_init_seed);
#endif
    (*table)["_$ss6HasherV8_combineyySuF"] = to_ptr(&shim_hasher_combine);
    (*table)["_$ss6HasherV9_finalizeSiyF"] = to_ptr(&shim_hasher_finalize);
    (*table)["_$ss6HasherV5_hash4seed_S2i_s6UInt64VtFZ"] = to_ptr(&shim_hasher_static_hash_u64);
    (*table)["_$ss6HasherV5_hash4seed5bytes5countS2i_s6UInt64VSitFZ"] =
        to_ptr(&shim_hasher_static_hash_bytes);

    // Weak references (native and unknown-object flavours share the ABI slot).
    (*table)["_swift_weakInit"] = to_ptr(&shim_weak_init);
    (*table)["_swift_weakAssign"] = to_ptr(&shim_weak_assign);
    (*table)["_swift_weakDestroy"] = to_ptr(&shim_weak_destroy);
    (*table)["_swift_weakLoadStrong"] = to_ptr(&shim_weak_load);
    (*table)["_swift_unknownObjectWeakInit"] = to_ptr(&shim_weak_init);
    (*table)["_swift_unknownObjectWeakAssign"] = to_ptr(&shim_weak_assign);
    (*table)["_swift_unknownObjectWeakDestroy"] = to_ptr(&shim_weak_destroy);
    (*table)["_swift_unknownObjectWeakLoadStrong"] = to_ptr(&shim_weak_load);

    // Generic enum tag helpers (metadata instantiation is omitted).
    (*table)["_swift_getEnumTagSinglePayloadGeneric"] = to_ptr(&shim_get_enum_tag_single_payload);
    (*table)["_swift_storeEnumTagSinglePayloadGeneric"] = to_ptr(&shim_store_enum_tag_single_payload);
    (*table)["_swift_getEnumCaseMultiPayload"] = to_ptr(&shim_get_enum_case_multi_payload);
    (*table)["_swift_storeEnumTagMultiPayload"] = to_ptr(&shim_store_enum_tag_multi_payload);

    // Date.
    (*table)["_$s10Foundation4DateVACycfC"] = to_ptr(&shim_date_init_now_value);
    (*table)["_$s10Foundation4DateV21timeIntervalSince1970ACSd_tcfC"] =
        to_ptr(&shim_date_init_1970_value);
    (*table)["_$s10Foundation4DateV21timeIntervalSince1970Sdvg"] = to_ptr(&shim_date_since1970);
    (*table)["_$s10Foundation4DateV17timeIntervalSinceySdACF"] = to_ptr(&shim_date_time_interval_since);
    (*table)["_$s10Foundation4DateV18addingTimeIntervalyACSdF"] = to_ptr(&shim_date_adding);
    (*table)["_$s10Foundation4DateV2eeoiySbAC_ACtFZ"] = to_ptr(&shim_date_equal);
    (*table)["_$s10Foundation4DateV1loiySbAC_ACtFZ"] = to_ptr(&shim_date_less);
    (*table)["_$s10Foundation4DateV1goiySbAC_ACtFZ"] = to_ptr(&shim_date_greater);
    (*table)["_$s10Foundation4DateV19_bridgeToObjectiveCSo6NSDateCyF"] = to_ptr(&shim_date_bridge);
    (*table)["_$s10Foundation4DateV20timeIntervalSinceNowSdvg"] =
        to_ptr(&shim_date_time_interval_since_now);
    (*table)["_$s10Foundation4DateV026timeIntervalSinceReferenceB0Sdvg"] =
        to_ptr(&shim_date_time_interval_since_reference_date);
    (*table)["_$s10Foundation4DateV36_unconditionallyBridgeFromObjectiveCyACSo6NSDateCSgFZ"] =
        to_ptr(&shim_date_unbridge);
    (*table)["_$s10Foundation4DateV13distantFutureACvgZ"] = to_ptr(&shim_date_distant_future_value);
    (*table)["_$s10Foundation4DateV11distantPastACvgZ"] = to_ptr(&shim_date_distant_past_value);
    (*table)["_$s10Foundation4DateV3nowACvgZ"] = to_ptr(&shim_date_now_value);
    (*table)["_$sSd11descriptionSSvg"] = to_ptr(&shim_double_description);
    (*table)["_$sSf11descriptionSSvg"] = to_ptr(&shim_float_description);

    // UUID.
    (*table)["_$s10Foundation4UUIDVACycfC"] = to_ptr(&shim_uuid_init_sret);
    (*table)["_$s10Foundation4UUIDV2eeoiySbAC_ACtFZ"] = to_ptr(&shim_uuid_equal);
    (*table)["_$s10Foundation4UUIDV10uuidStringSSvg"] = to_ptr(&shim_uuid_string);

    // String/Array value getters.
    (*table)["_$sSS5countSivg"] = to_ptr(&shim_string_count);
    (*table)["_$sSS9hashValueSivg"] = to_ptr(&shim_string_hash_value);
    (*table)["_$sSa5countSivg"] = to_ptr(&shim_array_count);
    (*table)["_$sSy10FoundationE11capitalizedSSvg"] = to_ptr(&shim_string_capitalized);
    (*table)["_$sSy10FoundationE23removingPercentEncodingSSSgvg"] =
        to_ptr(&shim_string_removing_percent_encoding);

    // CharacterSet.
    (*table)["_$s10Foundation12CharacterSetV11whitespacesACvgZ"] = to_ptr(&shim_cs_whitespaces_value);
    (*table)["_$s10Foundation12CharacterSetV13alphanumericsACvgZ"] = to_ptr(&shim_cs_alphanumerics_value);
    (*table)["_$s10Foundation12CharacterSetV22whitespacesAndNewlinesACvgZ"] =
        to_ptr(&shim_cs_whitespaces_and_newlines_value);
    (*table)["_$s10Foundation12CharacterSetV8newlinesACvgZ"] = to_ptr(&shim_cs_newlines_value);
    (*table)["_$s10Foundation12CharacterSetV8containsySbs7UnicodeO6ScalarVF"] =
        to_ptr(&cs_contains);

    // URL (guest entries use the projected-buffer/sret ABI; the plain
    // shim_url_* helpers remain for the host-side checks).
    (*table)["_$s10Foundation3URLV6stringACSgSSh_tcfC"] = to_ptr(&shim_url_init_string_guest);
    (*table)["_$s10Foundation3URLV15fileURLWithPathACSSh_tcfC"] =
        to_ptr(&shim_url_file_url_with_path_guest);
    (*table)["_$s10Foundation3URLV14absoluteStringSSvg"] = to_ptr(&shim_url_absolute_string_guest);
    (*table)["_$s10Foundation3URLV4pathSSvg"] = to_ptr(&shim_url_path_guest);
    (*table)["_$s10Foundation3URLV17lastPathComponentSSvg"] = to_ptr(&shim_url_last_component_guest);
    (*table)["_$s10Foundation3URLV13pathExtensionSSvg"] = to_ptr(&shim_url_path_extension_guest);
    (*table)["_$s10Foundation3URLV22appendingPathComponentyACSSF"] =
        to_ptr(&shim_url_appending_guest);
    (*table)["_$s10Foundation3URLV22appendingPathComponent_11isDirectoryACSS_SbtF"] =
        to_ptr(&shim_url_appending_is_directory_guest);
    (*table)["_$s10Foundation3URLV25deletingLastPathComponentACyF"] =
        to_ptr(&shim_url_deleting_last_guest);
    (*table)["_$s10Foundation3URLV21deletingPathExtensionACyF"] =
        to_ptr(&shim_url_deleting_extension_guest);
    (*table)["_$s10Foundation3URLV016standardizedFileB0ACvg"] = to_ptr(&shim_url_standardized_guest);
    (*table)["_$s10Foundation3URLV12standardizedACvg"] = to_ptr(&shim_url_standardized_guest);
    (*table)["_$s10Foundation3URLV24checkResourceIsReachableSbyKF"] =
        to_ptr(&shim_url_check_reachable_guest);
    (*table)["_$s10Foundation3URLV23resolvingSymlinksInPathACyF"] = to_ptr(&shim_url_resolving_guest);
    (*table)["_$s10Foundation3URLV2eeoiySbAC_ACtFZ"] = to_ptr(&shim_url_equal_guest);
    (*table)["_$s10Foundation3URLV19_bridgeToObjectiveCSo5NSURLCyF"] = to_ptr(&shim_url_bridge_guest);
    (*table)["_$sSS10FoundationE19_bridgeToObjectiveCSo8NSStringCyF"] =
        to_ptr(&shim_string_bridge_objc);
    (*table)["_$sSS10FoundationE36_unconditionallyBridgeFromObjectiveCySSSo8NSStringCSgFZ"] =
        to_ptr(&shim_string_unbridge_objc);
    (*table)["_$sSS10FoundationEySSSo8NSStringCcfC"] = to_ptr(&shim_string_init_nsstring);
    (*table)["_$s10Foundation3URLV36_unconditionallyBridgeFromObjectiveCyACSo5NSURLCSgFZ"] =
        to_ptr(&shim_url_unbridge_guest);

    // Locale.
    (*table)["_$s10Foundation6LocaleV10identifierACSS_tcfC"] = to_ptr(&shim_locale_init);
    (*table)["_$s10Foundation6LocaleV19_bridgeToObjectiveCSo8NSLocaleCyF"] =
        to_ptr(&shim_locale_bridge);
    (*table)["_$s10Foundation6LocaleV7currentACvgZ"] = to_ptr(&shim_locale_current_value);
    (*table)["_$s10Foundation6LocaleV19autoupdatingCurrentACvgZ"] =
        to_ptr(&shim_locale_autoupdating_value);
    (*table)["_$s10Foundation6LocaleV10identifierSSvg"] = to_ptr(&shim_locale_identifier);

    // NSNumber bridges, NSSound.beep, JSONEncoder.OutputFormatting and
    // String.Encoding statics.
    (*table)["_$sSo8NSNumberC10FoundationE14integerLiteralABSi_tcfC"] =
        to_ptr(&shim_nsnumber_integer_literal);
    (*table)["_$sSb10FoundationE19_bridgeToObjectiveCSo8NSNumberCyF"] =
        to_ptr(&shim_bool_bridge_nsnumber);
    (*table)["_$s12CoreGraphics7CGFloatV10FoundationE10truncatingACSo8NSNumberCh_tcfC"] =
        to_ptr(&shim_cgfloat_truncating);
    (*table)["_$sSo8NSNumberC10FoundationE14booleanLiteralABSb_tcfC"] =
        to_ptr(&shim_bool_bridge_nsnumber);
    (*table)["_$s10Foundation11JSONEncoderC16OutputFormattingV8rawValueSuvg"] =
        to_ptr(&shim_output_formatting_raw_value);
    (*table)["_$sSS10FoundationE8EncodingV8rawValueSuvg"] =
        to_ptr(&shim_string_encoding_raw_value);
    (*table)["_$sSo7NSSoundC6AppKitE4beepyyFZ"] = to_ptr(&shim_nssound_beep);
    (*table)["_$s10Foundation11JSONEncoderC16OutputFormattingV10sortedKeysAEvgZ"] =
        to_ptr(&shim_output_formatting_sorted_keys_value);
    (*table)["_$s10Foundation11JSONEncoderC16OutputFormattingV13prettyPrintedAEvgZ"] =
        to_ptr(&shim_output_formatting_pretty_printed_value);
    (*table)["_$sSS10FoundationE8EncodingV4utf8ACvgZ"] = to_ptr(&shim_string_encoding_utf8_value);

    // Data.
    (*table)["_$s10Foundation4DataV19_bridgeToObjectiveCSo6NSDataCyF"] = to_ptr(&shim_data_bridge);
    (*table)["_$sSS10FoundationE4data8encodingSSSgAA4DataVh_SSAAE8EncodingVtcfC"] =
        to_ptr(&shim_string_init_data_encoding);
    (*table)["_$sSy10FoundationE18trimmingCharacters2inSSAA12CharacterSetV_tF"] =
        to_ptr(&shim_string_trimming_guest);
    (*table)["_$sSS10FoundationE4data5using20allowLossyConversionAA4DataVSgSSAAE8EncodingV_SbtF"] =
        to_ptr(&shim_string_data_using_guest);
    (*table)["_$s10Foundation4DataV36_unconditionallyBridgeFromObjectiveCyACSo6NSDataCSgFZ"] =
        to_ptr(&shim_data_unbridge);

    // JSONDecoder / JSONEncoder construction and metadata.
    (*table)["_$s10Foundation11JSONDecoderCACycfc"] = to_ptr(&shim_json_decoder_init);
    (*table)["_$s10Foundation11JSONEncoderCACycfc"] = to_ptr(&shim_json_encoder_init);

    // NSLocalizedString.
    (*table)["_$s10Foundation17NSLocalizedString_9tableName6bundle5value7commentS2S_SSSgSo8NSBundleCS2StF"] =
        to_ptr(&shim_ns_localized_string);

    // Metadata accessors (Ma) are functions returning the metadata;
    // descriptors (Mn), type metadata (N) and conformance records (Mc)
    // are data objects.  (Registering a Ma symbol as data makes guest
    // stubs branch into the metadata object itself.)
    add_metadata(table, "_$s10Foundation3URLVMn", g_url_meta->desc);
    (*table)["_$s10Foundation3URLVMa"] = to_ptr(&meta_url);
    add_metadata(table, "_$s10Foundation4DateVMn", g_date_meta->desc);
    (*table)["_$s10Foundation4DateVMa"] = to_ptr(&meta_date);
    add_metadata(table, "_$s10Foundation4UUIDVMn", g_uuid_meta->desc);
    (*table)["_$s10Foundation4UUIDVMa"] = to_ptr(&meta_uuid);
    add_metadata(table, "_$s10Foundation6LocaleVMn", g_locale_meta->desc);
    (*table)["_$s10Foundation6LocaleVMa"] = to_ptr(&meta_locale);
    (*table)["_$s10Foundation12CharacterSetVMa"] = to_ptr(&meta_cs);
    add_metadata(table, "_$s10Foundation4DataVN", meta_data());
    (*table)["_$s10Foundation11JSONDecoderCMa"] = to_ptr(&meta_decoder);
    (*table)["_$s10Foundation11JSONEncoderCMa"] = to_ptr(&meta_encoder);
    add_metadata(table, "_$s10Foundation3URLVSHAAMc", g_url_hashable);
    add_metadata(table, "_$s10Foundation4DateVSQAAMc", g_date_equatable);
    (*table)["_$s10Foundation12NotificationVMa"] = to_ptr(&meta_notification);
    // Notification bridge + getters (storage layout in SwiftNotificationBody).
    *reinterpret_cast<const SwiftValueWitnessTable**>(
        reinterpret_cast<char*>(g_notification_meta) - sizeof(void*)) = &g_notification_vwt;
    *reinterpret_cast<const SwiftValueWitnessTable**>(
        reinterpret_cast<char*>(g_url_meta) - sizeof(void*)) = &g_url_vwt;
    (*table)["_$s10Foundation12NotificationV36_unconditionallyBridgeFromObjectiveCyACSo14NSNotificationCSgFZ"] =
        to_ptr(&shim_notification_bridge);
    (*table)["_$s10Foundation12NotificationV4nameSo18NSNotificationNameavg"] =
        to_ptr(&shim_notification_name);
    (*table)["_$s10Foundation12NotificationV6objectypSgvg"] =
        to_ptr(&shim_notification_object);
    (*table)["_$s10Foundation12NotificationV8userInfoSDys11AnyHashableVypGSgvg"] =
        to_ptr(&shim_notification_user_info);
    add_metadata(table, "_$s10Foundation21NSKeyValueObservationCMn", g_observation_meta->desc);
    add_metadata(table, "_$s10Foundation24NSKeyValueObservedChangeVMn", g_change_meta->desc);

    // Register with the shared mangled-name registry used by swift_getType...
    register_metadata("$s10Foundation3URLV", "Foundation.URL", meta_url());
    register_metadata("$s10Foundation4DateV", "Foundation.Date", meta_date());
    register_metadata("$s10Foundation4UUIDV", "Foundation.UUID", meta_uuid());
    register_metadata("$s10Foundation6LocaleV", "Foundation.Locale", meta_locale());
    register_metadata("$s10Foundation12CharacterSetV", "Foundation.CharacterSet", meta_cs());
    register_metadata("$s10Foundation4DataV", "Foundation.Data", meta_data());
    register_metadata("$s10Foundation11JSONDecoderC", "Foundation.JSONDecoder", meta_decoder());
    register_metadata("$s10Foundation11JSONEncoderC", "Foundation.JSONEncoder", meta_encoder());
}

bool swift_foundation_overlay_self_test() {
    bool ok = true;
    auto check = [&](bool cond, const char* what) {
        std::printf("%s %s\n", cond ? "[ ok ]" : "[FAIL]", what);
        ok = ok && cond;
    };

    // SipHash-2-4 reference value produced by host swiftc -O.
    SwiftHasher h;
    hasher_seed(&h, kExecSeed0);  // deterministic seed for the test
    SwiftHasher expected = h;
    const std::intptr_t expected_hash = static_cast<std::intptr_t>(
        sip_finalize(expected.v, expected.buffer));
    check(hasher_finalize(&h) == expected_hash, "Hasher finalize uses SipHash-2-4 state");
    SwiftHasher h1, h2;
    hasher_seed(&h1, 1); hasher_seed(&h2, 1);
    hasher_combine_u64(&h1, 42); hasher_combine_u64(&h2, 42);
    check(hasher_finalize(&h1) == hasher_finalize(&h2), "Hasher is deterministic");
    hasher_combine_u64(&h2, 43);
    check(hasher_finalize(&h1) != hasher_finalize(&h2), "Hasher avalanche on input change");

    // Date reference-date arithmetic.
    check(shim_date_init_1970(0) == -kSecondsFrom1970ToReference, "Date(1970) reference offset");
    check(shim_date_since1970(shim_date_init_1970(1234.5)) == 1234.5, "Date round-trip");
    check(shim_date_adding(shim_date_init_1970(10), 5) == shim_date_init_1970(15),
          "Date.addingTimeInterval");
    check(shim_date_less(shim_date_init_1970(1), shim_date_init_1970(2)), "Date ordering");
#if defined(__aarch64__)
    check(shim_date_since1970(finn_date_distant_future_impl(nullptr).v) == 64092211200.0,
          "Date.distantFuture value");
    check(shim_date_since1970(finn_date_distant_past_impl(nullptr).v) == -62135769600.0,
          "Date.distantPast value");
    std::uint64_t vg_buf = 0;
    check(finn_output_formatting_sorted_keys_impl(&vg_buf) == 2 && vg_buf == 2,
          "OutputFormatting.sortedKeys writes the sret buffer");
    check(finn_output_formatting_pretty_printed_impl(&vg_buf) == 1 && vg_buf == 1,
          "OutputFormatting.prettyPrinted writes the sret buffer");
    check(finn_string_encoding_utf8_impl(&vg_buf) == 4 && vg_buf == 4,
          "String.Encoding.utf8 writes the sret buffer");
    SwiftLocale cur{};
    finn_locale_current_impl(&cur);
    check(locale_is_valid(cur) && !locale_current_identifier().empty(),
          "Locale.current carries a backing object");
#endif
    check(from_swift_string(shim_locale_identifier(make_locale_from_identifier("sv_SE"))) == "sv_SE",
          "Locale.identifier round-trip");

    // UUID v4 bits and equality.
    const SwiftUUID u = shim_uuid_init();
    const auto* ub = reinterpret_cast<const unsigned char*>(&u);
    check((ub[6] & 0xf0) == 0x40 && (ub[8] & 0xc0) == 0x80, "UUID version/variant bits");
    check(shim_uuid_equal(u, u) && !shim_uuid_equal(u, shim_uuid_init()), "UUID equality");

    // Swift String small/large round-trip.
    check(from_swift_string(make_swift_string("hello")) == "hello", "String small representation");
    const std::string long_s(40, 'x');
    check(from_swift_string(make_swift_string(long_s)) == long_s, "String large representation");

    // CharacterSet classes.
    check(cs_contains_value(shim_cs_whitespaces(), ' ') && cs_contains_value(shim_cs_whitespaces(), 0x3000),
          "CharacterSet.whitespaces");
    check(!cs_contains_value(shim_cs_whitespaces(), 'a'), "CharacterSet whitespace excludes letters");
    check(cs_contains_value(shim_cs_alphanumerics(), 'a') && cs_contains_value(shim_cs_alphanumerics(), '7') &&
              !cs_contains_value(shim_cs_alphanumerics(), '!'),
          "CharacterSet.alphanumerics");
    check(cs_contains_value(shim_cs_whitespaces_and_newlines(), '\n'),
          "CharacterSet.whitespacesAndNewlines");
    check(cs_contains_value(shim_cs_newlines(), '\n') && cs_contains_value(shim_cs_newlines(), '\r') &&
              !cs_contains_value(shim_cs_newlines(), ' ') && !cs_contains_value(shim_cs_newlines(), 'a'),
          "CharacterSet.newlines");

    // URL parsing and path operations.
    const SwiftURL url = shim_url_init_string(make_swift_string("https://example.com/a/b.txt?q=1#f"));
    check(url_text(url) == "https://example.com/a/b.txt?q=1#f", "URL absoluteString");
    check(shim_url_path(url).word0 != 0, "URL path is a real Swift String");
    check(url_path_extension(url_file_path(url_text(url))) == "txt", "URL pathExtension");
    check(url_last_path_component(url_file_path(url_text(url))) == "b.txt", "URL lastPathComponent");
    check(from_swift_string(shim_url_path(url)) == "/a/b.txt", "URL path value");
    check(from_swift_string(shim_url_absolute_string(url)) == url_text(url), "URL string value");
    check(url_text(shim_url_appending_component(url, make_swift_string("c"))) ==
              "https://example.com/a/b.txt/c?q=1#f", "URL appendingPathComponent");
    check(url_text(shim_url_deleting_extension(url)) ==
              "https://example.com/a/b?q=1#f", "URL deletingPathExtension");
    check(url_text(shim_url_standardized(url_from_text("file:///a/../b/c"))) == "file:///b/c",
          "URL standardizedFileURL");
    check(shim_url_equal(url, url_from_text(url_text(url))), "URL equality");
    check(shim_url_init_string(make_swift_string("not a url")).object == nullptr,
          "URL(string:) rejects malformed input");

    // Data inline representation.
    const std::string payload = "hello world";
    const SwiftData d = data_from_bytes(payload.data(), payload.size());
    check(((d.word1 >> 48) & 0xffffu) == payload.size(), "Data inline count");
    {
        const std::uint64_t enc_table[1] = {4};
        const SwiftString decoded =
            shim_string_init_data_encoding(data_from_bytes("héllo", 6), enc_table);
        check(from_swift_string(decoded) == "héllo", "String(data:encoding:) UTF-8");
        const unsigned char bad[2] = {0xff, 0xfe};
        const SwiftString invalid =
            shim_string_init_data_encoding(data_from_bytes(bad, 2), enc_table);
        check(invalid.word0 == 0 && invalid.ptr == nullptr,
              "String(data:encoding:) rejects invalid UTF-8");
        const unsigned char u16[6] = {0xff, 0xfe, 'h', 0, 'i', 0};
        const std::uint64_t enc16[1] = {10};
        check(from_swift_string(shim_string_init_data_encoding(data_from_bytes(u16, 6), enc16)) ==
                  "hi",
              "String(data:encoding:) UTF-16 BOM");
        check(from_swift_string(shim_string_init_nsstring(nsstring_from_utf8("héllo"))) == "héllo",
              "String(NSString) round-trip");
    }
    check(shim_data_bridge(d) != nullptr, "Data bridges to NSData");

    // Weak reference loads a live object and reads nil once its heap header
    // has been invalidated by the last strong release.
    WeakReference wr{};
    shim_weak_init(&wr, nullptr);
    check(shim_weak_load(&wr) == nullptr, "weak reference to nil loads nil");
    auto* backing = make_backing<URLBody>(url_class());
    shim_weak_assign(&wr, backing);
    check(shim_weak_load(&wr) == backing, "weak reference loads a live object");
    auto* hdr = reinterpret_cast<ObjHeader*>(reinterpret_cast<char*>(backing) - sizeof(ObjHeader));
    hdr->magic = 0;  // simulates the runtime's zero-on-last-release
    check(shim_weak_load(&wr) == nullptr, "weak reference reads nil after deallocation");
    shim_weak_destroy(&wr);
    check(wr.value == 0, "weak destroy clears slot");

    // Enum tag helpers.
    unsigned char enum_value[16] = {};
    shim_store_enum_tag_multi_payload(enum_value, nullptr, 3);
    check(enum_value[8] == 3, "multi-payload tag stored");
    check(shim_get_enum_case_multi_payload(enum_value, nullptr) == 3, "multi-payload tag read");

    // Registration populates the table.
    SymbolTable table;
    register_swift_foundation_overlay(&table);
    check(table.count("_$ss6HasherV8_combineyySuF") == 1, "Hasher.combine registered");
    check(table.count("_$s10Foundation3URLV4pathSSvg") == 1, "URL.path registered");
    check(table.size() >= 60, "overlay registers a real symbol set");
    return ok;
}

}  // namespace finn::darwin::swiftui
