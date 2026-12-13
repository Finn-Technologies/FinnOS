// Host unit tests for the clean-room finn-android runtime. No display, no
// Waydroid, no Android SDK: every fixture below is a real binary built byte by
// byte, and every assert checks a real parser/VM/installer result.

#include "android/android_format.hpp"
#include "android/android_installer.hpp"
#include "android/art_bridge.hpp"
#include "android/dex_runtime.hpp"
#include "android/dex_vm.hpp"
#include "android/framework.hpp"
#include "android/jni_bridge.hpp"
#include "android/microg_provider.hpp"
#include "android/ui_bridge.hpp"
#include "android/zip_reader.hpp"
#include "compat/android_runner.hpp"

#include <zlib.h>

#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace fs = std::filesystem;
namespace android = finn::android;

namespace {

#define CHECK(cond)                                                            \
    do {                                                                       \
        if (!(cond)) {                                                         \
            std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__,        \
                         __LINE__, #cond);                                     \
            return false;                                                      \
        }                                                                      \
    } while (false)

class TempDir {
public:
    explicit TempDir(const std::string& tag) {
        root_ = fs::temp_directory_path() /
                ("finn-android-test-" + tag + "-" + std::to_string(::getpid()));
        std::error_code ec;
        fs::remove_all(root_, ec);
        fs::create_directories(root_, ec);
    }
    ~TempDir() {
        std::error_code ec;
        fs::remove_all(root_, ec);
    }
    fs::path path(std::string_view rel) const { return root_ / std::string(rel); }
    const fs::path& root() const { return root_; }

private:
    fs::path root_;
};

void u16(std::vector<std::uint8_t>& o, std::uint16_t v) {
    o.push_back(static_cast<std::uint8_t>(v));
    o.push_back(static_cast<std::uint8_t>(v >> 8));
}
void u32(std::vector<std::uint8_t>& o, std::uint32_t v) {
    for (int i = 0; i < 4; ++i) o.push_back(static_cast<std::uint8_t>(v >> (i * 8)));
}
void uleb(std::vector<std::uint8_t>& o, std::uint32_t v) {
    do {
        std::uint8_t b = static_cast<std::uint8_t>(v & 0x7fu);
        v >>= 7;
        if (v) b |= 0x80u;
        o.push_back(b);
    } while (v != 0);
}

std::vector<std::uint8_t> deflate_bytes(const std::vector<std::uint8_t>& in) {
    z_stream s{};
    if (::deflateInit2(&s, Z_DEFAULT_COMPRESSION, Z_DEFLATED, -MAX_WBITS, 8,
                       Z_DEFAULT_STRATEGY) != Z_OK) return {};
    std::vector<std::uint8_t> out(in.size() + 256);
    s.next_in = const_cast<Bytef*>(reinterpret_cast<const Bytef*>(in.data()));
    s.avail_in = static_cast<uInt>(in.size());
    s.next_out = out.data();
    s.avail_out = static_cast<uInt>(out.size());
    const int rc = ::deflate(&s, Z_FINISH);
    ::deflateEnd(&s);
    if (rc != Z_STREAM_END) return {};
    out.resize(s.total_out);
    return out;
}

// Minimal ZIP builder with Stored and Deflate entries.
class ZipBuilder {
public:
    void add(const std::string& name, const std::vector<std::uint8_t>& data,
             bool compress = true) {
        items_.push_back({name, data, compress});
    }
    void add_text(const std::string& name, const std::string& text, bool compress = true) {
        add(name, std::vector<std::uint8_t>(text.begin(), text.end()), compress);
    }
    std::vector<std::uint8_t> build() const {
        struct Cd {
            std::string name;
            std::uint16_t method;
            std::uint32_t crc;
            std::uint32_t csize;
            std::uint32_t usize;
            std::uint32_t off;
        };
        std::vector<std::uint8_t> out;
        std::vector<Cd> cds;
        for (const auto& it : items_) {
            const std::uint32_t crc = static_cast<std::uint32_t>(
                ::crc32(0L, it.data.empty() ? Z_NULL : it.data.data(),
                        static_cast<uInt>(it.data.size())));
            std::vector<std::uint8_t> payload = it.data;
            std::uint16_t method = android::kZipMethodStore;
            if (it.compress && !it.data.empty()) {
                auto d = deflate_bytes(it.data);
                if (!d.empty()) {
                    payload = std::move(d);
                    method = android::kZipMethodDeflate;
                }
            }
            const std::uint32_t off = static_cast<std::uint32_t>(out.size());
            u32(out, android::kZipLocalFileSig);
            u16(out, 20); u16(out, 0); u16(out, method);
            u16(out, 0); u16(out, 0);
            u32(out, crc);
            u32(out, static_cast<std::uint32_t>(payload.size()));
            u32(out, static_cast<std::uint32_t>(it.data.size()));
            u16(out, static_cast<std::uint16_t>(it.name.size()));
            u16(out, 0);
            out.insert(out.end(), it.name.begin(), it.name.end());
            out.insert(out.end(), payload.begin(), payload.end());
            cds.push_back({it.name, method, crc,
                           static_cast<std::uint32_t>(payload.size()),
                           static_cast<std::uint32_t>(it.data.size()), off});
        }
        const std::uint32_t cd_off = static_cast<std::uint32_t>(out.size());
        for (const auto& c : cds) {
            u32(out, android::kZipCentralDirSig);
            u16(out, 20); u16(out, 20); u16(out, 0); u16(out, c.method);
            u16(out, 0); u16(out, 0);
            u32(out, c.crc); u32(out, c.csize); u32(out, c.usize);
            u16(out, static_cast<std::uint16_t>(c.name.size()));
            u16(out, 0); u16(out, 0); u16(out, 0); u16(out, 0);
            u32(out, 0); u32(out, c.off);
            out.insert(out.end(), c.name.begin(), c.name.end());
        }
        const std::uint32_t cd_size = static_cast<std::uint32_t>(out.size()) - cd_off;
        u32(out, android::kZipEndCentralDirSig);
        u16(out, 0); u16(out, 0);
        u16(out, static_cast<std::uint16_t>(cds.size()));
        u16(out, static_cast<std::uint16_t>(cds.size()));
        u32(out, cd_size); u32(out, cd_off); u16(out, 0);
        return out;
    }
    bool write(const fs::path& p) const {
        const auto b = build();
        std::ofstream out(p, std::ios::binary | std::ios::trunc);
        out.write(reinterpret_cast<const char*>(b.data()),
                  static_cast<std::streamsize>(b.size()));
        return static_cast<bool>(out);
    }

private:
    struct Item {
        std::string name;
        std::vector<std::uint8_t> data;
        bool compress;
    };
    std::vector<Item> items_;
};

// Binary AXML builder. String indices are real; the attribute table uses the
// real ResXMLTree_attribute layout (dataType at byte 15, data at byte 16).
class AxmlBuilder {
public:
    std::uint32_t string(const std::string& s) {
        auto it = idx_.find(s);
        if (it != idx_.end()) return it->second;
        const std::uint32_t idx = static_cast<std::uint32_t>(strings_.size());
        strings_.push_back(s);
        idx_[s] = idx;
        return idx;
    }

    struct Attr {
        std::uint32_t name;
        std::string value;             // raw string value when non-empty
        std::uint8_t type = android::kResNull;
        std::uint32_t data = 0;
    };

    void start(const std::string& name, std::vector<Attr> attrs) {
        string(name);
        // Register every raw string value before finish() builds the pool;
        // otherwise late string() calls would produce indices outside it.
        for (const auto& a : attrs) {
            if (!a.value.empty()) string(a.value);
        }
        elements_.push_back({true, string(name), std::move(attrs)});
    }
    void end(const std::string& name) {
        elements_.push_back({false, string(name), {}});
    }

    std::vector<std::uint8_t> finish() {
        std::vector<std::uint8_t> pool;
        u16(pool, android::kAxmlStringPool);  // type
        u16(pool, 28);                        // headerSize
        u32(pool, 0);                         // chunk size, patched below
        std::vector<std::uint8_t> strings_blob;
        std::vector<std::uint32_t> offsets;
        for (const auto& s : strings_) {
            offsets.push_back(static_cast<std::uint32_t>(strings_blob.size()));
            uleb(strings_blob, static_cast<std::uint32_t>(s.size()));
            uleb(strings_blob, static_cast<std::uint32_t>(s.size()));
            strings_blob.insert(strings_blob.end(), s.begin(), s.end());
            strings_blob.push_back(0);
        }
        u32(pool, static_cast<std::uint32_t>(strings_.size()));  // stringCount
        u32(pool, 0);                                            // styleCount
        u32(pool, android::kAxmlUtf8Flag);                       // flags
        u32(pool, 28u + 4u * static_cast<std::uint32_t>(strings_.size()));
        u32(pool, 0);
        for (std::uint32_t off : offsets) u32(pool, off);
        pool.insert(pool.end(), strings_blob.begin(), strings_blob.end());
        const std::uint32_t pool_size = static_cast<std::uint32_t>(pool.size());
        for (int i = 0; i < 4; ++i)
            pool[4 + i] = static_cast<std::uint8_t>(pool_size >> (i * 8));

        std::vector<std::uint8_t> out;
        u16(out, android::kAxmlType); u16(out, 8); u32(out, 0);
        out.insert(out.end(), pool.begin(), pool.end());
        for (const auto& el : elements_) {
            const bool is_start = el.start;
            const std::uint32_t size = is_start
                                           ? 36u + static_cast<std::uint32_t>(el.attrs.size()) * 20u
                                           : 24u;
            u16(out, is_start ? android::kAxmlStartElement : android::kAxmlEndElement);
            u16(out, 16); u32(out, size); u32(out, 1); u32(out, 0);  // line/comment
            u32(out, 0);                       // ns
            u32(out, el.name);                 // name
            if (is_start) {
                u16(out, 20);                  // attributeStart
                u16(out, 20);                  // attributeSize
                u16(out, static_cast<std::uint16_t>(el.attrs.size()));
                u16(out, 0); u16(out, 0); u16(out, 0);
                for (const auto& a : el.attrs) {
                    u32(out, 0);               // ns
                    u32(out, a.name);          // name
                    u32(out, a.value.empty() ? android::kAxmlNoEntry : string(a.value));
                    u16(out, 8);               // Res_value size
                    out.push_back(0);          // res0
                    out.push_back(a.type);     // dataType  <-- byte 15
                    u32(out, a.data);          // data      <-- bytes 16..19
                }
            }
        }
        const std::uint32_t total = static_cast<std::uint32_t>(out.size());
        for (int i = 0; i < 4; ++i)
            out[4 + i] = static_cast<std::uint8_t>(total >> (i * 8));
        return out;
    }

private:
    struct Element {
        bool start;
        std::uint32_t name;
        std::vector<Attr> attrs;
    };
    std::vector<std::string> strings_;
    std::map<std::string, std::uint32_t> idx_;
    std::vector<Element> elements_;
};

std::vector<std::uint8_t> make_manifest_axml() {
    AxmlBuilder b;
    const std::uint32_t kPackage = b.string("package");
    (void)kPackage;
    b.start("manifest", {
        {b.string("package"), "com.example.demo", android::kResNull, 0},
        {b.string("versionCode"), "", android::kResIntDec, 7},
        {b.string("versionName"), "1.2.3", android::kResNull, 0},
    });
    b.start("uses-sdk", {
        {b.string("minSdkVersion"), "", android::kResIntDec, 21},
        {b.string("targetSdkVersion"), "", android::kResIntDec, 37},
    });
    b.end("uses-sdk");
    b.start("application", {
        {b.string("label"), "Demo App", android::kResNull, 0},
        {b.string("name"), "com.example.demo.DemoApp", android::kResNull, 0},
    });
    b.start("activity", {
        {b.string("name"), ".MainActivity", android::kResNull, 0},
        {b.string("exported"), "", android::kResIntBoolean, 1},
    });
    b.start("intent-filter", {});
    b.start("action", {{b.string("name"), "android.intent.action.MAIN",
                        android::kResNull, 0}});
    b.end("action");
    b.start("category", {{b.string("name"), "android.intent.category.LAUNCHER",
                          android::kResNull, 0}});
    b.end("category");
    b.end("intent-filter");
    b.end("activity");
    b.end("application");
    b.end("manifest");
    return b.finish();
}

std::vector<std::uint8_t> make_layout_axml() {
    AxmlBuilder b;
    b.start("LinearLayout", {{b.string("orientation"), "vertical", android::kResNull, 0}});
    b.start("TextView", {
        {b.string("id"), "@+id/demo_text", android::kResNull, 0},
        {b.string("text"), "Hello FinnOS", android::kResNull, 0},
    });
    b.end("TextView");
    b.start("Button", {
        {b.string("id"), "@+id/tap_button", android::kResNull, 0},
        {b.string("text"), "Tap me", android::kResNull, 0},
        {b.string("onClick"), "onTap", android::kResNull, 0},
    });
    b.end("Button");
    b.end("LinearLayout");
    return b.finish();
}

// SHA-1 for the DEX signature field (independent copy from the runtime's one).
void sha1(const std::uint8_t* data, std::size_t len, std::uint8_t out[20]) {
    const std::size_t padded = ((len + 9u + 63u) / 64u) * 64u;
    std::vector<std::uint8_t> m(padded, 0);
    if (len) std::memcpy(m.data(), data, len);
    m[len] = 0x80u;
    const std::uint64_t bits = static_cast<std::uint64_t>(len) * 8u;
    for (int i = 0; i < 8; ++i)
        m[padded - 1u - static_cast<std::size_t>(i)] =
            static_cast<std::uint8_t>(bits >> (i * 8));
    std::uint32_t h[5] = {0x67452301u, 0xEFCDAB89u, 0x98BADCFEu,
                          0x10325476u, 0xC3D2E1F0u};
    std::uint32_t w[80] = {};
    auto rot = [](std::uint32_t v, unsigned n) { return (v << n) | (v >> (32 - n)); };
    for (std::size_t off = 0; off < padded; off += 64u) {
        for (int i = 0; i < 16; ++i) {
            const std::uint8_t* p = m.data() + off + static_cast<std::size_t>(i) * 4;
            w[i] = (std::uint32_t(p[0]) << 24) | (std::uint32_t(p[1]) << 16) |
                   (std::uint32_t(p[2]) << 8) | std::uint32_t(p[3]);
        }
        for (int i = 16; i < 80; ++i)
            w[i] = rot(w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16], 1);
        std::uint32_t a = h[0], bb = h[1], c = h[2], d = h[3], e = h[4];
        for (int i = 0; i < 80; ++i) {
            std::uint32_t f = 0, k = 0;
            if (i < 20) { f = (bb & c) | (~bb & d); k = 0x5A827999u; }
            else if (i < 40) { f = bb ^ c ^ d; k = 0x6ED9EBA1u; }
            else if (i < 60) { f = (bb & c) | (bb & d) | (c & d); k = 0x8F1BBCDCu; }
            else { f = bb ^ c ^ d; k = 0xCA62C1D6u; }
            const std::uint32_t t = rot(a, 5) + f + e + k + w[i];
            e = d; d = c; c = rot(bb, 30); bb = a; a = t;
        }
        h[0] += a; h[1] += bb; h[2] += c; h[3] += d; h[4] += e;
    }
    for (int i = 0; i < 5; ++i) {
        out[i * 4] = static_cast<std::uint8_t>(h[i] >> 24);
        out[i * 4 + 1] = static_cast<std::uint8_t>(h[i] >> 16);
        out[i * 4 + 2] = static_cast<std::uint8_t>(h[i] >> 8);
        out[i * 4 + 3] = static_cast<std::uint8_t>(h[i]);
    }
}

void patch32(std::vector<std::uint8_t>& b, std::size_t off, std::uint32_t v) {
    for (int i = 0; i < 4; ++i)
        b[off + static_cast<std::size_t>(i)] = static_cast<std::uint8_t>(v >> (i * 8));
}

// A real, verifiable DEX with three methods: addOne (interpretable),
// onCreate (return-void) and unsupported (opcode outside the decoder subset).
std::vector<std::uint8_t> make_test_dex() {
    const std::vector<std::string> strings = {
        "Demo.java", "Lcom/example/Demo;", "V", "I", "addOne", "onCreate",
        "unsupported", "DemoActivity",
    };
    std::vector<std::uint8_t> b(android::kDexHeaderSize, 0);
    std::memcpy(b.data(), "dex\n035\0", 8);
    patch32(b, 36, android::kDexHeaderSize);
    patch32(b, 40, android::kDexEndianLittle);

    std::vector<std::uint8_t> body;
    std::vector<std::uint32_t> str_off;
    for (const auto& s : strings) {
        // DEX offsets are file-relative; strings live after the 0x70 header.
        str_off.push_back(static_cast<std::uint32_t>(
            android::kDexHeaderSize + body.size()));
        uleb(body, static_cast<std::uint32_t>(s.size()));
        body.insert(body.end(), s.begin(), s.end());
        body.push_back(0);
    }
    while (body.size() % 4u) body.push_back(0);
    const std::uint32_t string_ids_off = static_cast<std::uint32_t>(b.size() + body.size());
    for (std::uint32_t off : str_off) u32(body, off);

    // Index spaces: string indices are 0..7; type_ids are 0(LDemo;) and 1(V);
    // method_ids reference a type index and a string index for the name.
    const std::uint16_t demo_type_idx = 0;
    const std::uint16_t void_type_idx = 1;
    const std::uint32_t type_ids_off = static_cast<std::uint32_t>(b.size() + body.size());
    u32(body, 1);  // descriptor_idx for Lcom/example/Demo;
    u32(body, 2);  // descriptor_idx for V

    // proto: shorty "V" (string 2), return type V (type 1), no params
    const std::uint32_t proto_ids_off = static_cast<std::uint32_t>(b.size() + body.size());
    u32(body, 2); u32(body, void_type_idx); u32(body, 0);

    const std::uint32_t method_ids_off = static_cast<std::uint32_t>(b.size() + body.size());
    const std::uint32_t addOne_idx = 0, onCreate_idx = 1, unsupported_idx = 2;
    for (std::uint32_t name_idx : {4u, 5u, 6u}) {
        u16(body, demo_type_idx);
        u16(body, 0);  // proto
        u32(body, name_idx);
    }

    auto code_item = [](std::uint16_t regs, std::uint16_t ins,
                        const std::vector<std::uint16_t>& insns) {
        std::vector<std::uint8_t> c;
        u16(c, regs); u16(c, ins); u16(c, 0); u16(c, 0);
        u32(c, 0);
        u32(c, static_cast<std::uint32_t>(insns.size()));
        for (std::uint16_t i : insns) u16(c, i);
        return c;
    };
    // addOne(int x): v2 = x; const/4 v1, #1; add-int v0, v2, v1; return v0
    const std::vector<std::uint16_t> add_code = {
        0x1112u,  // const/4 v1, #1 (opcode in low byte of first unit)
        0x0090u,  // add-int opcode; vAA in high byte = v0 (destination)
        0x0102u,  // vBB = v2, vCC = v1  -> v0 = v2 + v1
        0x000fu,  // return v0
    };
    const std::vector<std::uint16_t> create_code = {0x000eu};  // return-void
    const std::vector<std::uint16_t> bad_code = {0x00e3u};     // unsupported

    const std::uint32_t code_add = static_cast<std::uint32_t>(b.size() + body.size());
    auto c1 = code_item(3, 1, add_code); body.insert(body.end(), c1.begin(), c1.end());
    const std::uint32_t code_create = static_cast<std::uint32_t>(b.size() + body.size());
    auto c2 = code_item(1, 0, create_code); body.insert(body.end(), c2.begin(), c2.end());
    const std::uint32_t code_bad = static_cast<std::uint32_t>(b.size() + body.size());
    auto c3 = code_item(1, 0, bad_code); body.insert(body.end(), c3.begin(), c3.end());

    while (body.size() % 4u) body.push_back(0);
    const std::uint32_t class_data_off = static_cast<std::uint32_t>(b.size() + body.size());
    uleb(body, 0);  // static fields
    uleb(body, 0);  // instance fields
    uleb(body, 3);  // direct methods
    uleb(body, 0);  // virtual methods
    uleb(body, addOne_idx);        uleb(body, 1); uleb(body, code_add);
    uleb(body, onCreate_idx - addOne_idx);  uleb(body, 1); uleb(body, code_create);
    uleb(body, unsupported_idx - onCreate_idx); uleb(body, 1); uleb(body, code_bad);

    while (body.size() % 4u) body.push_back(0);
    const std::uint32_t class_defs_off = static_cast<std::uint32_t>(b.size() + body.size());
    u32(body, 0);            // class_idx
    u32(body, 1);            // access_flags
    u32(body, 0xffffffffu);  // superclass_idx (absent)
    u32(body, 0); u32(body, 0); u32(body, 0);  // interfaces, source_file_idx, annotations
    u32(body, class_data_off); u32(body, 0);

    const std::uint32_t data_off = static_cast<std::uint32_t>(b.size() + body.size() -
                                                               (class_defs_off - (b.size() + body.size() - 0)));
    (void)data_off;
    b.insert(b.end(), body.begin(), body.end());
    const std::uint32_t file_size = static_cast<std::uint32_t>(b.size());
    patch32(b, 32, file_size);
    patch32(b, 56, static_cast<std::uint32_t>(strings.size()));
    patch32(b, 60, string_ids_off);
    patch32(b, 64, 2); patch32(b, 68, type_ids_off);
    patch32(b, 72, 1); patch32(b, 76, proto_ids_off);
    patch32(b, 88, 3); patch32(b, 92, method_ids_off);
    patch32(b, 96, 1); patch32(b, 100, class_defs_off);
    // The checksum covers bytes 12..end, including the signature field, so
    // write the signature first and only then compute Adler-32.
    std::uint8_t digest[20] = {};
    sha1(b.data() + 32, file_size - 32u, digest);
    std::memcpy(b.data() + 12, digest, 20);
    const std::uint32_t adler = static_cast<std::uint32_t>(
        ::adler32(::adler32(0L, Z_NULL, 0), b.data() + 12,
                  static_cast<uInt>(file_size - 12u)));
    patch32(b, 8, adler);
    return b;
}

std::vector<std::uint8_t> make_test_elf(std::uint16_t machine) {
    std::vector<std::uint8_t> e(64, 0);
    e[0] = 0x7f; e[1] = 'E'; e[2] = 'L'; e[3] = 'F';
    e[4] = 2; e[5] = 1; e[6] = 1; e[16] = 3;
    e[18] = static_cast<std::uint8_t>(machine);
    e[19] = static_cast<std::uint8_t>(machine >> 8);
    return e;
}

bool test_zip_reader() {
    ZipBuilder z;
    z.add_text("stored.txt", "stored payload", false);
    z.add_text("nested/deflated.txt", std::string(512, 'Z') + " end", true);
    const auto bytes = z.build();
    android::ZipReader r;
    std::string err;
    CHECK(r.open_memory(bytes.data(), bytes.size(), &err));
    CHECK(r.entries().size() == 2);
    std::string s;
    CHECK(r.read_entry_text("stored.txt", &s, &err));
    CHECK(s == "stored payload");
    CHECK(r.read_entry_text("nested/deflated.txt", &s, &err));
    CHECK(s == std::string(512, 'Z') + " end");
    CHECK(!android::ZipReader::is_safe_entry_path("../evil"));
    CHECK(!android::ZipReader::is_safe_entry_path("/etc/passwd"));
    CHECK(android::ZipReader::is_safe_entry_path("res/layout/main.xml"));
    ZipBuilder evil;
    evil.add_text("../evil.txt", "x", false);
    const auto eb = evil.build();
    CHECK(!r.open_memory(eb.data(), eb.size(), &err));
    return true;
}

bool test_axml_typed_values_and_manifest() {
    const auto bytes = make_manifest_axml();
    const auto doc = android::parse_axml_bytes(bytes);
    CHECK(doc.valid);
    CHECK(doc.strings.size() > 8);
    int saw_int = 0;
    for (const auto& el : doc.elements) {
        if (el.name != "manifest" || el.is_end) continue;
        const auto* vc = el.attr("versionCode");
        CHECK(vc != nullptr);
        // Typed integer: rawValue is absent, dataType is INT_DEC, data is 7.
        CHECK(vc->raw_value == android::kAxmlNoEntry);
        CHECK(vc->data_type == android::kResIntDec);
        CHECK(vc->data == 7);
        CHECK(vc->value == "7");
        ++saw_int;
    }
    CHECK(saw_int == 1);
    const auto m = android::parse_binary_manifest(doc);
    CHECK(m.valid);
    CHECK(m.package_name == "com.example.demo");
    CHECK(m.version_code == 7);          // the typed-value offset regression
    CHECK(m.version_name == "1.2.3");
    CHECK(m.min_sdk == 21);
    CHECK(m.target_sdk == 37);
    CHECK(m.application_label == "Demo App");
    CHECK(m.activities.size() == 1);
    CHECK(m.activities[0].launcher);     // MAIN + LAUNCHER attached to activity
    CHECK(m.activities[0].name == ".MainActivity");
    CHECK(m.activities[0].exported);
    return true;
}

bool test_dex_decode_and_interpreter() {
    const auto bytes = make_test_dex();
    const auto v = android::verify_dex_header(bytes.data(), bytes.size());
    CHECK(v.valid);
    CHECK(v.checksum_valid);
    CHECK(v.signature_valid);
    const auto dex = android::parse_dex_bytes(bytes);
    CHECK(dex.valid);
    CHECK(dex.classes.size() == 1);
    CHECK(dex.methods.size() == 3);
    CHECK(dex.code_method_count() == 3);

    android::ArtBridge art;
    std::string err;
    CHECK(art.load(dex, &err));
    const auto* add = art.dex().find_method("Lcom/example/Demo;", "addOne");
    CHECK(add != nullptr);
    const auto dis = android::disassemble_dex_code([&] {
        for (const auto& c : art.dex().classes)
            for (const auto& m : c.direct_methods)
                if (m.name == "addOne") return m.code;
        return android::DexCodeItem{};
    }());
    CHECK(dis.complete);
    CHECK(dis.instructions.size() == 3);     // const/4, add-int (2 units), return
    CHECK(dis.instructions[0].mnemonic == "const/4");
    CHECK(dis.instructions[1].width == 2);   // add-int is 23x, two code units
    CHECK(dis.instructions[2].mnemonic == "return");

    const auto result = art.execute_simple(*add, {41}, 3u, &err);
    CHECK(result.ok);
    CHECK(result.return_value == 42);

    const auto* bad = art.dex().find_method("Lcom/example/Demo;", "unsupported");
    CHECK(bad != nullptr);
    const auto bad_result = art.execute_simple(*bad, {}, 1u);
    CHECK(!bad_result.ok);
    CHECK(!bad_result.supported);
    CHECK(bad_result.error.find("outside") != std::string::npos);

    const auto audit = art.audit();
    CHECK(audit.valid);
    CHECK(audit.code_method_count == 3);
    CHECK(audit.fully_decoded_methods == 2);
    CHECK(audit.partial_methods == 1);
    CHECK(!audit.unsupported_opcodes.empty());
    return true;
}

bool test_install_diagnose_run() {
    TempDir tmp("install");
    const std::string root = tmp.path("android_root").string();

    ZipBuilder z;
    const auto manifest = make_manifest_axml();
    z.add("AndroidManifest.xml", manifest, true);
    z.add_text("res/layout/main.xml", std::string(), false);  // replaced below
    // Replace the placeholder with real binary layout bytes.
    {
        ZipBuilder z2;
        z2.add("AndroidManifest.xml", manifest, true);
        z2.add("res/layout/main.xml", make_layout_axml(), true);
        z2.add("classes.dex", make_test_dex(), true);
        z2.add("lib/" + android::abi_name(android::host_abi()) + "/libdemo.so",
               make_test_elf(android::abi_elf_machine(android::host_abi())), true);
        const auto bytes = z2.build();
        const fs::path apk = tmp.path("demo.apk");
        std::ofstream out(apk, std::ios::binary | std::ios::trunc);
        out.write(reinterpret_cast<const char*>(bytes.data()),
                  static_cast<std::streamsize>(bytes.size()));
        out.close();

        CHECK(finn::compat::is_apk_package_path(apk.string()));
        const auto d = android::diagnose_android_package(apk.string());
        CHECK(d.valid);
        CHECK(d.apk.manifest.package_name == "com.example.demo");
        CHECK(d.apk.manifest.version_code == 7);
        CHECK(d.api_compatible);
        CHECK(d.dex_analyzable);
        CHECK(!d.apk.dex_files.empty() && d.apk.dex_files[0].header_valid);
        CHECK(!d.apk.native_libs.empty() && d.apk.native_libs[0].host_compatible);

        const auto install = android::install_android_package(apk.string(), root);
        CHECK(install.ok);
        CHECK(install.app.id == "android:com-example-demo");
        CHECK(install.app.version_code == 7);
        CHECK(fs::exists(install.app.package_path));

        auto apps = android::discover_installed_android_apps(root);
        // Install also registers the two pre-installed microG providers.
        std::vector<android::InstalledAndroidApp> demo_apps;
        for (const auto& a : apps)
            if (a.package_name == "com.example.demo") demo_apps.push_back(a);
        CHECK(demo_apps.size() == 1);
        const auto compat_apps = finn::compat::discover_android_apps(
            android::default_android_registry_path(root));
        bool compat_has_demo = false;
        for (const auto& a : compat_apps)
            if (a.id == demo_apps[0].id) compat_has_demo = true;
        CHECK(compat_has_demo);

        std::string run_err;
        const auto report = android::run_android_package(
            "com.example.demo", true, root, &run_err);
        CHECK(report.ok);
        CHECK(report.activity == "com.example.demo.MainActivity");
        CHECK(!report.lifecycle_log.empty());

        CHECK(android::uninstall_android_app("com.example.demo", root, &run_err));
        // The demo app is gone; the pre-installed microG provider packages
        // registered by the run above remain (they are system packages).
        for (const auto& remaining : android::discover_installed_android_apps(root))
            CHECK(remaining.package_name != "com.example.demo");
    }
    return true;
}

bool test_ui_bridge_json() {
    android::AndroidUiEngine ui;
    const std::string json = R"({
      "title":"Demo",
      "state":{"count":1},
      "root":{"type":"LinearLayout","id":"root","children":[
        {"type":"TextView","id":"label","text":"Count: {{count}}"},
        {"type":"Button","id":"btn","text":"Tap","onClick":"onTap"}
      ]}
    })";
    std::string err;
    CHECK(ui.inflate_json(json, &err));
    CHECK(ui.title() == "Demo");
    const auto* label = ui.find_node("label");
    CHECK(label != nullptr);
    CHECK(ui.resolve_text(*label) == "Count: 1");
    ui.set_state("count", "2");
    CHECK(ui.resolve_text(*label) == "Count: 2");
    int clicks = 0;
    ui.set_event_handler([&](const std::string& h, const std::string& id,
                             const std::string&) {
        if (h == "onTap" && id == "btn") ++clicks;
    });
    CHECK(ui.trigger_click("btn"));
    CHECK(clicks == 1);
    CHECK(ui.set_text("label", "Changed"));
    CHECK(ui.get_text("label") == "Changed");
    ui.run_activity_lifecycle({"onCreate", "onResume", "bogus"});
    CHECK(ui.lifecycle_log().size() == 3);
    CHECK(ui.lifecycle_log()[2].find("unknown lifecycle phase") != std::string::npos);
    return true;
}


// ------------------------------------------------------------ DexBuilder
// Minimal configurable DEX writer for VM tests: strings/types/protos/
// methods/fields/classes/code items (incl. try/catch tables), emitting a
// verifiable header (SHA-1 + Adler-32) exactly like make_test_dex above.
void put_sleb(std::vector<std::uint8_t>& o, std::int64_t v) {
    bool more = true;
    while (more) {
        std::uint8_t byte = static_cast<std::uint8_t>(v & 0x7f);
        v >>= 7;
        if ((v == 0 && (byte & 0x40u) == 0u) || (v == -1 && (byte & 0x40u) != 0u))
            more = false;
        else
            byte = static_cast<std::uint8_t>(byte | 0x80u);
        o.push_back(byte);
    }
}

struct DexBuilder {
    struct CodeSpec {
        std::uint16_t regs = 0;
        std::uint16_t ins = 0;
        std::vector<std::uint16_t> insns;
        struct TrySpec {
            std::uint32_t start = 0;
            std::uint32_t count = 0;
            std::uint32_t handler = 0;
        };
        struct HandlerSpec {
            std::vector<std::pair<std::uint32_t, std::uint32_t>> entries;  // type,addr
            bool has_catch_all = false;
            std::uint32_t catch_all = 0;
        };
        std::vector<TrySpec> tries;
        std::vector<HandlerSpec> handlers;
    };
    struct EncodedMethodSpec {
        std::uint32_t method_idx = 0;
        std::uint32_t flags = 0x1;  // public
        bool has_code = true;
        CodeSpec code;
    };
    struct EncodedFieldSpec {
        std::uint32_t field_idx = 0;
        std::uint32_t flags = 0x1;
    };
    struct ClassSpec {
        std::string name;   // descriptor
        std::string super;  // descriptor, empty = none
        std::vector<EncodedFieldSpec> sfields;
        std::vector<EncodedFieldSpec> ifields;
        std::vector<EncodedMethodSpec> dmethods;
        std::vector<EncodedMethodSpec> vmethods;
        std::uint32_t access = 0x1;
    };

    std::vector<std::string> strings;
    std::map<std::string, std::uint32_t> string_idx;
    std::vector<std::string> types;
    std::map<std::string, std::uint32_t> type_idx;
    struct Proto {
        std::string ret;
        std::vector<std::string> params;
        std::string shorty;
    };
    std::vector<Proto> protos;
    std::map<std::string, std::uint32_t> proto_idx;
    struct MethodId {
        std::uint16_t cls = 0;
        std::uint16_t proto = 0;
        std::uint32_t name = 0;
    };
    std::vector<MethodId> methods;
    std::map<std::string, std::uint32_t> method_lookup;
    struct FieldId {
        std::uint16_t cls = 0;
        std::uint16_t type = 0;
        std::uint32_t name = 0;
    };
    std::vector<FieldId> fields;
    std::map<std::string, std::uint32_t> field_lookup;
    std::vector<ClassSpec> classes;

    std::uint32_t str(const std::string& s) {
        const auto it = string_idx.find(s);
        if (it != string_idx.end()) return it->second;
        const std::uint32_t idx = static_cast<std::uint32_t>(strings.size());
        strings.push_back(s);
        string_idx[s] = idx;
        return idx;
    }
    std::uint32_t type(const std::string& desc) {
        const auto it = type_idx.find(desc);
        if (it != type_idx.end()) return it->second;
        str(desc);
        const std::uint32_t idx = static_cast<std::uint32_t>(types.size());
        types.push_back(desc);
        type_idx[desc] = idx;
        return idx;
    }
    static std::string signature_of(const std::string& ret,
                                    const std::vector<std::string>& params) {
        std::string sig = "(";
        for (const auto& p : params) sig += p;
        sig += ")" + ret;
        return sig;
    }
    std::uint32_t proto(const std::string& ret,
                        const std::vector<std::string>& params) {
        const std::string key = signature_of(ret, params);
        const auto it = proto_idx.find(key);
        if (it != proto_idx.end()) return it->second;
        type(ret);
        for (const auto& p : params) type(p);
        std::string shorty(1, ret.empty() ? 'V' : ret[0]);
        for (const auto& p : params) shorty.push_back(p.empty() ? 'V' : p[0]);
        str(shorty);
        const std::uint32_t idx = static_cast<std::uint32_t>(protos.size());
        protos.push_back({ret, params, shorty});
        proto_idx[key] = idx;
        return idx;
    }
    std::uint32_t method(const std::string& cls, const std::string& name,
                         const std::string& ret,
                         const std::vector<std::string>& params) {
        const std::string key = cls + "->" + name + signature_of(ret, params);
        const auto it = method_lookup.find(key);
        if (it != method_lookup.end()) return it->second;
        MethodId m;
        m.cls = static_cast<std::uint16_t>(type(cls));
        m.proto = static_cast<std::uint16_t>(proto(ret, params));
        m.name = str(name);
        const std::uint32_t idx = static_cast<std::uint32_t>(methods.size());
        methods.push_back(m);
        method_lookup[key] = idx;
        return idx;
    }
    std::uint32_t field(const std::string& cls, const std::string& name,
                        const std::string& type_desc) {
        const std::string key = cls + "->" + name;
        const auto it = field_lookup.find(key);
        if (it != field_lookup.end()) return it->second;
        FieldId f;
        f.cls = static_cast<std::uint16_t>(type(cls));
        f.type = static_cast<std::uint16_t>(type(type_desc));
        f.name = str(name);
        const std::uint32_t idx = static_cast<std::uint32_t>(fields.size());
        fields.push_back(f);
        field_lookup[key] = idx;
        return idx;
    }

    std::vector<std::uint8_t> build() {
        for (const auto& c : classes) {
            type(c.name);
            if (!c.super.empty()) type(c.super);
        }
        std::vector<std::uint8_t> b(android::kDexHeaderSize, 0);
        std::memcpy(b.data(), "dex\n035\0", 8);
        patch32(b, 36, android::kDexHeaderSize);
        patch32(b, 40, android::kDexEndianLittle);
        std::vector<std::uint8_t> body;
        const auto file_off = [&]() {
            return static_cast<std::uint32_t>(android::kDexHeaderSize + body.size());
        };
        const auto align4 = [&]() {
            while (file_off() % 4u) body.push_back(0);
        };
        std::vector<std::uint32_t> string_offsets;
        for (const auto& s : strings) {
            string_offsets.push_back(file_off());
            uleb(body, static_cast<std::uint32_t>(s.size()));
            body.insert(body.end(), s.begin(), s.end());
            body.push_back(0);
        }
        align4();
        const std::uint32_t string_ids_off = file_off();
        for (std::uint32_t off : string_offsets) u32(body, off);
        const std::uint32_t type_ids_off = file_off();
        for (const auto& t : types) u32(body, string_idx[t]);
        // parameter lists (referenced by proto_ids below)
        std::vector<std::uint32_t> params_offs;
        {
            std::vector<std::uint8_t> blob;
            for (const auto& p : protos) {
                if (p.params.empty()) {
                    params_offs.push_back(0);
                    continue;
                }
                params_offs.push_back(static_cast<std::uint32_t>(
                    android::kDexHeaderSize + body.size() + blob.size()));
                u32(blob, static_cast<std::uint32_t>(p.params.size()));
                for (const auto& param : p.params)
                    u16(blob, static_cast<std::uint16_t>(type_idx[param]));
            }
            body.insert(body.end(), blob.begin(), blob.end());
        }
        align4();
        const std::uint32_t proto_ids_off = file_off();
        for (std::size_t i = 0; i < protos.size(); ++i) {
            u32(body, string_idx[protos[i].shorty]);
            u32(body, type_idx[protos[i].ret]);
            u32(body, params_offs[i]);
        }
        const std::uint32_t field_ids_off = file_off();
        for (const auto& f : fields) {
            u16(body, f.cls);
            u16(body, f.type);
            u32(body, f.name);
        }
        const std::uint32_t method_ids_off = file_off();
        for (const auto& m : methods) {
            u16(body, m.cls);
            u16(body, m.proto);
            u32(body, m.name);
        }
        // code items first (class_data references their offsets)
        std::map<const EncodedMethodSpec*, std::uint32_t> code_off_of;
        for (const auto& c : classes) {
            const auto emit_code = [&](const EncodedMethodSpec& em) {
                if (!em.has_code) {
                    code_off_of[&em] = 0;
                    return;
                }
                align4();
                code_off_of[&em] = file_off();
                const CodeSpec& code = em.code;
                u16(body, code.regs);
                u16(body, code.ins);
                u16(body, code.ins);
                u16(body, static_cast<std::uint16_t>(code.tries.size()));
                u32(body, 0);
                u32(body, static_cast<std::uint32_t>(code.insns.size()));
                for (std::uint16_t unit : code.insns) u16(body, unit);
                if (!code.tries.empty()) {
                    align4();
                    std::vector<std::vector<std::uint8_t>> encoded;
                    for (const auto& h : code.handlers) {
                        std::vector<std::uint8_t> hb;
                        const std::int64_t count =
                            h.has_catch_all
                                ? -static_cast<std::int64_t>(h.entries.size()) - 1
                                : static_cast<std::int64_t>(h.entries.size());
                        put_sleb(hb, count);
                        std::uint64_t prev_type = 0;
                        std::uint64_t prev_addr = 0;
                        for (const auto& [tidx, addr] : h.entries) {
                            uleb(hb, tidx - prev_type);
                            prev_type = tidx;
                            uleb(hb, addr - prev_addr);
                            prev_addr = addr;
                        }
                        if (h.has_catch_all)
                            put_sleb(hb, static_cast<std::int64_t>(h.catch_all) -
                                             static_cast<std::int64_t>(prev_addr));
                        encoded.push_back(std::move(hb));
                    }
                    std::vector<std::uint8_t> size_prefix;
                    uleb(size_prefix, static_cast<std::uint32_t>(encoded.size()));
                    std::vector<std::uint32_t> handler_offsets;
                    std::uint32_t cursor =
                        static_cast<std::uint32_t>(size_prefix.size());
                    for (const auto& hb : encoded) {
                        handler_offsets.push_back(cursor);
                        cursor += static_cast<std::uint32_t>(hb.size());
                    }
                    for (const auto& t : code.tries) {
                        u32(body, t.start);
                        u16(body, static_cast<std::uint16_t>(t.count));
                        u16(body, static_cast<std::uint16_t>(
                                      handler_offsets[t.handler]));
                    }
                    body.insert(body.end(), size_prefix.begin(), size_prefix.end());
                    for (const auto& hb : encoded)
                        body.insert(body.end(), hb.begin(), hb.end());
                }
            };
            for (const auto& em : c.dmethods) emit_code(em);
            for (const auto& em : c.vmethods) emit_code(em);
        }
        align4();
        std::vector<std::uint32_t> class_data_offsets;
        for (const auto& c : classes) {
            class_data_offsets.push_back(file_off());
            const auto emit_fields = [&](std::vector<EncodedFieldSpec> specs) {
                std::stable_sort(specs.begin(), specs.end(),
                                 [](const EncodedFieldSpec& a,
                                    const EncodedFieldSpec& b) {
                                     return a.field_idx < b.field_idx;
                                 });
                std::uint32_t prev = 0;
                for (const auto& sspec : specs) {
                    uleb(body, sspec.field_idx - prev);
                    prev = sspec.field_idx;
                    uleb(body, sspec.flags);
                }
            };
            const auto emit_methods = [&](const std::vector<EncodedMethodSpec>& specs) {
                std::vector<const EncodedMethodSpec*> sorted;
                for (const auto& sspec : specs) sorted.push_back(&sspec);
                std::stable_sort(sorted.begin(), sorted.end(),
                                 [](const EncodedMethodSpec* a,
                                    const EncodedMethodSpec* b) {
                                     return a->method_idx < b->method_idx;
                                 });
                std::uint32_t prev = 0;
                for (const EncodedMethodSpec* em : sorted) {
                    uleb(body, em->method_idx - prev);
                    prev = em->method_idx;
                    uleb(body, em->flags);
                    uleb(body, code_off_of[em]);
                }
            };
            // DEX class_data layout: all four counts first, then entries.
            uleb(body, static_cast<std::uint32_t>(c.sfields.size()));
            uleb(body, static_cast<std::uint32_t>(c.ifields.size()));
            uleb(body, static_cast<std::uint32_t>(c.dmethods.size()));
            uleb(body, static_cast<std::uint32_t>(c.vmethods.size()));
            emit_fields(c.sfields);
            emit_fields(c.ifields);
            emit_methods(c.dmethods);
            emit_methods(c.vmethods);
        }
        const std::uint32_t class_defs_off = file_off();
        for (std::size_t i = 0; i < classes.size(); ++i) {
            const auto& c = classes[i];
            u32(body, type_idx[c.name]);
            u32(body, c.access);
            u32(body, c.super.empty() ? 0xffffffffu : type_idx[c.super]);
            u32(body, 0);
            u32(body, 0xffffffffu);
            u32(body, 0);
            u32(body, class_data_offsets[i]);
            u32(body, 0);
        }
        b.insert(b.end(), body.begin(), body.end());
        patch32(b, 32, static_cast<std::uint32_t>(b.size()));
        patch32(b, 56, static_cast<std::uint32_t>(strings.size()));
        patch32(b, 60, string_ids_off);
        patch32(b, 64, static_cast<std::uint32_t>(types.size()));
        patch32(b, 68, type_ids_off);
        patch32(b, 72, static_cast<std::uint32_t>(protos.size()));
        patch32(b, 76, proto_ids_off);
        patch32(b, 80, static_cast<std::uint32_t>(fields.size()));
        patch32(b, 84, field_ids_off);
        patch32(b, 88, static_cast<std::uint32_t>(methods.size()));
        patch32(b, 92, method_ids_off);
        patch32(b, 96, static_cast<std::uint32_t>(classes.size()));
        patch32(b, 100, class_defs_off);
        std::uint8_t digest[20] = {};
        sha1(b.data() + 32, b.size() - 32u, digest);
        std::memcpy(b.data() + 12, digest, 20);
        const std::uint32_t adler = static_cast<std::uint32_t>(
            ::adler32(::adler32(0L, Z_NULL, 0), b.data() + 12,
                      static_cast<uInt>(b.size() - 12u)));
        patch32(b, 8, adler);
        return b;
    }
};

// Instruction encoders (Dalvik formats used by the tests below).
using Insns = std::vector<std::uint16_t>;
void e_const4(Insns& v, unsigned reg, int lit) {
    v.push_back(static_cast<std::uint16_t>((0x12u) | ((reg & 0xfu) << 8) |
                                           ((static_cast<unsigned>(lit) & 0xfu) << 12)));
}
void e_const16(Insns& v, unsigned reg, std::int32_t lit) {
    v.push_back(static_cast<std::uint16_t>(0x13u | (reg << 8)));
    v.push_back(static_cast<std::uint16_t>(lit));
}
void e_const_wide(Insns& v, unsigned reg, std::int64_t lit) {
    v.push_back(static_cast<std::uint16_t>(0x18u | (reg << 8)));
    const std::uint64_t u = static_cast<std::uint64_t>(lit);
    for (int i = 0; i < 4; ++i) v.push_back(static_cast<std::uint16_t>(u >> (i * 16)));
}
[[maybe_unused]] void e_move(Insns& v, unsigned dst, unsigned src) {
    v.push_back(static_cast<std::uint16_t>(0x01u | (((src & 0xfu) << 4) | (dst & 0xfu)) << 8));
}
void e_move_result(Insns& v, unsigned reg) {
    v.push_back(static_cast<std::uint16_t>(0x0au | (reg << 8)));
}
void e_move_result_object(Insns& v, unsigned reg) {
    v.push_back(static_cast<std::uint16_t>(0x0cu | (reg << 8)));
}
void e_move_exception(Insns& v, unsigned reg) {
    v.push_back(static_cast<std::uint16_t>(0x0du | (reg << 8)));
}
void e_return(Insns& v, unsigned reg) {
    v.push_back(static_cast<std::uint16_t>(0x0fu | (reg << 8)));
}
void e_return_wide(Insns& v, unsigned reg) {
    v.push_back(static_cast<std::uint16_t>(0x10u | (reg << 8)));
}
void e_return_object(Insns& v, unsigned reg) {
    v.push_back(static_cast<std::uint16_t>(0x11u | (reg << 8)));
}
[[maybe_unused]] void e_return_void(Insns& v) { v.push_back(0x000eu); }
void e_op23(Insns& v, std::uint16_t op, unsigned aa, unsigned bb, unsigned cc) {
    v.push_back(static_cast<std::uint16_t>(op | (aa << 8)));
    v.push_back(static_cast<std::uint16_t>((bb & 0xffu) | ((cc & 0xffu) << 8)));
}
void e_add_lit16(Insns& v, unsigned aa, unsigned bb, std::int32_t lit) {
    // add-int/lit16 is opcode 0xd0, format 22s (dest low nibble, src high).
    v.push_back(static_cast<std::uint16_t>(0xd0u | (((bb & 0xfu) << 4) | (aa & 0xfu)) << 8));
    v.push_back(static_cast<std::uint16_t>(lit));
}
void e_goto16(Insns& v, std::int32_t off) {
    v.push_back(0x0029u);
    v.push_back(static_cast<std::uint16_t>(off));
}
[[maybe_unused]] void e_if_gez(Insns& v, unsigned reg, std::int32_t off) {
    v.push_back(static_cast<std::uint16_t>(0x3bu | (reg << 8)));
    v.push_back(static_cast<std::uint16_t>(off));
}
void e_if_ge(Insns& v, unsigned aa, unsigned bb, std::int32_t off) {
    v.push_back(static_cast<std::uint16_t>(0x35u | (((bb & 0xfu) << 4) | (aa & 0xfu)) << 8));
    v.push_back(static_cast<std::uint16_t>(off));
}
void e_if_gt(Insns& v, unsigned aa, unsigned bb, std::int32_t off) {
    v.push_back(static_cast<std::uint16_t>(0x36u | (((bb & 0xfu) << 4) | (aa & 0xfu)) << 8));
    v.push_back(static_cast<std::uint16_t>(off));
}
void e_invoke(Insns& v, std::uint16_t op, std::uint32_t method_idx,
              const std::vector<unsigned>& regs) {
    const unsigned count = static_cast<unsigned>(regs.size());
    const unsigned g = count > 4u ? regs[4] : 0u;
    // Spec 35c: count in the HIGH nibble of the second byte, G low.
    v.push_back(static_cast<std::uint16_t>(op | ((count & 0xfu) << 12) | ((g & 0xfu) << 8)));
    v.push_back(static_cast<std::uint16_t>(method_idx));
    std::uint16_t third = 0;
    for (unsigned i = 0; i < count && i < 4u; ++i)
        third = static_cast<std::uint16_t>(third | ((regs[i] & 0xfu) << (i * 4u)));
    v.push_back(third);
}
void e_const_string(Insns& v, unsigned reg, std::uint32_t str_idx) {
    v.push_back(static_cast<std::uint16_t>(0x1au | (reg << 8)));
    v.push_back(static_cast<std::uint16_t>(str_idx));
}
[[maybe_unused]] void e_new_instance(Insns& v, unsigned reg, std::uint32_t type_idx) {
    v.push_back(static_cast<std::uint16_t>(0x22u | (reg << 8)));
    v.push_back(static_cast<std::uint16_t>(type_idx));
}
void e_iget(Insns& v, unsigned aa, unsigned bb, std::uint32_t field_idx) {
    v.push_back(static_cast<std::uint16_t>(0x52u | (((bb & 0xfu) << 4) | (aa & 0xfu)) << 8));
    v.push_back(static_cast<std::uint16_t>(field_idx));
}
void e_iput(Insns& v, unsigned aa, unsigned bb, std::uint32_t field_idx) {
    v.push_back(static_cast<std::uint16_t>(0x59u | (((bb & 0xfu) << 4) | (aa & 0xfu)) << 8));
    v.push_back(static_cast<std::uint16_t>(field_idx));
}
void e_sget(Insns& v, unsigned reg, std::uint32_t field_idx) {
    v.push_back(static_cast<std::uint16_t>(0x60u | (reg << 8)));
    v.push_back(static_cast<std::uint16_t>(field_idx));
}
void e_sput(Insns& v, unsigned reg, std::uint32_t field_idx) {
    v.push_back(static_cast<std::uint16_t>(0x67u | (reg << 8)));
    v.push_back(static_cast<std::uint16_t>(field_idx));
}
[[maybe_unused]] void e_new_array(Insns& v, unsigned aa, unsigned bb, std::uint32_t type_idx) {
    v.push_back(static_cast<std::uint16_t>(0x23u | (((bb & 0xfu) << 4) | (aa & 0xfu)) << 8));
    v.push_back(static_cast<std::uint16_t>(type_idx));
}
void e_aget(Insns& v, unsigned aa, unsigned bb, unsigned cc) {
    e_op23(v, 0x44u, aa, bb, cc);
}
void e_array_length(Insns& v, unsigned aa, unsigned bb) {
    v.push_back(static_cast<std::uint16_t>(0x21u | (((bb & 0xfu) << 4) | (aa & 0xfu)) << 8));
}
void e_packed_switch(Insns& v, unsigned reg, std::int32_t payload_off) {
    v.push_back(static_cast<std::uint16_t>(0x2bu | (reg << 8)));
    v.push_back(static_cast<std::uint16_t>(static_cast<std::uint32_t>(payload_off) & 0xffffu));
    v.push_back(static_cast<std::uint16_t>(
        (static_cast<std::uint32_t>(payload_off) >> 16) & 0xffffu));
}
void append_packed_payload(Insns& v, std::int32_t first_key,
                           const std::vector<std::int32_t>& targets) {
    v.push_back(0x0100u);
    v.push_back(static_cast<std::uint16_t>(targets.size()));
    v.push_back(static_cast<std::uint16_t>(static_cast<std::uint32_t>(first_key) & 0xffffu));
    v.push_back(static_cast<std::uint16_t>(
        (static_cast<std::uint32_t>(first_key) >> 16) & 0xffffu));
    for (std::int32_t t : targets) {
        v.push_back(static_cast<std::uint16_t>(static_cast<std::uint32_t>(t) & 0xffffu));
        v.push_back(static_cast<std::uint16_t>(
            (static_cast<std::uint32_t>(t) >> 16) & 0xffffu));
    }
}


// ------------------------------------------------------------ VM tests
android::DexVm make_test_vm(const std::vector<std::uint8_t>& dex_bytes) {
    android::DexVm::Config cfg;
    cfg.package_name = "com.example.vmtest";
    cfg.data_dir = "/tmp/finn-vmtest-data";
    android::DexVm vm(cfg);
    std::string err;
    if (!vm.load_dex(android::parse_dex_bytes(dex_bytes), &err)) {
        std::fprintf(stderr, "make_test_vm: DEX load failed: %s\n", err.c_str());
        std::exit(1);
    }
    return vm;
}

void attach_framework(android::DexVm& vm, android::AndroidFramework& fw) {
    fw.seed_statics(vm);
    vm.set_framework_dispatch(
        [&fw](android::DexVm& dvm, const std::string& c, const std::string& n,
              const std::string& s, const std::vector<android::VmValue>& a,
              android::VmValue* o, std::string* e) {
            return fw.dispatch(dvm, c, n, s, a, o, e);
        });
}

android::AndroidFramework make_framework(const std::string& package_name) {
    android::FrameworkHost host;
    host.package_name = package_name;
    host.host_abi = android::abi_name(android::host_abi());
    host.packages = []() { return std::vector<android::FrameworkPackage>{}; };
    return android::AndroidFramework(host);
}

bool test_vm_arithmetic_loop() {
    DexBuilder b;
    const std::string cls = "Lcom/example/MathTest;";
    b.type(cls);
    b.type("Ljava/lang/Object;");
    DexBuilder::ClassSpec spec;
    spec.name = cls;
    spec.super = "Ljava/lang/Object;";
    Insns code;
    e_const4(code, 0, 0);    // acc = 0
    e_const4(code, 1, 1);    // i = 1
    // loop @2
    e_if_gt(code, 1, 3, 8);  // if i > n goto return (offset +8 from pc=2)
    e_op23(code, 0x90u, 0, 0, 1);  // acc += i
    e_add_lit16(code, 1, 1, 1);    // i++
    e_goto16(code, -6);            // back to loop @2 (pc=8 -> 2)
    // return @10
    e_return(code, 0);
    DexBuilder::EncodedMethodSpec m;
    m.method_idx = b.method(cls, "sumTo", "I", {"I"});
    m.flags = 0x9;  // public|static
    m.code.regs = 4;
    m.code.ins = 1;
    m.code.insns = code;
    spec.dmethods.push_back(m);
    b.classes.push_back(spec);
    auto vm = make_test_vm(b.build());
    const auto r100 = vm.invoke_static(cls, "sumTo", "(I)I", {android::VmValue::integer(100)});
    CHECK(r100.ok);
    CHECK(r100.value.i32() == 5050);
    const auto r0 = vm.invoke_static(cls, "sumTo", "(I)I", {android::VmValue::integer(0)});
    CHECK(r0.ok);
    CHECK(r0.value.i32() == 0);
    CHECK(vm.stats().instructions > 0);
    return true;
}

bool test_vm_objects_and_statics() {
    DexBuilder b;
    const std::string counter = "Lcom/example/Counter;";
    const std::string flags_cls = "Lcom/example/Flags;";
    b.type("Ljava/lang/Object;");
    const std::uint32_t value_field = b.field(counter, "value", "I");
    const std::uint32_t count_field = b.field(flags_cls, "count", "I");
    DexBuilder::ClassSpec cs;
    cs.name = counter;
    cs.super = "Ljava/lang/Object;";
    cs.ifields.push_back({value_field, 0x1});
    {
        DexBuilder::EncodedMethodSpec init;
        init.method_idx = b.method(counter, "<init>", "V", {});
        init.flags = 0x10001;  // public|constructor
        init.code.regs = 1;
        init.code.ins = 1;
        init.code.insns = {0x000e};  // return-void
        cs.dmethods.push_back(init);
    }
    {
        // this is the single ins register: regs=3, ins=1 => this == v2.
        Insns code;
        e_iget(code, 1, 2, value_field);
        e_add_lit16(code, 1, 1, 1);
        e_iput(code, 1, 2, value_field);
        e_return(code, 1);
        DexBuilder::EncodedMethodSpec inc;
        inc.method_idx = b.method(counter, "inc", "I", {});
        inc.flags = 0x1;
        inc.code.regs = 3;
        inc.code.ins = 1;
        inc.code.insns = code;
        cs.vmethods.push_back(inc);
    }
    b.classes.push_back(cs);
    DexBuilder::ClassSpec fs;
    fs.name = flags_cls;
    fs.super = "Ljava/lang/Object;";
    fs.sfields.push_back({count_field, 0x9});
    {
        Insns code;
        e_sget(code, 0, count_field);
        e_add_lit16(code, 0, 0, 1);
        e_sput(code, 0, count_field);
        e_return(code, 0);
        DexBuilder::EncodedMethodSpec bump;
        bump.method_idx = b.method(flags_cls, "bump", "I", {});
        bump.flags = 0x9;
        bump.code.regs = 1;
        bump.code.ins = 0;
        bump.code.insns = code;
        fs.dmethods.push_back(bump);
    }
    b.classes.push_back(fs);
    auto vm = make_test_vm(b.build());
    const std::int32_t obj = vm.alloc_object(counter);
    const auto r1 = vm.invoke_virtual(obj, "inc", "()I", {});
    const auto r2 = vm.invoke_virtual(obj, "inc", "()I", {});
    CHECK(r1.ok && r1.value.i32() == 1);
    CHECK(r2.ok && r2.value.i32() == 2);
    const auto b1 = vm.invoke_static(flags_cls, "bump", "()I", {});
    const auto b2 = vm.invoke_static(flags_cls, "bump", "()I", {});
    CHECK(b1.ok && b1.value.i32() == 1);
    CHECK(b2.ok && b2.value.i32() == 2);
    return true;
}

bool test_vm_invoke_super() {
    // invoke-super must start at the referenced superclass: Leaf.probe()
    // calls Mid.value() (2), not Grand.value() (1).
    DexBuilder b;
    const std::string grand = "Lcom/example/Grand;";
    const std::string mid = "Lcom/example/Mid;";
    const std::string leaf = "Lcom/example/Leaf;";
    b.type("Ljava/lang/Object;");
    const std::uint32_t grand_value = b.method(grand, "value", "I", {});
    const std::uint32_t mid_value = b.method(mid, "value", "I", {});
    const auto make_value = [&](DexBuilder::ClassSpec& spec, const std::string& cls,
                                int ret) {
        Insns code;
        e_const4(code, 0, ret);
        e_return(code, 0);
        DexBuilder::EncodedMethodSpec m;
        m.method_idx = b.method(cls, "value", "I", {});
        m.flags = 0x1;
        m.code.regs = 1;
        m.code.ins = 1;
        m.code.insns = code;
        spec.vmethods.push_back(m);
    };
    DexBuilder::ClassSpec gs;
    gs.name = grand;
    gs.super = "Ljava/lang/Object;";
    make_value(gs, grand, 1);
    b.classes.push_back(gs);
    DexBuilder::ClassSpec ms;
    ms.name = mid;
    ms.super = grand;
    make_value(ms, mid, 2);
    b.classes.push_back(ms);
    DexBuilder::ClassSpec ls;
    ls.name = leaf;
    ls.super = mid;
    {
        Insns code;
        e_invoke(code, 0x6f, mid_value, {1});  // invoke-super Mid.value()
        e_move_result(code, 0);
        e_add_lit16(code, 0, 0, 10);
        e_return(code, 0);
        DexBuilder::EncodedMethodSpec probe;
        probe.method_idx = b.method(leaf, "probe", "I", {});
        probe.flags = 0x1;
        probe.code.regs = 2;
        probe.code.ins = 1;
        probe.code.insns = code;
        ls.vmethods.push_back(probe);
    }
    b.classes.push_back(ls);
    (void)grand_value;
    auto vm = make_test_vm(b.build());
    const std::int32_t obj = vm.alloc_object(leaf);
    const auto r = vm.invoke_virtual(obj, "probe", "()I", {});
    CHECK(r.ok && r.value.i32() == 12);
    return true;
}

bool test_vm_arrays() {
    DexBuilder b;
    const std::string cls = "Lcom/example/Arr;";
    b.type("Ljava/lang/Object;");
    b.type("[I");
    DexBuilder::ClassSpec spec;
    spec.name = cls;
    spec.super = "Ljava/lang/Object;";
    {
        Insns code;
        DexBuilder::EncodedMethodSpec m;
        m.method_idx = b.method(cls, "sum", "I", {"[I"});
        m.flags = 0x9;
        m.code.regs = 5;
        m.code.ins = 1;
        code.clear();
        e_const4(code, 0, 0);            // acc v0
        e_const4(code, 1, 0);            // i v1
        e_array_length(code, 2, 4);      // len v2, arr v4
        const std::uint32_t loop_at = static_cast<std::uint32_t>(code.size());
        e_if_ge(code, 1, 2, 0);          // patched below
        e_aget(code, 3, 4, 1);           // tmp v3 = arr[i]
        e_op23(code, 0x90u, 0, 0, 3);    // acc += tmp
        e_add_lit16(code, 1, 1, 1);
        e_goto16(code, static_cast<std::int32_t>(loop_at) -
                           static_cast<std::int32_t>(code.size()));
        const std::uint32_t end_at = static_cast<std::uint32_t>(code.size());
        code[loop_at + 1] = static_cast<std::uint16_t>(
            static_cast<std::int32_t>(end_at) - static_cast<std::int32_t>(loop_at));
        e_return(code, 0);
        m.code.insns = code;
        spec.dmethods.push_back(m);
    }
    {
        Insns code;
        e_const16(code, 0, 10);
        e_const16(code, 1, 20);
        e_const16(code, 2, 30);
        const std::uint32_t array_type = b.type("[I");
        e_invoke(code, 0x24u, array_type, {0, 1, 2});  // filled-new-array
        e_move_result_object(code, 0);
        e_return_object(code, 0);
        DexBuilder::EncodedMethodSpec m;
        m.method_idx = b.method(cls, "make", "[I", {});
        m.flags = 0x9;
        m.code.regs = 3;
        m.code.ins = 0;
        m.code.insns = code;
        spec.dmethods.push_back(m);
    }
    b.classes.push_back(spec);
    auto vm = make_test_vm(b.build());
    const std::int32_t arr = vm.alloc_array("I", 3);
    if (auto* a = vm.heap_get(arr)) {
        a->elems[0] = android::VmValue::integer(10);
        a->elems[1] = android::VmValue::integer(20);
        a->elems[2] = android::VmValue::integer(30);
    }
    const auto r = vm.invoke_static(cls, "sum", "([I)I", {android::VmValue::object(arr)});
    CHECK(r.ok);
    CHECK(r.value.i32() == 60);
    const auto made = vm.invoke_static(cls, "make", "()[I", {});
    CHECK(made.ok);
    const auto* made_arr = vm.heap_get(made.value.ref);
    CHECK(made_arr != nullptr && made_arr->elems.size() == 3);
    CHECK(made_arr->elems[0].i32() == 10 && made_arr->elems[2].i32() == 30);
    return true;
}

bool test_vm_strings_framework() {
    DexBuilder b;
    const std::string cls = "Lcom/example/Str;";
    b.type("Ljava/lang/Object;");
    b.type("Ljava/lang/String;");
    const std::uint32_t len_m = b.method("Ljava/lang/String;", "length", "I", {});
    const std::uint32_t sub_m =
        b.method("Ljava/lang/String;", "substring", "Ljava/lang/String;", {"I", "I"});
    const std::uint32_t eq_m =
        b.method("Ljava/lang/String;", "equals", "Z", {"Ljava/lang/Object;"});
    DexBuilder::ClassSpec spec;
    spec.name = cls;
    spec.super = "Ljava/lang/Object;";
    Insns code;
    e_const_string(code, 0, b.str("hello"));
    e_invoke(code, 0x6eu, len_m, {0});
    e_move_result(code, 3);  // len -> v3
    e_const_string(code, 0, b.str("finnos-android"));
    e_const4(code, 1, 0);
    e_const4(code, 2, 6);
    e_invoke(code, 0x6eu, sub_m, {0, 1, 2});
    e_move_result_object(code, 0);
    e_const_string(code, 1, b.str("finnos"));
    e_invoke(code, 0x6eu, eq_m, {0, 1});
    e_move_result(code, 1);
    e_op23(code, 0x90u, 3, 3, 1);  // len + equals
    e_return(code, 3);
    DexBuilder::EncodedMethodSpec m;
    m.method_idx = b.method(cls, "probe", "I", {});
    m.flags = 0x9;
    m.code.regs = 5;
    m.code.ins = 0;
    m.code.insns = code;
    spec.dmethods.push_back(m);
    b.classes.push_back(spec);
    auto vm = make_test_vm(b.build());
    auto fw = make_framework("com.example.vmtest");
    attach_framework(vm, fw);
    const auto r = vm.invoke_static(cls, "probe", "()I", {});
    CHECK(r.ok);
    CHECK(r.value.i32() == 6);  // "hello".length==5 + substring equals ==1
    return true;
}

bool test_vm_try_catch() {
    DexBuilder b;
    const std::string cls = "Lcom/example/Div;";
    b.type("Ljava/lang/Object;");
    DexBuilder::ClassSpec spec;
    spec.name = cls;
    spec.super = "Ljava/lang/Object;";
    const std::uint32_t arith = b.type("Ljava/lang/ArithmeticException;");
    {
        Insns code;
        e_const4(code, 0, 10);
        e_const4(code, 1, 0);
        e_op23(code, 0x93u, 0, 0, 1);  // div-int v0, v0, v1
        e_return(code, 0);
        // handler @5
        e_move_exception(code, 2);
        e_const4(code, 0, 7);
        e_return(code, 0);
        DexBuilder::EncodedMethodSpec m;
        m.method_idx = b.method(cls, "safeDiv", "I", {});
        m.flags = 0x9;
        m.code.regs = 3;
        m.code.ins = 0;
        m.code.insns = code;
        m.code.tries.push_back({0, 5, 0});
        m.code.handlers.push_back(DexBuilder::CodeSpec::HandlerSpec{{{arith, 5}}, false, 0});
        spec.dmethods.push_back(m);
    }
    {
        Insns code;
        e_const4(code, 0, 1);
        e_const4(code, 1, 0);
        e_op23(code, 0x93u, 0, 0, 1);
        e_return(code, 0);
        DexBuilder::EncodedMethodSpec m;
        m.method_idx = b.method(cls, "boom", "I", {});
        m.flags = 0x9;
        m.code.regs = 2;
        m.code.ins = 0;
        m.code.insns = code;
        spec.dmethods.push_back(m);
    }
    b.classes.push_back(spec);
    auto vm = make_test_vm(b.build());
    const auto caught = vm.invoke_static(cls, "safeDiv", "()I", {});
    CHECK(caught.ok);
    CHECK(caught.value.i32() == 7);
    const auto uncaught = vm.invoke_static(cls, "boom", "()I", {});
    CHECK(!uncaught.ok);
    CHECK(uncaught.exception_class == "Ljava/lang/ArithmeticException;");
    return true;
}

bool test_vm_switch() {
    DexBuilder b;
    const std::string cls = "Lcom/example/Sw;";
    b.type("Ljava/lang/Object;");
    DexBuilder::ClassSpec spec;
    spec.name = cls;
    spec.super = "Ljava/lang/Object;";
    Insns code;
    e_packed_switch(code, 1, 16);  // input is v1 (regs=2, ins=1); payload at 16
    e_goto16(code, 11);            // fall-through goes to default @14
    e_const16(code, 0, 100);       // case 0 @5
    e_return(code, 0);
    e_const16(code, 0, 200);       // case 1 @8
    e_return(code, 0);
    e_const16(code, 0, 300);       // case 2 @11
    e_return(code, 0);
    e_const4(code, 0, -1);         // default @14
    e_return(code, 0);
    CHECK(code.size() == 16);
    append_packed_payload(code, 0, {5, 8, 11});
    DexBuilder::EncodedMethodSpec m;
    m.method_idx = b.method(cls, "classify", "I", {"I"});
    m.flags = 0x9;
    m.code.regs = 2;
    m.code.ins = 1;
    m.code.insns = code;
    spec.dmethods.push_back(m);
    b.classes.push_back(spec);
    auto vm = make_test_vm(b.build());
    const auto c0 = vm.invoke_static(cls, "classify", "(I)I", {android::VmValue::integer(0)});
    const auto c1 = vm.invoke_static(cls, "classify", "(I)I", {android::VmValue::integer(1)});
    const auto c2 = vm.invoke_static(cls, "classify", "(I)I", {android::VmValue::integer(2)});
    const auto c9 = vm.invoke_static(cls, "classify", "(I)I", {android::VmValue::integer(9)});
    CHECK(c0.ok && c0.value.i32() == 100);
    CHECK(c1.ok && c1.value.i32() == 200);
    CHECK(c2.ok && c2.value.i32() == 300);
    CHECK(c9.ok && c9.value.i32() == -1);
    return true;
}

bool test_vm_long_double_invoke() {
    DexBuilder b;
    const std::string cls = "Lcom/example/Num;";
    b.type("Ljava/lang/Object;");
    DexBuilder::ClassSpec spec;
    spec.name = cls;
    spec.super = "Ljava/lang/Object;";
    {
        Insns code;
        e_const_wide(code, 0, 6);            // pair v0,v1 = 6
        e_op23(code, 0x9bu, 0, 0, 3);        // add-long pair0 = pair0 + pair@3
        e_return_wide(code, 0);
        DexBuilder::EncodedMethodSpec m;
        m.method_idx = b.method(cls, "plusSix", "J", {"J"});
        m.flags = 0x9;
        m.code.regs = 5;
        m.code.ins = 2;
        m.code.insns = code;
        spec.dmethods.push_back(m);
    }
    {
        Insns code;
        code.push_back(static_cast<std::uint16_t>(0x8au | ((1u << 4) | 0u) << 8));  // double-to-int v0, v1
        e_return(code, 0);
        DexBuilder::EncodedMethodSpec m;
        m.method_idx = b.method(cls, "toInt", "I", {"D"});
        m.flags = 0x9;
        m.code.regs = 3;
        m.code.ins = 2;
        m.code.insns = code;
        spec.dmethods.push_back(m);
    }
    {
        Insns code;
        e_op23(code, 0xa8u, 0, 1, 1);  // mul-float v0, v1, v1 (param at v1)
        e_return(code, 0);
        DexBuilder::EncodedMethodSpec m;
        m.method_idx = b.method(cls, "square", "F", {"F"});
        m.flags = 0x9;
        m.code.regs = 2;
        m.code.ins = 1;
        m.code.insns = code;
        spec.dmethods.push_back(m);
    }
    {
        Insns code;
        e_op23(code, 0x90u, 0, 1, 1);  // add-int v0, v1, v1 (param at v1)
        e_return(code, 0);
        DexBuilder::EncodedMethodSpec m;
        m.method_idx = b.method(cls, "dbl", "I", {"I"});
        m.flags = 0x9;
        m.code.regs = 2;
        m.code.ins = 1;
        m.code.insns = code;
        spec.dmethods.push_back(m);
    }
    {
        Insns code;
        const std::uint32_t dbl_m = b.method(cls, "dbl", "I", {"I"});
        e_invoke(code, 0x71u, dbl_m, {2});  // invoke-static dbl(v2)
        e_move_result(code, 1);
        e_add_lit16(code, 1, 1, 2);
        e_return(code, 1);
        DexBuilder::EncodedMethodSpec m;
        m.method_idx = b.method(cls, "caller", "I", {"I"});
        m.flags = 0x9;
        m.code.regs = 3;
        m.code.ins = 1;
        m.code.insns = code;
        spec.dmethods.push_back(m);
    }
    b.classes.push_back(spec);
    auto vm = make_test_vm(b.build());
    const auto plus = vm.invoke_static(cls, "plusSix", "(J)J",
                                       {android::VmValue::wide(36)});
    CHECK(plus.ok && plus.value.i64() == 42);
    const auto ti = vm.invoke_static(cls, "toInt", "(D)I",
                                     {android::VmValue::doubling(3.99)});
    CHECK(ti.ok && ti.value.i32() == 3);
    const auto sq = vm.invoke_static(cls, "square", "(F)F",
                                     {android::VmValue::floating(1.5f)});
    CHECK(sq.ok && sq.value.f32() == 2.25f);
    const auto caller = vm.invoke_static(cls, "caller", "(I)I",
                                         {android::VmValue::integer(20)});
    CHECK(caller.ok && caller.value.i32() == 42);
    return true;
}

bool test_framework_bundle_prefs_pm() {
    TempDir tmp("fwk");
    const std::string data_dir = tmp.path("data/com.example.demo").string();
    fs::create_directories(data_dir);
    android::DexVm::Config cfg;
    cfg.package_name = "com.example.demo";
    cfg.data_dir = data_dir;
    android::DexVm vm(cfg);
    android::FrameworkHost host;
    host.package_name = "com.example.demo";
    host.host_abi = android::abi_name(android::host_abi());
    host.packages = []() {
        android::FrameworkPackage p;
        p.name = "Demo";
        p.package_name = "com.example.demo";
        p.version_name = "1.2.3";
        p.version_code = 7;
        p.permissions = {"android.permission.INTERNET"};
        return std::vector<android::FrameworkPackage>{p};
    };
    android::AndroidFramework fw(host);
    attach_framework(vm, fw);

    // Build statics seeded before any bytecode runs.
    CHECK(vm.get_static("Landroid/os/Build$VERSION;", "SDK_INT", "I").i32() == 37);
    const android::VmValue abis =
        vm.get_static("Landroid/os/Build;", "SUPPORTED_ABIS", "[Ljava/lang/String;");
    const auto* abis_arr = vm.heap_get(abis.ref);
    CHECK(abis_arr != nullptr && abis_arr->elems.size() == 1);
    CHECK(vm.string_value_of(abis_arr->elems[0].ref) == host.host_abi);

    // Bundle put/get through the framework dispatch.
    const std::int32_t bundle = vm.new_framework_object("Landroid/os/Bundle;", "bundle");
    const auto put = vm.invoke_virtual(bundle, "putString",
                                       "(Ljava/lang/String;Ljava/lang/String;)V",
                                       {android::VmValue::object(vm.alloc_string("k")),
                                        android::VmValue::object(vm.alloc_string("v"))});
    CHECK(put.ok);
    const auto get = vm.invoke_virtual(bundle, "getString",
                                       "(Ljava/lang/String;)Ljava/lang/String;",
                                       {android::VmValue::object(vm.alloc_string("k"))});
    CHECK(get.ok);
    CHECK(vm.string_value_of(get.value.ref) == "v");

    // Integer/Long bit utilities (used by AndroidX scatter tables).
    {
        const auto tz = vm.invoke_static("Ljava/lang/Long;", "numberOfTrailingZeros",
                                         "(J)I", {android::VmValue::wide(0x8000)});
        CHECK(tz.ok && tz.value.i32() == 15);
        const auto tz0 = vm.invoke_static("Ljava/lang/Long;", "numberOfTrailingZeros",
                                          "(J)I", {android::VmValue::wide(0)});
        CHECK(tz0.ok && tz0.value.i32() == 64);
        const auto lz = vm.invoke_static("Ljava/lang/Integer;", "numberOfLeadingZeros",
                                         "(I)I", {android::VmValue::integer(0x00f00000)});
        CHECK(lz.ok && lz.value.i32() == 8);
        const auto bits = vm.invoke_static("Ljava/lang/Long;", "bitCount", "(J)I",
                                           {android::VmValue::wide(0xfull)});
        CHECK(bits.ok && bits.value.i32() == 4);
        const auto low = vm.invoke_static("Ljava/lang/Long;", "lowestOneBit", "(J)J",
                                          {android::VmValue::wide(0x28)});
        CHECK(low.ok && low.value.i64() == 8);
        const auto high = vm.invoke_static("Ljava/lang/Integer;", "highestOneBit", "(I)I",
                                           {android::VmValue::integer(0x28)});
        CHECK(high.ok && high.value.i32() == 32);
        const auto rev = vm.invoke_static("Ljava/lang/Long;", "reverseBytes", "(J)J",
                                          {android::VmValue::wide(
                                              static_cast<std::int64_t>(
                                                  0x0102030405060708ull))});
        CHECK(rev.ok && rev.value.i64() == static_cast<std::int64_t>(0x0807060504030201ull));
    }

    // Atomic holders must retain values (Kotlin sequences rely on them).
    {
        const std::int32_t aref = vm.new_framework_object(
            "Ljava/util/concurrent/atomic/AtomicReference;", "atomic");
        const std::int32_t held = vm.alloc_string("held-value");
        const auto init = vm.invoke_virtual(
            aref, "<init>", "(Ljava/lang/Object;)V", {android::VmValue::object(held)});
        CHECK(init.ok);
        const auto got = vm.invoke_virtual(aref, "get", "()Ljava/lang/Object;", {});
        CHECK(got.ok && got.value.ref == held);
        const std::int32_t other = vm.alloc_string("other-value");
        const auto swapped = vm.invoke_virtual(
            aref, "getAndSet", "(Ljava/lang/Object;)Ljava/lang/Object;",
            {android::VmValue::object(other)});
        CHECK(swapped.ok && swapped.value.ref == held);
        const auto got2 = vm.invoke_virtual(aref, "get", "()Ljava/lang/Object;", {});
        CHECK(got2.ok && got2.value.ref == other);

        const std::int32_t aint = vm.new_framework_object(
            "Ljava/util/concurrent/atomic/AtomicInteger;", "atomic");
        const auto iinit = vm.invoke_virtual(aint, "<init>", "(I)V",
                                             {android::VmValue::integer(41)});
        CHECK(iinit.ok);
        const auto inc = vm.invoke_virtual(aint, "incrementAndGet", "()I", {});
        CHECK(inc.ok && inc.value.i32() == 42);
        const auto post = vm.invoke_virtual(aint, "getAndIncrement", "()I", {});
        CHECK(post.ok && post.value.i32() == 42);
        const auto cur = vm.invoke_virtual(aint, "get", "()I", {});
        CHECK(cur.ok && cur.value.i32() == 43);
    }

    // Object.clone() on an array stays an array of the same type.
    {
        const std::int32_t arr = vm.alloc_array("Ljava/lang/String;", 2);
        const std::int32_t one = vm.alloc_string("one");
        const std::int32_t two = vm.alloc_string("two");
        if (android::VmHeapObject* a = vm.heap_get(arr)) {
            a->elems[0] = android::VmValue::object(one);
            a->elems[1] = android::VmValue::object(two);
        }
        const auto cloned = vm.invoke_static(
            "Ljava/lang/Object;", "clone", "()Ljava/lang/Object;",
            {android::VmValue::object(arr)});
        CHECK(cloned.ok && cloned.value.ref >= 0 && cloned.value.ref != arr);
        const auto* carr = vm.heap_get(cloned.value.ref);
        CHECK(carr != nullptr && carr->is_array && carr->elems.size() == 2);
        CHECK(vm.string_value_of(two) == "two");
    }

    // SharedPreferences persist across VM instances (real file on disk).
    const std::int32_t ctx = vm.new_framework_object("Landroid/content/Context;", "context");
    const auto prefs_r = vm.invoke_virtual(
        ctx, "getSharedPreferences",
        "(Ljava/lang/String;I)Landroid/content/SharedPreferences;",
        {android::VmValue::object(vm.alloc_string("testprefs")),
         android::VmValue::integer(0)});
    CHECK(prefs_r.ok);
    const auto editor_r = vm.invoke_virtual(
        prefs_r.value.ref, "edit", "()Landroid/content/SharedPreferences$Editor;", {});
    CHECK(editor_r.ok);
    const auto put_r = vm.invoke_virtual(
        editor_r.value.ref, "putString",
        "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/SharedPreferences$Editor;",
        {android::VmValue::object(vm.alloc_string("greeting")),
         android::VmValue::object(vm.alloc_string("hello-finn"))});
    CHECK(put_r.ok);
    const auto put_i = vm.invoke_virtual(
        editor_r.value.ref, "putInt",
        "(Ljava/lang/String;I)Landroid/content/SharedPreferences$Editor;",
        {android::VmValue::object(vm.alloc_string("n")), android::VmValue::integer(77)});
    CHECK(put_i.ok);
    const auto commit = vm.invoke_virtual(editor_r.value.ref, "commit", "()Z", {});
    CHECK(commit.ok && commit.value.i32() == 1);

    // PackageManager against the host package list.
    const auto pm_r = vm.invoke_virtual(ctx, "getPackageManager",
                                        "()Landroid/content/pm/PackageManager;", {});
    CHECK(pm_r.ok);
    const auto info_r = vm.invoke_virtual(
        pm_r.value.ref, "getPackageInfo",
        "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;",
        {android::VmValue::object(vm.alloc_string("com.example.demo")),
         android::VmValue::integer(0)});
    CHECK(info_r.ok);
    CHECK(vm.get_field(info_r.value.ref, "versionCode", "I").i32() == 7);
    const auto missing = vm.invoke_virtual(
        pm_r.value.ref, "getPackageInfo",
        "(Ljava/lang/String;I)Landroid/content/pm/PackageInfo;",
        {android::VmValue::object(vm.alloc_string("com.nope.missing")),
         android::VmValue::integer(0)});
    CHECK(!missing.ok);
    CHECK(missing.exception_class.find("NameNotFoundException") != std::string::npos);

    // Second VM, same data_dir: preferences survive.
    android::DexVm vm2(cfg);
    android::AndroidFramework fw2(host);
    attach_framework(vm2, fw2);
    const std::int32_t ctx2 = vm2.new_framework_object("Landroid/content/Context;", "context");
    const auto prefs2 = vm2.invoke_virtual(
        ctx2, "getSharedPreferences",
        "(Ljava/lang/String;I)Landroid/content/SharedPreferences;",
        {android::VmValue::object(vm2.alloc_string("testprefs")),
         android::VmValue::integer(0)});
    CHECK(prefs2.ok);
    const auto greet = vm2.invoke_virtual(
        prefs2.value.ref, "getString",
        "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        {android::VmValue::object(vm2.alloc_string("greeting")),
         android::VmValue::null_object()});
    CHECK(greet.ok);
    CHECK(vm2.string_value_of(greet.value.ref) == "hello-finn");
    const auto num = vm2.invoke_virtual(prefs2.value.ref, "getInt",
                                        "(Ljava/lang/String;I)I",
                                        {android::VmValue::object(vm2.alloc_string("n")),
                                         android::VmValue::integer(0)});
    CHECK(num.ok && num.value.i32() == 77);
    return true;
}

bool test_microg_provider() {
    TempDir tmp("microg");
    const std::string root = tmp.path("android_root").string();
    std::vector<std::string> log;
    std::string err;
    CHECK(android::ensure_microg_system_packages(root, &log, &err));
    const auto apps = android::discover_installed_android_apps(root);
    CHECK(apps.size() == 2);
    for (const auto& a : apps) CHECK(a.microg_provider);
    std::string uerr;
    CHECK(!android::uninstall_android_app("com.google.android.gms", root, &uerr));

    android::DexVm::Config cfg;
    cfg.package_name = "com.example.microgtest";
    cfg.data_dir = tmp.path("data").string();
    fs::create_directories(cfg.data_dir);
    android::DexVm vm(cfg);
    android::FrameworkHost host;
    host.package_name = cfg.package_name;
    host.host_abi = android::abi_name(android::host_abi());
    host.packages = [&root]() {
        std::vector<android::FrameworkPackage> out;
        for (const auto& a : android::discover_installed_android_apps(root)) {
            android::FrameworkPackage fp;
            fp.package_name = a.package_name;
            fp.microg_provider = a.microg_provider;
            out.push_back(fp);
        }
        return out;
    };
    android::AndroidFramework fw(host);
    attach_framework(vm, fw);
    const std::int32_t ctx = vm.new_framework_object("Landroid/content/Context;", "context");

    const auto avail = vm.invoke_static(
        "Lcom/google/android/gms/common/GooglePlayServicesUtil;",
        "isGooglePlayServicesAvailable", "(Landroid/content/Context;)I",
        {android::VmValue::object(ctx)});
    CHECK(avail.ok && avail.value.i32() == 0);

    const auto gcm = vm.invoke_static(
        "Lcom/google/android/gcm/GCMRegistrar;", "getRegistrationId",
        "(Landroid/content/Context;)Ljava/lang/String;",
        {android::VmValue::object(ctx)});
    CHECK(gcm.ok);
    CHECK(vm.string_value_of(gcm.value.ref).empty());

    const auto token = vm.invoke_static(
        "Lcom/google/android/gms/auth/GoogleAuthUtil;", "getToken",
        "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
        {android::VmValue::object(ctx), android::VmValue::object(vm.alloc_string("scope")),
         android::VmValue::object(vm.alloc_string("com.example.microgtest"))});
    CHECK(!token.ok);
    CHECK(token.exception_class == "Ljava/io/IOException;");

    const auto client = vm.invoke_static(
        "Lcom/google/android/gms/location/LocationServices;",
        "getFusedLocationProviderClient",
        "(Landroid/content/Context;)Lcom/google/android/gms/location/FusedLocationProviderClient;",
        {android::VmValue::object(ctx)});
    CHECK(client.ok);
    const auto task = vm.invoke_virtual(
        client.value.ref, "getLastLocation",
        "()Lcom/google/android/gms/tasks/Task;", {});
    CHECK(task.ok);
    const auto successful = vm.invoke_virtual(task.value.ref, "isSuccessful", "()Z", {});
    CHECK(successful.ok && successful.value.i32() == 1);
    const auto result = vm.invoke_virtual(task.value.ref, "getResult",
                                          "()Ljava/lang/Object;", {});
    CHECK(result.ok);
    CHECK(result.value.ref == -1);  // no fix without a host location source
    return true;
}

bool write_file_bytes(const fs::path& p, const std::vector<std::uint8_t>& bytes) {
    std::ofstream out(p, std::ios::binary | std::ios::trunc);
    out.write(reinterpret_cast<const char*>(bytes.data()),
              static_cast<std::streamsize>(bytes.size()));
    return static_cast<bool>(out);
}

std::vector<std::uint8_t> read_file_bytes(const fs::path& p) {
    std::ifstream in(p, std::ios::binary | std::ios::ate);
    const std::streamoff size = in.tellg();
    std::vector<std::uint8_t> bytes(static_cast<std::size_t>(size));
    in.seekg(0, std::ios::beg);
    in.read(reinterpret_cast<char*>(bytes.data()), size);
    return bytes;
}

bool test_apk_signature() {
    CHECK(android::sha256_hex(reinterpret_cast<const std::uint8_t*>("abc"), 3) ==
          "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    const std::string big(1000000, 'a');
    CHECK(android::sha256_hex(reinterpret_cast<const std::uint8_t*>(big.data()),
                              big.size()) ==
          "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0");

    TempDir tmp("sig");
    ZipBuilder z;
    z.add("AndroidManifest.xml", make_manifest_axml(), true);
    z.add("classes.dex", make_test_dex(), true);
    const fs::path unsigned_apk = tmp.path("unsigned.apk");
    CHECK(z.write(unsigned_apk));
    {
        const auto sig = android::verify_apk_signatures(unsigned_apk.string());
        CHECK(sig.scheme == "none");
        CHECK(!sig.tampered());
        CHECK(!sig.verified());
    }
    if (std::system("openssl version >/dev/null 2>&1") != 0) {
        std::fprintf(stderr, "openssl not found; v2 signature test cannot run\n");
        return false;
    }
    const fs::path dir = tmp.path("v2");
    fs::create_directories(dir);
    const auto qp = [&](const std::string& file) {
        return "\"" + (dir / file).string() + "\"";
    };
    const auto run = [](const std::string& cmd) {
        return std::system((cmd + " >/dev/null 2>&1").c_str()) == 0;
    };
    CHECK(run("openssl req -x509 -newkey rsa:2048 -keyout " + qp("key.pem") + " -out " +
              qp("cert.pem") + " -days 3650 -nodes -subj /CN=FinnOSTest -batch"));
    CHECK(run("openssl x509 -in " + qp("cert.pem") + " -outform DER -out " +
              qp("cert.der")));
    CHECK(run("openssl pkey -in " + qp("key.pem") +
              " -pubout -outform DER -out " + qp("spki.der")));
    std::vector<std::uint8_t> data = read_file_bytes(unsigned_apk);
    // Locate EOCD.
    std::size_t eocd = std::string::npos;
    for (std::size_t i = data.size() - 22;; --i) {
        if (data[i] == 0x50 && data[i + 1] == 0x4b && data[i + 2] == 0x05 &&
            data[i + 3] == 0x06) {
            eocd = i;
            break;
        }
        if (i == 0) break;
    }
    CHECK(eocd != std::string::npos);
    const auto rd32 = [&](std::size_t off) {
        return std::uint32_t(data[off]) | (std::uint32_t(data[off + 1]) << 8) |
               (std::uint32_t(data[off + 2]) << 16) |
               (std::uint32_t(data[off + 3]) << 24);
    };
    const std::uint32_t cd_size = rd32(eocd + 12);
    const std::uint32_t cd_off = rd32(eocd + 16);
    // Content digest per APK Signature Scheme v2 (SHA-256).
    std::vector<std::uint8_t> chunk_digests;
    std::uint32_t chunk_count = 0;
    const auto feed = [&](const std::uint8_t* p, std::size_t n) {
        std::size_t off = 0;
        while (off < n) {
            const std::size_t take = std::min<std::size_t>(n - off, 1048576);
            std::vector<std::uint8_t> chunk;
            chunk.push_back(0xa5);
            for (int b = 0; b < 4; ++b)
                chunk.push_back(static_cast<std::uint8_t>(take >> (b * 8)));
            chunk.insert(chunk.end(), p + off, p + off + take);
            const auto d = android::sha256_digest(chunk.data(), chunk.size());
            chunk_digests.insert(chunk_digests.end(), d.begin(), d.end());
            ++chunk_count;
            off += take;
        }
    };
    feed(data.data(), cd_off);
    feed(data.data() + cd_off, cd_size);
    {
        std::vector<std::uint8_t> eocd_copy(data.begin() + static_cast<std::ptrdiff_t>(eocd),
                                           data.end());
        for (int b = 0; b < 4; ++b)
            eocd_copy[16 + b] = static_cast<std::uint8_t>(cd_off >> (b * 8));
        feed(eocd_copy.data(), eocd_copy.size());
    }
    std::vector<std::uint8_t> top;
    top.push_back(0x5a);
    for (int b = 0; b < 4; ++b)
        top.push_back(static_cast<std::uint8_t>(chunk_count >> (b * 8)));
    top.insert(top.end(), chunk_digests.begin(), chunk_digests.end());
    const auto content_digest = android::sha256_digest(top.data(), top.size());
    const auto lp = [](const std::vector<std::uint8_t>& v) {
        std::vector<std::uint8_t> out;
        u32(out, static_cast<std::uint32_t>(v.size()));
        out.insert(out.end(), v.begin(), v.end());
        return out;
    };
    const std::vector<std::uint8_t> digest_entry = [&]() {
        std::vector<std::uint8_t> e;
        u32(e, 0x0101);
        e.insert(e.end(), content_digest.begin(), content_digest.end());
        return e;
    }();
    const std::vector<std::uint8_t> cert_der = read_file_bytes(dir / "cert.der");
    const std::vector<std::uint8_t> spki_der = read_file_bytes(dir / "spki.der");
    std::vector<std::uint8_t> signed_data;
    for (const auto* part : {&digest_entry, &cert_der}) {
        const auto wrapped = lp(*part);
        const auto outer = lp(wrapped);
        signed_data.insert(signed_data.end(), outer.begin(), outer.end());
    }
    {
        const auto empty = lp({});
        signed_data.insert(signed_data.end(), empty.begin(), empty.end());
    }
    CHECK(write_file_bytes(dir / "sd.bin", signed_data));
    CHECK(run("openssl dgst -sha256 -sign " + qp("key.pem") + " -out " + qp("sig.bin") +
              " " + qp("sd.bin")));
    const std::vector<std::uint8_t> signature = read_file_bytes(dir / "sig.bin");
    std::vector<std::uint8_t> sig_entry;
    u32(sig_entry, 0x0104);  // RSASSA-PKCS1 SHA-256
    sig_entry.insert(sig_entry.end(), signature.begin(), signature.end());
    std::vector<std::uint8_t> signer;
    {
        const auto a = lp(signed_data);
        const auto b = lp(lp(sig_entry));
        const auto c = lp(spki_der);
        signer.insert(signer.end(), a.begin(), a.end());
        signer.insert(signer.end(), b.begin(), b.end());
        signer.insert(signer.end(), c.begin(), c.end());
    }
    const std::vector<std::uint8_t> v2_block = lp(signer);
    std::vector<std::uint8_t> block;
    const std::uint64_t pair_len = 4u + v2_block.size();
    const auto put64 = [&](std::uint64_t v) {
        for (int b = 0; b < 8; ++b) block.push_back(static_cast<std::uint8_t>(v >> (b * 8)));
    };
    put64(pair_len + 32u);
    put64(pair_len);
    u32(block, 0x7109871au);
    block.insert(block.end(), v2_block.begin(), v2_block.end());
    put64(pair_len + 32u);
    const char magic[] = "APK Sig Block 42";
    block.insert(block.end(), magic, magic + 16);
    std::vector<std::uint8_t> signed_bytes;
    signed_bytes.insert(signed_bytes.end(), data.begin(),
                        data.begin() + static_cast<std::ptrdiff_t>(cd_off));
    signed_bytes.insert(signed_bytes.end(), block.begin(), block.end());
    signed_bytes.insert(signed_bytes.end(),
                        data.begin() + static_cast<std::ptrdiff_t>(cd_off), data.end());
    const std::size_t new_eocd = eocd + block.size();
    const std::uint32_t new_cd_off = cd_off + static_cast<std::uint32_t>(block.size());
    for (int b = 0; b < 4; ++b)
        signed_bytes[new_eocd + 16 + b] =
            static_cast<std::uint8_t>(new_cd_off >> (b * 8));
    const fs::path signed_apk = tmp.path("signed.apk");
    CHECK(write_file_bytes(signed_apk, signed_bytes));
    {
        const auto sig = android::verify_apk_signatures(signed_apk.string());
        CHECK(sig.present_v2);
        CHECK(sig.v2_digests_match);
        CHECK(sig.v2_signature_verified);
        CHECK(sig.scheme == "v2");
        CHECK(sig.signer_fingerprints_sha256.size() == 1);
        CHECK(sig.signer_fingerprints_sha256.front() ==
              android::sha256_hex(cert_der.data(), cert_der.size()));
    }
    {
        std::vector<std::uint8_t> tampered = signed_bytes;
        tampered[40] = static_cast<std::uint8_t>(tampered[40] ^ 0xffu);
        const fs::path tampered_apk = tmp.path("tampered.apk");
        CHECK(write_file_bytes(tampered_apk, tampered));
        const auto sig = android::verify_apk_signatures(tampered_apk.string());
        CHECK(sig.tampered());
        CHECK(!sig.v2_digests_match);
    }
    {
        // Flip a byte inside the RSA signature value itself: content
        // digests still match, but the cryptographic check must fail and
        // the APK must be treated as tampered.
        std::vector<std::uint8_t> bad_sig = signed_bytes;
        const auto at = std::search(bad_sig.begin(), bad_sig.end(),
                                    signature.begin(), signature.end());
        CHECK(at != bad_sig.end());
        *at = static_cast<std::uint8_t>(*at ^ 0xffu);
        const fs::path bad_sig_apk = tmp.path("badsig.apk");
        CHECK(write_file_bytes(bad_sig_apk, bad_sig));
        const auto sig = android::verify_apk_signatures(bad_sig_apk.string());
        CHECK(sig.v2_digests_match);
        CHECK(!sig.v2_signature_verified);
        CHECK(sig.v2_signature_failed);
        CHECK(sig.tampered());
    }
    return true;
}

std::string b64_encode(const std::uint8_t* data, std::size_t size) {
    static const char kTab[] =
        "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    std::string out;
    for (std::size_t i = 0; i < size; i += 3) {
        const unsigned remaining = static_cast<unsigned>(size - i);
        std::uint32_t v = std::uint32_t(data[i]) << 16;
        if (remaining > 1) v |= std::uint32_t(data[i + 1]) << 8;
        if (remaining > 2) v |= data[i + 2];
        out.push_back(kTab[(v >> 18) & 0x3f]);
        out.push_back(kTab[(v >> 12) & 0x3f]);
        out.push_back(remaining > 1 ? kTab[(v >> 6) & 0x3f] : '=');
        out.push_back(remaining > 2 ? kTab[v & 0x3f] : '=');
    }
    return out;
}

bool test_apk_signature_v1() {
    TempDir tmp("sigv1");
    const std::vector<std::uint8_t> manifest_bytes = make_manifest_axml();
    const std::vector<std::uint8_t> dex_bytes = make_test_dex();
    const auto b64_of = [](const std::vector<std::uint8_t>& v) {
        const auto d = android::sha256_digest(v.data(), v.size());
        return b64_encode(d.data(), d.size());
    };
    const std::string mf =
        "Manifest-Version: 1.0\r\nCreated-By: finn-android-test\r\n\r\n"
        "Name: AndroidManifest.xml\r\nSHA-256-Digest: " + b64_of(manifest_bytes) +
        "\r\n\r\n"
        "Name: classes.dex\r\nSHA-256-Digest: " + b64_of(dex_bytes) + "\r\n\r\n";
    // SF digests are over the raw MANIFEST.MF sections (incl. blank-line
    // terminators), mirroring split_lines_keep in the verifier.
    std::vector<std::string> sections;
    {
        std::size_t start = 0;
        while (start < mf.size()) {
            const std::size_t at = mf.find("\r\n\r\n", start);
            if (at == std::string::npos) {
                sections.push_back(mf.substr(start));
                break;
            }
            sections.push_back(mf.substr(start, at - start + 4));
            start = at + 4;
        }
    }
    std::string sf = "Signature-Version: 1.0\r\nSHA-256-Digest-Manifest: " +
                     b64_encode(android::sha256_digest(
                                    reinterpret_cast<const std::uint8_t*>(mf.data()),
                                    mf.size())
                                    .data(),
                                32) +
                     "\r\n\r\n";
    for (const auto& sec : sections) {
        const std::size_t nl = sec.find("\r\n");
        const std::string first_line = sec.substr(0, nl);
        if (first_line.rfind("Name: ", 0) != 0) continue;
        const std::string entry = first_line.substr(6);
        const auto d = android::sha256_digest(
            reinterpret_cast<const std::uint8_t*>(sec.data()), sec.size());
        sf += "Name: " + entry + "\r\nSHA-256-Digest: " + b64_encode(d.data(), d.size()) +
              "\r\n\r\n";
    }
    const auto build_apk = [&](const std::vector<std::uint8_t>& dex_payload) {
        ZipBuilder z;
        z.add("AndroidManifest.xml", manifest_bytes, false);
        z.add("classes.dex", dex_payload, false);
        z.add_text("META-INF/MANIFEST.MF", mf, false);
        z.add_text("META-INF/CERT.SF", sf, false);
        z.add_text("META-INF/CERT.RSA", "dummy-block", false);
        return z.build();
    };
    const fs::path good = tmp.path("v1.apk");
    CHECK(write_file_bytes(good, build_apk(dex_bytes)));
    {
        const auto sig = android::verify_apk_signatures(good.string());
        CHECK(sig.present_v1);
        CHECK(sig.v1_digests_verified);
        CHECK(!sig.tampered());
        CHECK(sig.scheme.find("v1") != std::string::npos);
    }
    {
        std::vector<std::uint8_t> altered = dex_bytes;
        altered[altered.size() / 2] =
            static_cast<std::uint8_t>(altered[altered.size() / 2] ^ 0xffu);
        const fs::path bad = tmp.path("v1tampered.apk");
        CHECK(write_file_bytes(bad, build_apk(altered)));
        const auto sig = android::verify_apk_signatures(bad.string());
        CHECK(sig.present_v1);
        CHECK(!sig.v1_digests_verified);
        CHECK(sig.tampered());
    }
    return true;
}

bool test_jni_bridge() {
    TempDir tmp("jni");
    const fs::path dir = tmp.path("native");
    fs::create_directories(dir);
    const std::string fixture_src = R"(
typedef int jint; typedef long long jlong; typedef float jfloat; typedef double jdouble;
static jint add_impl(void* env, void* clazz, jint a, jint b) { (void)env; (void)clazz; return a + b; }
static jdouble mix_impl(void* env, void* clazz, jlong a, jfloat f, jdouble d) { (void)env; (void)clazz; return d + (double)f + (double)a; }
static jint registered_impl(void* env, void* clazz, jint a) { (void)env; (void)clazz; return a * 3; }
static jint call_back_impl(void* env, void* obj) {
    void** table = (void**)*(void***)env;
    void* cls = ((void* (*)(void**, const char*))table[6])(env, "com/example/Native");
    void* mid = ((void* (*)(void**, void*, const char*, const char*))table[33])(env, cls, "valueOf", "()I");
    int v = ((int (*)(void**, void*, void*))table[49])(env, obj, mid);
    return v + 100;
}
typedef struct { const char* name; const char* sig; void* fn; } NativeMethodDef;
int JNI_OnLoad(void* vm, void* reserved) {
    (void)reserved;
    void** vmtable = *(void**)vm;
    void** env = 0;
    int rc = ((int (*)(void*, void***, int))vmtable[3])(vm, &env, 0x10008);
    if (rc != 0) return rc;
    void** table = (void**)*env;
    void* cls = ((void* (*)(void**, const char*))table[6])(env, "com/example/Native");
    if (!cls) return -1;
    NativeMethodDef defs[1] = {{"registered", "(I)I", (void*)&registered_impl}};
    int rrc = ((int (*)(void**, void*, NativeMethodDef*, int))table[215])(env, cls, defs, 1);
    return rrc == 0 ? 0x10008 : -1;
}
jint Java_com_example_Native_add(void* env, void* clazz, jint a, jint b) { return add_impl(env, clazz, a, b); }
jdouble Java_com_example_Native_mix(void* env, void* clazz, jlong a, jfloat f, jdouble d) { return mix_impl(env, clazz, a, f, d); }
jint Java_com_example_Native_callBack(void* env, void* obj) { return call_back_impl(env, obj); }
)";
    const fs::path src_path = dir / "fixture.c";
    {
        std::ofstream out(src_path, std::ios::trunc);
        out << fixture_src;
    }
    if (std::system("cc --version >/dev/null 2>&1") != 0 &&
        std::system("clang --version >/dev/null 2>&1") != 0) {
        std::fprintf(stderr, "no C compiler; JNI fixture cannot build\n");
        return false;
    }
    const std::string so_path = (dir / "libnative.so").string();
    {
        const std::string cmd = "cc -shared -fPIC -O2 -o \"" + so_path + "\" \"" +
                                src_path.string() + "\" >/dev/null 2>&1";
        if (std::system(cmd.c_str()) != 0) {
            const std::string cmd2 = "clang -shared -fPIC -O2 -o \"" + so_path +
                                     "\" \"" + src_path.string() + "\" >/dev/null 2>&1";
            CHECK(std::system(cmd2.c_str()) == 0);
        }
    }
    CHECK(fs::exists(so_path));

    DexBuilder b;
    const std::string cls = "Lcom/example/Native;";
    b.type("Ljava/lang/Object;");
    DexBuilder::ClassSpec spec;
    spec.name = cls;
    spec.super = "Ljava/lang/Object;";
    {
        Insns code;
        e_const4(code, 0, 7);
        e_op23(code, 0x90u, 0, 0, 0);  // placeholder replaced below
        code.clear();
        e_const16(code, 0, 23);
        e_return(code, 0);
        DexBuilder::EncodedMethodSpec m;
        m.method_idx = b.method(cls, "valueOf", "I", {});
        m.flags = 0x1;
        m.code.regs = 2;
        m.code.ins = 1;
        m.code.insns = code;
        spec.vmethods.push_back(m);
    }
    const auto native_method = [&](const char* name, const char* ret,
                                   const std::vector<std::string>& params) {
        DexBuilder::EncodedMethodSpec m;
        m.method_idx = b.method(cls, name, ret, params);
        m.flags = 0x9 | 0x100;  // public|static|native
        m.has_code = false;
        spec.dmethods.push_back(m);
    };
    native_method("add", "I", {"I", "I"});
    native_method("mix", "D", {"J", "F", "D"});
    native_method("registered", "I", {"I"});
    {
        DexBuilder::EncodedMethodSpec m;
        m.method_idx = b.method(cls, "callBack", "I", {});
        m.flags = 0x101;  // public|native (instance)
        m.has_code = false;
        spec.vmethods.push_back(m);
    }
    b.classes.push_back(spec);

    auto vm = make_test_vm(b.build());
    auto fw = make_framework("com.example.vmtest");
    attach_framework(vm, fw);
    android::JniBridge jni;
    vm.set_native_dispatch(
        [&jni](android::DexVm& nvm, const std::string& c, const std::string& n,
               const std::string& s, const std::vector<android::VmValue>& a,
               android::VmValue* o, std::string* e) {
            return jni.dispatch(nvm, c, n, s, a, o, e);
        });
    std::string err;
    CHECK(jni.load_library(so_path, vm, &err));
    CHECK(jni.registered_count() >= 1);
    CHECK(android::JniBridge::mangle_short(cls, "add") == "Java_com_example_Native_add");
    CHECK(android::JniBridge::mangle_long(cls, "add", "(II)I") ==
          "Java_com_example_Native_add__II");

    const auto add = vm.invoke_static(cls, "add", "(II)I",
                                      {android::VmValue::integer(40),
                                       android::VmValue::integer(2)});
    CHECK(add.ok);
    CHECK(add.value.i32() == 42);
    const auto mix = vm.invoke_static(cls, "mix", "(JFD)D",
                                      {android::VmValue::wide(10),
                                       android::VmValue::floating(0.5f),
                                       android::VmValue::doubling(2.25)});
    CHECK(mix.ok);
    CHECK(mix.value.f64() == 12.75);
    const auto reg = vm.invoke_static(cls, "registered", "(I)I",
                                      {android::VmValue::integer(14)});
    CHECK(reg.ok && reg.value.i32() == 42);
    const std::int32_t instance = vm.alloc_object(cls);
    const auto cb = vm.invoke_virtual(instance, "callBack", "()I", {});
    CHECK(cb.ok);
    CHECK(cb.value.i32() == 123);  // valueOf()==23 via JNI CallIntMethod, +100
    return true;
}



bool test_pm_collections_reflection() {
    // DEX with a tiny app class for reflection + Handler delivery.
    DexBuilder b;
    const std::string greeter = "Lcom/example/Greeter;";
    const std::string helper = "Lcom/example/Helper;";
    const std::string my_handler = "Lcom/example/MyHandler;";
    b.type("Ljava/lang/Object;");
    b.type("Landroid/os/Handler;");
    const std::uint32_t tag_field = b.field(greeter, "tag", "Ljava/lang/String;");
    const std::uint32_t seen_field = b.field(my_handler, "seen", "I");
    DexBuilder::ClassSpec gs;
    gs.name = greeter;
    gs.super = "Ljava/lang/Object;";
    gs.ifields.push_back({tag_field, 0x1});
    {
        DexBuilder::EncodedMethodSpec init;
        init.method_idx = b.method(greeter, "<init>", "V", {});
        init.flags = 0x10001;
        init.code.regs = 1;
        init.code.ins = 1;
        init.code.insns = {0x000e};
        gs.dmethods.push_back(init);
        Insns code;
        e_const16(code, 0, 42);
        e_return(code, 0);
        DexBuilder::EncodedMethodSpec answer;
        answer.method_idx = b.method(greeter, "answer", "I", {});
        answer.flags = 0x1;
        answer.code.regs = 2;  // this at v1, unused
        answer.code.ins = 1;
        answer.code.insns = code;
        gs.vmethods.push_back(answer);
    }
    b.classes.push_back(gs);

    DexBuilder::ClassSpec hs;
    hs.name = my_handler;
    hs.super = "Landroid/os/Handler;";
    hs.sfields.push_back({seen_field, 0x9});
    {
        DexBuilder::EncodedMethodSpec init;
        init.method_idx = b.method(my_handler, "<init>", "V", {});
        init.flags = 0x10001;
        init.code.regs = 1;
        init.code.ins = 1;
        init.code.insns = {0x000e};
        hs.dmethods.push_back(init);
        Insns code;
        // handleMessage(Message m): seen = m.what (this=v2 ins, m=v3)
        e_iget(code, 0, 3, b.field("Landroid/os/Message;", "what", "I"));
        e_sput(code, 0, seen_field);
        e_return_void(code);
        DexBuilder::EncodedMethodSpec hm;
        hm.method_idx =
            b.method(my_handler, "handleMessage", "V", {"Landroid/os/Message;"});
        hm.flags = 0x1;
        hm.code.regs = 4;
        hm.code.ins = 2;
        hm.code.insns = code;
        hs.vmethods.push_back(hm);
        Insns seen_code;
        e_sget(seen_code, 0, seen_field);
        e_return(seen_code, 0);
        DexBuilder::EncodedMethodSpec seen;
        seen.method_idx = b.method(my_handler, "seenValue", "I", {});
        seen.flags = 0x9;
        seen.code.regs = 1;
        seen.code.ins = 0;
        seen.code.insns = seen_code;
        hs.dmethods.push_back(seen);
    }
    b.classes.push_back(hs);

    DexBuilder::ClassSpec hp;
    hp.name = helper;
    hp.super = "Ljava/lang/Object;";
    {
        Insns code;
        e_const4(code, 0, 7);
        const std::uint32_t send_m = b.method("Landroid/os/Handler;",
                                              "sendEmptyMessage", "Z", {"I"});
        e_invoke(code, 0x6eu, send_m, {2, 0});  // handler is ins reg v2
        e_move_result(code, 0);
        e_return(code, 0);
        DexBuilder::EncodedMethodSpec fire;
        fire.method_idx = b.method(helper, "fire", "Z", {"Landroid/os/Handler;"});
        fire.flags = 0x9;
        fire.code.regs = 3;
        fire.code.ins = 1;
        fire.code.insns = code;
        hp.dmethods.push_back(fire);
    }
    b.classes.push_back(hp);

    auto vm = make_test_vm(b.build());
    android::FrameworkHost host;
    host.package_name = "com.example.demo";
    host.host_abi = android::abi_name(android::host_abi());
    host.packages = []() {
        android::FrameworkPackage p;
        p.name = "Demo";
        p.package_name = "com.example.demo";
        p.version_name = "1.0";
        p.version_code = 3;
        p.main_activity = "com.example.demo.MainActivity";
        return std::vector<android::FrameworkPackage>{p};
    };
    android::AndroidFramework fw(host);
    attach_framework(vm, fw);
    const std::int32_t ctx = vm.new_framework_object("Landroid/content/Context;", "context");

    // PackageManager argument offsets (receiver is args[0]).
    const auto pm_r = vm.invoke_virtual(ctx, "getPackageManager",
                                        "()Landroid/content/pm/PackageManager;", {});
    CHECK(pm_r.ok);
    const auto launch = vm.invoke_virtual(
        pm_r.value.ref, "getLaunchIntentForPackage",
        "(Ljava/lang/String;)Landroid/content/Intent;",
        {android::VmValue::object(vm.alloc_string("com.example.demo"))});
    CHECK(launch.ok && launch.value.ref >= 0);
    const auto feature = vm.invoke_virtual(
        pm_r.value.ref, "hasSystemFeature", "(Ljava/lang/String;)Z",
        {android::VmValue::object(vm.alloc_string("android.hardware.keyboard"))});
    CHECK(feature.ok && feature.value.i32() == 1);
    const auto nofeature = vm.invoke_virtual(
        pm_r.value.ref, "hasSystemFeature", "(Ljava/lang/String;)Z",
        {android::VmValue::object(vm.alloc_string("android.hardware.camera"))});
    CHECK(nofeature.ok && nofeature.value.i32() == 0);
    const auto appinfo = vm.invoke_virtual(
        pm_r.value.ref, "getApplicationInfo",
        "(Ljava/lang/String;I)Landroid/content/pm/ApplicationInfo;",
        {android::VmValue::object(vm.alloc_string("com.example.demo")),
         android::VmValue::integer(0)});
    CHECK(appinfo.ok && appinfo.value.ref >= 0);

    // ArrayList indexed operations.
    const std::int32_t list = vm.alloc_object("Ljava/util/ArrayList;");
    CHECK(vm.invoke_virtual(list, "<init>", "()V", {}).ok);
    const std::int32_t s1 = vm.alloc_string("one");
    const std::int32_t s2 = vm.alloc_string("two");
    CHECK(vm.invoke_virtual(list, "add", "(Ljava/lang/Object;)Z",
                            {android::VmValue::object(s1)}).ok);
    CHECK(vm.invoke_virtual(list, "add", "(ILjava/lang/Object;)V",
                            {android::VmValue::integer(0),
                             android::VmValue::object(s2)}).ok);
    const auto got0 = vm.invoke_virtual(list, "get", "(I)Ljava/lang/Object;",
                                        {android::VmValue::integer(0)});
    CHECK(got0.ok && got0.value.ref == s2);
    const auto got1 = vm.invoke_virtual(list, "get", "(I)Ljava/lang/Object;",
                                        {android::VmValue::integer(1)});
    CHECK(got1.ok && got1.value.ref == s1);
    const auto idx = vm.invoke_virtual(list, "indexOf", "(Ljava/lang/Object;)I",
                                       {android::VmValue::object(s1)});
    CHECK(idx.ok && idx.value.i32() == 1);
    const auto sz = vm.invoke_virtual(list, "size", "()I", {});
    CHECK(sz.ok && sz.value.i32() == 2);

    // Reflection: Class.forName + getMethod + Method.invoke, Field get/set.
    const auto class_r = vm.invoke_static(
        "Ljava/lang/Class;", "forName", "(Ljava/lang/String;)Ljava/lang/Class;",
        {android::VmValue::object(vm.alloc_string("com.example.Greeter"))});
    CHECK(class_r.ok);
    const std::int32_t greeter_ref = vm.alloc_object(greeter);
    CHECK(vm.invoke_virtual(greeter_ref, "<init>", "()V", {}).ok);
    const auto method_r = vm.invoke_virtual(
        class_r.value.ref, "getMethod",
        "(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;",
        {android::VmValue::object(vm.alloc_string("answer")),
         android::VmValue::object(vm.alloc_array("Ljava/lang/Class;", 0))});
    CHECK(method_r.ok);
    const auto invoke_r = vm.invoke_virtual(
        method_r.value.ref, "invoke",
        "(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;",
        {android::VmValue::object(greeter_ref),
         android::VmValue::null_object()});
    CHECK(invoke_r.ok);
    // Boxed Integer carries 42 in its "value" field.
    CHECK(vm.get_field(invoke_r.value.ref, "value", "I").i32() == 42);
    const auto field_r = vm.invoke_virtual(
        class_r.value.ref, "getField",
        "(Ljava/lang/String;)Ljava/lang/reflect/Field;",
        {android::VmValue::object(vm.alloc_string("tag"))});
    CHECK(field_r.ok);
    CHECK(vm.invoke_virtual(field_r.value.ref, "set",
                            "(Ljava/lang/Object;Ljava/lang/Object;)V",
                            {android::VmValue::object(greeter_ref),
                             android::VmValue::object(vm.alloc_string("tagged"))})
              .ok);
    const auto field_get = vm.invoke_virtual(
        field_r.value.ref, "get", "(Ljava/lang/Object;)Ljava/lang/Object;",
        {android::VmValue::object(greeter_ref)});
    CHECK(field_get.ok);
    CHECK(vm.string_value_of(field_get.value.ref) == "tagged");

    // Handler.sendEmptyMessage delivers to handleMessage synchronously.
    const std::int32_t handler_ref = vm.alloc_object(my_handler);
    CHECK(vm.invoke_virtual(handler_ref, "<init>", "()V", {}).ok);
    const auto fire = vm.invoke_static(helper, "fire",
                                       "(Landroid/os/Handler;)Z",
                                       {android::VmValue::object(handler_ref)});
    CHECK(fire.ok && fire.value.i32() == 1);
    const auto seen = vm.invoke_static(my_handler, "seenValue", "()I", {});
    CHECK(seen.ok && seen.value.i32() == 7);
    return true;
}

bool test_file_output_stream_append() {
    TempDir tmp("fos");
    android::DexVm::Config cfg;
    cfg.package_name = "com.example.fos";
    cfg.data_dir = tmp.path("data").string();
    fs::create_directories(cfg.data_dir);
    android::DexVm vm(cfg);
    auto fw = make_framework("com.example.fos");
    attach_framework(vm, fw);
    const fs::path target = tmp.path("out.bin");
    const auto write_all = [&](const char* text, bool append) -> bool {
        const std::int32_t fos = vm.alloc_object("Ljava/io/FileOutputStream;");
        const auto init = vm.invoke_virtual(
            fos, "<init>", "(Ljava/lang/String;Z)V",
            {android::VmValue::object(vm.alloc_string(target.string())),
             android::VmValue::integer(append ? 1 : 0)});
        CHECK(init.ok);
        const std::int32_t arr = vm.alloc_array("B", std::char_traits<char>::length(text));
        if (auto* a = vm.heap_get(arr))
            for (std::size_t i = 0; text[i]; ++i)
                a->elems[i] = android::VmValue::integer(
                    static_cast<std::int8_t>(text[i]));
        CHECK(vm.invoke_virtual(fos, "write", "([B)V",
                                {android::VmValue::object(arr)}).ok);
        CHECK(vm.invoke_virtual(fos, "close", "()V", {}).ok);
        return true;
    };
    write_all("hello", false);
    CHECK(read_file_bytes(target) == std::vector<std::uint8_t>({'h', 'e', 'l', 'l', 'o'}));
    write_all("!", true);
    CHECK(read_file_bytes(target) ==
          std::vector<std::uint8_t>({'h', 'e', 'l', 'l', 'o', '!'}));
    return true;
}

bool test_throwable_names_and_stringbuffer() {
    android::DexVm::Config cfg;
    cfg.package_name = "com.example.vmtest";
    android::DexVm vm(cfg);
    auto fw = make_framework("com.example.vmtest");
    attach_framework(vm, fw);

    const std::int32_t ex = vm.alloc_object("Lcom/example/FooException;");
    const std::int32_t msg = vm.alloc_string("disk full");
    android::VmValue out;
    std::string err;
    CHECK(fw.dispatch(vm, "Lcom/example/FooException;", "<init>",
                      "(Ljava/lang/String;)V",
                      {android::VmValue::object(ex), android::VmValue::object(msg)},
                      &out, &err));
    CHECK(fw.dispatch(vm, "Lcom/example/FooException;", "getMessage",
                      "()Ljava/lang/String;",
                      {android::VmValue::object(ex)}, &out, &err));
    CHECK(vm.string_value_of(out.ref) == "disk full");

    // Nine characters: the old size > 10 guard never reached the Error suffix.
    const std::int32_t err_obj = vm.alloc_object("LMyError;");
    CHECK(fw.dispatch(vm, "LMyError;", "toString", "()Ljava/lang/String;",
                      {android::VmValue::object(err_obj)}, &out, &err));
    CHECK(vm.string_value_of(out.ref) == "MyError");

    const std::int32_t not_ex = vm.alloc_object("Lcom/example/Exceptional;");
    CHECK(!fw.dispatch(vm, "Lcom/example/Exceptional;", "getMessage",
                       "()Ljava/lang/String;",
                       {android::VmValue::object(not_ex)}, &out, &err));

    const std::int32_t buffer = vm.alloc_object("Ljava/lang/StringBuffer;");
    CHECK(!vm.is_instance_of(buffer, "Ljava/lang/StringBuilder;"));
    CHECK(vm.is_instance_of(buffer, "Ljava/lang/CharSequence;"));
    CHECK(vm.is_instance_of(buffer, "Ljava/lang/Object;"));
    return true;
}


}  // namespace

bool android_unit_checks() {
    return test_zip_reader() && test_axml_typed_values_and_manifest() &&
           test_dex_decode_and_interpreter() && test_ui_bridge_json() &&
           test_install_diagnose_run() && test_vm_arithmetic_loop() &&
           test_vm_objects_and_statics() && test_vm_invoke_super() &&
           test_vm_arrays() &&
           test_vm_strings_framework() && test_vm_try_catch() &&
           test_vm_switch() && test_vm_long_double_invoke() &&
           test_framework_bundle_prefs_pm() && test_microg_provider() &&
           test_apk_signature() && test_apk_signature_v1() &&
           test_pm_collections_reflection() && test_file_output_stream_append() &&
           test_throwable_names_and_stringbuffer() &&
           test_jni_bridge();
}

int main() {
    // The runtime's own clean-room self-test (built from real in-memory ZIP,
    // AXML and DEX buffers) plus the host-side installer/VM checks below.
    if (!android::android_self_test() || !android_unit_checks()) {
        std::fputs("android tests: FAILED\n", stderr);
        return 1;
    }
    std::puts("android tests: OK");
    return 0;
}
