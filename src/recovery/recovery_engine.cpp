#include "recovery/recovery_engine.hpp"

#include <algorithm>
#include <array>
#include <cctype>
#include <charconv>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <initializer_list>
#include <limits>
#include <sstream>

namespace fs = std::filesystem;

namespace finn::recovery {

std::string PlanText::operator()(const char* context, const char* source) const {
    if (!lookup) return source;
    std::string text = lookup(context, source);
    // A missing translation must never turn a validation error into success.
    if (text.empty()) return source;
    return text;
}

namespace {

// Insert values in one pass. A filesystem label or path containing "%2"
// must never be treated as a second placeholder.
std::string insert_values(std::string_view pattern, std::initializer_list<std::string_view> values) {
    std::string result;
    for (std::size_t i = 0; i < pattern.size(); ++i) {
        if (pattern[i] == '%' && i + 1 < pattern.size() &&
            pattern[i + 1] >= '1' && pattern[i + 1] <= '9') {
            const auto index = static_cast<std::size_t>(pattern[i + 1] - '1');
            if (index < values.size()) {
                result += values.begin()[index];
                ++i;
                continue;
            }
        }
        result += pattern[i];
    }
    return result;
}

constexpr std::uint64_t kMiB = 1024ULL * 1024ULL;
constexpr std::uint64_t kGiB = 1024ULL * 1024ULL * 1024ULL;
constexpr std::uint64_t kMinFinnRootBytes = 12ULL * kGiB;
constexpr std::uint64_t kMinAbDiskBytes = 14ULL * kGiB;
// Marketed eMMC and SD capacity is decimal. An "8 GB" part is 8,000,000,000
// bytes (~7.45 GiB), which the 12 GiB desktop floor rejects.
constexpr std::uint64_t kMinLowTierDiskBytes = 8000000000ULL;
// USB sticks sit under this. A USB SSD is almost always larger and keeps the
// desktop layout, including A/B when the disk is big enough.
constexpr std::uint64_t kLowTierUsbMaxBytes = 64ULL * kGiB;
constexpr std::uint64_t kAutoEspBytes = 512ULL * kMiB;
constexpr std::uint64_t kLowTierEspBytes = 256ULL * kMiB;
constexpr std::uint64_t kSpaciousEspThresholdBytes = 300ULL * kMiB;
constexpr std::uint64_t kMinEspFreeForBootMountBytes = 220ULL * kMiB;
constexpr std::uint64_t kMinDiskForRecoveryPartBytes = 24ULL * kGiB;

std::string to_lower(std::string_view s) {
    std::string out(s);
    for (char& c : out) c = static_cast<char>(std::tolower(static_cast<unsigned char>(c)));
    return out;
}

std::string trim(std::string_view s) {
    const std::size_t a = s.find_first_not_of(" \t\r\n\"'");
    if (a == std::string_view::npos) return {};
    const std::size_t b = s.find_last_not_of(" \t\r\n\"'");
    return std::string(s.substr(a, b - a + 1));
}

int trailing_part_number(std::string_view path) {
    std::size_t end = path.size();
    std::size_t pos = end;
    while (pos > 0 && std::isdigit(static_cast<unsigned char>(path[pos - 1]))) --pos;
    if (pos == end) return 0;
    return std::atoi(std::string(path.substr(pos, end - pos)).c_str());
}

PartitionTableKind parse_pttype(std::string_view raw) {
    const std::string t = to_lower(raw);
    if (t == "gpt") return PartitionTableKind::GPT;
    if (t == "dos" || t == "mbr" || t == "msdos") return PartitionTableKind::MBR;
    return PartitionTableKind::None;
}

// ── Pure C++20 SHA-512 (FIPS 180-4) ─────────────────────────────────────────
struct Sha512 {
    static constexpr std::array<std::uint64_t, 80> kK = {
        0x428a2f98d728ae22ULL, 0x7137449123ef65cdULL, 0xb5c0fbcfec4d3b2fULL, 0xe9b5dba58189dbbcULL,
        0x3956c25bf348b538ULL, 0x59f111f1b605d019ULL, 0x923f82a4af194f9bULL, 0xab1c5ed5da6d8118ULL,
        0xd807aa98a3030242ULL, 0x12835b0145706fbeULL, 0x243185be4ee4b28cULL, 0x550c7dc3d5ffb4e2ULL,
        0x72be5d74f27b896fULL, 0x80deb1fe3b1696b1ULL, 0x9bdc06a725c71235ULL, 0xc19bf174cf692694ULL,
        0xe49b69c19ef14ad2ULL, 0xefbe4786384f25e3ULL, 0x0fc19dc68b8cd5b5ULL, 0x240ca1cc77ac9c65ULL,
        0x2de92c6f592b0275ULL, 0x4a7484aa6ea6e483ULL, 0x5cb0a9dcbd41fbd4ULL, 0x76f988da831153b5ULL,
        0x983e5152ee66dfabULL, 0xa831c66d2db43210ULL, 0xb00327c898fb213fULL, 0xbf597fc7beef0ee4ULL,
        0xc6e00bf33da88fc2ULL, 0xd5a79147930aa725ULL, 0x06ca6351e003826fULL, 0x142929670a0e6e70ULL,
        0x27b70a8546d22ffcULL, 0x2e1b21385c26c926ULL, 0x4d2c6dfc5ac42aedULL, 0x53380d139d95b3dfULL,
        0x650a73548baf63deULL, 0x766a0abb3c77b2a8ULL, 0x81c2c92e47edaee6ULL, 0x92722c851482353bULL,
        0xa2bfe8a14cf10364ULL, 0xa81a664bbc423001ULL, 0xc24b8b70d0f89791ULL, 0xc76c51a30654be30ULL,
        0xd192e819d6ef5218ULL, 0xd69906245565a910ULL, 0xf40e35855771202aULL, 0x106aa07032bbd1b8ULL,
        0x19a4c116b8d2d0c8ULL, 0x1e376c085141ab53ULL, 0x2748774cdf8eeb99ULL, 0x34b0bcb5e19b48a8ULL,
        0x391c0cb3c5c95a63ULL, 0x4ed8aa4ae3418acbULL, 0x5b9cca4f7763e373ULL, 0x682e6ff3d6b2b8a3ULL,
        0x748f82ee5defb2fcULL, 0x78a5636f43172f60ULL, 0x84c87814a1f0ab72ULL, 0x8cc702081a6439ecULL,
        0x90befffa23631e28ULL, 0xa4506cebde82bde9ULL, 0xbef9a3f7b2c67915ULL, 0xc67178f2e372532bULL,
        0xca273eceea26619cULL, 0xd186b8c721c0c207ULL, 0xeada7dd6cde0eb1eULL, 0xf57d4f7fee6ed178ULL,
        0x06f067aa72176fbaULL, 0x0a637dc5a2c898a6ULL, 0x113f9804bef90daeULL, 0x1b710b35131c471bULL,
        0x28db77f523047d84ULL, 0x32caab7b40c72493ULL, 0x3c9ebe0a15c9bebcULL, 0x431d67c49c100d4cULL,
        0x4cc5d4becb3e42b6ULL, 0x597f299cfc657e2aULL, 0x5fcb6fab3ad6faecULL, 0x6c44198c4a475817ULL,
    };

    std::array<std::uint64_t, 8> h = {
        0x6a09e667f3bcc908ULL, 0xbb67ae8584caa73bULL, 0x3c6ef372fe94f82bULL, 0xa54ff53a5f1d36f1ULL,
        0x510e527fade682d1ULL, 0x9b05688c2b3e6c1fULL, 0x1f83d9abfb41bd6bULL, 0x5be0cd19137e2179ULL,
    };
    std::array<std::uint8_t, 128> buf{};
    std::size_t buf_len = 0;
    std::uint64_t total_lo = 0;
    std::uint64_t total_hi = 0;

    static constexpr std::uint64_t rotr(std::uint64_t x, unsigned n) noexcept {
        return (x >> n) | (x << (64U - n));
    }

    void compress(const std::uint8_t* block) noexcept {
        std::array<std::uint64_t, 80> w{};
        for (std::size_t i = 0; i < 16; ++i) {
            std::uint64_t v = 0;
            for (std::size_t j = 0; j < 8; ++j) {
                v = (v << 8) | static_cast<std::uint64_t>(block[i * 8 + j]);
            }
            w[i] = v;
        }
        for (std::size_t i = 16; i < 80; ++i) {
            const std::uint64_t s0 = rotr(w[i - 15], 1) ^ rotr(w[i - 15], 8) ^ (w[i - 15] >> 7);
            const std::uint64_t s1 = rotr(w[i - 2], 19) ^ rotr(w[i - 2], 61) ^ (w[i - 2] >> 6);
            w[i] = w[i - 16] + s0 + w[i - 7] + s1;
        }
        std::uint64_t a = h[0], b = h[1], c = h[2], d = h[3];
        std::uint64_t e = h[4], f = h[5], g = h[6], hh = h[7];
        for (std::size_t i = 0; i < 80; ++i) {
            const std::uint64_t S1 = rotr(e, 14) ^ rotr(e, 18) ^ rotr(e, 41);
            const std::uint64_t ch = (e & f) ^ ((~e) & g);
            const std::uint64_t t1 = hh + S1 + ch + kK[i] + w[i];
            const std::uint64_t S0 = rotr(a, 28) ^ rotr(a, 34) ^ rotr(a, 39);
            const std::uint64_t maj = (a & b) ^ (a & c) ^ (b & c);
            const std::uint64_t t2 = S0 + maj;
            hh = g; g = f; f = e; e = d + t1;
            d = c; c = b; b = a; a = t1 + t2;
        }
        h[0] += a; h[1] += b; h[2] += c; h[3] += d;
        h[4] += e; h[5] += f; h[6] += g; h[7] += hh;
    }

    void update(const std::uint8_t* data, std::size_t len) noexcept {
        const std::uint64_t prev_lo = total_lo;
        total_lo += static_cast<std::uint64_t>(len);
        if (total_lo < prev_lo) ++total_hi;
        std::size_t off = 0;
        if (buf_len > 0) {
            const std::size_t take = std::min(len, 128 - buf_len);
            std::memcpy(buf.data() + buf_len, data, take);
            buf_len += take;
            off += take;
            if (buf_len == 128) {
                compress(buf.data());
                buf_len = 0;
            }
        }
        while (off + 128 <= len) {
            compress(data + off);
            off += 128;
        }
        if (off < len) {
            buf_len = len - off;
            std::memcpy(buf.data(), data + off, buf_len);
        }
    }

    std::string final_hex() {
        const std::uint64_t bits_lo = total_lo << 3;
        const std::uint64_t bits_hi = (total_hi << 3) | (total_lo >> 61);
        const std::uint8_t pad_one = 0x80;
        update(&pad_one, 1);
        const std::uint8_t zero = 0x00;
        while (buf_len != 112) update(&zero, 1);
        std::array<std::uint8_t, 16> len_bytes{};
        for (int i = 0; i < 8; ++i) {
            len_bytes[static_cast<std::size_t>(i)] = static_cast<std::uint8_t>((bits_hi >> (56 - 8 * i)) & 0xffU);
            len_bytes[static_cast<std::size_t>(8 + i)] = static_cast<std::uint8_t>((bits_lo >> (56 - 8 * i)) & 0xffU);
        }
        update(len_bytes.data(), 16);
        static constexpr char kHex[] = "0123456789abcdef";
        std::string out;
        out.reserve(128);
        for (std::uint64_t word : h) {
            for (int shift = 60; shift >= 0; shift -= 4) {
                out.push_back(kHex[(word >> shift) & 0x0fU]);
            }
        }
        return out;
    }
};

// ── Minimal strict recursive-descent JSON reader for lsblk -J output ────────
struct JsonVal {
    enum class Kind { Null, Bool, Number, String, Array, Object } kind = Kind::Null;
    bool b = false;
    std::uint64_t u = 0;
    std::string s;
    std::vector<JsonVal> arr;
    std::vector<std::pair<std::string, JsonVal>> obj;

    const JsonVal* field(std::string_view key) const {
        if (kind != Kind::Object) return nullptr;
        for (const auto& kv : obj) {
            if (kv.first == key) return &kv.second;
        }
        return nullptr;
    }

    std::string str(std::string_view key) const {
        const JsonVal* v = field(key);
        if (!v || v->kind != Kind::String) return {};
        return v->s;
    }

    std::uint64_t u64(std::string_view key) const {
        const JsonVal* v = field(key);
        if (!v) return 0;
        if (v->kind == Kind::Number) return v->u;
        if (v->kind == Kind::String && !v->s.empty()) {
            return std::strtoull(v->s.c_str(), nullptr, 10);
        }
        return 0;
    }

    bool flag(std::string_view key) const {
        const JsonVal* v = field(key);
        if (!v) return false;
        if (v->kind == Kind::Bool) return v->b;
        if (v->kind == Kind::Number) return v->u != 0;
        if (v->kind == Kind::String) return v->s == "1" || v->s == "true";
        return false;
    }
};

bool backs_running_system(const JsonVal& dev, std::string_view source, std::string_view iso_label) {
    if (!source.empty() && (dev.str("name") == source || dev.str("path") == source ||
                            "/dev/" + dev.str("name") == source)) return true;
    // After copy-to-RAM the hybrid image can be absent from the mount table.
    if (!iso_label.empty() && dev.str("fstype") == "iso9660" && dev.str("label") == iso_label) return true;
    auto is_system_mount = [](std::string_view m) {
        return m == "/" || m == "/boot" || m == "/boot/efi" || m == "/run/finn/recovery" ||
               m == "/run/archiso" || m.starts_with("/run/archiso/");
    };
    if (is_system_mount(dev.str("mountpoint"))) return true;
    if (const auto* mounts = dev.field("mountpoints")) {
        for (const auto& m : mounts->arr)
            if (is_system_mount(m.s)) return true;
    }
    // A root on LVM, dm-crypt or RAID can involve more than one physical disk.
    if (const auto* children = dev.field("children")) {
        for (const auto& child : children->arr)
            if (backs_running_system(child, source, iso_label)) return true;
    }
    return false;
}

struct JsonParser {
    std::string_view src;
    std::size_t i = 0;

    void skip_ws() {
        while (i < src.size() &&
               (src[i] == ' ' || src[i] == '\t' || src[i] == '\r' || src[i] == '\n')) {
            ++i;
        }
    }

    bool parse_string(std::string* out) {
        skip_ws();
        if (i >= src.size() || src[i] != '"') return false;
        ++i;
        out->clear();
        while (i < src.size()) {
            const char c = src[i++];
            if (c == '"') return true;
            if (c == '\\' && i < src.size()) {
                const char e = src[i++];
                switch (e) {
                    case '"': out->push_back('"'); break;
                    case '\\': out->push_back('\\'); break;
                    case '/': out->push_back('/'); break;
                    case 'n': out->push_back('\n'); break;
                    case 'r': out->push_back('\r'); break;
                    case 't': out->push_back('\t'); break;
                    default: out->push_back(e); break;
                }
            } else {
                out->push_back(c);
            }
        }
        return false;
    }

    bool parse_value(JsonVal* out, int depth = 0) {
        if (depth > 32) return false;
        skip_ws();
        if (i >= src.size()) return false;
        const char c = src[i];
        if (c == '"') {
            out->kind = JsonVal::Kind::String;
            return parse_string(&out->s);
        }
        if (c == '{') {
            ++i;
            out->kind = JsonVal::Kind::Object;
            skip_ws();
            if (i < src.size() && src[i] == '}') { ++i; return true; }
            while (i < src.size()) {
                std::string k;
                if (!parse_string(&k)) return false;
                skip_ws();
                if (i >= src.size() || src[i] != ':') return false;
                ++i;
                JsonVal v;
                if (!parse_value(&v, depth + 1)) return false;
                out->obj.emplace_back(std::move(k), std::move(v));
                skip_ws();
                if (i < src.size() && src[i] == ',') { ++i; continue; }
                if (i < src.size() && src[i] == '}') { ++i; return true; }
                return false;
            }
            return false;
        }
        if (c == '[') {
            ++i;
            out->kind = JsonVal::Kind::Array;
            skip_ws();
            if (i < src.size() && src[i] == ']') { ++i; return true; }
            while (i < src.size()) {
                JsonVal v;
                if (!parse_value(&v, depth + 1)) return false;
                out->arr.push_back(std::move(v));
                skip_ws();
                if (i < src.size() && src[i] == ',') { ++i; continue; }
                if (i < src.size() && src[i] == ']') { ++i; return true; }
                return false;
            }
            return false;
        }
        if (src.substr(i, 4) == "true") {
            i += 4;
            out->kind = JsonVal::Kind::Bool;
            out->b = true;
            return true;
        }
        if (src.substr(i, 5) == "false") {
            i += 5;
            out->kind = JsonVal::Kind::Bool;
            out->b = false;
            return true;
        }
        if (src.substr(i, 4) == "null") {
            i += 4;
            out->kind = JsonVal::Kind::Null;
            return true;
        }
        if (c == '-' || std::isdigit(static_cast<unsigned char>(c))) {
            const std::size_t start = i;
            if (src[i] == '-') ++i;
            while (i < src.size() &&
                   (std::isdigit(static_cast<unsigned char>(src[i])) ||
                    src[i] == '.' || src[i] == 'e' || src[i] == 'E' ||
                    src[i] == '+' || src[i] == '-')) {
                ++i;
            }
            out->kind = JsonVal::Kind::Number;
            const std::string num(src.substr(start, i - start));
            out->u = (num[0] == '-') ? 0 : std::strtoull(num.c_str(), nullptr, 10);
            return true;
        }
        return false;
    }
};

bool is_ab_volume(const PartitionInfo& p) {
    const auto reserved = [](const std::string& name) {
        const auto value = to_lower(name);
        return value == "finnos_a" || value == "finnos_b" || value == "finnos_data";
    };
    return reserved(p.partlabel) || reserved(p.label);
}

void classify_partition(PartitionInfo& p, PartitionTableKind parent_table) {
    const std::string fs_l = to_lower(p.fstype);
    const std::string pt_l = to_lower(p.parttype);
    const std::string pl_l = to_lower(p.partlabel);
    const std::string lb_l = to_lower(p.label);

    // BIOS Boot partition (GPT GUID 21686148-6449-6E6F-744E-656564454649)
    if (pt_l == "21686148-6449-6e6f-744e-656564454649" ||
        pl_l == "bios_boot" || pl_l == "bios boot") {
        p.is_bios_boot = true;
    }

    // MBR Extended / Logical classification
    if (parent_table == PartitionTableKind::MBR ||
        pt_l == "0x5" || pt_l == "0x05" || pt_l == "5" ||
        pt_l == "0xf" || pt_l == "0x0f" || pt_l == "f" ||
        pt_l == "0x85" || pt_l == "85") {
        if (pt_l == "0x5" || pt_l == "0x05" || pt_l == "5" ||
            pt_l == "0xf" || pt_l == "0x0f" || pt_l == "f" ||
            pt_l == "0x85" || pt_l == "85") {
            p.is_extended = true;
        }
        if (parent_table == PartitionTableKind::MBR && p.part_number >= 5) {
            p.is_logical = true;
        }
    }

    // Dedicated FinnOS Offline Recovery partition
    if (pl_l == "finnos_recovery" || lb_l == "finnos_recovery") {
        p.is_recovery_part = true;
    }

    // A FAT volume with an EFI-looking name or size can still be a data disk.
    p.is_esp = pt_l == "c12a7328-f81f-11d2-ba4b-00a0c93ec93b" ||
               pt_l == "0xef" || pt_l == "ef";

    // Determine safe offline shrink capability honestly.
    p.is_ab_partition = is_ab_volume(p);
    if (p.is_esp) {
        p.can_shrink = false;
        p.shrink_reason = "EFI System Partition cannot be shrunk";
    } else if (p.is_bios_boot) {
        p.can_shrink = false;
        p.shrink_reason = "BIOS Boot partition cannot be shrunk";
    } else if (p.is_extended) {
        p.can_shrink = false;
        p.shrink_reason = "Extended container partition cannot be shrunk directly";
    } else if (p.is_recovery_part) {
        p.can_shrink = false;
        p.shrink_reason = "FinnOS Recovery partition holds the offline OS image";
    } else if (is_ab_volume(p)) {
        p.can_shrink = false;
        p.shrink_reason = "A/B system slots and data volumes must keep their layout";
    } else if (fs_l == "ext4" || fs_l == "ext3" || fs_l == "ext2") {
        p.can_shrink = p.size_bytes >= (20ULL * kGiB);
        p.min_size_bytes = 8ULL * kGiB;
        p.shrink_reason = p.can_shrink ? "Safe offline resize via e2fsck + resize2fs"
                                       : "Partition too small to shrink for dual-boot";
    } else if (fs_l == "ntfs") {
        p.can_shrink = p.size_bytes >= (32ULL * kGiB);
        p.min_size_bytes = 20ULL * kGiB;
        p.shrink_reason = p.can_shrink ? "Safe resize via ntfsresize (disable Windows Fast Startup first)"
                                       : "NTFS partition too small to shrink safely";
    } else if (fs_l == "btrfs") {
        p.can_shrink = p.size_bytes >= (20ULL * kGiB);
        p.min_size_bytes = 8ULL * kGiB;
        p.shrink_reason = p.can_shrink ? "Safe resize via btrfs filesystem resize"
                                       : "btrfs partition too small to shrink";
    } else if (fs_l == "xfs") {
        p.can_shrink = false;
        p.shrink_reason = "XFS filesystems cannot be shrunk";
    } else if (fs_l == "apfs" || pt_l == "7c3457ef-0000-11aa-aa11-00306543ecac") {
        p.can_shrink = false;
        p.shrink_reason = "Resize APFS in macOS Disk Utility first, then choose Install into free space";
    } else if (fs_l == "bitlocker" || fs_l == "crypto_luks") {
        p.can_shrink = false;
        p.shrink_reason = "Encrypted volume must be unlocked/resized before dual-booting";
    } else {
        p.can_shrink = false;
        p.shrink_reason = fs_l.empty() ? "Unformatted partition"
                                       : ("Shrinking " + p.fstype + " is not supported");
    }

    // Heuristic OS classification from partition labels/GUIDs (upgraded by directory probing).
    if (pl_l == "finnos_a" || pl_l == "finnos_b" || lb_l == "finnos" ||
        lb_l == "finnos_a" || lb_l == "finnos_b") {
        p.os_kind = OsKind::FinnOS;
        p.os_name = "FinnOS";
    } else if (pt_l == "7c3457ef-0000-11aa-aa11-00306543ecac" ||
               pt_l == "48465300-0000-11aa-aa11-00306543ecac" ||
               fs_l == "apfs" || fs_l == "hfsplus") {
        p.os_kind = OsKind::MacOS;
        p.os_name = "macOS";
    } else if (fs_l == "ntfs" &&
               pl_l.find("recovery") == std::string::npos &&
               lb_l.find("recovery") == std::string::npos &&
               lb_l != "system reserved" &&
               p.size_bytes >= 2ULL * kGiB) {
        p.os_kind = OsKind::Windows;
        p.os_name = lb_l.empty() ? "Windows" : ("Windows (" + p.label + ")");
    }
}

std::string read_os_release_field(const fs::path& os_release_path, std::string_view key) {
    std::ifstream in(os_release_path);
    if (!in) return {};
    std::string line;
    const std::string prefix = std::string(key) + "=";
    while (std::getline(in, line)) {
        if (line.rfind(prefix, 0) == 0) {
            return trim(line.substr(prefix.size()));
        }
    }
    return {};
}

const DiskInfo* find_disk(const std::vector<DiskInfo>& disks, std::string_view path) {
    for (const auto& d : disks) {
        if (d.path == path || d.name == path) return &d;
    }
    return nullptr;
}

const PartitionInfo* find_partition(const std::vector<DiskInfo>& disks,
                                    std::string_view path,
                                    const DiskInfo** out_disk = nullptr) {
    for (const auto& d : disks) {
        for (const auto& p : d.partitions) {
            if (p.path == path || p.name == path) {
                if (out_disk) *out_disk = &d;
                return &p;
            }
        }
    }
    return nullptr;
}

bool is_fat_esp(const PartitionInfo& part) {
    const auto fs = to_lower(part.fstype);
    return fs == "vfat" || fs == "fat32" || fs == "fat16";
}

// Decide whether an existing ESP is spacious enough to mount at /boot (systemd-boot)
// or should be mounted at /boot/efi (GRUB UEFI) to avoid ENOSPC on 100 MiB Windows ESPs.
bool esp_is_spacious_for_boot_mount(const PartitionInfo& esp) noexcept {
    if (esp.size_bytes < kSpaciousEspThresholdBytes) return false;
    if (esp.fs_avail_bytes > 0 && esp.fs_avail_bytes < kMinEspFreeForBootMountBytes) {
        return false;
    }
    return true;
}

// Check if an MBR disk can accept `needed_partitions` new partitions without violating
// the 4-primary-partition MBR limit.
bool mbr_can_add_partitions(const DiskInfo& disk,
                            int needed_partitions,
                            bool inside_existing_extended,
                            std::string* out_error, PlanText translate) {
    if (disk.table_kind != PartitionTableKind::MBR) return true;
    if (inside_existing_extended && disk.has_extended_part) {
        if (needed_partitions == 1) return true;
        if (out_error) *out_error = translate("RecoveryPlan", "A new EFI System Partition needs a primary MBR slot.");
        return false;
    }
    const int free_primary_slots = std::max(0, 4 - disk.primary_part_count);
    if (needed_partitions <= free_primary_slots) return true;
    if (out_error) {
        *out_error = insert_values(
            translate("RecoveryPlan", "MBR disk %1 has too few of its 4 primary slots left for the requested layout."),
            {disk.path});
    }
    return false;
}

void attach_offline_image_args(InstallPlan& plan,
                               const InstallRequest& req,
                               const HostEnvironment& env) {
    if (req.offline_only) {
        plan.finn_install_args.push_back("--offline-only");
    }
    if (env.image.found && !env.image.source_path.empty()) {
        plan.finn_install_args.push_back("--image");
        plan.finn_install_args.push_back(env.image.source_path);
    }
    plan.finn_install_args.push_back("--firmware");
    plan.finn_install_args.push_back(std::string(firmware_mode_id(env.firmware)));
}

}  // namespace

bool is_low_storage_tier(const DiskInfo& disk) noexcept {
    if (disk.transport == "mmc" || disk.name.rfind("mmcblk", 0) == 0) return true;
    // rota has to be present. A USB disk with no rotational bit is not
    // assumed to be flash, so a USB hard disk is not shrunk by a missing field.
    if (disk.transport == "usb" && disk.rotational_known && !disk.rotational &&
        disk.size_bytes > 0 && disk.size_bytes < kLowTierUsbMaxBytes) {
        return true;
    }
    return false;
}

std::uint64_t minimum_install_bytes(const DiskInfo& disk) noexcept {
    return is_low_storage_tier(disk) ? kMinLowTierDiskBytes : kMinFinnRootBytes;
}

std::uint64_t install_esp_bytes(const DiskInfo& disk) noexcept {
    return is_low_storage_tier(disk) ? kLowTierEspBytes : kAutoEspBytes;
}

namespace {

const char* new_esp_label(const DiskInfo& disk) noexcept {
    return is_low_storage_tier(disk) ? "256 MiB" : "512 MiB";
}

void apply_low_tier_install(InstallPlan& plan, const DiskInfo& disk, bool ab_slots, PlanText translate) {
    if (!is_low_storage_tier(disk)) return;
    if (ab_slots) {
        plan.warnings.push_back(translate("RecoveryPlan",
            "This drive is eMMC, SD, or USB flash. A/B rollback keeps two system copies, which leaves less room for files."));
        return;
    }
    plan.warnings.push_back(translate("RecoveryPlan",
        "This drive is eMMC, SD, or USB flash. FinnOS keeps one system copy and a 256 MiB EFI partition so more of the drive stays free."));
    plan.finn_install_args.push_back("--compact");
}

}  // namespace

std::string_view os_kind_id(OsKind kind) noexcept {
    switch (kind) {
        case OsKind::FinnOS:  return "finnos";
        case OsKind::Windows: return "windows";
        case OsKind::MacOS:   return "macos";
        case OsKind::Linux:   return "linux";
        case OsKind::None:
        default:              return "none";
    }
}

std::string_view os_kind_label(OsKind kind) noexcept {
    switch (kind) {
        case OsKind::FinnOS:  return "FinnOS";
        case OsKind::Windows: return "Windows";
        case OsKind::MacOS:   return "macOS";
        case OsKind::Linux:   return "Linux";
        case OsKind::None:
        default:              return "Unknown";
    }
}

std::string_view firmware_mode_id(FirmwareMode fw) noexcept {
    return (fw == FirmwareMode::UEFI) ? "uefi" : "bios";
}

std::string_view firmware_mode_label(FirmwareMode fw) noexcept {
    return (fw == FirmwareMode::UEFI) ? "UEFI" : "Legacy BIOS";
}

std::string_view partition_table_id(PartitionTableKind pt) noexcept {
    switch (pt) {
        case PartitionTableKind::GPT:  return "gpt";
        case PartitionTableKind::MBR:  return "mbr";
        case PartitionTableKind::None:
        default:                       return "none";
    }
}

std::string_view partition_table_label(PartitionTableKind pt) noexcept {
    switch (pt) {
        case PartitionTableKind::GPT:  return "GPT";
        case PartitionTableKind::MBR:  return "MBR";
        case PartitionTableKind::None:
        default:                       return "Unpartitioned";
    }
}

std::string_view esp_action_id(EspAction act) noexcept {
    switch (act) {
        case EspAction::UseExistingAtBoot:         return "share-boot";
        case EspAction::UseExistingAtBootEfi:      return "share-boot-efi";
        case EspAction::FormatExistingEsp:         return "format-esp";
        case EspAction::CreateNewEspFromFreeSpace: return "create-esp";
        case EspAction::SplitTargetForEsp:         return "split-esp";
        case EspAction::CreateNewTableWithEsp:     return "new-table";
        case EspAction::None:
        default:                                   return "none";
    }
}

std::string_view bootloader_strategy_id(BootloaderStrategy strat) noexcept {
    switch (strat) {
        case BootloaderStrategy::SystemdBoot:       return "systemd-boot";
        case BootloaderStrategy::GrubUefi:          return "grub-efi";
        case BootloaderStrategy::GrubBios:          return "grub-bios";
        case BootloaderStrategy::HybridUefiAndBios: return "hybrid";
        case BootloaderStrategy::ShimUki:            return "shim-uki";
        default:                                    return "systemd-boot";
    }
}

FirmwareMode detect_firmware_mode(std::string_view sys_efi_path) noexcept {
    std::error_code ec;
    return fs::is_directory(fs::path(sys_efi_path), ec)
        ? FirmwareMode::UEFI
        : FirmwareMode::LegacyBios;
}

std::vector<DiskInfo> parse_lsblk_json(std::string_view json,
                                       std::string_view live_backing_disk,
                                       std::string_view live_iso_label) {
    std::vector<DiskInfo> disks;
    JsonParser parser{json, 0};
    JsonVal root;
    if (!parser.parse_value(&root) || root.kind != JsonVal::Kind::Object) return disks;
    const JsonVal* blockdevs = root.field("blockdevices");
    if (!blockdevs || blockdevs->kind != JsonVal::Kind::Array) return disks;

    for (const JsonVal& dev : blockdevs->arr) {
        if (dev.kind != JsonVal::Kind::Object) continue;
        if (dev.str("type") != "disk") continue;
        const std::string name = dev.str("name");
        if (name.empty() || name.rfind("loop", 0) == 0 ||
            name.rfind("zram", 0) == 0 || name.rfind("ram", 0) == 0 ||
            name.rfind("sr", 0) == 0) {
            continue;
        }
        DiskInfo d;
        d.name = name;
        d.path = dev.str("path").empty() ? ("/dev/" + name) : dev.str("path");
        d.model = trim(dev.str("model"));
        d.transport = to_lower(dev.str("tran"));
        if (dev.field("rota")) {
            d.rotational_known = true;
            d.rotational = dev.flag("rota");
        }
        d.size_bytes = dev.u64("size");
        d.table_kind = parse_pttype(dev.str("pttype"));
        d.table_uuid = dev.str("ptuuid");
        d.removable = dev.flag("rm");
        d.read_only = dev.flag("ro");
        d.is_live_medium = backs_running_system(dev, live_backing_disk, live_iso_label);

        if (const JsonVal* children = dev.field("children");
            children && children->kind == JsonVal::Kind::Array) {
            // Infer partition table kind if lsblk omitted pttype on disk.
            if (d.table_kind == PartitionTableKind::None) {
                for (const JsonVal& ch : children->arr) {
                    if (ch.kind != JsonVal::Kind::Object) continue;
                    const std::string pt = to_lower(ch.str("parttype"));
                    const std::string child_pttype = to_lower(ch.str("pttype"));
                    if (!child_pttype.empty()) {
                        d.table_kind = parse_pttype(child_pttype);
                        break;
                    }
                    if (pt.size() == 36 && pt.find('-') != std::string::npos) {
                        d.table_kind = PartitionTableKind::GPT;
                        break;
                    }
                    if (pt.rfind("0x", 0) == 0 || pt == "ef" || pt == "83" || pt == "7" || pt == "c") {
                        d.table_kind = PartitionTableKind::MBR;
                        break;
                    }
                }
            }

            for (const JsonVal& ch : children->arr) {
                if (ch.kind != JsonVal::Kind::Object) continue;
                const std::string ctype = ch.str("type");
                if (ctype != "part" && ctype != "crypt") continue;
                PartitionInfo p;
                p.name = ch.str("name");
                p.path = ch.str("path").empty() ? ("/dev/" + p.name) : ch.str("path");
                p.parent_disk = d.path;
                p.part_number = trailing_part_number(p.path);
                const auto sectors = ch.u64("start");
                if (sectors <= std::numeric_limits<std::uint64_t>::max() / 512) {
                    p.start_bytes = sectors * 512ULL;
                }
                p.size_bytes = ch.u64("size");
                p.fs_avail_bytes = ch.u64("fsavail");
                p.fstype = ch.str("fstype");
                p.label = ch.str("label");
                p.partlabel = ch.str("partlabel");
                p.uuid = ch.str("uuid");
                p.partuuid = ch.str("partuuid");
                p.parttype = to_lower(ch.str("parttype"));
                p.mountpoint = ch.str("mountpoint");
                p.read_only = ch.flag("ro");
                classify_partition(p, d.table_kind);
                // A volume name alone cannot reserve space for GRUB.
                if (p.parttype == "21686148-6449-6e6f-744e-656564454649") {
                    d.has_bios_boot = true;
                }
                if (p.is_extended) {
                    d.has_extended_part = true;
                    d.extended_part_number = p.part_number;
                }
                if (d.table_kind == PartitionTableKind::MBR &&
                    p.part_number >= 1 && p.part_number <= 4) {
                    ++d.primary_part_count;
                }
                if (p.is_esp && d.esp_partition_path.empty()) {
                    d.esp_partition_path = p.path;
                    d.esp_size_bytes = p.size_bytes;
                    d.esp_free_bytes = p.fs_avail_bytes;
                    d.esp_formatted = is_fat_esp(p);
                }
                d.partitions.push_back(std::move(p));
            }
        }

        // Compute trailing unallocated space when start_bytes are available or
        // when the disk has partitions using substantially less than total size.
        if (d.free_regions.empty() && d.size_bytes > 2ULL * kMiB) {
            bool has_starts = !d.partitions.empty();
            for (const auto& p : d.partitions) {
                if (p.start_bytes == 0 || p.size_bytes == 0 || p.start_bytes > d.size_bytes ||
                    p.size_bytes > d.size_bytes - p.start_bytes) {
                    has_starts = false;
                    break;
                }
            }
            if (has_starts) {
                std::vector<std::pair<std::uint64_t, std::uint64_t>> spans;
                for (const auto& p : d.partitions) {
                    if (p.is_logical) continue; // Covered by parent extended span
                    spans.emplace_back(p.start_bytes, p.start_bytes + p.size_bytes);
                }
                std::sort(spans.begin(), spans.end());
                std::uint64_t cursor = kMiB;
                for (const auto& sp : spans) {
                    if (sp.first > cursor && sp.first - cursor > 4ULL * kMiB) {
                        d.free_regions.push_back(FreeRegion{
                            cursor, sp.first, sp.first - cursor, false});
                    }
                    cursor = std::max(cursor, sp.second);
                }
                const std::uint64_t usable_end = (d.size_bytes > kMiB) ? (d.size_bytes - kMiB) : d.size_bytes;
                if (usable_end > cursor && usable_end - cursor > 4ULL * kMiB) {
                    d.free_regions.push_back(FreeRegion{
                        cursor, usable_end, usable_end - cursor, false});
                }
            }
        }

        disks.push_back(std::move(d));
    }
    return disks;
}

std::vector<FreeRegion> parse_parted_free_regions(std::string_view parted_machine_output) {
    std::vector<FreeRegion> regions;
    auto parse_bytes_token = [](std::string_view tok, std::uint64_t& value) {
        if (!tok.ends_with('B')) return false;
        tok.remove_suffix(1);
        const char* end = tok.data() + tok.size();
        const auto result = std::from_chars(tok.data(), end, value);
        return result.ec == std::errc{} && result.ptr == end;
    };

    std::size_t pos = 0;
    while (pos < parted_machine_output.size()) {
        std::size_t nl = parted_machine_output.find('\n', pos);
        if (nl == std::string_view::npos) nl = parted_machine_output.size();
        std::string_view line = parted_machine_output.substr(pos, nl - pos);
        pos = nl + 1;
        if (!line.empty() && line.back() == '\r') line.remove_suffix(1);

        // Machine output line for free space: `1:1048576B:53687091199B:53686042624B:free;`
        std::vector<std::string_view> cols;
        std::size_t cstart = 0;
        while (cstart <= line.size()) {
            std::size_t colon = line.find(':', cstart);
            if (colon == std::string_view::npos) {
                cols.push_back(line.substr(cstart));
                break;
            }
            cols.push_back(line.substr(cstart, colon - cstart));
            cstart = colon + 1;
        }
        if (cols.size() == 5) {
            std::string_view kind = cols[4];
            if (!kind.empty() && kind.back() == ';') kind.remove_suffix(1);
            if (kind == "free") {
                // parted reports the last byte *in* the gap, unlike the exclusive
                // end used by the rest of Recovery and by MiB partition commands.
                std::uint64_t start, last, size;
                if (parse_bytes_token(cols[1], start) && parse_bytes_token(cols[2], last) &&
                    parse_bytes_token(cols[3], size) && last >= start &&
                    last < std::numeric_limits<std::uint64_t>::max() &&
                    last + 1 - start == size && size >= 4ULL * kMiB) {
                    regions.push_back(FreeRegion{start, last + 1, size, false});
                }
            }
        }
    }
    return regions;
}

const FreeRegion* find_best_free_region(const DiskInfo& disk, std::uint64_t min_bytes) noexcept {
    const FreeRegion* best = nullptr;
    for (const auto& r : disk.free_regions) {
        if (r.size_bytes < min_bytes) continue;
        if (!best || r.size_bytes > best->size_bytes) {
            best = &r;
        }
    }
    return best;
}

std::vector<DetectedOs> probe_os_directory(const std::string& mount_root,
                                           const PartitionInfo& part) {
    std::vector<DetectedOs> found;
    std::error_code ec;
    const fs::path root(mount_root);
    if (!fs::is_directory(root, ec)) return found;

    // 1. EFI System Partition inspection (Windows Boot Manager, macOS, Linux)
    const fs::path win_efi = root / "EFI" / "Microsoft" / "Boot" / "bootmgfw.efi";
    if (fs::is_regular_file(win_efi, ec)) {
        DetectedOs os;
        os.kind = OsKind::Windows;
        os.name = "Windows Boot Manager";
        os.detail = "UEFI bootloader on " + part.path;
        os.disk_path = part.parent_disk;
        os.esp_path = part.path;
        os.partition_path = part.path;
        os.efi_loader_path = "\\EFI\\Microsoft\\Boot\\bootmgfw.efi";
        found.push_back(std::move(os));
    }

    const fs::path apple_efi = root / "EFI" / "Apple" / "Boot" / "boot.efi";
    const fs::path mac_core = root / "System" / "Library" / "CoreServices" / "boot.efi";
    if (fs::is_regular_file(apple_efi, ec) || fs::is_regular_file(mac_core, ec)) {
        DetectedOs os;
        os.kind = OsKind::MacOS;
        os.name = "macOS";
        os.detail = "UEFI bootloader on " + part.path;
        os.disk_path = part.parent_disk;
        os.esp_path = part.path;
        os.partition_path = part.path;
        os.efi_loader_path = fs::is_regular_file(mac_core, ec)
            ? "\\System\\Library\\CoreServices\\boot.efi"
            : "\\EFI\\Apple\\Boot\\boot.efi";
        found.push_back(std::move(os));
    }

    // 2. Windows NTFS root check (UEFI & Legacy BIOS)
    if (fs::is_regular_file(root / "Windows" / "System32" / "ntoskrnl.exe", ec) ||
        fs::is_regular_file(root / "Windows" / "System32" / "winload.efi", ec) ||
        fs::is_regular_file(root / "Windows" / "System32" / "winload.exe", ec)) {
        DetectedOs os;
        os.kind = OsKind::Windows;
        os.name = "Microsoft Windows";
        os.detail = "NTFS system volume on " + part.path;
        os.disk_path = part.parent_disk;
        os.partition_path = part.path;
        found.push_back(std::move(os));
    }

    // 3. macOS root volume check
    if (fs::is_regular_file(root / "System" / "Library" / "CoreServices" / "SystemVersion.plist", ec)) {
        DetectedOs os;
        os.kind = OsKind::MacOS;
        os.name = "macOS";
        os.detail = "System volume on " + part.path;
        os.disk_path = part.parent_disk;
        os.partition_path = part.path;
        found.push_back(std::move(os));
    }

    // 4. Linux / FinnOS /etc/os-release inspection
    const fs::path os_rel = root / "etc" / "os-release";
    if (fs::is_regular_file(os_rel, ec)) {
        const std::string id = to_lower(read_os_release_field(os_rel, "ID"));
        const std::string pretty = read_os_release_field(os_rel, "PRETTY_NAME");
        DetectedOs os;
        os.kind = (id == "finnos") ? OsKind::FinnOS : OsKind::Linux;
        os.name = pretty.empty() ? (id == "finnos" ? "FinnOS" : "Linux") : pretty;
        os.detail = part.fstype + " root on " + part.path;
        os.disk_path = part.parent_disk;
        os.partition_path = part.path;
        found.push_back(std::move(os));
    }

    return found;
}

std::vector<DetectedOs> detect_oses(const std::vector<DiskInfo>& disks) {
    std::vector<DetectedOs> out;
    auto push_unique = [&out](DetectedOs cand) {
        for (const auto& existing : out) {
            if (existing.kind == cand.kind &&
                existing.partition_path == cand.partition_path &&
                existing.efi_loader_path == cand.efi_loader_path) {
                return;
            }
        }
        out.push_back(std::move(cand));
    };

    for (const auto& d : disks) {
        if (d.is_live_medium) continue;
        for (const auto& p : d.partitions) {
            bool probed = false;
            if (!p.mountpoint.empty() && p.mountpoint != "/") {
                auto found = probe_os_directory(p.mountpoint, p);
                if (!found.empty()) {
                    probed = true;
                    for (auto& os : found) {
                        if (os.esp_path.empty()) os.esp_path = d.esp_partition_path;
                        push_unique(std::move(os));
                    }
                }
            }
            if (!probed && p.os_kind != OsKind::None) {
                DetectedOs os;
                os.kind = p.os_kind;
                os.name = p.os_name.empty() ? std::string(os_kind_label(p.os_kind)) : p.os_name;
                os.detail = (p.fstype.empty() ? "partition" : p.fstype) + " on " + p.path +
                            " (" + format_bytes(p.size_bytes) + ")";
                os.disk_path = d.path;
                os.partition_path = p.path;
                os.esp_path = d.esp_partition_path;
                push_unique(std::move(os));
            }
        }
    }
    return out;
}

const PartitionInfo* find_best_shrinkable_partition(const DiskInfo& disk) noexcept {
    const PartitionInfo* best = nullptr;
    for (const auto& p : disk.partitions) {
        if (!p.can_shrink) continue;
        if (!best || p.size_bytes > best->size_bytes) {
            best = &p;
        }
    }
    return best;
}

std::string sha512_hex(std::string_view data) {
    Sha512 hasher;
    if (!data.empty()) {
        hasher.update(reinterpret_cast<const std::uint8_t*>(data.data()), data.size());
    }
    return hasher.final_hex();
}

bool sha512_file_hex(const std::string& path, std::string* out_hex, std::string* out_error) {
    std::ifstream in(path, std::ios::binary);
    if (!in) {
        if (out_error) *out_error = "Cannot open file for SHA-512 verification: " + path;
        return false;
    }
    Sha512 hasher;
    std::array<char, 65536> buf{};
    while (in) {
        in.read(buf.data(), static_cast<std::streamsize>(buf.size()));
        const std::streamsize got = in.gcount();
        if (got > 0) {
            hasher.update(reinterpret_cast<const std::uint8_t*>(buf.data()),
                          static_cast<std::size_t>(got));
        }
    }
    if (in.bad()) {
        if (out_error) *out_error = "I/O error reading file for SHA-512 verification: " + path;
        return false;
    }
    if (out_hex) *out_hex = hasher.final_hex();
    return true;
}

OfflineImageInfo discover_offline_image(const std::vector<std::string>& extra_search_roots,
                                        std::string_view arch) {
    OfflineImageInfo info;
    std::error_code ec;
    const std::string arch_s(arch.empty() ? "x86_64" : arch);

    // Build ordered search roots: caller-supplied roots first (for testing/recovery),
    // then standard live ISO and recovery partition mount points.
    std::vector<fs::path> roots;
    for (const auto& r : extra_search_roots) {
        if (!r.empty()) roots.emplace_back(r);
    }
    if (extra_search_roots.empty()) {
        roots = {
            fs::path("/run/archiso/airootfs"),
            fs::path("/run/archiso/bootmnt"),
            fs::path("/run/finn/recovery"),
            fs::path("/recovery"),
            fs::path("/var/lib/finn/recovery"),
            fs::path("/finnos-iso"),
        };
    }

    auto find_kernel_near = [&](const fs::path& base) -> std::string {
        const std::vector<fs::path> cands = {
            base / "finn" / "boot" / arch_s / "vmlinuz-linux",
            base / "finn" / "boot" / arch_s / "vmlinuz-linux-aarch64",
            base / "vmlinuz-linux",
            base / "boot" / "vmlinuz-linux",
            fs::path("/run/archiso/bootmnt/finn/boot") / arch_s / "vmlinuz-linux",
            fs::path("/run/archiso/bootmnt/finn/boot") / arch_s / "vmlinuz-linux-aarch64",
        };
        for (const auto& k : cands) {
            if (fs::is_regular_file(k, ec)) return k.string();
        }
        return {};
    };

    for (const auto& root : roots) {
        if (!fs::exists(root, ec)) continue;

        // 1. Live unpacked squashfs root directory (e.g. /run/archiso/airootfs)
        if (fs::is_directory(root / "usr" / "bin", ec) &&
            fs::is_directory(root / "var" / "lib" / "pacman" / "local", ec)) {
            info.found = true;
            info.kind = OfflineImageKind::LiveSquashfsRoot;
            info.source_path = root.string();
            info.label = "Live Media Image";
            info.kernel_path = find_kernel_near(root.parent_path() / "bootmnt");
            const fs::path sha = root.parent_path() / "bootmnt" / "finn" / arch_s / "airootfs.sha512";
            const fs::path sfs = root.parent_path() / "bootmnt" / "finn" / arch_s / "airootfs.sfs";
            if (fs::is_regular_file(sha, ec) && fs::is_regular_file(sfs, ec)) {
                info.checksum_path = sha.string();
                info.size_bytes = fs::file_size(sfs, ec);
            }
            return info;
        }

        // 2. Squashfs image inside ISO layout (<root>/finn/<arch>/airootfs.sfs)
        const fs::path iso_sfs = root / "finn" / arch_s / "airootfs.sfs";
        if (fs::is_regular_file(iso_sfs, ec)) {
            info.found = true;
            info.kind = OfflineImageKind::SquashfsFile;
            info.source_path = iso_sfs.string();
            info.label = "Installation Media SquashFS";
            info.size_bytes = fs::file_size(iso_sfs, ec);
            info.kernel_path = find_kernel_near(root);
            const fs::path sha = root / "finn" / arch_s / "airootfs.sha512";
            if (fs::is_regular_file(sha, ec)) info.checksum_path = sha.string();
            return info;
        }

        // 3. Dedicated Recovery Partition squashfs (<root>/finnos.sfs or <root>/airootfs.sfs)
        for (const char* name : {"finnos.sfs", "recovery.sfs", "airootfs.sfs"}) {
            const fs::path cand = root / name;
            if (fs::is_regular_file(cand, ec)) {
                info.found = true;
                info.kind = OfflineImageKind::RecoveryPartitionSquashfs;
                info.source_path = cand.string();
                info.label = "Offline Recovery Partition Image";
                info.size_bytes = fs::file_size(cand, ec);
                info.kernel_path = find_kernel_near(root);
                fs::path sha = cand;
                sha.replace_extension(".sha512");
                if (fs::is_regular_file(sha, ec)) info.checksum_path = sha.string();
                return info;
            }
        }

        // 4. Local rootfs tarball (<root>/finnos-rootfs.tar.zst)
        const fs::path tar = root / "finnos-rootfs.tar.zst";
        if (fs::is_regular_file(tar, ec)) {
            info.found = true;
            info.kind = OfflineImageKind::RootfsTarball;
            info.source_path = tar.string();
            info.label = "Offline Recovery Archive";
            info.size_bytes = fs::file_size(tar, ec);
            info.kernel_path = find_kernel_near(root);
            const fs::path sha = root / "finnos-rootfs.tar.zst.sha512";
            if (fs::is_regular_file(sha, ec)) info.checksum_path = sha.string();
            return info;
        }
    }

    info.found = false;
    info.integrity_detail = "No offline FinnOS image found on live media or recovery partition.";
    return info;
}

bool verify_offline_image(OfflineImageInfo& image) {
    image.integrity_checked = true;
    image.integrity_ok = false;
    std::error_code ec;

    if (!image.found || image.source_path.empty()) {
        image.integrity_detail = "No offline FinnOS image is available.";
        return false;
    }

    // If a SHA-512 sidecar exists, cryptographically verify the underlying image file!
    if (!image.checksum_path.empty() && fs::is_regular_file(image.checksum_path, ec)) {
        std::ifstream sf(image.checksum_path);
        std::string line;
        std::getline(sf, line);
        std::istringstream iss(line);
        std::string expected_hex;
        iss >> expected_hex;
        expected_hex = to_lower(trim(expected_hex));
        if (expected_hex.size() != 128) {
            image.integrity_detail = "Malformed SHA-512 checksum file: " + image.checksum_path;
            return false;
        }

        // Determine which concrete archive file the sidecar hashes.
        fs::path file_to_hash(image.source_path);
        if (image.kind == OfflineImageKind::LiveSquashfsRoot) {
            file_to_hash = fs::path(image.checksum_path).parent_path() / "airootfs.sfs";
        }
        std::string actual_hex;
        std::string err;
        if (!sha512_file_hex(file_to_hash.string(), &actual_hex, &err)) {
            image.integrity_detail = err;
            return false;
        }
        if (actual_hex != expected_hex) {
            image.integrity_detail = "SHA-512 mismatch on " + file_to_hash.filename().string() +
                                     " (image is corrupted or tampered).";
            return false;
        }
        image.integrity_ok = true;
        image.integrity_detail = "SHA-512 verified (" + actual_hex.substr(0, 16) + "...)";
        return true;
    }

    // Without a checksum sidecar, verify real structural integrity (never rubber-stamp).
    if (image.kind == OfflineImageKind::LiveSquashfsRoot) {
        const fs::path root(image.source_path);
        if (!fs::is_directory(root / "usr" / "bin", ec) ||
            !fs::is_directory(root / "var" / "lib" / "pacman" / "local", ec)) {
            image.integrity_detail = "Live root image is missing /usr/bin or package database.";
            return false;
        }
        image.integrity_ok = true;
        image.integrity_detail = "Live image structure verified (no .sha512 sidecar present)";
        return true;
    }

    if (image.kind == OfflineImageKind::SquashfsFile ||
        image.kind == OfflineImageKind::RecoveryPartitionSquashfs) {
        // Verify SquashFS magic bytes ("hsqs" little-endian or "sqsh" big-endian).
        std::ifstream f(image.source_path, std::ios::binary);
        char magic[4] = {};
        if (!f || !f.read(magic, 4)) {
            image.integrity_detail = "Cannot read SquashFS header from " + image.source_path;
            return false;
        }
        const bool ok_magic = (std::memcmp(magic, "hsqs", 4) == 0 ||
                               std::memcmp(magic, "sqsh", 4) == 0);
        if (!ok_magic) {
            image.integrity_detail = "Invalid SquashFS header in " + image.source_path;
            return false;
        }
        image.integrity_ok = true;
        image.integrity_detail = "SquashFS header verified (no .sha512 sidecar present)";
        return true;
    }

    if (image.kind == OfflineImageKind::RootfsTarball) {
        // Verify zstd frame magic (0x28 0xB5 0x2F 0xFD).
        std::ifstream f(image.source_path, std::ios::binary);
        unsigned char magic[4] = {};
        if (!f || !f.read(reinterpret_cast<char*>(magic), 4)) {
            image.integrity_detail = "Cannot read zstd archive header from " + image.source_path;
            return false;
        }
        if (!(magic[0] == 0x28 && magic[1] == 0xB5 && magic[2] == 0x2F && magic[3] == 0xFD)) {
            image.integrity_detail = "Invalid zstd archive header in " + image.source_path;
            return false;
        }
        image.integrity_ok = true;
        image.integrity_detail = "zstd archive header verified (no .sha512 sidecar present)";
        return true;
    }

    image.integrity_detail = "Unknown offline image format.";
    return false;
}

InstallPlan plan_install(const InstallRequest& req,
                         const std::vector<DiskInfo>& disks) {
    HostEnvironment default_env;
    default_env.firmware = FirmwareMode::UEFI;
    return plan_install(req, disks, default_env);
}

InstallPlan plan_install(const InstallRequest& req,
                         const std::vector<DiskInfo>& disks,
                         const HostEnvironment& env, PlanText translate) {
    InstallPlan plan;
    plan.mode = req.mode;
    plan.firmware = env.firmware;

    if (!req.confirmed) {
        plan.error = translate("RecoveryPlan", "Explicit confirmation is required before modifying storage.");
        return plan;
    }

    if (env.owner_signed_live &&
        (env.firmware != FirmwareMode::UEFI || req.mode != InstallMode::CleanErase ||
         req.preferred_table != PartitionTableKind::GPT || req.create_recovery_partition ||
         !req.offline_only)) {
        plan.error = translate("RecoveryPlan",
            "This Secure Boot image requires a single-system, clean GPT installation in UEFI mode.");
        return plan;
    }

    // If caller explicitly verified an offline image and it failed integrity, refuse immediately.
    if (req.mode != InstallMode::RepairBootloader &&
        env.image.integrity_checked && !env.image.integrity_ok) {
        plan.error = insert_values(
            translate("RecoveryPlan", "Offline OS image integrity verification failed: %1"),
            {env.image.integrity_detail});
        return plan;
    }

    auto resolve_esp = [&](const DiskInfo& disk) -> const PartitionInfo* {
        if (env.firmware != FirmwareMode::UEFI) return nullptr;
        const auto& path = req.esp_partition.empty() ? disk.esp_partition_path : req.esp_partition;
        auto usable = [&](const DiskInfo& owner, const PartitionInfo& part) {
            const bool local = owner.path == disk.path;
            return part.is_esp && !part.is_recovery_part && !part.is_bios_boot && !is_ab_volume(part) &&
                   !part.read_only && part.mountpoint.empty() && !owner.read_only &&
                   !owner.is_live_medium &&
                   (local || (!owner.removable && owner.transport != "usb")) &&
                   (is_fat_esp(part) || (local && part.fstype.empty()));
        };
        if (!path.empty()) {
            const DiskInfo* owner = nullptr;
            const auto* part = find_partition(disks, path, &owner);
            if (!part || !usable(*owner, *part)) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Cannot use %1 as an EFI System Partition. Check the partition type, filesystem and mount status."),
                    {path});
                return nullptr;
            }
            return part;
        }
        // Sharing an existing internal ESP is supported. Never format another disk.
        for (const auto& other : disks) {
            if (other.path == disk.path) continue;
            for (const auto& part : other.partitions) {
                if (usable(other, part)) return &part;
            }
        }
        return nullptr;
    };

    auto plan_existing_esp = [&](const PartitionInfo& esp, PartitionTableKind table,
                                 EspAction& action, BootloaderStrategy& strategy) {
        const bool boot = table != PartitionTableKind::MBR && esp_is_spacious_for_boot_mount(esp);
        strategy = boot ? BootloaderStrategy::SystemdBoot : BootloaderStrategy::GrubUefi;
        if (esp.fstype.empty()) {
            action = EspAction::FormatExistingEsp;
            plan.auto_fixes.push_back(insert_values(
                translate("RecoveryPlan", "Check that EFI partition %1 is blank before formatting it as FAT32."),
                {esp.path}));
        } else if (boot) {
            action = EspAction::UseExistingAtBoot;
        } else {
            action = EspAction::UseExistingAtBootEfi;
            plan.auto_fixes.push_back(insert_values(
                translate("RecoveryPlan", "Mount %1 at /boot/efi with GRUB UEFI and keep the kernel on the FinnOS root."),
                {esp.path}));
        }
    };

    auto confirm_targets = [&](const DiskInfo& disk, const PartitionInfo* esp = nullptr) {
        plan.reviewed_disks.push_back(disk);
        auto& args = plan.finn_install_args;
        if (!disk.disk_sequence.empty()) {
            args.insert(args.end(), {"--disk-seq", disk.disk_sequence});
        }
        if (esp && (plan.esp_action == EspAction::UseExistingAtBoot ||
                    plan.esp_action == EspAction::UseExistingAtBootEfi ||
                    plan.esp_action == EspAction::FormatExistingEsp)) {
            args.insert(args.end(), {"--esp-part", esp->path});
            const DiskInfo* owner = nullptr;
            find_partition(disks, esp->path, &owner);
            if (owner) {
                if (owner != &disk) plan.reviewed_disks.push_back(*owner);
                if (!owner->disk_sequence.empty()) {
                    args.insert(args.end(), {"--esp-disk-seq", owner->disk_sequence});
                }
            }
        }
        args.push_back("--yes");
    };

    switch (req.mode) {
        case InstallMode::CleanErase:
        case InstallMode::CleanEraseAB: {
            const DiskInfo* disk = find_disk(disks, req.target_disk);
            if (!disk) {
                plan.error = translate("RecoveryPlan", "Select a valid target disk.");
                return plan;
            }
            if (disk->is_live_medium) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Cannot erase the active live/recovery medium (%1)."),
                    {disk->path});
                return plan;
            }
            if (disk->read_only) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Target disk %1 is read-only."),
                    {disk->path});
                return plan;
            }
            const bool low = is_low_storage_tier(*disk);
            const char* esp_label = env.owner_signed_live ? "1024 MiB" : low ? "256 MiB" : "512 MiB";
            const std::uint64_t min_disk = low ? kMinLowTierDiskBytes : kMinFinnRootBytes;
            if (disk->size_bytes == 0) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Cannot determine disk capacity for %1. Refusing to erase."),
                    {disk->path});
                return plan;
            }
            if (disk->size_bytes < min_disk) {
                plan.error = low
                    ? translate("RecoveryPlan",
                        "Target disk is smaller than the 8 GB minimum for eMMC, SD, and USB flash.")
                    : translate("RecoveryPlan", "Target disk is smaller than the 12 GiB minimum for FinnOS.");
                return plan;
            }
            if (req.mode == InstallMode::CleanEraseAB && disk->size_bytes < kMinAbDiskBytes) {
                plan.error = translate("RecoveryPlan",
                    "A/B slots require at least 14 GiB. The selected image may need more space.");
                return plan;
            }

            // A/B OTA always uses GPT (PARTLABEL=FINNOS_A/B); CleanErase respects
            // GPT (default, boots BOTH UEFI and Legacy BIOS) or explicit MBR.
            const PartitionTableKind table =
                (req.mode == InstallMode::CleanEraseAB)
                    ? PartitionTableKind::GPT
                    : (req.preferred_table == PartitionTableKind::MBR
                           ? PartitionTableKind::MBR
                           : PartitionTableKind::GPT);

            const bool make_recovery =
                req.create_recovery_partition && disk->size_bytes >= kMinDiskForRecoveryPartBytes;

            plan.valid = true;
            plan.target_table = table;
            plan.esp_action = (table == PartitionTableKind::GPT || env.firmware == FirmwareMode::UEFI)
                ? EspAction::CreateNewTableWithEsp
                : EspAction::None;
            plan.bootloader = (table == PartitionTableKind::GPT)
                ? BootloaderStrategy::HybridUefiAndBios
                : (env.firmware == FirmwareMode::UEFI
                       ? BootloaderStrategy::GrubUefi
                       : BootloaderStrategy::GrubBios);
            if (env.owner_signed_live) plan.bootloader = BootloaderStrategy::ShimUki;
            plan.need_bios_boot = (table == PartitionTableKind::GPT && !env.owner_signed_live);
            plan.create_recovery_partition = make_recovery;

            if (req.mode == InstallMode::CleanEraseAB) {
                plan.summary = insert_values(
                    translate("RecoveryPlan", "Erase %1 and install FinnOS offline with GPT A/B OTA slots (FINNOS_A / FINNOS_B / FINNOS_DATA)."),
                    {disk->path});
            } else if (env.owner_signed_live) {
                plan.summary = insert_values(
                    translate("RecoveryPlan", "Erase %1 and install one GPT system with a 1024 MiB EFI partition and an owner-signed UKI."),
                    {disk->path});
            } else if (table == PartitionTableKind::MBR) {
                plan.summary = insert_values(
                    translate("RecoveryPlan", "Erase %1 and install FinnOS offline with MBR partition table (%2)."),
                    {disk->path, firmware_mode_label(env.firmware)});
            } else {
                plan.summary = insert_values(
                    translate("RecoveryPlan", "Erase %1 and install FinnOS offline (GPT: %2 FAT32 ESP + 1 MiB BIOS Boot + ext4 root)."),
                    {disk->path, esp_label});
            }

            plan.warnings.push_back(insert_values(
                translate("RecoveryPlan", "All existing partitions and data on %1 will be permanently erased."),
                {disk->path}));
            plan.warnings.push_back(translate("RecoveryPlan",
                "Language, Wi-Fi, user account, hostname, and appearance will be configured on first boot in OOBE."));

            if (req.mode == InstallMode::CleanEraseAB) {
                plan.steps.push_back(translate("RecoveryPlan",
                    "Check space for both system slots and an unpacked update before erasing the disk"));
            }
            if (env.owner_signed_live) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Verify the signed USB payload before erasing %1"),
                    {disk->path}));
                plan.steps.push_back(translate("RecoveryPlan",
                    "Create GPT with a 1024 MiB FAT32 EFI partition, 1 MiB reserved and an ext4 root"));
            } else if (table == PartitionTableKind::GPT) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Create clean GPT partition table on %1"),
                    {disk->path}));
                plan.steps.push_back(req.mode == InstallMode::CleanEraseAB
                    ? translate("RecoveryPlan",
                        "Format 1024 MiB FAT32 ESP + 1 MiB BIOS Boot + FINNOS_A, FINNOS_B, FINNOS_DATA ext4 volumes")
                    : insert_values(
                        translate("RecoveryPlan", "Format %1 FAT32 ESP + 1 MiB BIOS Boot + ext4 root volume"),
                        {esp_label}));
            } else {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Create clean MBR partition table on %1"),
                    {disk->path}));
                plan.steps.push_back(env.firmware == FirmwareMode::UEFI
                    ? insert_values(
                        translate("RecoveryPlan", "Format %1 FAT32 EFI partition (0xef) + ext4 root partition"),
                        {esp_label})
                    : translate("RecoveryPlan", "Format bootable ext4 root partition"));
            }
            if (make_recovery) {
                plan.steps.push_back(translate("RecoveryPlan",
                    "Create FINNOS_RECOVERY partition and copy verified offline OS image"));
            }
            plan.steps.push_back(translate("RecoveryPlan",
                "Deploy FinnOS directly from local offline image (zero internet required)"));
            if (env.owner_signed_live) {
                plan.steps.push_back(translate("RecoveryPlan",
                    "Install and verify shim, MokManager and the owner-signed UEFI system image"));
            } else {
                plan.steps.push_back(table == PartitionTableKind::GPT
                    ? translate("RecoveryPlan",
                        "Install FinnOS UEFI (finn-boot / systemd-boot) + BIOS (GRUB) bootloaders and mark first-boot OOBE pending")
                    : (env.firmware == FirmwareMode::UEFI
                        ? translate("RecoveryPlan",
                            "Install GRUB UEFI bootloader on MBR ESP and mark first-boot OOBE pending")
                        : translate("RecoveryPlan",
                            "Install GRUB BIOS bootloader on MBR and mark first-boot OOBE pending")));
            }

            plan.finn_install_args = {
                "--disk", disk->path,
                "--mode", "clean",
                "--table", std::string(partition_table_id(table)),
            };
            if (req.mode == InstallMode::CleanEraseAB) {
                plan.finn_install_args.push_back("--ab-slots");
            }
            if (make_recovery) {
                plan.finn_install_args.push_back("--create-recovery-part");
            }
            attach_offline_image_args(plan, req, env);
            if (!env.owner_signed_live) {
                apply_low_tier_install(plan, *disk, req.mode == InstallMode::CleanEraseAB, translate);
            }
            confirm_targets(*disk);
            return plan;
        }

        case InstallMode::DualBootFreeSpace: {
            const DiskInfo* disk = find_disk(disks, req.target_disk);
            if (!disk) {
                plan.error = translate("RecoveryPlan",
                    "Select a valid target disk with unallocated free space.");
                return plan;
            }
            if (disk->is_live_medium) {
                plan.error = translate("RecoveryPlan", "Cannot partition the active live/recovery medium.");
                return plan;
            }
            if (disk->read_only) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Target disk %1 is read-only."),
                    {disk->path});
                return plan;
            }

            if ((req.free_start_mb == 0) != (req.free_size_mb == 0)) {
                plan.error = translate("RecoveryPlan",
                    "Provide both a start and a size for the requested free region.");
                return plan;
            }
            std::uint64_t start_mb = 0;
            std::uint64_t size_mb = 0;
            bool inside_ext = false;
            for (const auto& region : disk->free_regions) {
                if (region.end_bytes <= region.start_bytes ||
                    region.end_bytes - region.start_bytes != region.size_bytes ||
                    (disk->size_bytes && region.end_bytes > disk->size_bytes) ||
                    region.end_bytes > std::numeric_limits<std::int64_t>::max()) continue;
                const auto first = std::max<std::uint64_t>(1, region.start_bytes / kMiB +
                                                              (region.start_bytes % kMiB != 0));
                const auto limit = region.end_bytes / kMiB;
                if (limit <= first) continue;
                if (req.free_size_mb) {
                    if (req.free_start_mb < first || req.free_start_mb >= limit ||
                        req.free_size_mb > limit - req.free_start_mb) continue;
                    start_mb = req.free_start_mb;
                    size_mb = req.free_size_mb;
                } else if (limit - first > size_mb) {
                    start_mb = first;
                    size_mb = limit - first;
                } else {
                    continue;
                }
                inside_ext = region.inside_extended;
            }
            if (!size_mb) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "No matching unallocated region on %1. Refresh the disk list."),
                    {disk->path});
                return plan;
            }
            const auto region_bytes = size_mb * kMiB;

            const PartitionTableKind table =
                (disk->table_kind == PartitionTableKind::None)
                    ? PartitionTableKind::GPT
                    : disk->table_kind;

            const PartitionInfo* esp = resolve_esp(*disk);
            if (!plan.error.empty()) return plan;
            EspAction esp_act = EspAction::None;
            BootloaderStrategy strat = BootloaderStrategy::GrubBios;
            bool need_bios_boot = false;
            int parts_needed = 1; // ext4 root

            if (env.firmware == FirmwareMode::UEFI) {
                if (esp) {
                    plan_existing_esp(*esp, table, esp_act, strat);
                } else {
                    esp_act = EspAction::CreateNewEspFromFreeSpace;
                    strat = (table == PartitionTableKind::GPT)
                        ? BootloaderStrategy::SystemdBoot
                        : BootloaderStrategy::GrubUefi;
                    ++parts_needed;
                    plan.auto_fixes.push_back(insert_values(
                        translate("RecoveryPlan", "No EFI System Partition found — Recovery Mode will automatically create a %1 FAT32 EFI partition."),
                        {new_esp_label(*disk)}));
                }
            } else {
                // Legacy BIOS
                strat = BootloaderStrategy::GrubBios;
                if (table == PartitionTableKind::GPT && !disk->has_bios_boot) {
                    need_bios_boot = true;
                    ++parts_needed;
                    plan.auto_fixes.push_back(translate("RecoveryPlan",
                        "GPT disk has no BIOS Boot partition — Recovery Mode will automatically create a 2 MiB BIOS Boot (ef02) partition."));
                }
            }

            const std::uint64_t required_bytes =
                minimum_install_bytes(*disk) +
                (esp_act == EspAction::CreateNewEspFromFreeSpace ? install_esp_bytes(*disk) : 0ULL) +
                (need_bios_boot ? 2ULL * kMiB : 0ULL);
            if (region_bytes < required_bytes) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Unallocated space (%1) is smaller than the %2 required."),
                    {format_bytes(region_bytes), format_bytes(required_bytes)});
                return plan;
            }

            std::string mbr_err;
            if (!mbr_can_add_partitions(*disk, parts_needed, inside_ext, &mbr_err, translate)) {
                plan.error = mbr_err;
                return plan;
            }

            plan.valid = true;
            plan.target_table = table;
            plan.esp_action = esp_act;
            plan.bootloader = strat;
            plan.need_bios_boot = need_bios_boot;
            plan.summary = insert_values(
                translate("RecoveryPlan", "Install FinnOS offline into %1 of unallocated space on %2 alongside existing OSes."),
                {format_bytes(size_mb * kMiB), disk->path});
            plan.warnings.push_back(translate("RecoveryPlan",
                "Existing system partitions are preserved. EFI boot files may change."));
            plan.warnings.push_back(translate("RecoveryPlan",
                "Personal setup (user account, language, Wi-Fi) runs on first boot in OOBE."));

            if (esp_act == EspAction::FormatExistingEsp) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Format blank EFI partition %1 as FAT32"),
                    {esp->path}));
            } else if (esp_act == EspAction::CreateNewEspFromFreeSpace) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Create %1 FAT32 EFI System Partition in unallocated space on %2"),
                    {new_esp_label(*disk), disk->path}));
            }
            if (need_bios_boot) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Create 2 MiB BIOS Boot (ef02) partition on GPT disk %1"),
                    {disk->path}));
            }
            plan.steps.push_back(insert_values(
                translate("RecoveryPlan", "Create and format ext4 FinnOS root partition in unallocated space on %1"),
                {disk->path}));
            if (esp && (esp_act == EspAction::UseExistingAtBoot || esp_act == EspAction::UseExistingAtBootEfi)) {
                plan.steps.push_back(esp_act == EspAction::UseExistingAtBoot
                    ? insert_values(
                        translate("RecoveryPlan", "Share existing EFI partition %1 at /mnt/boot without formatting"),
                        {esp->path})
                    : insert_values(
                        translate("RecoveryPlan", "Share existing EFI partition %1 at /mnt/boot/efi without formatting"),
                        {esp->path}));
            }
            plan.steps.push_back(translate("RecoveryPlan",
                "Deploy FinnOS offline from local recovery/live image"));
            plan.steps.push_back(translate("RecoveryPlan",
                "Install dual-boot bootloader preserving Windows, macOS, and Linux entries"));

            plan.finn_install_args = {
                "--disk", disk->path,
                "--mode", "dualboot-free",
                "--free-start-mb", std::to_string(start_mb),
                "--free-end-mb", std::to_string(start_mb + size_mb),
                "--esp-action", std::string(esp_action_id(esp_act)),
            };
            if (need_bios_boot) {
                plan.finn_install_args.push_back("--need-bios-boot");
            }
            attach_offline_image_args(plan, req, env);
            apply_low_tier_install(plan, *disk, false, translate);
            confirm_targets(*disk, esp);
            return plan;
        }

        case InstallMode::DualBootResize: {
            const DiskInfo* disk = nullptr;
            const PartitionInfo* part = find_partition(disks, req.resize_partition, &disk);
            if (!part || !disk) {
                plan.error = translate("RecoveryPlan", "Select an existing partition to shrink for dual-boot.");
                return plan;
            }
            if (disk->is_live_medium) {
                plan.error = translate("RecoveryPlan", "Cannot partition the active live/recovery medium.");
                return plan;
            }
            if (disk->read_only) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Target disk %1 is read-only."),
                    {disk->path});
                return plan;
            }
            if (part->read_only || !part->mountpoint.empty()) {
                plan.error = translate("RecoveryPlan", "Select an unmounted, writable partition to resize.");
                return plan;
            }
            if (!part->can_shrink) {
                plan.error = part->shrink_reason.empty()
                    ? insert_values(
                        translate("RecoveryPlan", "Partition %1 cannot be shrunk safely."),
                        {part->path})
                    : part->shrink_reason;
                return plan;
            }

            const PartitionTableKind table =
                (disk->table_kind == PartitionTableKind::None)
                    ? PartitionTableKind::GPT
                    : disk->table_kind;

            const PartitionInfo* esp = resolve_esp(*disk);
            if (!plan.error.empty()) return plan;
            EspAction esp_act = EspAction::None;
            BootloaderStrategy strat = BootloaderStrategy::GrubBios;
            bool need_bios_boot = false;
            int parts_needed = 1; // New FinnOS root partition

            if (env.firmware == FirmwareMode::UEFI) {
                if (esp) {
                    plan_existing_esp(*esp, table, esp_act, strat);
                } else {
                    // Carve an ESP from the freed dual-boot space on UEFI. Lower-tier
                    // drives use 256 MiB so the system root still fits.
                    esp_act = EspAction::CreateNewEspFromFreeSpace;
                    strat = (table == PartitionTableKind::GPT)
                        ? BootloaderStrategy::SystemdBoot
                        : BootloaderStrategy::GrubUefi;
                    ++parts_needed;
                    plan.auto_fixes.push_back(insert_values(
                        translate("RecoveryPlan", "No EFI System Partition detected on UEFI system — Recovery Mode will automatically generate a %1 FAT32 EFI partition."),
                        {new_esp_label(*disk)}));
                }
            } else {
                strat = BootloaderStrategy::GrubBios;
                if (table == PartitionTableKind::GPT && !disk->has_bios_boot) {
                    need_bios_boot = true;
                    ++parts_needed;
                    plan.auto_fixes.push_back(translate("RecoveryPlan",
                        "GPT disk has no BIOS Boot partition — Recovery Mode will automatically generate a 2 MiB BIOS Boot (ef02) partition."));
                }
            }

            if (req.resize_new_size_mb > part->size_bytes / kMiB) {
                plan.error = translate("RecoveryPlan", "Requested resize exceeds the original partition.");
                return plan;
            }
            const std::uint64_t new_bytes = req.resize_new_size_mb * kMiB;
            if (new_bytes < part->min_size_bytes) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Shrunk size must be at least %1."),
                    {format_bytes(part->min_size_bytes)});
                return plan;
            }
            const std::uint64_t extra_bytes =
                (esp_act == EspAction::CreateNewEspFromFreeSpace ? install_esp_bytes(*disk) : 0ULL) +
                (need_bios_boot ? 2ULL * kMiB : 0ULL);
            // The installer keeps four MiB past the filesystem and rounds
            // both ends inward. A logical MBR partition also needs an EBR.
            const auto offset = part->start_bytes % kMiB;
            const auto head = (kMiB - offset) % kMiB;
            const auto tail = (offset + part->size_bytes % kMiB) % kMiB;
            const bool logical = table == PartitionTableKind::MBR &&
                (part->is_logical || (!disk->has_extended_part &&
                                      disk->primary_part_count + parts_needed == 4));
            const auto min_freed = minimum_install_bytes(*disk) + extra_bytes + head + tail +
                                   (logical ? 5ULL : 4ULL) * kMiB;
            if (new_bytes >= part->size_bytes || (part->size_bytes - new_bytes) < min_freed) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Shrinking must free at least %1 for FinnOS."),
                    {format_bytes(min_freed)});
                return plan;
            }

            std::string mbr_err;
            if (!mbr_can_add_partitions(*disk, parts_needed, part->is_logical, &mbr_err, translate)) {
                plan.error = mbr_err;
                return plan;
            }

            plan.valid = true;
            plan.target_table = table;
            plan.esp_action = esp_act;
            plan.bootloader = strat;
            plan.need_bios_boot = need_bios_boot;
            if (env.firmware == FirmwareMode::UEFI && esp) {
                plan.summary = insert_values(
                    translate("RecoveryPlan", "Shrink %1 (%2) to %3, install FinnOS offline into %4 freed space, preserving ESP %5."),
                    {part->path, part->fstype, format_bytes(new_bytes),
                     format_bytes(part->size_bytes - new_bytes), esp->path});
            } else if (esp_act == EspAction::CreateNewEspFromFreeSpace) {
                plan.summary = insert_values(
                    translate("RecoveryPlan", "Shrink %1 (%2) to %3, install FinnOS offline into %4 freed space, and auto-create a %5 FAT32 EFI partition."),
                    {part->path, part->fstype, format_bytes(new_bytes),
                     format_bytes(part->size_bytes - new_bytes), new_esp_label(*disk)});
            } else {
                plan.summary = insert_values(
                    translate("RecoveryPlan", "Shrink %1 (%2) to %3, install FinnOS offline into %4 freed space (BIOS/MBR bootloader)."),
                    {part->path, part->fstype, format_bytes(new_bytes),
                     format_bytes(part->size_bytes - new_bytes)});
            }
            if (env.firmware == FirmwareMode::UEFI && esp && esp_act != EspAction::FormatExistingEsp) {
                plan.warnings.push_back(insert_values(
                    translate("RecoveryPlan", "Existing EFI bootloaders on %1 (Windows/macOS/Linux) will be preserved untouched."),
                    {esp->path}));
            }
            plan.warnings.push_back(translate("RecoveryPlan",
                "Any trailing recovery partition (e.g. Windows Recovery) will be preserved untouched."));
            plan.warnings.push_back(translate("RecoveryPlan",
                "User account, hostname, Wi-Fi, and preferences will be set on first normal boot in OOBE."));

            plan.steps.push_back(insert_values(
                translate("RecoveryPlan", "Verify & shrink %1 (%2) to %3 MiB"),
                {part->path, part->fstype, std::to_string(req.resize_new_size_mb)}));
            if (esp_act == EspAction::CreateNewEspFromFreeSpace) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Automatically create %1 FAT32 EFI System Partition in freed space"),
                    {new_esp_label(*disk)}));
            }
            if (need_bios_boot) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Automatically create 2 MiB BIOS Boot (ef02) partition on %1"),
                    {disk->path}));
            }
            plan.steps.push_back(insert_values(
                translate("RecoveryPlan", "Create new ext4 FinnOS root partition in the freed space on %1"),
                {disk->path}));
            if (esp && esp_act == EspAction::UseExistingAtBoot) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Mount existing ESP %1 at /mnt/boot without formatting"),
                    {esp->path}));
            } else if (esp && esp_act == EspAction::UseExistingAtBootEfi) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Mount existing ESP %1 at /mnt/boot/efi without formatting (GRUB UEFI)"),
                    {esp->path}));
            } else if (esp && esp_act == EspAction::FormatExistingEsp) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Format uninitialized ESP %1 as FAT32"),
                    {esp->path}));
            } else if (env.firmware == FirmwareMode::LegacyBios) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Install BIOS/MBR GRUB bootloader on %1"),
                    {disk->path}));
            }
            plan.steps.push_back(translate("RecoveryPlan",
                "Deploy FinnOS offline from local recovery/live media and register dual-boot OSes"));

            plan.finn_install_args = {
                "--disk", disk->path,
                "--mode", "dualboot-resize",
                "--resize-part", part->path,
                "--resize-mb", std::to_string(req.resize_new_size_mb),
                "--esp-action", std::string(esp_action_id(esp_act)),
            };
            if (need_bios_boot) {
                plan.finn_install_args.push_back("--need-bios-boot");
            }
            attach_offline_image_args(plan, req, env);
            apply_low_tier_install(plan, *disk, false, translate);
            confirm_targets(*disk, esp);
            return plan;
        }

        case InstallMode::TargetPartition: {
            const DiskInfo* disk = nullptr;
            const PartitionInfo* part = find_partition(disks, req.target_partition, &disk);
            if (!part || !disk) {
                plan.error = translate("RecoveryPlan", "Select a target partition for FinnOS.");
                return plan;
            }
            if (disk->is_live_medium) {
                plan.error = translate("RecoveryPlan", "Cannot install onto the active live/recovery medium.");
                return plan;
            }
            if (disk->read_only) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Target disk %1 is read-only."),
                    {disk->path});
                return plan;
            }
            if (part->read_only || !part->mountpoint.empty() || part->is_esp ||
                part->is_bios_boot || part->is_extended || part->is_recovery_part || is_ab_volume(*part)) {
                plan.error = translate("RecoveryPlan",
                    "Select a writable, unmounted data partition for the FinnOS root.");
                return plan;
            }

            const PartitionTableKind table =
                (disk->table_kind == PartitionTableKind::None)
                    ? PartitionTableKind::GPT
                    : disk->table_kind;

            const PartitionInfo* esp = resolve_esp(*disk);
            if (!plan.error.empty()) return plan;
            EspAction esp_act = EspAction::None;
            BootloaderStrategy strat = BootloaderStrategy::GrubBios;
            bool need_bios_boot = false;
            int extra_parts = 0;

            if (env.firmware == FirmwareMode::UEFI) {
                if (esp) {
                    plan_existing_esp(*esp, table, esp_act, strat);
                } else {
                    const FreeRegion* free_esp = find_best_free_region(*disk, install_esp_bytes(*disk) + 4ULL * kMiB);
                    if (free_esp) {
                        esp_act = EspAction::CreateNewEspFromFreeSpace;
                        plan.auto_fixes.push_back(insert_values(
                            translate("RecoveryPlan", "No EFI System Partition found — Recovery Mode will automatically create a %1 FAT32 EFI partition in free space."),
                            {new_esp_label(*disk)}));
                    } else {
                        esp_act = EspAction::SplitTargetForEsp;
                        plan.auto_fixes.push_back(insert_values(
                            translate("RecoveryPlan", "No EFI System Partition found — Recovery Mode will automatically carve a %1 FAT32 EFI partition from %2."),
                            {new_esp_label(*disk), part->path}));
                    }
                    strat = (table == PartitionTableKind::GPT)
                        ? BootloaderStrategy::SystemdBoot
                        : BootloaderStrategy::GrubUefi;
                    ++extra_parts;
                }
            } else {
                strat = BootloaderStrategy::GrubBios;
                if (table == PartitionTableKind::GPT && !disk->has_bios_boot) {
                    need_bios_boot = true;
                    ++extra_parts;
                    plan.auto_fixes.push_back(translate("RecoveryPlan",
                        "GPT disk has no BIOS Boot partition — Recovery Mode will automatically carve a 2 MiB BIOS Boot (ef02) partition."));
                }
            }

            const std::uint64_t min_part_bytes =
                minimum_install_bytes(*disk) +
                (esp_act == EspAction::SplitTargetForEsp ? install_esp_bytes(*disk) : 0ULL) +
                (need_bios_boot ? 2ULL * kMiB : 0ULL);
            if (part->size_bytes > 0 && part->size_bytes < min_part_bytes) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Selected partition is smaller than the %1 minimum required."),
                    {format_bytes(min_part_bytes)});
                return plan;
            }

            std::string mbr_err;
            if (extra_parts > 0 && !mbr_can_add_partitions(*disk, extra_parts, part->is_logical, &mbr_err, translate)) {
                plan.error = mbr_err;
                return plan;
            }

            plan.valid = true;
            plan.target_table = table;
            plan.esp_action = esp_act;
            plan.bootloader = strat;
            plan.need_bios_boot = need_bios_boot;
            if (esp) {
                plan.summary = insert_values(
                    translate("RecoveryPlan", "Format %1 as ext4, install FinnOS offline, sharing ESP %2."),
                    {part->path, esp->path});
            } else if (esp_act == EspAction::SplitTargetForEsp || esp_act == EspAction::CreateNewEspFromFreeSpace) {
                plan.summary = insert_values(
                    translate("RecoveryPlan", "Format %1 as ext4, install FinnOS offline, and auto-generate a %2 FAT32 EFI partition."),
                    {part->path, new_esp_label(*disk)});
            } else {
                plan.summary = insert_values(
                    translate("RecoveryPlan", "Format %1 as ext4, install FinnOS offline (BIOS/MBR bootloader)."),
                    {part->path});
            }
            plan.warnings.push_back(insert_values(
                translate("RecoveryPlan", "Data on %1 will be erased; other partitions are preserved."),
                {part->path}));

            if (esp_act == EspAction::FormatExistingEsp) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Format blank EFI partition %1 as FAT32"),
                    {esp->path}));
            }
            if (esp_act == EspAction::SplitTargetForEsp) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Automatically split %1 into %2 FAT32 ESP + ext4 FinnOS root"),
                    {part->path, new_esp_label(*disk)}));
            } else if (esp_act == EspAction::CreateNewEspFromFreeSpace) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Automatically create %1 FAT32 ESP in unallocated space on %2"),
                    {new_esp_label(*disk), disk->path}));
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Format %1 as ext4 (label finnos)"),
                    {part->path}));
            } else {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Format %1 as ext4 (label finnos)"),
                    {part->path}));
            }
            if (need_bios_boot) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Automatically create 2 MiB BIOS Boot (ef02) partition on %1"),
                    {disk->path}));
            }
            if (esp && esp_act == EspAction::UseExistingAtBoot) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Mount existing ESP %1 at /mnt/boot without formatting"),
                    {esp->path}));
            } else if (esp && esp_act == EspAction::UseExistingAtBootEfi) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Mount existing ESP %1 at /mnt/boot/efi without formatting"),
                    {esp->path}));
            }
            plan.steps.push_back(translate("RecoveryPlan",
                "Deploy FinnOS offline from local recovery/live image"));
            plan.steps.push_back(translate("RecoveryPlan", "Register FinnOS + existing OSes in bootloader"));

            plan.finn_install_args = {
                "--disk", disk->path,
                "--mode", "partition",
                "--root-part", part->path,
                "--esp-action", std::string(esp_action_id(esp_act)),
            };
            if (need_bios_boot) {
                plan.finn_install_args.push_back("--need-bios-boot");
            }
            attach_offline_image_args(plan, req, env);
            apply_low_tier_install(plan, *disk, false, translate);
            confirm_targets(*disk, esp);
            return plan;
        }

        case InstallMode::ReinstallPreserveData:
        case InstallMode::RepairBootloader: {
            const bool repair = req.mode == InstallMode::RepairBootloader;
            const bool uefi = env.firmware == FirmwareMode::UEFI;
            const DiskInfo* disk = nullptr;
            const PartitionInfo* part = find_partition(disks, req.target_partition, &disk);
            if (!part || !disk || disk->table_kind == PartitionTableKind::None) {
                plan.error = translate("RecoveryPlan", "Select an existing FinnOS root on a GPT or MBR disk.");
                return plan;
            }
            if (disk->is_live_medium) {
                plan.error = translate("RecoveryPlan", "Cannot modify the active live or recovery medium.");
                return plan;
            }
            const auto fs = to_lower(part->fstype);
            if (fs != "ext4" && fs != "btrfs") {
                plan.error = translate("RecoveryPlan",
                    "Select an existing ext4 or Btrfs FinnOS root partition.");
                return plan;
            }
            if (disk->read_only || part->read_only || !part->mountpoint.empty() ||
                part->is_esp || part->is_bios_boot || part->is_recovery_part || part->is_extended || is_ab_volume(*part)) {
                plan.error = translate("RecoveryPlan", "Select an unmounted, writable FinnOS root partition.");
                return plan;
            }

            const PartitionInfo* esp = resolve_esp(*disk);
            if (!plan.error.empty()) return plan;
            plan.target_table = disk->table_kind;
            plan.bootloader = BootloaderStrategy::GrubBios;
            if (!uefi && disk->table_kind == PartitionTableKind::GPT && disk->has_bios_boot) {
                int entries = 0;
                for (const auto& p : disk->partitions) {
                    if (p.parttype != "21686148-6449-6e6f-744e-656564454649") continue;
                    if (++entries > 1 || !p.fstype.empty() || p.size_bytes < kMiB ||
                        p.read_only || !p.mountpoint.empty()) {
                        plan.error = translate("RecoveryPlan",
                            "Check the BIOS Boot partition. GRUB needs one writable partition of at least 1 MiB with no filesystem.");
                        return plan;
                    }
                }
            }
            if (esp) {
                plan_existing_esp(*esp, disk->table_kind, plan.esp_action, plan.bootloader);
                if (plan.esp_action == EspAction::FormatExistingEsp) {
                    plan.steps.push_back(insert_values(
                        translate("RecoveryPlan", "Format blank EFI partition %1 as FAT32"),
                        {esp->path}));
                }
            } else if (uefi || (disk->table_kind == PartitionTableKind::GPT && !disk->has_bios_boot)) {
                // Existing roots cannot be split to make room. Round both ends
                // inwards as the installer does before making a new partition.
                const auto required = uefi ? install_esp_bytes(*disk) / kMiB : 2;
                const bool room = std::any_of(disk->free_regions.begin(), disk->free_regions.end(),
                    [&](const FreeRegion& r) {
                        if (r.inside_extended || r.end_bytes <= r.start_bytes ||
                            r.end_bytes - r.start_bytes != r.size_bytes ||
                            (disk->size_bytes && r.end_bytes > disk->size_bytes)) return false;
                        const auto first = std::max<std::uint64_t>(1, r.start_bytes / kMiB + (r.start_bytes % kMiB != 0));
                        return r.end_bytes / kMiB >= first + required;
                    });
                if (!room || (disk->table_kind == PartitionTableKind::MBR && disk->primary_part_count >= 4)) {
                    plan.error = uefi
                        ? translate("RecoveryPlan",
                            "UEFI requires an EFI System Partition or enough free space to create one.")
                        : translate("RecoveryPlan",
                            "GPT requires a BIOS Boot partition or 2 MiB of aligned free space.");
                    return plan;
                }
                if (uefi) {
                    plan.esp_action = EspAction::CreateNewEspFromFreeSpace;
                    plan.bootloader = disk->table_kind == PartitionTableKind::MBR
                        ? BootloaderStrategy::GrubUefi : BootloaderStrategy::SystemdBoot;
                    plan.steps.push_back(insert_values(
                        translate("RecoveryPlan", "Create a %1 FAT32 EFI System Partition on %2"),
                        {new_esp_label(*disk), disk->path}));
                } else {
                    plan.need_bios_boot = true;
                    plan.steps.push_back(insert_values(
                        translate("RecoveryPlan", "Create a 2 MiB BIOS Boot partition in free space on %1"),
                        {disk->path}));
                }
                plan.auto_fixes.push_back(plan.steps.back());
            }

            plan.summary = repair
                ? insert_values(
                    translate("RecoveryPlan", "Repair the %1 bootloader on %2 for %3."),
                    {bootloader_strategy_id(plan.bootloader), esp ? esp->path : disk->path, part->path})
                : insert_values(
                    translate("RecoveryPlan", "Reinstall FinnOS on %1 while preserving /home, accounts, hostname and Wi-Fi profiles."),
                    {part->path});
            plan.steps.push_back(insert_values(
                translate("RecoveryPlan", "Check and mount %1 without formatting it"),
                {part->path}));
            if (uefi) {
                plan.steps.push_back(insert_values(
                    translate("RecoveryPlan", "Mount %1 at %2"),
                    {esp ? esp->path : translate("RecoveryPlan", "the new EFI partition"),
                     plan.bootloader == BootloaderStrategy::GrubUefi ? "/boot/efi" : "/boot"}));
            }
            if (!repair) plan.steps.push_back(translate("RecoveryPlan",
                "Refresh the kernel and system files while keeping user data"));
            plan.steps.push_back(translate("RecoveryPlan",
                "Rebuild initramfs and refresh the bootloader and filesystem table"));
            plan.finn_install_args = {
                "--disk", disk->path, "--mode", repair ? "repair-boot" : "reinstall",
                "--root-part", part->path, "--esp-action", std::string(esp_action_id(plan.esp_action)),
            };
            if (plan.need_bios_boot) plan.finn_install_args.push_back("--need-bios-boot");
            if (repair) {
                plan.finn_install_args.push_back("--firmware");
                plan.finn_install_args.push_back(std::string(firmware_mode_id(env.firmware)));
            } else {
                attach_offline_image_args(plan, req, env);
            }
            if (is_low_storage_tier(*disk)) plan.finn_install_args.push_back("--compact");
            confirm_targets(*disk, esp);
            plan.valid = true;
            return plan;
        }
    }

    plan.error = translate("RecoveryPlan", "Unsupported install mode.");
    return plan;
}

DiskOpPlan plan_disk_op(DiskOpKind op,
                        const PartitionInfo& part,
                        std::uint64_t new_size_mb,
                        const std::string& new_label, PlanText translate) {
    DiskOpPlan plan;
    if (!part.path.starts_with("/dev/") || part.is_extended) {
        plan.error = translate("RecoveryPlan", "Select a filesystem partition.");
        return plan;
    }
    if (part.read_only && op != DiskOpKind::FirstAidCheck && op != DiskOpKind::Unmount) {
        plan.error = insert_values(translate("RecoveryPlan", "%1 is read-only."), {part.path});
        return plan;
    }
    const std::string fs_l = to_lower(part.fstype);

    switch (op) {
        case DiskOpKind::FirstAidCheck:
        case DiskOpKind::FirstAidRepair: {
            const bool repair = (op == DiskOpKind::FirstAidRepair);
            if (!part.mountpoint.empty()) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Unmount %1 before running First Aid."),
                    {part.path});
                return plan;
            }
            if (fs_l == "ext4" || fs_l == "ext3" || fs_l == "ext2") {
                plan.valid = true;
                plan.program = "e2fsck";
                plan.args = {repair ? "-f" : "-fn", repair ? "-p" : part.path};
                if (repair) plan.args.push_back(part.path);
                plan.summary = repair
                    ? insert_values(translate("RecoveryPlan", "Repair ext filesystem on %1"), {part.path})
                    : insert_values(translate("RecoveryPlan", "Verify ext filesystem on %1"), {part.path});
            } else if (fs_l == "vfat" || fs_l == "fat32") {
                plan.valid = true;
                plan.program = "fsck.fat";
                plan.args = {repair ? "-a" : "-n", part.path};
                plan.summary = repair
                    ? insert_values(translate("RecoveryPlan", "Repair FAT32 volume %1"), {part.path})
                    : insert_values(translate("RecoveryPlan", "Verify FAT32 volume %1"), {part.path});
            } else if (fs_l == "ntfs") {
                plan.valid = true;
                plan.program = "ntfsfix";
                plan.args = repair ? std::vector<std::string>{part.path}
                                   : std::vector<std::string>{"--no-action", part.path};
                plan.summary = repair
                    ? insert_values(translate("RecoveryPlan", "Repair NTFS volume %1"), {part.path})
                    : insert_values(translate("RecoveryPlan", "Inspect NTFS volume %1"), {part.path});
            } else if (fs_l == "btrfs") {
                if (repair) {
                    plan.error = translate("RecoveryPlan",
                        "Automatic repair is unavailable for Btrfs. Run a read-only check first.");
                    return plan;
                }
                plan.valid = true;
                plan.program = "btrfs";
                plan.args = {"check", "--readonly", part.path};
                plan.summary = insert_values(translate("RecoveryPlan", "Verify Btrfs volume %1"), {part.path});
            } else {
                plan.error = insert_values(
                    translate("RecoveryPlan", "First Aid does not support filesystem type '%1'."),
                    {part.fstype});
            }
            return plan;
        }

        case DiskOpKind::FormatExt4:
            if (!part.mountpoint.empty()) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Unmount %1 before formatting."),
                    {part.path});
                return plan;
            }
            plan.valid = true;
            plan.program = "mkfs.ext4";
            plan.args = {"-F"};
            if (!new_label.empty()) { plan.args.push_back("-L"); plan.args.push_back(new_label); }
            plan.args.push_back(part.path);
            plan.summary = insert_values(translate("RecoveryPlan", "Format %1 as ext4"), {part.path});
            return plan;

        case DiskOpKind::FormatFat32:
            if (!part.mountpoint.empty()) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Unmount %1 before formatting."),
                    {part.path});
                return plan;
            }
            plan.valid = true;
            plan.program = "mkfs.vfat";
            plan.args = {"-F", "32"};
            if (!new_label.empty()) { plan.args.push_back("-n"); plan.args.push_back(new_label); }
            plan.args.push_back(part.path);
            plan.summary = insert_values(translate("RecoveryPlan", "Format %1 as FAT32"), {part.path});
            return plan;

        case DiskOpKind::FormatBtrfs:
            if (!part.mountpoint.empty()) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Unmount %1 before formatting."),
                    {part.path});
                return plan;
            }
            plan.valid = true;
            plan.program = "mkfs.btrfs";
            plan.args = {"-f"};
            if (!new_label.empty()) { plan.args.push_back("-L"); plan.args.push_back(new_label); }
            plan.args.push_back(part.path);
            plan.summary = insert_values(translate("RecoveryPlan", "Format %1 as btrfs"), {part.path});
            return plan;

        case DiskOpKind::Mount:
            if (!part.mountpoint.empty()) {
                plan.error = insert_values(
                    translate("RecoveryPlan", "%1 is already mounted at %2."),
                    {part.path, part.mountpoint});
                return plan;
            }
            plan.valid = true;
            plan.program = "mount";
            plan.args = {part.path, "/mnt/recovery-" + part.name};
            plan.summary = insert_values(
                translate("RecoveryPlan", "Mount %1 at /mnt/recovery-%2"),
                {part.path, part.name});
            return plan;

        case DiskOpKind::Unmount:
            if (part.mountpoint.empty()) {
                plan.error = insert_values(translate("RecoveryPlan", "%1 is not mounted."), {part.path});
                return plan;
            }
            plan.valid = true;
            plan.program = "umount";
            plan.args = {part.path};
            plan.summary = insert_values(translate("RecoveryPlan", "Unmount %1"), {part.path});
            return plan;

        case DiskOpKind::Resize:
            if (!part.can_shrink) {
                plan.error = part.shrink_reason;
                return plan;
            }
            if (!part.mountpoint.empty() && fs_l != "btrfs") {
                plan.error = insert_values(
                    translate("RecoveryPlan", "Unmount %1 before resizing."),
                    {part.path});
                return plan;
            }
            if (!new_size_mb || new_size_mb > part.size_bytes / kMiB ||
                new_size_mb * kMiB < part.min_size_bytes || new_size_mb * kMiB >= part.size_bytes) {
                plan.error = translate("RecoveryPlan", "Target resize size is out of safe range.");
                return plan;
            }
            if (fs_l == "btrfs" && !part.mountpoint.starts_with('/')) {
                plan.error = translate("RecoveryPlan", "Mount the selected Btrfs volume before resizing it.");
                return plan;
            }
            plan.valid = true;
            if (fs_l == "ntfs") {
                plan.program = "ntfsresize";
                plan.args = {"--size", std::to_string(new_size_mb * kMiB), part.path};
            } else if (fs_l == "btrfs") {
                plan.program = "btrfs";
                plan.args = {"filesystem", "resize", std::to_string(new_size_mb) + "M", part.mountpoint};
            } else {
                plan.program = "resize2fs";
                plan.args = {part.path, std::to_string(new_size_mb) + "M"};
            }
            plan.summary = insert_values(
                translate("RecoveryPlan", "Resize %1 to %2 MiB"),
                {part.path, std::to_string(new_size_mb)});
            return plan;
    }

    plan.error = translate("RecoveryPlan", "Unknown disk operation.");
    return plan;
}


namespace {

// Disk names can be reused while the confirmation dialog is open. Check
// the selected media again in the process that will perform the write.
constexpr auto kCheckDisk = R"disk(
set -euo pipefail
export LC_ALL=C
disk=$1
bytes=$2
table=$3
uuid=$4
sequence=$5
shift 5
fail() { echo "$*" >&2; exit 1; }
check_media() {
    [ -b "$disk" ] && [ "$(lsblk -bdnro SIZE "$disk")" = "$bytes" ] ||
        fail "The selected drive has changed. Refresh the drive list."
    if [ -n "$sequence" ]; then
        [ "$(cat "/sys/class/block/${disk##*/}/diskseq")" = "$sequence" ] ||
            fail "The selected media has changed."
    fi
    if [ -n "$table" ]; then
        [ "$(blkid -p -s PTTYPE -o value "$disk")" = "$table" ] ||
            fail "The partition table type has changed."
    fi
    if [ -n "$uuid" ]; then
        [ "$(blkid -p -s PTUUID -o value "$disk")" = "$uuid" ] ||
            fail "The partition table identity has changed."
    fi
    tree=$(lsblk -rpn -o PATH,TYPE,RO,MOUNTPOINTS "$disk")
    [ -n "$tree" ] || fail "Cannot inspect the selected drive."
    while read -r node kind ro mounted; do
        [ "$node" = "$disk" ] || [ "$kind" = part ] || fail "Close active mappings on $disk first."
        [ "$ro" = 0 ] && [ -z "$mounted" ] || fail "Unmount $node and check write access first."
    done <<< "$tree"
}
refresh() {
    partprobe "$disk"
    udevadm settle --timeout=10
}
udevadm settle --timeout=10
check_media
)disk";

bool prepare_disk_operation(DiskOpPlan& plan, const DiskInfo& disk, bool require_table, PlanText translate) {
    if (disk.path.empty() || !disk.size_bytes || disk.read_only || disk.is_live_medium) {
        plan.error = translate("RecoveryPlan", "Choose a writable drive other than the active live medium.");
        return false;
    }
    for (const auto& part : disk.partitions) {
        if (part.read_only || !part.mountpoint.empty()) {
            plan.error = insert_values(
                translate("RecoveryPlan", "Check write access and unmount %1 before modifying the drive."),
                {part.path});
            return false;
        }
    }
    if (require_table && disk.table_kind == PartitionTableKind::None) {
        plan.error = translate("RecoveryPlan", "Create a GPT or MBR partition table first.");
        return false;
    }
    const auto* table = disk.table_kind == PartitionTableKind::GPT ? "gpt" :
                        disk.table_kind == PartitionTableKind::MBR ? "dos" : "";
    plan.program = "bash";
    plan.args = {"-c", kCheckDisk, "_", disk.path, std::to_string(disk.size_bytes),
                 table, disk.table_uuid, disk.disk_sequence};
    return true;
}

bool prepare_partition_operation(DiskOpPlan& plan, const DiskInfo& disk, const PartitionInfo& part,
                                 PlanText translate) {
    if (!prepare_disk_operation(plan, disk, true, translate)) return false;
    const auto selected = std::find_if(disk.partitions.begin(), disk.partitions.end(),
        [&](const PartitionInfo& p) { return p.path == part.path; });
    if (selected == disk.partitions.end() || part.path.empty() || part.parent_disk != disk.path ||
        selected->parent_disk != disk.path || selected->part_number != part.part_number ||
        part.part_number <= 0 || selected->partuuid != part.partuuid || selected->uuid != part.uuid ||
        selected->start_bytes != part.start_bytes || selected->size_bytes != part.size_bytes ||
        !part.start_bytes || part.start_bytes % 512 || !part.size_bytes || part.read_only ||
        !part.mountpoint.empty() || part.is_extended || selected->is_extended) {
        plan.error = translate("RecoveryPlan",
            "Select an unmounted partition on this drive and refresh the layout.");
        return false;
    }
    plan.args[1] += R"disk(
target=$1
number=$2
first=$3
length=$4
partuuid=$5
shift 5
[ -b "$target" ] || fail "The selected partition is no longer available."
row=$(lsblk -bdnrpo PKNAME,PARTN,START,SIZE,PARTUUID "$target")
read -r parent n start size id <<< "$row"
[ "$parent" = "$disk" ] && [ "$n" = "$number" ] && [ "$start" = "$first" ] &&
    [ "$size" = "$length" ] && [ "$id" = "$partuuid" ] ||
    fail "The selected partition changed. Refresh the drive list."
)disk";
    plan.args.insert(plan.args.end(), {part.path, std::to_string(part.part_number),
        std::to_string(part.start_bytes / 512), std::to_string(part.size_bytes), part.partuuid});
    return true;
}

DiskOpPlan plan_new_table(const DiskInfo& disk, bool gpt, PlanText translate) {
    DiskOpPlan plan;
    if (!prepare_disk_operation(plan, disk, false, translate)) return plan;
    plan.args[1] += R"disk(
parted -s "$disk" mklabel "$1"
refresh
[ "$(blkid -p -s PTTYPE -o value "$disk")" = "$2" ] &&
    [ "$(lsblk -rnpo PATH "$disk")" = "$disk" ] ||
    fail "The new partition table could not be verified. Refresh the drive list."
)disk";
    plan.args.insert(plan.args.end(), {gpt ? "gpt" : "msdos", gpt ? "gpt" : "dos"});
    plan.valid = true;
    plan.summary = insert_values(
        translate("RecoveryPlan", "Created an empty %1 table on %2."),
        {gpt ? "GPT" : "MBR", disk.path});
    return plan;
}

}  // namespace

DiskOpPlan plan_disk_wipe_gpt(const DiskInfo& disk, PlanText translate) {
    return plan_new_table(disk, true, translate);
}

DiskOpPlan plan_disk_wipe_mbr(const DiskInfo& disk, PlanText translate) {
    return plan_new_table(disk, false, translate);
}

DiskOpPlan plan_offline_disk_op(DiskOpKind op, const DiskInfo& disk, const PartitionInfo& part,
                               PlanText translate) {
    DiskOpPlan plan;
    if (!prepare_partition_operation(plan, disk, part, translate)) return plan;
    if (op == DiskOpKind::Mount || op == DiskOpKind::Unmount || op == DiskOpKind::Resize) {
        plan.error = translate("RecoveryPlan", "Choose an offline filesystem check or format operation.");
        return plan;
    }
    const auto command = plan_disk_op(op, part, 0, {}, translate);
    if (!command.valid) return command;
    plan.args[1] += R"disk(
if [ -n "$1" ]; then
    [ "$(blkid -p -s UUID -o value "$target")" = "$1" ] ||
        fail "The filesystem changed. Refresh the drive list."
fi
shift
exec "$@"
)disk";
    plan.args.push_back(part.uuid);
    plan.args.push_back(command.program);
    plan.args.insert(plan.args.end(), command.args.begin(), command.args.end());
    plan.summary = command.summary;
    plan.valid = true;
    return plan;
}

DiskOpPlan plan_disk_delete_partition(const DiskInfo& disk, const PartitionInfo& part,
                                     PlanText translate) {
    DiskOpPlan plan;
    if (!prepare_partition_operation(plan, disk, part, translate)) return plan;
    plan.args[1] += R"disk(
sfdisk --verify "$disk"
parted -s "$disk" rm "$number"
refresh
check_media
lsblk -brno TYPE,START,SIZE "$disk" |
    awk -v first="$first" -v size="$length" '
        $1=="part" && $2==first && $3==size { present=1 }
        END { exit present }
    ' || fail "The original partition is still visible. Refresh the drive list."
)disk";
    plan.valid = true;
    plan.summary = insert_values(translate("RecoveryPlan", "Deleted %1."), {part.path});
    return plan;
}

DiskOpPlan plan_disk_create_partition(const DiskInfo& disk,
                                      std::uint64_t size_gib,
                                      bool use_all_remaining,
                                      std::string_view fstype, PlanText translate) {
    DiskOpPlan plan;
    if (!prepare_disk_operation(plan, disk, true, translate)) return plan;
    const auto fs = to_lower(fstype);
    const bool esp = fs == "efi";
    const bool fat = esp || fs == "fat32" || fs == "vfat";
    if (!fat && fs != "ext4" && fs != "btrfs") {
        plan.error = translate("RecoveryPlan", "Select ext4, Btrfs, FAT32 or EFI.");
        return plan;
    }
    if (!mbr_can_add_partitions(disk, 1, false, &plan.error, translate)) return plan;
    if (!esp && !use_all_remaining && (size_gib == 0 || size_gib > disk.size_bytes / kGiB)) {
        plan.error = translate("RecoveryPlan", "Select a partition size that fits the drive.");
        return plan;
    }
    // Constrain formatting to the exact aligned extent shown for confirmation.
    // A primary MBR partition cannot live inside an extended container.
    std::uint64_t first = 0;
    std::uint64_t length = 0;
    for (const auto& gap : disk.free_regions) {
        if (gap.inside_extended || gap.end_bytes <= gap.start_bytes ||
            gap.end_bytes > disk.size_bytes || gap.size_bytes != gap.end_bytes - gap.start_bytes) continue;
        const auto start = std::max<std::uint64_t>(1, gap.start_bytes / kMiB + (gap.start_bytes % kMiB != 0));
        const auto limit = gap.end_bytes / kMiB;
        if (limit <= start || limit - start <= length) continue;
        const auto overlaps = std::any_of(disk.partitions.begin(), disk.partitions.end(), [&](const auto& p) {
            if (!p.start_bytes || p.start_bytes >= limit * kMiB) return false;
            return p.start_bytes >= start * kMiB || p.size_bytes > start * kMiB - p.start_bytes;
        });
        if (overlaps) continue;
        first = start;
        length = limit - start;
    }
    const auto needed = esp ? 512ULL : use_all_remaining ? length : size_gib * 1024ULL;
    if (needed == 0 || needed > length || (fat && needed < 64) || (fs == "btrfs" && needed < 128)) {
        plan.error = translate("RecoveryPlan", "No aligned free region can hold the requested partition.");
        return plan;
    }

    plan.args[1] += R"disk(
start=$1
size=$2
fs=$3
end=$((start + size - 1))
snapshot() {
    lsblk -brnpo PATH,TYPE,PARTN,START,SIZE,PARTUUID "$disk" |
        awk '$2 == "part" { if (NF != 6) exit 1; print }' | sort
}
before=$(snapshot)
sfdisk --verify "$disk"
parted -ms "$disk" unit B print free |
    awk -F: -v lo="$start" -v hi="$end" '
        $5 == "free;" && $2 ~ /^[0-9]+B$/ && $3 ~ /^[0-9]+B$/ &&
        $2 + 0 <= lo && $3 + 0 >= hi { found=1 }
        END { exit !found }
    ' || fail "The selected space is no longer free. Refresh the drive list."
name=primary
[ "$table" = dos ] || name=FinnOS
hint=$fs
case "$fs" in efi|vfat) hint=fat32 ;; esac
parted -s "$disk" unit B mkpart "$name" "$hint" "${start}B" "${end}B"
refresh
check_media
after=$(snapshot)
added=$(comm -13 <(printf '%s\n' "$before") <(printf '%s\n' "$after"))
removed=$(comm -23 <(printf '%s\n' "$before") <(printf '%s\n' "$after"))
[ -z "$removed" ] && [ -n "$added" ] && [[ "$added" != *$'\n'* ]] ||
    fail "Cannot identify exactly one new partition. No filesystem was written."
read -r target _ number sectors actual _ <<< "$added"
[ -b "$target" ] && [[ "$number" =~ ^[1-9][0-9]*$ ]] && [ "$actual" = "$size" ] &&
    [ "$sectors" = "$((start / 512))" ] && [ "$(lsblk -dnrpo PKNAME "$target")" = "$disk" ] ||
    fail "The new partition does not match the requested region. No filesystem was written."
if [ "$fs" = efi ]; then
    parted -s "$disk" set "$number" esp on
    refresh
    case "$(lsblk -dnro PARTTYPE "$target")" in
        c12a7328-f81f-11d2-ba4b-00a0c93ec93b|0xef|ef) ;;
        *) fail "Could not mark the EFI System Partition." ;;
    esac
fi
check_media
[ "$(snapshot)" = "$after" ] || fail "The partition layout changed before formatting."
case "$fs" in
    efi)   mkfs.vfat -F32 -n FINNOS_EFI "$target" ;;
    fat32|vfat) mkfs.vfat -F32 "$target" ;;
    ext4)  mkfs.ext4 "$target" ;;
    btrfs) mkfs.btrfs "$target" ;;
esac
udevadm settle --timeout=10
expected=$fs
case "$fs" in efi|fat32) expected=vfat ;; esac
[ "$(blkid -p -s TYPE -o value "$target")" = "$expected" ] ||
    fail "Could not verify the new filesystem."
)disk";
    plan.new_partition_bytes = needed * kMiB;
    plan.args.insert(plan.args.end(), {std::to_string(first * kMiB), std::to_string(plan.new_partition_bytes), fs});
    plan.valid = true;
    plan.summary = insert_values(
        translate("RecoveryPlan", "Created a %1 MiB %2 partition on %3."),
        {std::to_string(needed), fs, disk.path});
    return plan;
}

std::string format_bytes(std::uint64_t bytes) {
    char buf[64];
    if (bytes >= 1024ULL * kGiB) {
        std::snprintf(buf, sizeof(buf), "%.2f TiB",
                      static_cast<double>(bytes) / (1024.0 * 1024.0 * 1024.0 * 1024.0));
    } else if (bytes >= kGiB) {
        std::snprintf(buf, sizeof(buf), "%.1f GiB",
                      static_cast<double>(bytes) / static_cast<double>(kGiB));
    } else if (bytes >= kMiB) {
        std::snprintf(buf, sizeof(buf), "%.0f MiB",
                      static_cast<double>(bytes) / static_cast<double>(kMiB));
    } else {
        std::snprintf(buf, sizeof(buf), "%llu B", static_cast<unsigned long long>(bytes));
    }
    return buf;
}

std::string generate_loader_conf(std::string_view default_entry, int timeout_sec) {
    std::ostringstream out;
    out << "default " << (default_entry.empty() ? "finnos.conf" : default_entry) << '\n';
    out << "timeout " << std::clamp(timeout_sec, 0, 60) << '\n';
    out << "console-mode max\n";
    out << "editor no\n";
    out << "auto-entries yes\n";
    out << "auto-firmware yes\n";
    return out.str();
}

std::string generate_bls_entry(std::string_view title,
                               std::string_view version,
                               std::string_view linux_path,
                               const std::vector<std::string>& initrds,
                               std::string_view options,
                               std::string_view sort_key) {
    std::ostringstream out;
    out << "title   " << title << '\n';
    if (!version.empty()) out << "version " << version << '\n';
    if (!sort_key.empty()) out << "sort-key " << sort_key << '\n';
    out << "linux   " << linux_path << '\n';
    for (const auto& rd : initrds) {
        if (!rd.empty()) out << "initrd  " << rd << '\n';
    }
    if (!options.empty()) out << "options " << options << '\n';
    return out.str();
}

}  // namespace finn::recovery
