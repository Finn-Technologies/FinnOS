#include "swift_runtime_ext.hpp"
#include "abi_metadata.hpp"
#include "darwin/objc_runtime.hpp"

#include <cstdint>
#include <cstdio>
#include <cstring>
#include <initializer_list>
#include <string>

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
// Mangled-name parsing (Swift 5 grammar subset used by this binary).
// ---------------------------------------------------------------------------

bool is_digit(char c) { return c >= '0' && c <= '9'; }

std::string demangle_impl(std::string_view s) {
    // Strip the `$s` mangling prefix.
    if (s.size() >= 2 && s[0] == '$' && s[1] == 's') s.remove_prefix(2);

    std::string result;
    std::size_t i = 0;
    while (i < s.size()) {
        const char c = s[i];
        if (is_digit(c)) {
            std::size_t len = 0;
            while (i < s.size() && is_digit(s[i])) {
                len = len * 10 + static_cast<std::size_t>(s[i] - '0');
                ++i;
            }
            if (len == 0 || i + len > s.size()) return {};
            if (!result.empty()) result.push_back('.');
            result.append(s.substr(i, len));
            i += len;
        } else if (c == 's') {
            if (!result.empty()) result.push_back('.');
            result += "Swift";
            ++i;
        } else if (c == 'S' && i + 1 < s.size() && s[i + 1] == 'S') {
            if (!result.empty()) result.push_back('.');
            result += "String";
            i += 2;
        } else if (c == 'S') {
            // `S` alone starts a substitution/shorthand we do not expand.
            ++i;
        } else if (c == 'V' || c == 'O' || c == 'C' || c == 'P' || c == 'T' ||
                   c == 'F' || c == 'N' || c == 'M' || c == 'A' || c == 'R' ||
                   c == 'G' || c == 'y' || c == 'p' || c == 'd' || c == '_') {
            // Type/kind and generic markers terminate the nominal name.
            ++i;
        } else {
            return {};  // unknown grammar — do not invent a type
        }
    }
    return result;
}

// ---------------------------------------------------------------------------
// swift_getTypeByMangledNameInContext and friends.
// ---------------------------------------------------------------------------

using GetTypeFn = const void* (*)(const char*, std::size_t, const void*, const void* const*);
using GetTypeInStateFn = const void* (*)(const char*, std::size_t, const void*,
                                         const void* const*, unsigned);

const void* shim_get_type_by_mangled_name(const char* name, std::size_t length,
                                            const void*, const void* const*) {
    if (!name || length == 0) return nullptr;
    // A corrupt or compressed ref cannot be parsed safely; use the documented
    // opaque fallback rather than reading out of bounds.
    if (length > 4096) return find_metadata_by_demangled("Swift.String");
    const std::string mangled(name, length);

    // Exact registered mangled names first.
    if (const void* m = find_metadata_by_mangled(mangled)) return m;

    // Try progressively shorter prefixes so generic specialisations resolve to
    // their base nominal type (e.g. `$s7SwiftUI6VStackVyxG...` -> `...VStackV`).
    for (std::size_t n = mangled.size() - 1; n >= 2; --n) {
        if (const void* m = find_metadata_by_mangled(std::string_view(mangled.data(), n))) {
            return m;
        }
    }

    const std::string demangled = demangle_impl(mangled);
    if (!demangled.empty()) {
        if (const void* m = find_metadata_by_demangled(demangled)) return m;
    }
    // Swift binaries store type references in a compressed format with
    // symbolic references that this parser does not decode.  Return a real,
    // ABI-shaped opaque metadata object so compiled body getters can proceed;
    // the content of the view tree is captured independently by the view
    // constructors.  This is a documented fallback, not a claimed type match.
    return find_metadata_by_demangled("Swift.String");
}

const void* shim_get_type_by_mangled_name_in_state(const char* name, std::size_t length,
                                                    const void* context,
                                                    const void* const* args,
                                                    unsigned) {
    return shim_get_type_by_mangled_name(name, length, context, args);
}

// InContext2 has the identical register layout to InContext at verified
// call sites (name, length, context, genericArgs).
const void* shim_get_type_by_mangled_name_in_context2(const char* name,
                                                      std::size_t length,
                                                      const void* context,
                                                      const void* const* args) {
    return shim_get_type_by_mangled_name(name, length, context, args);
}

// InMetadataState2 call sites pass (kind/state int, name, length,
// context, genericArgs) — resolve by name and ignore the leading int.
const void* shim_get_type_by_mangled_name_in_state2(std::int32_t, const char* name,
                                                    std::size_t length,
                                                    const void* context,
                                                    const void* const* args) {
    return shim_get_type_by_mangled_name(name, length, context, args);
}

// `swift_getWitnessTable` returns the witness table pointer stored in a
// conformance descriptor.  Our descriptors use Swift relative pointers.
const void* shim_get_witness_table(const void* conformance, const void*, const void*) {
    if (!conformance) return nullptr;
    // Conformance record: { int32 typeRef; int32 witnessTable; int32 conformance; }
    auto* record = static_cast<const std::int32_t*>(conformance);
    const auto* wt_field = record + 1;
    const auto rel = *wt_field;
    if (rel == 0) return nullptr;
    return reinterpret_cast<const char*>(wt_field) + rel;
}

const void* shim_get_opaque_type_conformance(const void* descriptor, const void*) {
    if (!descriptor) return nullptr;
    // Opaque type descriptors carry their conformance as a relative pointer at
    // a fixed offset; resolve it defensively, falling back to the Any witness.
    const auto* words = static_cast<const std::int32_t*>(descriptor);
    const std::int32_t rel = words[2];
    if (rel != 0) return reinterpret_cast<const char*>(&words[2]) + rel;
    return find_witness("Swift.Any");
}

// Foreign types are referenced by their mangled symbol name.
const void* shim_get_foreign_type_metadata(const char* mangled_name) {
    if (!mangled_name) return nullptr;
    return shim_get_type_by_mangled_name(mangled_name, std::strlen(mangled_name),
                                         nullptr, nullptr);
}

// Opaque-type metadata materialization is not modelled; the documented
// opaque fallback (the same one mangled-name resolution uses) applies.
const void* shim_get_opaque_type_metadata(const void*, const void* const*) {
    return find_metadata_by_demangled("Swift.String");
}
const void* shim_get_opaque_type_metadata2(const void*, const void*) {
    return find_metadata_by_demangled("Swift.String");
}

// Associated-type/conformance witnesses for guest protocols have no
// registered tables in this runtime; answer with the Any witness — the
// same documented fallback object the witness resolver uses — rather
// than a fabricated conformance.
const void* shim_get_associated_witness(const void*, const void*) {
    return find_witness("Swift.Any");
}

// Nominal descriptor -> ObjC class by its (demangled) unqualified name.
void* shim_get_objc_class_from_metadata(const void* metadata) {
    if (!metadata) return nullptr;
    const void* desc = reinterpret_cast<void* const*>(metadata)[1];
    if (!desc) return nullptr;
    const auto* name_field = reinterpret_cast<const std::int32_t*>(desc) + 2;
    const std::int32_t rel = *name_field;
    if (rel == 0) return nullptr;
    const char* mangled = reinterpret_cast<const char*>(name_field) + rel;
    const std::string demangled = demangle_impl(mangled);
    if (demangled.empty()) return nullptr;
    const std::size_t dot = demangled.rfind('.');
    const std::string short_name = dot == std::string::npos ? demangled : demangled.substr(dot + 1);
    return finn_objc_getClass(short_name.c_str());
}

const void* shim_get_objc_class_metadata(void* cls) {
    if (!cls) return nullptr;
    const std::string& name = reinterpret_cast<ObjcClass*>(cls)->name;
    if (name.empty()) return nullptr;
    if (const void* meta = find_metadata_by_demangled(name)) return meta;
    return find_metadata_by_demangled("Swift.String");
}

// Singleton metadata for builtin types: the second argument is the
// nominal descriptor; resolve its mangled name like any other type.
const void* shim_get_singleton_metadata(std::int32_t, const void* descriptor) {
    if (!descriptor) return nullptr;
    const auto* name_field = reinterpret_cast<const std::int32_t*>(descriptor) + 2;
    const std::int32_t rel = *name_field;
    if (rel == 0) return nullptr;
    const char* mangled = reinterpret_cast<const char*>(name_field) + rel;
    return shim_get_type_by_mangled_name(mangled, std::strlen(mangled), nullptr, nullptr);
}

// ---------------------------------------------------------------------------
// Stack probe.  On Apple arm64 this is a no-op (the architecture does not need
// a stack-clash helper); on x86_64 it probes one page per interval.
// ---------------------------------------------------------------------------
void shim_chkstk_darwin() {
#if defined(__x86_64__)
    // The caller passes the required stack size in %rax and probes downward
    // from %rsp.  Written in inline asm so it matches the Darwin helper ABI.
    __asm__ volatile(
        "mov %%rsp, %%r11\n"
        "1:\n"
        "sub $0x1000, %%r11\n"
        "test %%r11, (%%r11)\n"
        "sub $0x1000, %%rax\n"
        "ja 1b\n"
        :
        : "r"(0)
        : "r11", "rax", "cc", "memory");
#else
    // arm64: no-op, matching Apple's ___chkstk_darwin implementation.
#endif
}

// ---------------------------------------------------------------------------
// `_stdlib_isOSVersionAtLeast`: a real, deterministic answer for our platform.
// FinnOS reports a declared Darwin API-compatibility baseline (13.0.0).
// ---------------------------------------------------------------------------
bool shim_is_os_version_at_least(unsigned major, unsigned minor, unsigned patch) {
    constexpr unsigned kMajor = 13, kMinor = 0, kPatch = 0;
    if (major != kMajor) return major < kMajor;
    if (minor != kMinor) return minor < kMinor;
    return patch <= kPatch;
}

// `__swift_stdlib_operatingSystemVersion`: returned by value (major,
// minor, patch).  Matches the NSProcessInfo operatingSystemVersionString
// declaration (Version 14.0) reported by the Foundation bridge.
struct SwiftOSVersion {
    std::int64_t major;
    std::int64_t minor;
    std::int64_t patch;
};

SwiftOSVersion shim_stdlib_operating_system_version() {
    return SwiftOSVersion{14, 0, 0};
}

// ---------------------------------------------------------------------------
// Swift `print`.  Verified against compiled call sites (hello-world and
// Maccy): the first argument is the `_ContiguousArrayStorage<Any>` heap
// object (isa, refcounts, count at +16, capacity at +24, then 32-byte
// existential elements: inline value words, metadata at +24).  Separator
// and terminator are Swift Strings passed by value in the next registers
// (word0, word1) — there is no byte-count argument.
// ---------------------------------------------------------------------------
struct SwiftString {
    std::uint64_t word0 = 0;
    std::uint64_t word1 = 0;
};

// Decodes a Swift String's (word0, word1).  Small strings keep the tag in
// word1's top byte (0xE0|count) and their bytes in word0 then word1's low
// bytes.  Native/static strings keep the count in word0's low bits with
// 0xD0 in its top byte and a character pointer in word1; static literals
// tag that pointer with bit 63 and bias it by -0x20 (compiler-emitted
// encoding, verified in hello-world disassembly).  A range is only read
// once every page it spans is mapped; anything else decodes to empty
// rather than inventing content or dereferencing blindly.
std::string decode_swift_string(SwiftString s) {
    const auto tag1 = static_cast<std::uint8_t>(s.word1 >> 56);
    if (((tag1 >> 4) == 0xEu || (tag1 >> 4) == 0xAu)) {
        const std::size_t n = tag1 & 0x1fu;
        std::string out(n, '\0');
        std::memcpy(out.data(), &s.word0, std::min<std::size_t>(8, n));
        if (n > 8) std::memcpy(out.data() + 8, &s.word1, n - 8);
        return out;
    }
    const auto tag0 = static_cast<std::uint8_t>(s.word0 >> 56);
    if (tag0 == 0xd0u || tag0 == 0x90u) {
        const std::size_t n = static_cast<std::size_t>(s.word0 & 0xffffffffu);
        if (n > (1u << 24)) return {};
        std::uintptr_t ptr = static_cast<std::uintptr_t>(s.word1);
        if ((ptr & (std::uintptr_t{1} << 63)) != 0) {
            const std::uintptr_t cand = (ptr & ~(std::uintptr_t{1} << 63)) + 0x20u;
            if (finn_guest_range_is_mapped(reinterpret_cast<const void*>(cand), n)) {
                return std::string(reinterpret_cast<const char*>(cand), n);
            }
            ptr &= ~(std::uintptr_t{1} << 63);
        }
        if (!finn_guest_range_is_mapped(reinterpret_cast<const void*>(ptr), n)) return {};
        return std::string(reinterpret_cast<const char*>(ptr), n);
    }
    return {};
}

bool metadata_is(const void* meta, std::initializer_list<const void*> known) {
    if (!meta) return false;
    for (const void* k : known) {
        if (k && meta == k) return true;
    }
    return false;
}

std::uint64_t word_at(const char* base, std::size_t offset) {
    std::uint64_t v = 0;
    std::memcpy(&v, base + offset, sizeof(v));
    return v;
}

// Fallback type identification for print decoding: instantiated
// metadata objects differ from the canonical registered ones, so also
// recognise values by their nominal descriptor's mangled name.
std::string metadata_mangled_name(const void* meta) {
    if (!meta || !finn_guest_range_is_mapped(meta, 16)) return {};
    const void* desc = reinterpret_cast<const void* const*>(meta)[1];
    if (!desc || !finn_guest_range_is_mapped(desc, 16)) return {};
    std::int32_t rel = 0;
    std::memcpy(&rel, static_cast<const char*>(desc) + 8, sizeof(rel));
    const char* name = static_cast<const char*>(desc) + 8 + rel;
    if (!finn_guest_range_is_mapped(name, 1)) return {};
    return std::string(name);
}

void shim_swift_print(const void* storage, SwiftString separator, SwiftString terminator) {
    const auto* base = reinterpret_cast<const char*>(storage);
    const void* string_meta = find_metadata_by_demangled("Swift.String");
    // Guest GOT loads of `_$sSSN` yield the nominal descriptor registered
    // in the symbol table, so it is an equally valid String identity here.
    const void* string_nominal = find_nominal("Swift.String");
    const void* int_meta = find_metadata_by_demangled("Swift.Int");
    const void* int_nominal = find_nominal("Swift.Int");
    const void* int64_meta = find_metadata_by_mangled("_$ss5Int64VN");
    const void* uint_meta = find_metadata_by_demangled("Swift.UInt");
    const void* uint_nominal = find_nominal("Swift.UInt");
    const void* bool_meta = find_metadata_by_demangled("Swift.Bool");
    const void* bool_nominal = find_nominal("Swift.Bool");
    const void* double_meta = find_metadata_by_demangled("Swift.Double");
    const void* double_nominal = find_nominal("Swift.Double");
    // CGFloat is a Double typealias with its own nominal/metadata identity.
    const void* cgfloat_meta = find_metadata_by_mangled("_$s12CoreGraphics7CGFloatVN");
    const void* cgfloat_nominal = find_nominal("CoreGraphics.CGFloat");
    const void* float_meta = find_metadata_by_demangled("Swift.Float");
    const void* float_nominal = find_nominal("Swift.Float");

    std::size_t count = 0;
    if (finn_guest_range_is_mapped(storage, 32)) {
        const std::uint64_t n = word_at(base, 16);
        const std::uint64_t cap = word_at(base, 24);
        if (n <= 4096 && cap >= n && cap <= (1ull << 20) &&
            finn_guest_range_is_mapped(base + 32, static_cast<std::size_t>(n) * 32)) {
            count = static_cast<std::size_t>(n);
        }
    }
    const std::string sep = decode_swift_string(separator);
    for (std::size_t i = 0; i < count; ++i) {
        const char* elem = base + 32 + i * 32;
        const auto* meta = reinterpret_cast<const void*>(
            static_cast<std::uintptr_t>(word_at(elem, 24)));
        std::string text;
        if (metadata_is(meta, {string_meta, string_nominal, find_metadata_by_mangled("_$sSSN")})) {
            text = decode_swift_string(SwiftString{word_at(elem, 0), word_at(elem, 8)});
        } else if (metadata_is(meta, {int_meta, int_nominal, int64_meta,
                                      find_metadata_by_mangled("_$sSiN")})) {
            text = std::to_string(static_cast<std::int64_t>(word_at(elem, 0)));
        } else if (metadata_is(meta, {uint_meta, uint_nominal,
                                      find_metadata_by_mangled("_$sSuN")})) {
            text = std::to_string(word_at(elem, 0));
        } else if (metadata_is(meta, {bool_meta, bool_nominal,
                                      find_metadata_by_mangled("_$sSbN")})) {
            // Swift writes a single byte for Bool. The remaining bytes
            // can still hold an earlier value in a reused print buffer.
            text = elem[0] ? "true" : "false";
        } else if (metadata_is(meta, {double_meta, double_nominal, cgfloat_meta, cgfloat_nominal,
                                      find_metadata_by_mangled("_$sSdN")})) {
            const double d = [&] {
                double out;
                const std::uint64_t bits = word_at(elem, 0);
                std::memcpy(&out, &bits, sizeof(out));
                return out;
            }();
            char buf[64];
            std::snprintf(buf, sizeof(buf), "%g", d);
            text = buf;
        } else if (metadata_is(meta, {float_meta, float_nominal,
                                      find_metadata_by_mangled("_$sSfN")})) {
            float f;
            std::memcpy(&f, elem, sizeof(f));
            char buf[64];
            std::snprintf(buf, sizeof(buf), "%g", static_cast<double>(f));
            text = buf;
        }
        if (text.empty()) {
            const std::string mname = metadata_mangled_name(meta);
            if (mname.find("7CGFloatV") != std::string::npos ||
                mname.find("CGFloat") != std::string::npos ||
                mname == "$sSd" || mname == "sSd") {
                double dv;
                const std::uint64_t bits = word_at(elem, 0);
                std::memcpy(&dv, &bits, sizeof(dv));
                char buf[64];
                std::snprintf(buf, sizeof(buf), "%g", dv);
                text = buf;
            } else if (mname == "$sSf" || mname == "sSf") {
                const float fv = static_cast<float>(static_cast<std::uint32_t>(word_at(elem, 0)));
                char buf[64];
                std::snprintf(buf, sizeof(buf), "%g", static_cast<double>(fv));
                text = buf;
            }
        }
        if (i > 0) std::fwrite(sep.data(), 1, sep.size(), stdout);
        std::fwrite(text.data(), 1, text.size(), stdout);
    }
    const std::string term = decode_swift_string(terminator);
    std::fwrite(term.data(), 1, term.size(), stdout);
    std::fflush(stdout);
}

}  // namespace

std::string demangle_swift_type(std::string_view mangled) { return demangle_impl(mangled); }

const void* resolve_type_metadata(const char* name, std::size_t length) {
    return shim_get_type_by_mangled_name(name, length, nullptr, nullptr);
}

void register_swift_runtime(SymbolTable* table) {
    (*table)["_swift_getTypeByMangledNameInContext"] =
        to_ptr<GetTypeFn>(&shim_get_type_by_mangled_name);
    (*table)["_swift_getTypeByMangledName"] =
        to_ptr<GetTypeFn>(&shim_get_type_by_mangled_name);
    (*table)["_swift_getTypeByMangledNameInContextInMetadataState"] =
        to_ptr<GetTypeInStateFn>(&shim_get_type_by_mangled_name_in_state);
    (*table)["_swift_getTypeByMangledNameInContext2"] =
        to_ptr<GetTypeFn>(&shim_get_type_by_mangled_name_in_context2);
    (*table)["_swift_getTypeByMangledNameInContextInMetadataState2"] =
        to_ptr(&shim_get_type_by_mangled_name_in_state2);
    (*table)["_swift_getWitnessTable"] = to_ptr(&shim_get_witness_table);
    (*table)["_swift_getOpaqueTypeConformance"] = to_ptr(&shim_get_opaque_type_conformance);
    (*table)["_swift_getOpaqueTypeConformance2"] = to_ptr(&shim_get_opaque_type_conformance);
    (*table)["_swift_getForeignTypeMetadata"] = to_ptr(&shim_get_foreign_type_metadata);
    (*table)["_swift_getOpaqueTypeMetadata"] = to_ptr(&shim_get_opaque_type_metadata);
    (*table)["_swift_getOpaqueTypeMetadata2"] = to_ptr(&shim_get_opaque_type_metadata2);
    (*table)["_swift_getAssociatedTypeWitness"] = to_ptr(&shim_get_associated_witness);
    (*table)["_swift_getAssociatedConformanceWitness"] = to_ptr(&shim_get_associated_witness);
    (*table)["_swift_getObjCClassFromMetadata"] = to_ptr(&shim_get_objc_class_from_metadata);
    (*table)["_swift_getObjCClassMetadata"] = to_ptr(&shim_get_objc_class_metadata);
    (*table)["_swift_getSingletonMetadata"] = to_ptr(&shim_get_singleton_metadata);
    (*table)["__swift_stdlib_operatingSystemVersion"] =
        to_ptr(&shim_stdlib_operating_system_version);
    (*table)["___chkstk_darwin"] = to_ptr(&shim_chkstk_darwin);
    (*table)["_$ss26_stdlib_isOSVersionAtLeastyBi1_Bw_BwBwtF"] =
        to_ptr(&shim_is_os_version_at_least);
    (*table)["_$ss5print_9separator10terminatoryypd_S2StF"] = to_ptr(&shim_swift_print);
}

}  // namespace finn::darwin::swiftui
