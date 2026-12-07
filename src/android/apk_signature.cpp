// APK Signature Scheme v2 + v1 digest-chain verification. See header.

#include "android/apk_signature.hpp"

#include "android/zip_reader.hpp"

#include <algorithm>
#include <cstring>
#include <filesystem>
#include <fstream>

namespace finn::android {
namespace {

// ---------------------------------------------------------------- SHA-256
struct Sha256 {
    std::uint32_t h[8] = {0x6a09e667u, 0xbb67ae85u, 0x3c6ef372u, 0xa54ff53au,
                          0x510e527fu, 0x9b05688cu, 0x1f83d9abu, 0x5be0cd19u};
    void block(const std::uint8_t* p) {
        static constexpr std::uint32_t K[64] = {
            0x428a2f98u, 0x71374491u, 0xb5c0fbcfu, 0xe9b5dba5u, 0x3956c25bu, 0x59f111f1u,
            0x923f82a4u, 0xab1c5ed5u, 0xd807aa98u, 0x12835b01u, 0x243185beu, 0x550c7dc3u,
            0x72be5d74u, 0x80deb1feu, 0x9bdc06a7u, 0xc19bf174u, 0xe49b69c1u, 0xefbe4786u,
            0x0fc19dc6u, 0x240ca1ccu, 0x2de92c6fu, 0x4a7484aau, 0x5cb0a9dcu, 0x76f988dau,
            0x983e5152u, 0xa831c66du, 0xb00327c8u, 0xbf597fc7u, 0xc6e00bf3u, 0xd5a79147u,
            0x06ca6351u, 0x14292967u, 0x27b70a85u, 0x2e1b2138u, 0x4d2c6dfcu, 0x53380d13u,
            0x650a7354u, 0x766a0abbu, 0x81c2c92eu, 0x92722c85u, 0xa2bfe8a1u, 0xa81a664bu,
            0xc24b8b70u, 0xc76c51a3u, 0xd192e819u, 0xd6990624u, 0xf40e3585u, 0x106aa070u,
            0x19a4c116u, 0x1e376c08u, 0x2748774cu, 0x34b0bcb5u, 0x391c0cb3u, 0x4ed8aa4au,
            0x5b9cca4fu, 0x682e6ff3u, 0x748f82eeu, 0x78a5636fu, 0x84c87814u, 0x8cc70208u,
            0x90befffau, 0xa4506cebu, 0xbef9a3f7u, 0xc67178f2u};
        std::uint32_t w[64];
        for (int i = 0; i < 16; ++i)
            w[i] = (std::uint32_t(p[i * 4]) << 24) | (std::uint32_t(p[i * 4 + 1]) << 16) |
                   (std::uint32_t(p[i * 4 + 2]) << 8) | std::uint32_t(p[i * 4 + 3]);
        for (int i = 16; i < 64; ++i) {
            auto rotr = [](std::uint32_t x, int n) { return (x >> n) | (x << (32 - n)); };
            const std::uint32_t x = w[i - 15], y = w[i - 2];
            w[i] = w[i - 16] + (rotr(x, 7) ^ rotr(x, 18) ^ (x >> 3)) + w[i - 7] +
                   (rotr(y, 17) ^ rotr(y, 19) ^ (y >> 10));
        }
        auto rotr = [](std::uint32_t x, int n) { return (x >> n) | (x << (32 - n)); };
        std::uint32_t a = h[0], b = h[1], c = h[2], d = h[3], e = h[4], f = h[5],
                      g = h[6], hh = h[7];
        for (int i = 0; i < 64; ++i) {
            const std::uint32_t s1 = rotr(e, 6) ^ rotr(e, 11) ^ rotr(e, 25);
            const std::uint32_t ch = (e & f) ^ (~e & g);
            const std::uint32_t t1 = hh + s1 + ch + K[i] + w[i];
            const std::uint32_t s0 = rotr(a, 2) ^ rotr(a, 13) ^ rotr(a, 22);
            const std::uint32_t maj = (a & b) ^ (a & c) ^ (b & c);
            const std::uint32_t t2 = s0 + maj;
            hh = g; g = f; f = e; e = d + t1; d = c; c = b; b = a; a = t1 + t2;
        }
        h[0] += a; h[1] += b; h[2] += c; h[3] += d;
        h[4] += e; h[5] += f; h[6] += g; h[7] += hh;
    }
    void update(const std::uint8_t* p, std::size_t n) {
        while (n > 0u) {
            const std::size_t take = std::min(64u - tail_len_, n);
            std::memcpy(tail_ + tail_len_, p, take);
            tail_len_ += take;
            p += take;
            n -= take;
            if (tail_len_ == 64u) {
                block(tail_);
                tail_len_ = 0;
            }
        }
    }
    std::array<std::uint8_t, 32> finish(std::uint64_t total) {
        const std::uint8_t pad[64] = {0x80u};
        const std::size_t pad_len = (tail_len_ < 56u) ? (56u - tail_len_) : (120u - tail_len_);
        update(pad, pad_len);
        // tail_len_ is now 56; append the bit length without flushing early.
        std::uint8_t lenbuf[8];
        const std::uint64_t bits = total * 8u;
        for (int i = 0; i < 8; ++i) lenbuf[i] = static_cast<std::uint8_t>(bits >> (56 - i * 8));
        update(lenbuf, 8);
        std::array<std::uint8_t, 32> out{};
        for (int i = 0; i < 8; ++i)
            for (int j = 0; j < 4; ++j)
                out[i * 4 + j] = static_cast<std::uint8_t>(h[i] >> (24 - j * 8));
        return out;
    }
    std::uint8_t tail_[64] = {};
    std::size_t tail_len_ = 0;
};

std::array<std::uint8_t, 32> sha256_of(const std::uint8_t* p, std::size_t n) {
    Sha256 s;
    s.update(p, n);
    return s.finish(n);
}

// SHA-1 (v1 JAR digests on older F-Droid-built APKs use SHA1-Digest only).
std::array<std::uint8_t, 20> sha1_of(const std::uint8_t* data, std::size_t len) {
    std::uint32_t h[5] = {0x67452301u, 0xEFCDAB89u, 0x98BADCFEu, 0x10325476u,
                          0xC3D2E1F0u};
    const std::size_t padded = ((len + 9u + 63u) / 64u) * 64u;
    std::vector<std::uint8_t> m(padded, 0);
    if (len) std::memcpy(m.data(), data, len);
    m[len] = 0x80u;
    const std::uint64_t bits = static_cast<std::uint64_t>(len) * 8u;
    for (int i = 0; i < 8; ++i)
        m[padded - 1u - static_cast<std::size_t>(i)] =
            static_cast<std::uint8_t>(bits >> (i * 8));
    const auto rotl = [](std::uint32_t v, unsigned n) { return (v << n) | (v >> (32 - n)); };
    for (std::size_t off = 0; off < padded; off += 64u) {
        std::uint32_t w[80] = {};
        for (int i = 0; i < 16; ++i)
            w[i] = (std::uint32_t(m[off + i * 4]) << 24) |
                   (std::uint32_t(m[off + i * 4 + 1]) << 16) |
                   (std::uint32_t(m[off + i * 4 + 2]) << 8) |
                   std::uint32_t(m[off + i * 4 + 3]);
        for (int i = 16; i < 80; ++i)
            w[i] = rotl(w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16], 1);
        std::uint32_t a = h[0], b = h[1], c = h[2], d = h[3], e = h[4];
        for (int i = 0; i < 80; ++i) {
            std::uint32_t f = 0, k = 0;
            if (i < 20) { f = (b & c) | (~b & d); k = 0x5A827999u; }
            else if (i < 40) { f = b ^ c ^ d; k = 0x6ED9EBA1u; }
            else if (i < 60) { f = (b & c) | (b & d) | (c & d); k = 0x8F1BBCDCu; }
            else { f = b ^ c ^ d; k = 0xCA62C1D6u; }
            const std::uint32_t t = rotl(a, 5) + f + e + k + w[i];
            e = d; d = c; c = rotl(b, 30); b = a; a = t;
        }
        h[0] += a; h[1] += b; h[2] += c; h[3] += d; h[4] += e;
    }
    std::array<std::uint8_t, 20> out{};
    for (int i = 0; i < 5; ++i)
        for (int j = 0; j < 4; ++j)
            out[i * 4 + j] = static_cast<std::uint8_t>(h[i] >> (24 - j * 8));
    return out;
}

// ------------------------------------------------------------- BigUint
// Minimal non-negative big integer: little-endian 32-bit limbs, normalized
// on construction paths that matter. Only what RSA/ECDSA verification needs.
struct BigUint {
    std::vector<std::uint32_t> w;  // little-endian limbs; empty == 0
    void trim() {
        while (!w.empty() && w.back() == 0u) w.pop_back();
    }
    bool is_zero() const { return w.empty(); }
    bool odd() const { return !w.empty() && (w[0] & 1u); }
    bool bit(std::size_t i) const {
        const std::size_t limb = i / 32u;
        return limb < w.size() && ((w[limb] >> (i % 32u)) & 1u);
    }
    std::size_t bits() const {
        if (w.empty()) return 0;
        std::size_t top = (w.size() - 1u) * 32u;
        std::uint32_t v = w.back();
        while (v) { ++top; v >>= 1; }
        return top;
    }
    static BigUint from_bytes(const std::uint8_t* p, std::size_t n) {
        BigUint r;
        // Byte-by-byte from the least significant end.
        r.w.assign((n + 3u) / 4u, 0);
        for (std::size_t i = 0; i < n; ++i) {
            const std::size_t from_lsb = n - 1u - i;
            r.w[from_lsb / 4u] |= std::uint32_t(p[i]) << ((from_lsb % 4u) * 8u);
        }
        r.trim();
        return r;
    }
    std::vector<std::uint8_t> to_bytes(std::size_t size) const {
        std::vector<std::uint8_t> out(size, 0);
        for (std::size_t i = 0; i < size; ++i) {
            const std::size_t from_lsb = size - 1u - i;
            const std::size_t limb = from_lsb / 4u;
            if (limb < w.size())
                out[i] = static_cast<std::uint8_t>(w[limb] >> ((from_lsb % 4u) * 8u));
        }
        return out;
    }
};

int cmp_big(const BigUint& a, const BigUint& b) {
    if (a.w.size() != b.w.size()) return a.w.size() < b.w.size() ? -1 : 1;
    for (std::size_t i = a.w.size(); i-- > 0;) {
        if (a.w[i] != b.w[i]) return a.w[i] < b.w[i] ? -1 : 1;
    }
    return 0;
}

BigUint add_big(const BigUint& a, const BigUint& b) {
    BigUint r;
    r.w.resize(std::max(a.w.size(), b.w.size()) + 1u, 0);
    std::uint64_t carry = 0;
    for (std::size_t i = 0; i < r.w.size(); ++i) {
        std::uint64_t s = carry;
        if (i < a.w.size()) s += a.w[i];
        if (i < b.w.size()) s += b.w[i];
        r.w[i] = static_cast<std::uint32_t>(s);
        carry = s >> 32u;
    }
    r.trim();
    return r;
}

BigUint sub_big(const BigUint& a, const BigUint& b) {  // requires a >= b
    BigUint r;
    r.w.resize(a.w.size(), 0);
    std::int64_t borrow = 0;
    for (std::size_t i = 0; i < a.w.size(); ++i) {
        std::int64_t d = static_cast<std::int64_t>(a.w[i]) - borrow -
                         (i < b.w.size() ? static_cast<std::int64_t>(b.w[i]) : 0);
        if (d < 0) { d += (std::int64_t{1} << 32); borrow = 1; } else { borrow = 0; }
        r.w[i] = static_cast<std::uint32_t>(d);
    }
    r.trim();
    return r;
}

// (a + b) mod m, with a,b < m handled by one conditional subtraction after
// a full-width add (result may have m's limb count + 1 limbs before trim).
BigUint addmod_big(const BigUint& a, const BigUint& b, const BigUint& m) {
    BigUint s = add_big(a, b);
    if (cmp_big(s, m) >= 0) s = sub_big(s, m);
    return s;
}

BigUint mul_big(const BigUint& a, const BigUint& b) {
    BigUint r;
    if (a.is_zero() || b.is_zero()) return r;
    r.w.assign(a.w.size() + b.w.size(), 0);
    for (std::size_t i = 0; i < a.w.size(); ++i) {
        std::uint64_t carry = 0;
        for (std::size_t j = 0; j < b.w.size(); ++j) {
            const std::uint64_t cur = r.w[i + j] + carry +
                                      std::uint64_t(a.w[i]) * b.w[j];
            r.w[i + j] = static_cast<std::uint32_t>(cur);
            carry = cur >> 32u;
        }
        std::size_t k = i + b.w.size();
        while (carry) {
            const std::uint64_t cur = std::uint64_t(r.w[k]) + carry;
            r.w[k] = static_cast<std::uint32_t>(cur);
            carry = cur >> 32u;
            ++k;
        }
    }
    r.trim();
    return r;
}

// v mod m by bitwise long division; correct for inputs of any size, and
// the result is always < m (callers may pass operands >= m).
BigUint mod_reduce(BigUint v, const BigUint& m) {
    if (m.is_zero() || cmp_big(v, m) < 0) return v;
    BigUint result;
    const std::size_t nbits = v.bits();
    for (std::size_t i = nbits; i-- > 0;) {
        // result = result * 2 + next bit
        std::uint32_t carry = 0;
        for (std::size_t k = 0; k < result.w.size(); ++k) {
            const std::uint32_t cur = (result.w[k] << 1) | carry;
            carry = result.w[k] >> 31u;
            result.w[k] = cur;
        }
        if (carry) result.w.push_back(carry);
        if (result.w.empty()) result.w.push_back(0);
        if (v.bit(i)) result.w[0] |= 1u;
        if (cmp_big(result, m) >= 0) result = sub_big(result, m);
    }
    result.trim();
    return result;
}

BigUint mod_mul(const BigUint& a, const BigUint& b, const BigUint& m) {
    return mod_reduce(mul_big(a, b), m);
}

BigUint mod_pow(BigUint base, const BigUint& exp, const BigUint& m) {
    BigUint result;
    result.w = {1u};
    if (cmp_big(result, m) >= 0) result = sub_big(result, m);
    if (cmp_big(base, m) >= 0) base = sub_big(base, m);
    // base < 2m not guaranteed for all callers; reduce by repeated subtract
    // only when base is just above m (signatures come from to_bytes of
    // modulus size, so base < 2^bits and m > 2^(bits-1): at most one
    // subtraction shortfall handled by mod_mul's addmod chain is wrong for
    // oversized base, so do a bit-wise reduction here via mod_mul(base,1)).
    base = mod_mul(base, BigUint{{1u}}, m);
    const std::size_t nbits = exp.bits();
    for (std::size_t i = 0; i < nbits; ++i) {
        if (exp.bit(i)) result = mod_mul(result, base, m);
        if (i + 1u < nbits) base = mod_mul(base, base, m);
    }
    return result;
}

// ------------------------------------------------------------------ DER
struct DerCursor {
    const std::uint8_t* p = nullptr;
    std::size_t n = 0;
    std::size_t pos = 0;
    // Reads one TLV header; returns tag and sets content range.
    bool tlv(std::uint8_t* tag, const std::uint8_t** content, std::size_t* clen) {
        if (pos + 2u > n) return false;
        *tag = p[pos];
        std::size_t len = p[pos + 1u];
        std::size_t hdr = 2;
        if ((len & 0x80u) != 0u) {
            const unsigned nb = len & 0x7fu;
            if (nb == 0u || nb > 4u || pos + 2u + nb > n) return false;
            len = 0;
            for (unsigned i = 0; i < nb; ++i) len = (len << 8) | p[pos + 2u + i];
            hdr += nb;
        }
        if (pos + hdr + len > n) return false;
        *content = p + pos + hdr;
        *clen = len;
        pos += hdr + len;
        return true;
    }
};

bool oid_equal(const std::uint8_t* oid, std::size_t n,
               const std::uint8_t* expect, std::size_t en) {
    return n == en && std::memcmp(oid, expect, en) == 0;
}

// rsaEncryption 1.2.840.113549.1.1.1, ecPublicKey 1.2.840.10045.2.1,
// prime256v1 1.2.840.10045.3.1.7, SHA256withRSA handled at DigestInfo level.
const std::uint8_t kOidRsa[] = {0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01};
const std::uint8_t kOidEc[] = {0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01};
const std::uint8_t kOidP256[] = {0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07};
const std::uint8_t kSha256DigestInfoPrefix[] = {
    0x30, 0x31, 0x30, 0x0d, 0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04,
    0x02, 0x01, 0x05, 0x00, 0x04, 0x20};

struct PublicKey {
    bool is_rsa = false;
    bool is_ec_p256 = false;
    BigUint rsa_n;
    BigUint rsa_e;
    BigUint ec_x;
    BigUint ec_y;
};

bool parse_spki(const std::uint8_t* der, std::size_t n, PublicKey* out) {
    DerCursor c{der, n, 0};
    std::uint8_t tag = 0;
    const std::uint8_t* content = nullptr;
    std::size_t clen = 0;
    if (!c.tlv(&tag, &content, &clen) || tag != 0x30u) return false;
    DerCursor inner{content, clen, 0};
    const std::uint8_t* alg_content = nullptr;
    std::size_t alg_len = 0;
    if (!inner.tlv(&tag, &alg_content, &alg_len) || tag != 0x30u) return false;
    DerCursor alg{alg_content, alg_len, 0};
    const std::uint8_t* oid = nullptr;
    std::size_t oid_len = 0;
    if (!alg.tlv(&tag, &oid, &oid_len) || tag != 0x06u) return false;
    const std::uint8_t* bitstr = nullptr;
    std::size_t bitstr_len = 0;
    if (!inner.tlv(&tag, &bitstr, &bitstr_len) || tag != 0x03u || bitstr_len < 1u)
        return false;
    const std::uint8_t* key = bitstr + 1;  // skip "unused bits" byte
    const std::size_t key_len = bitstr_len - 1u;

    if (oid_equal(oid, oid_len, kOidRsa, sizeof(kOidRsa))) {
        DerCursor kc{key, key_len, 0};
        const std::uint8_t* seq = nullptr;
        std::size_t seq_len = 0;
        if (!kc.tlv(&tag, &seq, &seq_len) || tag != 0x30u) return false;
        DerCursor ints{seq, seq_len, 0};
        const std::uint8_t* nb = nullptr;
        std::size_t nb_len = 0;
        if (!ints.tlv(&tag, &nb, &nb_len) || tag != 0x02u) return false;
        const std::uint8_t* eb = nullptr;
        std::size_t eb_len = 0;
        if (!ints.tlv(&tag, &eb, &eb_len) || tag != 0x02u) return false;
        out->is_rsa = true;
        out->rsa_n = BigUint::from_bytes(nb, nb_len);
        out->rsa_e = BigUint::from_bytes(eb, eb_len);
        return !out->rsa_n.is_zero() && !out->rsa_e.is_zero();
    }
    if (oid_equal(oid, oid_len, kOidEc, sizeof(kOidEc))) {
        const std::uint8_t* curve = nullptr;
        std::size_t curve_len = 0;
        if (!alg.tlv(&tag, &curve, &curve_len) || tag != 0x06u ||
            !oid_equal(curve, curve_len, kOidP256, sizeof(kOidP256)))
            return false;
        if (key_len != 65u || key[0] != 0x04u) return false;  // uncompressed point
        out->is_ec_p256 = true;
        out->ec_x = BigUint::from_bytes(key + 1, 32);
        out->ec_y = BigUint::from_bytes(key + 33, 32);
        return true;
    }
    return false;
}

// Extracts the SPKI from an X.509 certificate (smallest honest walk:
// Certificate SEQ -> TBSCertificate SEQ -> skip [0]/serial/alg/issuer/
// validity/subject -> SPKI SEQ).
bool spki_from_cert(const std::uint8_t* der, std::size_t n, PublicKey* out) {
    DerCursor c{der, n, 0};
    std::uint8_t tag = 0;
    const std::uint8_t* content = nullptr;
    std::size_t clen = 0;
    if (!c.tlv(&tag, &content, &clen) || tag != 0x30u) return false;
    DerCursor top{content, clen, 0};
    const std::uint8_t* tbs = nullptr;
    std::size_t tbs_len = 0;
    if (!top.tlv(&tag, &tbs, &tbs_len) || tag != 0x30u) return false;
    DerCursor t{tbs, tbs_len, 0};
    // Optional [0] EXPLICIT version.
    const std::size_t save = t.pos;
    const std::uint8_t* junk = nullptr;
    std::size_t junk_len = 0;
    if (t.tlv(&tag, &junk, &junk_len) && tag == 0xa0u) {
        // version present; continue after it
    } else {
        t.pos = save;
    }
    // serial, signature alg, issuer, validity, subject: five TLVs to skip.
    for (int i = 0; i < 5; ++i) {
        if (!t.tlv(&tag, &junk, &junk_len)) return false;
    }
    if (t.pos + 2u > t.n) return false;
    std::uint8_t stag = 0;
    const std::uint8_t* scontent = nullptr;
    std::size_t slen = 0;
    const std::size_t spos = t.pos;
    DerCursor sub{t.p, t.n, spos};
    if (!sub.tlv(&stag, &scontent, &slen) || stag != 0x30u) return false;
    return parse_spki(sub.p + spos, sub.n - spos, out);
}

bool rsa_pkcs1_sha256_verify(const PublicKey& key,
                             const std::array<std::uint8_t, 32>& digest,
                             const std::uint8_t* sig, std::size_t sig_len) {
    const std::size_t k = (key.rsa_n.bits() + 7u) / 8u;
    if (sig_len != k) return false;
    const BigUint m = BigUint::from_bytes(sig, sig_len);
    if (cmp_big(m, key.rsa_n) >= 0) return false;
    const BigUint em = mod_pow(m, key.rsa_e, key.rsa_n);
    const std::vector<std::uint8_t> bytes = em.to_bytes(k);
    // Expected: 00 01 FF..FF 00 || DigestInfo(SHA-256) || H
    const std::size_t tlen = sizeof(kSha256DigestInfoPrefix) + 32u;
    if (k < tlen + 11u) return false;
    if (bytes[0] != 0x00u || bytes[1] != 0x01u) return false;
    const std::size_t ps_len = k - tlen - 3u;
    for (std::size_t i = 0; i < ps_len; ++i)
        if (bytes[2u + i] != 0xffu) return false;
    if (bytes[2u + ps_len] != 0x00u) return false;
    const std::uint8_t* t = bytes.data() + k - tlen;
    if (std::memcmp(t, kSha256DigestInfoPrefix,
                    sizeof(kSha256DigestInfoPrefix)) != 0)
        return false;
    return std::memcmp(t + sizeof(kSha256DigestInfoPrefix), digest.data(), 32) == 0;
}

// ECDSA over NIST P-256.
struct EcPoint {
    bool infinity = true;
    BigUint x;
    BigUint y;
};

BigUint p256_p() {
    static const std::uint8_t bytes[] = {
        0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff};
    return BigUint::from_bytes(bytes, sizeof(bytes));
}
BigUint p256_n() {
    // Group order from `openssl ecparam -name prime256v1 -text` (verified:
    // n*G == infinity with these bytes).
    static const std::uint8_t bytes[] = {
        0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff,
        0xff, 0xff, 0xff, 0xff, 0xbc, 0xe6, 0xfa, 0xad, 0xa7, 0x17, 0x9e, 0x84,
        0xf3, 0xb9, 0xca, 0xc2, 0xfc, 0x63, 0x25, 0x51};
    return BigUint::from_bytes(bytes, sizeof(bytes));
}

BigUint addmod_p(const BigUint& a, const BigUint& b, const BigUint& p) {
    return addmod_big(a, b, p);
}
BigUint submod_p(const BigUint& a, const BigUint& b, const BigUint& p) {
    if (cmp_big(a, b) >= 0) return sub_big(a, b);
    return sub_big(add_big(a, p), b);
}
BigUint mulmod_p(const BigUint& a, const BigUint& b, const BigUint& p) {
    return mod_mul(a, b, p);
}
BigUint invmod_p(const BigUint& a, const BigUint& p) {
    BigUint exp = sub_big(p, BigUint{{2u}});
    return mod_pow(a, exp, p);
}

// Jacobian coordinates (X, Y, Z) represent affine (X/Z^2, Y/Z^3), so scalar
// multiplication needs field inversions only once at the end instead of one
// per point operation (Fermat inversion through the bit-wise mod_mul here
// would otherwise dominate the whole verification).
struct EcJac {
    bool infinity = true;
    BigUint x;
    BigUint y;
    BigUint z;
};

EcJac ec_jac_double(const EcJac& a, const BigUint& p, const BigUint& aa) {
    EcJac r;
    if (a.infinity || a.y.is_zero()) return r;
    const BigUint xx = mulmod_p(a.x, a.x, p);
    const BigUint yy = mulmod_p(a.y, a.y, p);
    const BigUint yyyy = mulmod_p(yy, yy, p);
    const BigUint zz = mulmod_p(a.z, a.z, p);
    // S = 2*((X+YY)^2 - XX - YYYY)  (== 4*X*YY)
    const BigUint xpyy = addmod_p(a.x, yy, p);
    const BigUint s_full = mulmod_p(
        submod_p(submod_p(mulmod_p(xpyy, xpyy, p), xx, p), yyyy, p), BigUint{{2u}}, p);
    // M = 3*XX + a*ZZ^2
    const BigUint m = addmod_p(
        mulmod_p(xx, BigUint{{3u}}, p),
        mulmod_p(aa, mulmod_p(zz, zz, p), p), p);
    r.infinity = false;
    r.x = submod_p(mulmod_p(m, m, p), addmod_p(s_full, s_full, p), p);
    const BigUint eight_yyyy = mulmod_p(yyyy, BigUint{{8u}}, p);
    r.y = submod_p(mulmod_p(m, submod_p(s_full, r.x, p), p), eight_yyyy, p);
    // Z' = (Y+Z)^2 - YY - ZZ  (== 2*Y*Z)
    const BigUint ypz = addmod_p(a.y, a.z, p);
    r.z = submod_p(submod_p(mulmod_p(ypz, ypz, p), yy, p), zz, p);
    return r;
}

EcJac ec_jac_add(const EcJac& a, const EcJac& b, const BigUint& p) {
    EcJac r;
    if (a.infinity) return b;
    if (b.infinity) return a;
    const BigUint z1z1 = mulmod_p(a.z, a.z, p);
    const BigUint z2z2 = mulmod_p(b.z, b.z, p);
    const BigUint u1 = mulmod_p(a.x, z2z2, p);
    const BigUint u2 = mulmod_p(b.x, z1z1, p);
    const BigUint s1 = mulmod_p(mulmod_p(a.y, b.z, p), z2z2, p);
    const BigUint s2 = mulmod_p(mulmod_p(b.y, a.z, p), z1z1, p);
    if (cmp_big(u1, u2) == 0) {
        if (cmp_big(s1, s2) != 0) return r;  // inverses -> infinity
        return ec_jac_double(a, p, submod_p(p, BigUint{{3u}}, p));
    }
    const BigUint h = submod_p(u2, u1, p);
    // I = (2H)^2, J = H*I, r = 2*(S2-S1), V = U1*I
    const BigUint two_h = addmod_p(h, h, p);
    const BigUint ii = mulmod_p(two_h, two_h, p);
    const BigUint j = mulmod_p(h, ii, p);
    const BigUint rr = mulmod_p(submod_p(s2, s1, p), BigUint{{2u}}, p);
    const BigUint v = mulmod_p(u1, ii, p);
    r.infinity = false;
    r.x = submod_p(submod_p(mulmod_p(rr, rr, p), j, p), addmod_p(v, v, p), p);
    const BigUint s1j2 = mulmod_p(s1, j, p);
    r.y = submod_p(mulmod_p(rr, submod_p(v, r.x, p), p), addmod_p(s1j2, s1j2, p), p);
    const BigUint zp = addmod_p(a.z, b.z, p);
    const BigUint z3 = submod_p(
        submod_p(mulmod_p(zp, zp, p), z1z1, p), z2z2, p);
    r.z = mulmod_p(z3, h, p);
    return r;
}

EcPoint ec_jac_to_affine(const EcJac& a, const BigUint& p) {
    EcPoint r;
    if (a.infinity) return r;
    const BigUint zinv = invmod_p(a.z, p);
    const BigUint zinv2 = mulmod_p(zinv, zinv, p);
    const BigUint zinv3 = mulmod_p(zinv2, zinv, p);
    r.infinity = false;
    r.x = mulmod_p(a.x, zinv2, p);
    r.y = mulmod_p(a.y, zinv3, p);
    return r;
}

EcPoint ec_mul(const BigUint& k, const EcPoint& pt, const BigUint& p, const BigUint& aa) {
    EcJac result;
    EcJac addend;
    addend.infinity = false;
    addend.x = pt.x;
    addend.y = pt.y;
    addend.z = BigUint{{1u}};
    const std::size_t nbits = k.bits();
    for (std::size_t i = 0; i < nbits; ++i) {
        if (k.bit(i)) result = ec_jac_add(result, addend, p);
        if (i + 1u < nbits) addend = ec_jac_double(addend, p, aa);
    }
    return ec_jac_to_affine(result, p);
}

EcPoint ec_add_affine(const EcPoint& a, const EcPoint& b, const BigUint& p,
                      const BigUint& aa) {
    EcJac ja;
    ja.infinity = a.infinity;
    ja.x = a.x;
    ja.y = a.y;
    ja.z = BigUint{{1u}};
    EcJac jb;
    jb.infinity = b.infinity;
    jb.x = b.x;
    jb.y = b.y;
    jb.z = BigUint{{1u}};
    (void)aa;
    return ec_jac_to_affine(ec_jac_add(ja, jb, p), p);
}

bool ecdsa_p256_verify(const PublicKey& key,
                       const std::array<std::uint8_t, 32>& digest,
                       const std::uint8_t* sig, std::size_t sig_len) {
    DerCursor c{sig, sig_len, 0};
    std::uint8_t tag = 0;
    const std::uint8_t* content = nullptr;
    std::size_t clen = 0;
    if (!c.tlv(&tag, &content, &clen) || tag != 0x30u) return false;
    DerCursor ints{content, clen, 0};
    const std::uint8_t* rb = nullptr;
    std::size_t rb_len = 0;
    if (!ints.tlv(&tag, &rb, &rb_len) || tag != 0x02u) return false;
    const std::uint8_t* sb = nullptr;
    std::size_t sb_len = 0;
    if (!ints.tlv(&tag, &sb, &sb_len) || tag != 0x02u) return false;
    const BigUint r = BigUint::from_bytes(rb, rb_len);
    const BigUint s = BigUint::from_bytes(sb, sb_len);
    const BigUint p = p256_p();
    const BigUint n = p256_n();
    if (r.is_zero() || s.is_zero()) return false;
    if (cmp_big(r, n) >= 0 || cmp_big(s, n) >= 0) return false;
    EcPoint g;
    g.infinity = false;
    {
        // NIST P-256 generator (FIPS 186-4), 32 bytes each.
        static const std::uint8_t gx_bytes[] = {
            0x6b, 0x17, 0xd1, 0xf2, 0xe1, 0x2c, 0x42, 0x47, 0xf8, 0xbc, 0xe6, 0xe5,
            0x63, 0xa4, 0x40, 0xf2, 0x77, 0x03, 0x7d, 0x81, 0x2d, 0xeb, 0x33, 0xa0,
            0xf4, 0xa1, 0x39, 0x45, 0xd8, 0x98, 0xc2, 0x96};
        static const std::uint8_t gy_bytes[] = {
            0x4f, 0xe3, 0x42, 0xe2, 0xfe, 0x1a, 0x7f, 0x9b, 0x8e, 0xe7, 0xeb, 0x4a,
            0x7c, 0x0f, 0x9e, 0x16, 0x2b, 0xce, 0x33, 0x57, 0x6b, 0x31, 0x5e, 0xce,
            0xcb, 0xb6, 0x40, 0x68, 0x37, 0xbf, 0x51, 0xf5};
        g.x = BigUint::from_bytes(gx_bytes, sizeof(gx_bytes));
        g.y = BigUint::from_bytes(gy_bytes, sizeof(gy_bytes));
    }
    const BigUint a = submod_p(p, BigUint{{3u}}, p);
    const BigUint e = BigUint::from_bytes(digest.data(), digest.size());
    const BigUint n_minus2 = sub_big(n, BigUint{{2u}});
    const BigUint w = mod_pow(s, n_minus2, n);
    const BigUint u1 = mod_mul(e, w, n);
    const BigUint u2 = mod_mul(r, w, n);
    EcPoint q;
    q.infinity = false;
    q.x = mod_mul(key.ec_x, BigUint{{1u}}, p);
    q.y = mod_mul(key.ec_y, BigUint{{1u}}, p);
    const EcPoint p1 = ec_mul(u1, g, p, a);
    const EcPoint p2 = ec_mul(u2, q, p, a);
    const EcPoint pt = ec_add_affine(p1, p2, p, a);
    if (pt.infinity) return false;
    const BigUint vx = mod_mul(pt.x, BigUint{{1u}}, n);
    return cmp_big(vx, r) == 0;
}

// ------------------------------------------------------------ LE helpers
std::uint32_t le32(const std::uint8_t* p) {
    return std::uint32_t(p[0]) | (std::uint32_t(p[1]) << 8) |
           (std::uint32_t(p[2]) << 16) | (std::uint32_t(p[3]) << 24);
}
std::uint64_t le64(const std::uint8_t* p) {
    return std::uint64_t(le32(p)) | (std::uint64_t(le32(p + 4)) << 32);
}


// Recomputes the v2 content digest for one digest algorithm. Only
// SHA-256 (0x0101) is implemented; others return false.
bool v2_content_digest(const std::vector<std::uint8_t>& data, std::size_t sig_start,
                       std::size_t cd_off, std::size_t cd_size, std::size_t eocd_off,
                       std::size_t eocd_size,
                       std::array<std::uint8_t, 32>* out) {
    constexpr std::size_t kChunk = 1024u * 1024u;
    std::vector<std::uint8_t> chunk_digests;
    std::uint32_t chunk_count = 0;
    const auto feed_section = [&](const std::uint8_t* p, std::size_t n) {
        std::size_t off = 0;
        while (off < n) {
            const std::size_t take = std::min(kChunk, n - off);
            Sha256 s;
            const std::uint8_t a5 = 0xa5u;
            s.update(&a5, 1);
            std::uint8_t lenbuf[4] = {static_cast<std::uint8_t>(take),
                                      static_cast<std::uint8_t>(take >> 8),
                                      static_cast<std::uint8_t>(take >> 16),
                                      static_cast<std::uint8_t>(take >> 24)};
            s.update(lenbuf, 4);
            s.update(p + off, take);
            const auto d = s.finish(1u + 4u + take);
            chunk_digests.insert(chunk_digests.end(), d.begin(), d.end());
            ++chunk_count;
            off += take;
        }
    };
    feed_section(data.data(), sig_start);
    if (cd_size > 0u) feed_section(data.data() + cd_off, cd_size);
    // EOCD with the CD offset rewritten to the signing-block start.
    std::vector<std::uint8_t> eocd(data.begin() + static_cast<std::ptrdiff_t>(eocd_off),
                                   data.begin() + static_cast<std::ptrdiff_t>(eocd_off + eocd_size));
    if (eocd.size() < 22u) return false;
    const std::uint32_t block_start = static_cast<std::uint32_t>(sig_start);
    eocd[16] = static_cast<std::uint8_t>(block_start);
    eocd[17] = static_cast<std::uint8_t>(block_start >> 8);
    eocd[18] = static_cast<std::uint8_t>(block_start >> 16);
    eocd[19] = static_cast<std::uint8_t>(block_start >> 24);
    feed_section(eocd.data(), eocd.size());

    Sha256 top;
    const std::uint8_t a5a = 0x5au;
    top.update(&a5a, 1);
    std::uint8_t lenbuf[4] = {static_cast<std::uint8_t>(chunk_count),
                              static_cast<std::uint8_t>(chunk_count >> 8),
                              static_cast<std::uint8_t>(chunk_count >> 16),
                              static_cast<std::uint8_t>(chunk_count >> 24)};
    top.update(lenbuf, 4);
    top.update(chunk_digests.data(), chunk_digests.size());
    *out = top.finish(1u + 4u + chunk_digests.size());
    return true;
}

// Length-prefixed reader used throughout the signing block.
struct LpReader {
    const std::uint8_t* p = nullptr;
    std::size_t n = 0;
    std::size_t pos = 0;
    bool lp(const std::uint8_t** out, std::size_t* out_len) {
        if (pos + 4u > n) return false;
        const std::uint32_t len = le32(p + pos);
        pos += 4u;
        if (pos + len > n) return false;
        *out = p + pos;
        *out_len = len;
        pos += len;
        return true;
    }
    bool remaining_is_zero() const { return pos == n; }
};

std::string to_hex(const std::uint8_t* p, std::size_t n) {
    static constexpr char kHex[] = "0123456789abcdef";
    std::string out;
    out.reserve(n * 2u);
    for (std::size_t i = 0; i < n; ++i) {
        out.push_back(kHex[p[i] >> 4]);
        out.push_back(kHex[p[i] & 0x0fu]);
    }
    return out;
}

std::string sha256_hex_of(const std::uint8_t* p, std::size_t n) {
    const auto d = sha256_of(p, n);
    return to_hex(d.data(), d.size());
}

// v1 helpers: base64 decode (standard alphabet, padding tolerated).
std::vector<std::uint8_t> b64_decode(const std::string& s) {
    static const std::string kTab =
        "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    std::vector<std::uint8_t> out;
    std::uint32_t acc = 0;
    int bits = 0;
    for (char c : s) {
        if (c == '=') break;
        const std::size_t v = kTab.find(c);
        if (v == std::string::npos) continue;
        acc = (acc << 6) | static_cast<std::uint32_t>(v);
        bits += 6;
        if (bits >= 8) {
            bits -= 8;
            out.push_back(static_cast<std::uint8_t>(acc >> bits));
        }
    }
    return out;
}

std::vector<std::string> split_lines_keep(const std::uint8_t* p, std::size_t n) {
    // Returns section raw byte ranges as strings split on blank lines.
    std::vector<std::string> sections;
    std::string cur(reinterpret_cast<const char*>(p), n);
    std::size_t start = 0;
    while (start < cur.size()) {
        const std::size_t nl = cur.find("\n\n", start);
        const std::size_t nl2 = cur.find("\r\n\r\n", start);
        std::size_t best = std::string::npos;
        std::size_t adv = 0;
        if (nl2 != std::string::npos && (nl == std::string::npos || nl2 < nl)) {
            best = nl2; adv = 4;
        } else if (nl != std::string::npos) {
            best = nl; adv = 2;
        }
        if (best == std::string::npos) {
            sections.push_back(cur.substr(start));
            break;
        }
        sections.push_back(cur.substr(start, best - start + adv));
        start = best + adv;
    }
    return sections;
}

std::string section_attr(const std::string& section, const std::string& attr) {
    // JAR manifest continuation lines (leading space) are folded here.
    std::string folded;
    std::size_t pos = 0;
    while (pos < section.size()) {
        const std::size_t nl = section.find('\n', pos);
        const std::size_t end = (nl == std::string::npos) ? section.size() : nl + 1;
        std::string line = section.substr(pos, end - pos);
        while (!line.empty() && (line.back() == '\n' || line.back() == '\r'))
            line.pop_back();
        if (!line.empty() && line[0] == ' ' && !folded.empty()) {
            folded += line.substr(1);
        } else {
            if (!folded.empty()) folded += '\n';
            folded += line;
        }
        pos = end;
    }
    const std::string prefix = attr + ": ";
    std::size_t at = 0;
    while (at < folded.size()) {
        const std::size_t nl = folded.find('\n', at);
        const std::size_t end = (nl == std::string::npos) ? folded.size() : nl;
        const std::string line = folded.substr(at, end - at);
        if (line.rfind(prefix, 0) == 0) return line.substr(prefix.size());
        at = end + 1;
    }
    return {};
}

}  // namespace

std::array<std::uint8_t, 32> sha256_digest(const std::uint8_t* data, std::size_t size) {
    return sha256_of(data, size);
}

std::string sha256_hex(const std::uint8_t* data, std::size_t size) {
    return sha256_hex_of(data, size);
}

ApkSignatureInfo verify_apk_signatures(const std::string& path) {
    ApkSignatureInfo info;
    std::error_code ec;
    const auto fsize = std::filesystem::file_size(path, ec);
    if (ec) {
        info.scheme = "invalid";
        info.error = "cannot stat APK: " + path;
        return info;
    }
    if (fsize > (std::uint64_t{1} << 30)) {
        info.scheme = "invalid";
        info.error = "APK too large to verify in memory (>1 GiB)";
        return info;
    }
    std::ifstream in(path, std::ios::binary);
    if (!in) {
        info.scheme = "invalid";
        info.error = "cannot open APK: " + path;
        return info;
    }
    std::vector<std::uint8_t> data(static_cast<std::size_t>(fsize));
    if (fsize > 0u && !in.read(reinterpret_cast<char*>(data.data()),
                               static_cast<std::streamsize>(fsize))) {
        info.scheme = "invalid";
        info.error = "short read on APK: " + path;
        return info;
    }

    // ---- locate EOCD (scan the tail; comment up to 64 KiB) ----
    const std::size_t tail = std::min<std::size_t>(data.size(), 65557u + 22u);
    std::size_t eocd_off = std::string::npos;
    for (std::size_t i = data.size() - tail; i + 22u <= data.size(); ++i) {
        if (le32(data.data() + i) == 0x06054b50u) {
            const std::size_t comment =
                std::size_t(data[i + 20u]) | (std::size_t(data[i + 21u]) << 8);
            if (i + 22u + comment == data.size()) eocd_off = i;
        }
    }
    if (eocd_off == std::string::npos) {
        info.scheme = "invalid";
        info.error = "no end-of-central-directory record";
        return info;
    }
    const std::uint32_t cd_size = le32(data.data() + eocd_off + 12u);
    const std::uint32_t cd_off = le32(data.data() + eocd_off + 16u);
    const std::size_t eocd_size = data.size() - eocd_off;

    // ---- APK signing block (v2) ----
    static constexpr char kMagic[] = "APK Sig Block 42";
    std::size_t sig_start = 0;
    bool have_block = false;
    if (cd_off >= 24u && cd_off + static_cast<std::size_t>(cd_size) <= eocd_off + 2u) {
        const std::uint8_t* footer = data.data() + cd_off - 24u;
        const std::uint64_t block_size = le64(footer);
        if (block_size >= 24u && block_size + 8u <= cd_off &&
            std::memcmp(footer + 8, kMagic, 16) == 0) {
            sig_start = cd_off - static_cast<std::size_t>(block_size + 8u);
            have_block = true;
            // Cross-check the leading size field.
            const std::uint64_t lead = le64(data.data() + sig_start);
            if (lead != block_size) {
                info.warnings.push_back(
                    "APK signing block size fields disagree; treating as unsigned");
                have_block = false;
            }
        }
    }

    std::array<std::uint8_t, 32> expected_digest{};
    bool have_expected = false;
    if (have_block) {
        info.present_v2 = true;
        const std::uint8_t* block = data.data() + sig_start;
        const std::size_t block_total = (cd_off - sig_start);
        // Pairs start after the=u64 total size, end before footer size+magic.
        LpReader pairs{block + 8, block_total - 8u - 24u, 0};
        const std::uint8_t* v2_block = nullptr;
        std::size_t v2_len = 0;
        while (pairs.pos + 12u <= pairs.n) {
            // Each pair: u64 length (id + value), u32 id, value bytes.
            const std::uint64_t pair_len = le64(pairs.p + pairs.pos);
            if (pair_len < 4u || pairs.pos + 8u + pair_len > pairs.n) break;
            const std::uint32_t id = le32(pairs.p + pairs.pos + 8u);
            if (id == 0x7109871au) {
                v2_block = pairs.p + pairs.pos + 12u;
                v2_len = static_cast<std::size_t>(pair_len - 4u);
            }
            pairs.pos += 8u + static_cast<std::size_t>(pair_len);
        }
        if (!v2_block) {
            info.warnings.push_back("APK signing block has no v2 signer block");
            info.present_v2 = false;
        } else {
            LpReader signers{v2_block, v2_len, 0};
            const std::uint8_t* signer = nullptr;
            std::size_t signer_len = 0;
            bool any_digest = false;
            bool any_sig = false;
            if (signers.lp(&signer, &signer_len)) {
                LpReader sr{signer, signer_len, 0};
                const std::uint8_t* signed_data = nullptr;
                std::size_t sd_len = 0;
                const std::uint8_t* signatures = nullptr;
                std::size_t sig_len = 0;
                if (sr.lp(&signed_data, &sd_len) && sr.lp(&signatures, &sig_len)) {
                    LpReader sd{signed_data, sd_len, 0};
                    const std::uint8_t* digests = nullptr;
                    std::size_t dig_len = 0;
                    const std::uint8_t* certs = nullptr;
                    std::size_t cert_len = 0;
                    if (sd.lp(&digests, &dig_len) && sd.lp(&certs, &cert_len)) {
                        // Certificates: first is the signer's.
                        LpReader cr{certs, cert_len, 0};
                        const std::uint8_t* cert = nullptr;
                        std::size_t certn = 0;
                        PublicKey pub;
                        bool have_pub = false;
                        if (cr.lp(&cert, &certn)) {
                            info.signer_fingerprints_sha256.push_back(
                                sha256_hex_of(cert, certn));
                            info.signer_cert_der.assign(cert, cert + certn);
                            have_pub = spki_from_cert(cert, certn, &pub);
                            if (!have_pub)
                                info.warnings.push_back(
                                    "signer certificate public key not understood "
                                    "(only RSA and ECDSA P-256 are verified)");
                        }
                        // Digests list.
                        LpReader dr{digests, dig_len, 0};
                        const std::uint8_t* dentry = nullptr;
                        std::size_t dentry_len = 0;
                        std::vector<std::uint8_t> signed_digest;
                        std::uint32_t digest_alg = 0;
                        while (dr.lp(&dentry, &dentry_len) && dentry_len >= 4u) {
                            digest_alg = le32(dentry);
                            if (digest_alg == 0x0101u) {  // SHA-256
                                signed_digest.assign(dentry + 4, dentry + dentry_len);
                            }
                        }
                        if (!signed_digest.empty()) {
                            any_digest = true;
                            std::array<std::uint8_t, 32> computed{};
                            if (v2_content_digest(data, sig_start, cd_off, cd_size,
                                                  eocd_off, eocd_size, &computed)) {
                                expected_digest = computed;
                                have_expected = true;
                                info.v2_digests_checked = true;
                                info.v2_digests_match =
                                    signed_digest.size() == 32u &&
                                    std::memcmp(signed_digest.data(), computed.data(), 32) == 0;
                            }
                        } else {
                            info.warnings.push_back(
                                "v2 signer uses a digest algorithm other than SHA-256; "
                                "content digests not verified");
                        }
                        // Signatures list: first (alg, signature) pair.
                        LpReader sigr{signatures, sig_len, 0};
                        const std::uint8_t* sentry = nullptr;
                        std::size_t sentry_len = 0;
                        if (have_pub && sigr.lp(&sentry, &sentry_len) && sentry_len > 4u) {
                            const std::uint32_t salg = le32(sentry);
                            const std::uint8_t* sig = sentry + 4;
                            const std::size_t sign = sentry_len - 4u;
                            const auto sd_digest = sha256_of(signed_data, sd_len);
                            if (salg == 0x0104u && pub.is_rsa) {  // RSASSA-PKCS1 SHA-256
                                info.v2_signature_verified =
                                    rsa_pkcs1_sha256_verify(pub, sd_digest, sig, sign);
                                info.v2_signature_failed = !info.v2_signature_verified;
                                any_sig = true;
                            } else if (salg == 0x0201u && pub.is_ec_p256) {
                                info.v2_signature_verified =
                                    ecdsa_p256_verify(pub, sd_digest, sig, sign);
                                info.v2_signature_failed = !info.v2_signature_verified;
                                any_sig = true;
                            } else {
                                info.warnings.push_back(
                                    "v2 signature algorithm 0x" +
                                    to_hex(reinterpret_cast<const std::uint8_t*>(&salg), 1) +
                                    " not verified (supported: RSA-PKCS1-SHA256, "
                                    "ECDSA-P256-SHA256)");
                            }
                        }
                    }
                }
            }
            (void)any_digest;
            (void)any_sig;
            (void)have_expected;
        }
    }

    // ---- v1: META-INF digest chain ----
    {
        ZipReader zip;
        std::string zerr;
        if (zip.open_memory(data.data(), data.size(), &zerr)) {
            std::vector<std::uint8_t> manifest;
            const bool has_manifest =
                zip.read_entry("META-INF/MANIFEST.MF", &manifest, &zerr);
            bool has_sf = false;
            std::string sf_name;
            for (const auto& e : zip.entries()) {
                const std::string& nm = e.name;
                if (nm.rfind("META-INF/", 0) == 0 && nm.size() > 9u &&
                    nm.find('/', 9) == std::string::npos &&
                    ((nm.size() > 3u && nm.compare(nm.size() - 3u, 3u, ".SF") == 0) ||
                     (nm.size() > 4u && nm.compare(nm.size() - 4u, 4u, ".RSA") == 0) ||
                     (nm.size() > 4u && nm.compare(nm.size() - 4u, 4u, ".EC") == 0) ||
                     (nm.size() > 4u && nm.compare(nm.size() - 4u, 4u, ".DSA") == 0))) {
                    info.present_v1 = true;
                    if (nm.compare(nm.size() - 3u, 3u, ".SF") == 0 && sf_name.empty())
                        sf_name = nm;
                }
            }
            has_sf = !sf_name.empty();
            info.has_v1_pair_ = has_manifest && has_sf;
            if (has_manifest && has_sf) {
                std::vector<std::uint8_t> sf_bytes;
                if (zip.read_entry(sf_name, &sf_bytes, &zerr)) {
                    bool ok = true;
                    bool any_checked = false;
                    const std::string sf_text(sf_bytes.begin(), sf_bytes.end());
                    const auto check_digest = [&](const std::string& b64,
                                                  const std::uint8_t* data,
                                                  std::size_t size, bool sha256) {
                        if (b64.empty()) return;
                        any_checked = true;
                        const auto got = b64_decode(b64);
                        if (sha256) {
                            const auto calc = sha256_of(data, size);
                            if (got.size() != 32u ||
                                std::memcmp(got.data(), calc.data(), 32) != 0)
                                ok = false;
                        } else {
                            const auto calc = sha1_of(data, size);
                            if (got.size() != 20u ||
                                std::memcmp(got.data(), calc.data(), 20) != 0)
                                ok = false;
                        }
                    };
                    // Whole-manifest digests (either algorithm, whichever
                    // the signer emitted).
                    check_digest(section_attr(sf_text, "SHA-256-Digest-Manifest"),
                                 manifest.data(), manifest.size(), true);
                    check_digest(section_attr(sf_text, "SHA1-Digest-Manifest"),
                                 manifest.data(), manifest.size(), false);
                    // Per-entry digests in MANIFEST.MF.
                    const auto msections =
                        split_lines_keep(manifest.data(), manifest.size());
                    for (const auto& sec : msections) {
                        const std::string name = section_attr(sec, "Name");
                        const std::string dig256 = section_attr(sec, "SHA-256-Digest");
                        const std::string dig1 = section_attr(sec, "SHA1-Digest");
                        if (name.empty() || (dig256.empty() && dig1.empty())) continue;
                        std::vector<std::uint8_t> entry;
                        if (!zip.read_entry(name, &entry, &zerr)) { ok = false; break; }
                        check_digest(dig256, entry.data(), entry.size(), true);
                        check_digest(dig1, entry.data(), entry.size(), false);
                        if (!ok) break;
                    }
                    // SF digests over the raw MANIFEST sections.
                    if (ok) {
                        const auto ssections =
                            split_lines_keep(sf_bytes.data(), sf_bytes.size());
                        for (const auto& sec : ssections) {
                            const std::string name = section_attr(sec, "Name");
                            const std::string dig256 = section_attr(sec, "SHA-256-Digest");
                            const std::string dig1 = section_attr(sec, "SHA1-Digest");
                            if (name.empty() || (dig256.empty() && dig1.empty())) continue;
                            bool found = false;
                            for (const auto& mraw : msections) {
                                if (section_attr(mraw, "Name") == name) {
                                    found = true;
                                    check_digest(
                                        dig256,
                                        reinterpret_cast<const std::uint8_t*>(mraw.data()),
                                        mraw.size(), true);
                                    check_digest(
                                        dig1,
                                        reinterpret_cast<const std::uint8_t*>(mraw.data()),
                                        mraw.size(), false);
                                    break;
                                }
                            }
                            if (!found) { ok = false; break; }
                            if (!ok) break;
                        }
                    }
                    if (!any_checked) ok = false;
                    info.v1_digests_verified = ok && any_checked;
                    if (!ok && any_checked)
                        info.warnings.push_back(
                            "v1 META-INF digest chain does not verify (file contents "
                            "were changed after signing)");
                    else if (!any_checked)
                        info.warnings.push_back(
                            "v1 META-INF present but carries no SHA-256/SHA1 digests; "
                            "not verified");
                }
            } else if (has_manifest || has_sf) {
                info.warnings.push_back(
                    "v1 signature structures are incomplete (MANIFEST.MF/.SF pair "
                    "missing); digests not verified");
            }
        }
    }

    if (info.present_v2 && info.present_v1) info.scheme = "v1+v2";
    else if (info.present_v2) info.scheme = "v2";
    else if (info.present_v1) info.scheme = "v1";
    else info.scheme = "none";
    if (info.tampered()) info.scheme += " (failed verification)";
    return info;
}

}  // namespace finn::android
