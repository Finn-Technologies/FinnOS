#include "darwin/appkit_bridge.hpp"
#include "darwin/appkit_toolbar.hpp"
#include "darwin/appkit_layout.hpp"
#include "darwin/appkit_path.hpp"
#include "darwin/asset_catalog.hpp"
#include "darwin/lzfse.hpp"
#include "common/macos_menu_bar.hpp"
#include "common/paths.hpp"
#include "darwin/compat_symbols.hpp"
#include "darwin/coregraphics.hpp"
#include "darwin/foundation.hpp"
#include "darwin/framework_coverage.hpp"
#include "darwin/late_frameworks.hpp"
#include "darwin/icns.hpp"
#include "darwin/installer.hpp"
#include "darwin/libsystem.hpp"
#include "darwin/macho_loader.hpp"
#include "darwin/main_nib.hpp"
#include "darwin/objc_runtime.hpp"
#include "darwin/plist.hpp"
#include "darwin/swift_runtime.hpp"
#include "darwin/swift_values.hpp"
#include "darwin/carbon_compat.hpp"
#include "darwin/swiftui/abi_metadata.hpp"
#include "darwin/swiftui/state_and_combine.hpp"
#include "darwin/swiftui/swift_runtime_ext.hpp"
#include "darwin/swiftui/views_and_scene.hpp"
#include "darwin/swiftui/contract.hpp"
#include "darwin/swiftui/foundation_overlay.hpp"
#include "darwin/swiftui/render_graph.hpp"
#include "darwin/swiftui/stdlib_metadata.hpp"
#include "darwin/workspace_shims.hpp"

#include <arpa/inet.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <pthread.h>
#include <sys/socket.h>
#include <unistd.h>
#include <zlib.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <climits>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <cstdarg>
#include <filesystem>
#include <fstream>
#include <future>
#include <string>
#include <thread>
#include <unordered_map>
#include <vector>

namespace fs = std::filesystem;

namespace {

#define CHECK(cond)                                                            \
    do {                                                                       \
        if (!(cond)) {                                                         \
            std::fprintf(stderr, "%s:%d: check failed: %s\n", __FILE__,        \
                         __LINE__, #cond);                                     \
            return false;                                                      \
        }                                                                      \
    } while (false)

template <typename Fn>
Fn from_void_ptr(void* p) {
    Fn out = nullptr;
    static_assert(sizeof(out) == sizeof(p));
    std::memcpy(&out, &p, sizeof(out));
    return out;
}

using finn::darwin::ObjcId;
using finn::darwin::ObjcImp;
using finn::darwin::ObjcSel;

using finn::darwin::DarwinRange;

std::atomic<int> g_tmp_seq{0};

class TempDir {
public:
    TempDir() {
        const int seq = g_tmp_seq.fetch_add(1, std::memory_order_relaxed);
        root_ = fs::temp_directory_path() /
                ("finn-darwin-test-" + std::to_string(::getpid()) + "-" + std::to_string(seq));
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

void append_le16(std::vector<std::uint8_t>& out, std::uint16_t v) {
    out.push_back(static_cast<std::uint8_t>(v & 0xffu));
    out.push_back(static_cast<std::uint8_t>((v >> 8) & 0xffu));
}

void append_le32(std::vector<std::uint8_t>& out, std::uint32_t v) {
    out.push_back(static_cast<std::uint8_t>(v & 0xffu));
    out.push_back(static_cast<std::uint8_t>((v >> 8) & 0xffu));
    out.push_back(static_cast<std::uint8_t>((v >> 16) & 0xffu));
    out.push_back(static_cast<std::uint8_t>((v >> 24) & 0xffu));
}

void append_be16(std::vector<std::uint8_t>& out, std::uint16_t v) {
    out.push_back(static_cast<std::uint8_t>((v >> 8) & 0xffu));
    out.push_back(static_cast<std::uint8_t>(v & 0xffu));
}

void append_be32(std::vector<std::uint8_t>& out, std::uint32_t v) {
    out.push_back(static_cast<std::uint8_t>((v >> 24) & 0xffu));
    out.push_back(static_cast<std::uint8_t>((v >> 16) & 0xffu));
    out.push_back(static_cast<std::uint8_t>((v >> 8) & 0xffu));
    out.push_back(static_cast<std::uint8_t>(v & 0xffu));
}

void append_be64(std::vector<std::uint8_t>& out, std::uint64_t v) {
    append_be32(out, static_cast<std::uint32_t>(v >> 32));
    append_be32(out, static_cast<std::uint32_t>(v & 0xffffffffu));
}

std::vector<std::uint8_t> zlib_compress(const std::uint8_t* data, std::size_t len, int wbits) {
    z_stream strm{};
    if (::deflateInit2(&strm, Z_DEFAULT_COMPRESSION, Z_DEFLATED, wbits, 8,
                       Z_DEFAULT_STRATEGY) != Z_OK) {
        return {};
    }
    std::vector<std::uint8_t> out(len + 128);
    strm.next_in = const_cast<Bytef*>(reinterpret_cast<const Bytef*>(data));
    strm.avail_in = static_cast<uInt>(len);
    strm.next_out = out.data();
    strm.avail_out = static_cast<uInt>(out.size());
    const int rc = ::deflate(&strm, Z_FINISH);
    ::deflateEnd(&strm);
    if (rc != Z_STREAM_END) return {};
    out.resize(strm.total_out);
    return out;
}

void append_cpio_odc_entry(std::vector<std::uint8_t>& cpio,
                           const std::string& name,
                           unsigned int mode,
                           const std::vector<std::uint8_t>& body) {
    char hdr[77] = {};
    std::snprintf(hdr, sizeof(hdr),
                  "070707%06o%06o%06o%06o%06o%06o%06o%011o%06o%011o",
                  0u, 1u, mode, 0u, 0u, 1u, 0u, 0u,
                  static_cast<unsigned int>(name.size() + 1),
                  static_cast<unsigned int>(body.size()));
    cpio.insert(cpio.end(), hdr, hdr + 76);
    cpio.insert(cpio.end(), name.begin(), name.end());
    cpio.push_back(0);
    cpio.insert(cpio.end(), body.begin(), body.end());
}

struct ZipEntrySpec {
    std::string name;
    std::vector<std::uint8_t> data;
    std::uint32_t unix_mode;
    bool deflate;
};

std::vector<std::uint8_t> build_zip_archive(const std::vector<ZipEntrySpec>& entries) {
    std::vector<std::uint8_t> zip;
    std::vector<std::uint8_t> cd;

    for (const auto& e : entries) {
        const std::uint32_t local_off = static_cast<std::uint32_t>(zip.size());
        const std::uint32_t crc = static_cast<std::uint32_t>(
            ::crc32(0u, e.data.empty() ? nullptr : e.data.data(),
                    static_cast<uInt>(e.data.size())));
        std::vector<std::uint8_t> payload = e.data;
        std::uint16_t method = 0;
        if (e.deflate && !e.data.empty()) {
            payload = zlib_compress(e.data.data(), e.data.size(), -MAX_WBITS);
            method = 8;
        }

        // Local file header
        append_le32(zip, 0x04034b50u);
        append_le16(zip, 20);
        append_le16(zip, 0);
        append_le16(zip, method);
        append_le16(zip, 0);
        append_le16(zip, 0);
        append_le32(zip, crc);
        append_le32(zip, static_cast<std::uint32_t>(payload.size()));
        append_le32(zip, static_cast<std::uint32_t>(e.data.size()));
        append_le16(zip, static_cast<std::uint16_t>(e.name.size()));
        append_le16(zip, 0);
        zip.insert(zip.end(), e.name.begin(), e.name.end());
        zip.insert(zip.end(), payload.begin(), payload.end());

        // Central directory header
        append_le32(cd, 0x02014b50u);
        append_le16(cd, static_cast<std::uint16_t>((3u << 8) | 20u));  // Unix
        append_le16(cd, 20);
        append_le16(cd, 0);
        append_le16(cd, method);
        append_le16(cd, 0);
        append_le16(cd, 0);
        append_le32(cd, crc);
        append_le32(cd, static_cast<std::uint32_t>(payload.size()));
        append_le32(cd, static_cast<std::uint32_t>(e.data.size()));
        append_le16(cd, static_cast<std::uint16_t>(e.name.size()));
        append_le16(cd, 0);
        append_le16(cd, 0);
        append_le16(cd, 0);
        append_le16(cd, 0);
        append_le32(cd, e.unix_mode << 16);
        append_le32(cd, local_off);
        cd.insert(cd.end(), e.name.begin(), e.name.end());
    }

    const std::uint32_t cd_off = static_cast<std::uint32_t>(zip.size());
    zip.insert(zip.end(), cd.begin(), cd.end());

    // End of central directory
    append_le32(zip, 0x06054b50u);
    append_le16(zip, 0);
    append_le16(zip, 0);
    append_le16(zip, static_cast<std::uint16_t>(entries.size()));
    append_le16(zip, static_cast<std::uint16_t>(entries.size()));
    append_le32(zip, static_cast<std::uint32_t>(cd.size()));
    append_le32(zip, cd_off);
    append_le16(zip, 0);
    return zip;
}

std::vector<std::uint8_t> make_test_icns() {
    static constexpr std::uint8_t kPngMagic[12] = {
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 'I', 'H', 'D', 'R'};
    std::vector<std::uint8_t> png_small(kPngMagic, kPngMagic + 12);
    png_small.push_back(0x32);
    std::vector<std::uint8_t> png_big(kPngMagic, kPngMagic + 12);
    png_big.push_back(0x99);
    png_big.push_back(0xaa);

    std::vector<std::uint8_t> icns = {'i', 'c', 'n', 's'};
    const std::uint32_t total =
        static_cast<std::uint32_t>(8 + 8 + png_small.size() + 8 + png_big.size());
    append_be32(icns, total);

    icns.insert(icns.end(), {'i', 'c', 'p', '5'});
    append_be32(icns, static_cast<std::uint32_t>(8 + png_small.size()));
    icns.insert(icns.end(), png_small.begin(), png_small.end());

    icns.insert(icns.end(), {'i', 'c', '0', '8'});
    append_be32(icns, static_cast<std::uint32_t>(8 + png_big.size()));
    icns.insert(icns.end(), png_big.begin(), png_big.end());
    return icns;
}

std::vector<std::uint8_t> build_pkg_bytes(const std::string& app_name,
                                          const std::string& bundle_id,
                                          const std::vector<std::uint8_t>& exe_bytes,
                                           bool name_after_data = false) {
    const std::string info_plist =
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
        "<plist version=\"1.0\"><dict>"
        "<key>CFBundleName</key><string>" + app_name + "</string>"
        "<key>CFBundleIdentifier</key><string>" + bundle_id + "</string>"
        "<key>CFBundleShortVersionString</key><string>1.2.0</string>"
        "<key>CFBundleExecutable</key><string>" + app_name + "</string>"
        "<key>CFBundleIconFile</key><string>AppIcon</string>"
        "</dict></plist>\n";
    const auto icns_bytes = make_test_icns();

    std::vector<std::uint8_t> cpio;
    append_cpio_odc_entry(cpio, app_name + ".app", 0040755, {});
    append_cpio_odc_entry(cpio, app_name + ".app/Contents", 0040755, {});
    append_cpio_odc_entry(cpio, app_name + ".app/Contents/Info.plist", 0100644,
                          std::vector<std::uint8_t>(info_plist.begin(), info_plist.end()));
    append_cpio_odc_entry(cpio, app_name + ".app/Contents/Resources/AppIcon.icns", 0100644,
                          icns_bytes);
    append_cpio_odc_entry(cpio, app_name + ".app/Contents/MacOS/" + app_name, 0100755, exe_bytes);
    append_cpio_odc_entry(cpio, "TRAILER!!!", 0, {});

    const auto payload_gz = zlib_compress(cpio.data(), cpio.size(), 16 + MAX_WBITS);
    if (payload_gz.empty()) return {};

    const std::string name_tag = "<name>Payload</name>";
    const std::string toc_xml =
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><xar><toc>"
        "<file id=\"1\">" + (name_after_data ? "" : name_tag) + "<data>"
        "<offset>0</offset>"
        "<length>" + std::to_string(payload_gz.size()) + "</length>"
        "<size>" + std::to_string(cpio.size()) + "</size>"
        "<encoding style=\"application/x-gzip\"/>"
        "</data>" + (name_after_data ? name_tag : "") + "</file></toc></xar>";
    const auto toc_z = zlib_compress(
        reinterpret_cast<const std::uint8_t*>(toc_xml.data()), toc_xml.size(), MAX_WBITS);
    if (toc_z.empty()) return {};

    std::vector<std::uint8_t> pkg = {'x', 'a', 'r', '!'};
    append_be16(pkg, 28);
    append_be16(pkg, 1);
    append_be64(pkg, toc_z.size());
    append_be64(pkg, toc_xml.size());
    append_be32(pkg, 1);
    pkg.insert(pkg.end(), toc_z.begin(), toc_z.end());
    pkg.insert(pkg.end(), payload_gz.begin(), payload_gz.end());
    return pkg;
}

// Synthetic NIBArchive, so Linux hosts can exercise the same decoder without
// Xcode, a display, or a checked-in binary generated by Interface Builder.
template<class Build>
std::string make_archive(Build build) {
    std::string objects, keys, values, classes;
    auto index = [](unsigned n) { return static_cast<char>(0x80 | n); };
    auto word = [](unsigned n) {
        std::string out;
        for (unsigned i = 0; i < 4; ++i) out += static_cast<char>(n >> (8 * i));
        return out;
    };
    unsigned object_count = 0, key_count = 0, value_count = 0;
    auto object = [&](std::string_view type, unsigned fields) {
        classes += index(type.size() + 1);
        classes += index(0);
        classes += type;
        classes += '\0';
        objects += index(object_count++);
        objects += index(value_count);
        objects += index(fields);
    };
    auto key = [&](std::string_view name) {
        keys += index(name.size());
        keys += name;
        values += index(key_count++);
        ++value_count;
    };
    auto ref = [&](std::string_view name, unsigned id) {
        key(name);
        values += char(10);
        values += word(id);
    };
    auto text = [&](std::string_view data, bool localizable = false) {
        object(localizable ? "NSLocalizableString" : "NSString", 1);
        key("NS.bytes");
        values += char(8);
        values += index(data.size());
        values += data;
    };
    auto number = [&](std::string_view name, unsigned value) {
        key(name);
        values += char(2);
        values += word(value);
    };
    build(object, ref, text, number);

    std::string header = "NIBArchive" + word(1) + word(10);
    std::string body;
    auto table = [&](unsigned count, const std::string& data) {
        header += word(count) + word(50 + body.size());
        body += data;
    };
    table(object_count, objects);
    table(key_count, keys);
    table(value_count, values);
    table(object_count, classes);
    return header + body;
}

std::string window_archive(unsigned child = 10, std::string_view control = "NSButton",
                           std::string_view owner = "NSApplication") {
    return make_archive([&](auto object, auto ref, auto text, auto number) {
        object("NSObject", 1); ref("IB.objectdata", 1);
        object("NSIBObjectData", 3); ref("NSRoot", 2); ref("NSVisibleWindows", 4); ref("NSConnections", 12);
        object("NSCustomObject", 1); ref("NSClassName", 3);
        text(owner);
        object("NSMutableSet", 1); ref("UINibEncoderEmptyKey", 5);
        object("NSWindowTemplate", 3); ref("NSWindowClass", 6); ref("NSWindowRect", 7); ref("NSWindowView", 8);
        text("NSWindow");
        text("{{45, 12}, {317.5, 110}}");
        object("NSView", 1); ref("NSSubviews", 9);
        object("NSArray", 1); ref("UINibEncoderEmptyKey", child);
        object(control, 2); ref("NSFrameSize", 11);
        if (control == "NSBox") number("NSBoxType", 2);
        else ref("NSCell", 15);
        text("{80, 30}");
        if (control == "NSBox") {
            object("NSArray", 0);
            return;
        }
        object("NSArray", 1); ref("UINibEncoderEmptyKey", 13);
        object("NSNibControlConnector", 3); ref("NSSource", 10); ref("NSDestination", 2); ref("NSLabel", 14);
        text("terminate:");
        object("NSButtonCell", 1); ref("NSContents", 16);
        text("Quit");
    });
}

bool test_storyboard() {
    using namespace finn::darwin;
    using Kind = MainNib::Kind;
    TempDir app;
    const auto board = app.path("Contents/Resources/Base.lproj/Main.storyboardc");
    fs::create_directories(board);
    std::ofstream(app.path("Contents/Info.plist"))
        << "<plist><dict><key>NSMainStoryboardFile</key><string>Main</string></dict></plist>";
    auto manifest = [&](std::string_view name, int version = 1) {
        std::ofstream(board / "Info.plist")
            << "<plist><dict><key>NSStoryboardVersion</key><integer>" << version << "</integer>"
               "<key>NSStoryboardDesignatedEntryPointIdentifier</key><string>Initial</string>"
               "<key>NSStoryboardMainMenu</key><string>Menu</string>"
               "<key>NSViewControllerIdentifiersToNibNames</key><dict>"
               "<key>Initial</key><string>" << name << "</string></dict></dict></plist>";
    };
    manifest("Window");
    const auto menu = make_archive([](auto object, auto ref, auto text, auto) {
        object("NSObject", 1); ref("IB.objectdata", 1);
        object("NSIBObjectData", 1); ref("NSRoot", 2);
        object("NSCustomObject", 1); ref("NSClassName", 3);
        text("NSObject");
        object("NSCustomObject", 1); ref("NSClassName", 5);
        text("NSApplication");
        object("NSMenu", 2); ref("NSName", 7); ref("NSTitle", 8);
        text("_NSMainMenu");
        text("App", true);
    });
    const auto window = make_archive([](auto object, auto ref, auto text, auto) {
        object("NSObject", 1); ref("IB.objectdata", 1);
        object("NSIBObjectData", 2); ref("NSRoot", 2); ref("NSConnections", 3);
        object("NSCustomObject", 0);
        object("NSArray", 1); ref("UINibEncoderEmptyKey", 4);
        object("NSNibOutletConnector", 3); ref("NSSource", 2); ref("NSDestination", 6); ref("NSLabel", 5);
        text("sceneController");
        object("NSWindowController", 2); ref("IBWindowTemplate", 7); ref("IBWindowTemplateContentViewController", 10);
        object("NSWindowTemplate", 2); ref("NSWindowClass", 8); ref("NSWindowRect", 9);
        text("NSWindow");
        text("{{0, 0}, {480, 300}}");
        object("NSClassSwapper", 4); ref("NSClassName", 11); ref("NSOriginalClassName", 12);
        ref("NSNibName", 13); ref("NSExternalObjectsTableForViewLoading", 14);
        text("Editor");
        text("NSViewController");
        text("EditorView");
        object("NSDictionary", 2); ref("UINibEncoderEmptyKey", 15); ref("UINibEncoderEmptyKey", 10);
        text("editor");
    });
    const auto view = make_archive([](auto object, auto ref, auto text, auto) {
        object("NSObject", 1); ref("IB.objectdata", 1);
        object("NSIBObjectData", 2); ref("NSRoot", 2); ref("NSConnections", 3);
        object("NSCustomObject", 0);
        object("NSArray", 2); ref("UINibEncoderEmptyKey", 4); ref("UINibEncoderEmptyKey", 12);
        object("NSNibOutletConnector", 3); ref("NSSource", 2); ref("NSDestination", 6); ref("NSLabel", 5);
        text("view");
        object("NSView", 2); ref("NSFrameSize", 7); ref("NSSubviews", 8);
        text("{480, 300}");
        object("NSArray", 1); ref("UINibEncoderEmptyKey", 9);
        object("NSTextView", 2); ref("NSFrameSize", 10); ref("NSReuseIdentifierKey", 11);
        text("{320, 200}");
        text("input");
        object("NSNibOutletConnector", 3); ref("NSSource", 9); ref("NSDestination", 13); ref("NSLabel", 14);
        object("NSNibExternalObjectPlaceholder", 1); ref("NSExternalObjectPlaceholderIdentifier", 15);
        text("delegate");
        text("editor");
    });
    MainNib nib;
    std::string error;
    auto load = [&] { return read_main_nib(app.root().string(), nib, error); };
    std::ofstream(board / "Menu.nib", std::ios::binary) << menu;
    std::ofstream(board / "Window.nib", std::ios::binary) << window;
    CHECK(!load() && error.find("EditorView") != std::string::npos && nib.nodes.empty());
    std::ofstream(board / "EditorView.nib", std::ios::binary) << view;
    CHECK(load());
    CHECK(nib.nodes.size() == 7 && nib.connections.size() == 1);
    CHECK(nib.nodes[1].kind == Kind::Menu && nib.nodes[1].text == "App");
    CHECK(nib.nodes[2].kind == Kind::Window && nib.nodes[2].visible);
    CHECK(nib.nodes[3].kind == Kind::WindowController && nib.nodes[3].parent == nib.nodes[2].id);
    CHECK(nib.nodes[4].kind == Kind::ViewController && nib.nodes[4].text == "Editor");
    CHECK(nib.nodes[5].kind == Kind::Content && nib.nodes[5].parent == nib.nodes[2].id);
    CHECK(nib.nodes[6].kind == Kind::TextView && nib.nodes[6].identifier == "input");
    CHECK(nib.connections[0].source == nib.nodes[6].id && nib.connections[0].destination == nib.nodes[4].id);
    CHECK(nib.nodes[1].id != nib.nodes[3].id && nib.nodes[3].id != nib.nodes[5].id);
    manifest("../Window");
    CHECK(!load() && nib.nodes.empty() && error.find("path") != std::string::npos);
    manifest("Window", 2);
    CHECK(!load() && error.find("version") != std::string::npos);
    manifest("Window");
    auto broken = view;
    broken.replace(broken.find("editor"), 6, "absent");
    std::ofstream(board / "EditorView.nib", std::ios::binary) << broken;
    CHECK(!load() && nib.nodes.empty() && error.find("external") != std::string::npos);
    return true;
}

bool test_catalog_image() {
    using finn::darwin::catalog_image;
    using finn::darwin::decode_lzfse;
    // Byte i of this 5000-byte test pattern is i % 17. The independent
    // reference stream comes from compression_encode_buffer(COMPRESSION_LZFSE).
    const std::vector<std::uint8_t> encoded{
        0x62, 0x76, 0x78, 0x32, 0x88, 0x13, 0x00, 0x00, 0x14, 0x00, 0xb0, 0x00, 0x00, 0x04, 0x00, 0x10,
        0x42, 0xdc, 0x62, 0x4f, 0x4b, 0x0f, 0x00, 0x30, 0x9e, 0x00, 0x00, 0x00, 0x32, 0xd0, 0x80, 0x0c,
        0x8f, 0x00, 0x1c, 0x02, 0x00, 0x00, 0x1c, 0x02, 0x87, 0x00, 0x00, 0x00, 0x00, 0x1c, 0x3e, 0x02,
        0x8f, 0xc6, 0xa3, 0x00, 0x00, 0x3c, 0x0a, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0xf0, 0x52, 0xbc, 0x13, 0xbf, 0xc1, 0x6f, 0xf0, 0x1b, 0xfc, 0x06, 0xbf,
        0xc1, 0x6f, 0xf0, 0x1b, 0xfc, 0x06, 0xbf, 0xc1, 0x6f, 0xf0, 0x1b, 0xfc, 0x06, 0xbf, 0xc1, 0x6f,
        0xf0, 0x4e, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40,
        0x46, 0x29, 0x17, 0x0b, 0x8f, 0xa7, 0x15, 0x9c, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x67, 0xf8, 0x3f, 0xf1, 0x7f, 0x01, 0x62, 0x76, 0x78, 0x24,
    };
    auto plain = decode_lzfse(encoded, 5000);
    CHECK(plain.size() == 5000);
    for (std::size_t i = 0; i < plain.size(); ++i) CHECK(plain[i] == i % 17);
    CHECK(decode_lzfse(encoded, 4999).empty());
    CHECK(decode_lzfse(encoded, 5001).empty());
    for (std::size_t n = 0; n < encoded.size(); ++n)
        CHECK(decode_lzfse({encoded.data(), n}, 5000).empty());

    // An in-memory BOM containing a 2 x 2 atlas, a single facet, and
    // a link to the bottom right pixel. Its logical name differs from
    // the source filename and its key fields have a different order.
    using Block = std::vector<std::uint8_t>;
    std::vector<Block> blocks(12);
    auto tag = [](Block& b, std::string_view s) { b.insert(b.end(), s.begin(), s.end()); };
    tag(blocks[1], "tmfk");
    for (unsigned n : {0, 2, 17, 1}) append_le32(blocks[1], n);
    for (unsigned tree : {2, 4}) {
        tag(blocks[tree], "tree");
        append_be32(blocks[tree], 1);
        append_be32(blocks[tree], tree + 1);
        append_be16(blocks[tree + 1], 1);
        append_be16(blocks[tree + 1], tree == 2 ? 1 : 2);
        blocks[tree + 1].resize(12);
    }
    for (unsigned n : {7, 6}) append_be32(blocks[3], n);
    for (unsigned n : {9, 8, 11, 10}) append_be32(blocks[5], n);
    tag(blocks[6], "Arrow");
    for (unsigned n : {0, 0, 2, 1, 85, 17, 42}) append_le16(blocks[7], n);
    for (unsigned n : {42, 85}) append_le16(blocks[8], n);
    for (unsigned n : {0, 9}) append_le16(blocks[10], n);
    auto header = [&](Block& b, unsigned edge, unsigned type, unsigned meta, unsigned payload) {
        tag(b, "ISTC");
        for (unsigned n : {1u, 8u, edge, edge, 100u}) append_le32(b, n);
        tag(b, " 8AG");
        b.resize(36);
        append_le32(b, type);
        b.resize(168);
        for (unsigned n : {meta, 1u, 0u, payload}) append_le32(b, n);
    };
    auto& item = blocks[9];
    header(item, 1, 1003, 46, 0);
    append_le32(item, 1010);
    append_le32(item, 38);
    tag(item, "KLNI");
    for (unsigned n : {0, 1, 0, 1, 1}) append_le32(item, n);
    for (unsigned n : {12, 8, 0, 1, 9, 0, 0}) append_le16(item, n);
    auto& atlas = blocks[11];
    header(atlas, 2, 1004, 0, 68);
    tag(atlas, "MLEC");
    for (unsigned n : {0, 11, 52, 1, 2, 36, 0}) append_le32(atlas, n);
    tag(atlas, "dmp2");
    for (unsigned n : {0x103, 0x20a, 2, 2}) append_le16(atlas, n);
    append_le32(atlas, 20);
    tag(atlas, "bvx-");
    append_le32(atlas, 8);
    for (unsigned n : {1, 2, 3, 4, 5, 6, 37, 140}) atlas.push_back(n);
    tag(atlas, "bvx$");
    Block names;
    append_be32(names, 3);
    auto variable = [&](int n, std::string_view key) {
        append_be32(names, n); names.push_back(key.size()); tag(names, key);
    };
    variable(1, "KEYFORMAT");
    variable(2, "FACETKEYS");
    variable(4, "RENDITIONS");
    auto archive = [&]() {
        Block bytes;
        tag(bytes, "BOMStore");
        const unsigned count = blocks.size();
        const unsigned index_size = 4 + 8 * count;
        for (auto n : {1u, count - 1, 32u, index_size, 32u + index_size, unsigned(names.size())})
            append_be32(bytes, n);
        append_be32(bytes, blocks.size());
        unsigned pos = 32 + index_size + names.size();
        for (const auto& b : blocks) {
            append_be32(bytes, pos);
            append_be32(bytes, b.size());
            pos += b.size();
        }
        bytes.insert(bytes.end(), names.begin(), names.end());
        for (const auto& b : blocks) bytes.insert(bytes.end(), b.begin(), b.end());
        return std::string(bytes.begin(), bytes.end());
    };
    auto data = archive();
    auto image = catalog_image(data, "Arrow");
    CHECK(image && image->is_template && image->width == 1 && image->height == 1);
    CHECK(image->rgba == Block({37, 37, 37, 140}));
    CHECK(!catalog_image(data, "Absent"));
    CHECK(!catalog_image(std::string_view(data).substr(0, data.size() - 1), "Arrow"));
    item[200] = 2;
    CHECK(!catalog_image(archive(), "Arrow"));
    item[200] = 1;
    blocks[5][7] = 5;
    CHECK(!catalog_image(archive(), "Arrow"));

    // Appearance IDs are assigned by the catalog, including for dark mode.
    using finn::darwin::catalog_color;
    blocks.resize(16);
    blocks[5][7] = 0;
    blocks[1][8] = 3;
    append_le32(blocks[1], 7);
    append_le16(blocks[8], 0);
    blocks[10] = blocks[8];
    blocks[10][4] = 23;
    names[3] = 4;
    variable(12, "APPEARANCEKEYS");
    tag(blocks[12], "tree");
    append_be32(blocks[12], 1);
    append_be32(blocks[12], 13);
    append_be16(blocks[13], 1);
    append_be16(blocks[13], 1);
    blocks[13].resize(12);
    append_be32(blocks[13], 15);
    append_be32(blocks[13], 14);
    tag(blocks[14], "NSAppearanceNameDarkAqua");
    append_le16(blocks[15], 23);
    for (unsigned index : {9u, 11u}) {
        auto& color = blocks[index];
        color.clear();
        header(color, 0, 1009, 0, 48);
        tag(color, "RLOC");
        for (unsigned n : {1, 1, 4}) append_le32(color, n);
        for (unsigned component : {index == 9 ? 0x3ff00000u : 0u, 0u, 0x3fe00000u, 0x3ff00000u}) {
            append_le32(color, 0);
            append_le32(color, component);
        }
    }
    auto day = catalog_color(archive(), "Arrow", false);
    auto night = catalog_color(archive(), "Arrow", true);
    CHECK(day && day->red == 1 && day->blue == 0.5 && day->alpha == 1);
    CHECK(night && night->red == 0 && night->blue == 0.5 && night->alpha == 1);
    CHECK(!catalog_color(archive(), "Missing", false));
    blocks[11][192] = 3;
    CHECK(!catalog_color(archive(), "Arrow", true));
    blocks[10][4] = 15;
    auto fallback = catalog_color(archive(), "Arrow", true);
    CHECK(fallback && fallback->red == 1);
    blocks[10][4] = 0;
    CHECK(!catalog_color(archive(), "Arrow", true));
    return true;
}

bool test_appkit_layout() {
    namespace l = finn::darwin::layout;
    auto rules = l::parse_visual_format("H:|-margin-[a(22)]-(>=0)-[b(==a@700)]-(-2)-|",
                                        1u << l::centerY, [](auto key) -> std::optional<double> {
        if (key == "margin") return 5;
        return {};
    });
    CHECK(rules.size() == 6);
    CHECK(rules[0].first_attribute == l::width && rules[0].constant == 22);
    CHECK(rules[1].second == "|" && rules[1].constant == 5);
    CHECK(rules[2].second == "a" && rules[2].priority == 700);
    CHECK(rules[3].first_attribute == l::centerY);
    CHECK(rules[4].relation == 1 && rules[4].constant == 0);
    CHECK(rules[5].first == "|" && rules[5].constant == -2);
    CHECK(l::parse_visual_format("V:|[title]-", 0).empty());
    CHECK(l::parse_visual_format("V:|[title]-pad-[detail", 0).empty());
    auto aligned = l::parse_visual_format("H:[field]-[button]", 1u << l::lastBaseline);
    CHECK(aligned.size() == 2 && aligned[0].first_attribute == l::lastBaseline);
    std::vector<l::View> line(3);
    line[0].flipped = true;
    line[0].frame = {0, 0, 142, 48};
    line[1].parent = line[2].parent = 0;
    line[1].intrinsic = {90, 20};
    line[2].intrinsic = {26, 26};
    CHECK(l::solve(line, {{{1, l::top}, {0, l::top}, 10},
                          {{1, l::lastBaseline, {}, 5}, {2, l::lastBaseline, {}, 3}}}));
    CHECK(line[1].frame.y == 10 && line[2].frame.y == 9);
    for (bool flipped : {false, true}) {
        std::vector<l::View> views(3);
        views[1].parent = 0;
        views[1].flipped = flipped;
        views[2].parent = 1;
        views[2].frame = {6, 4, 180, 150};
        views[2].fixed_margins = {12, 10};
        for (double size : {240., 155.}) {
            CHECK(l::solve(views, {{{1, l::width}, {}, size}, {{1, l::height}, {}, size - 20}}));
            const auto& inset = views[2].frame;
            CHECK(inset.x == 6 && inset.y == 4);
            CHECK(inset.width == size - 12 && inset.height == size - 30);
        }
        CHECK(l::solve(views, {{{1, l::width}, {}, 240.}, {{2, l::width}, {}, 40.}}));
        CHECK(views[2].frame.width == 40);
    }

    // Independent trailing margins are lower bounds. The longest row
    // decides the fitting width even when the shortest was inserted first.
    {
        std::vector<l::View> fit(4);
        fit[1].parent = 0;
        fit[2].parent = fit[3].parent = 1;
        for (double height : {195., 233., 195.}) {
            fit[0].frame.height = 0;
            fit[2].intrinsic[1] = height;
            CHECK(l::solve(fit, {{{1, l::top}, {0, l::top}}, {{1, l::bottom}, {0, l::bottom}},
                                 {{2, l::top}, {1, l::top}}, {{3, l::top}, {2, l::bottom}},
                                 {{3, l::bottom}, {1, l::bottom}}}));
            CHECK(fit[0].frame.height == height && fit[3].frame.height == 0);
        }
    }
    for (bool reverse : {false, true}) {
        std::vector<l::View> panel(4);
        for (int i = 1; i <= 3; ++i) {
            panel[i].parent = 0;
            panel[i].use_frame = false;
        }
        panel[1].intrinsic = {110, 20};
        panel[2].intrinsic = {314, 20};
        std::vector<l::Constraint> edges{
            {{1, l::left}, {0, l::left}, 20}, {{0, l::right}, {1, l::right}, 20, 1, 1},
            {{2, l::left}, {0, l::left}, 20}, {{0, l::right}, {2, l::right}, 20, 1, 1},
            {{3, l::left}, {0, l::left}, 20}, {{0, l::right}, {3, l::right}, 20},
            {{3, l::width}, {}, 220, 1, 1}
        };
        if (reverse) std::reverse(edges.begin(), edges.end());
        CHECK(l::solve(panel, edges));
        CHECK(panel[0].frame.width == 354 && panel[3].frame.width == 314);
        CHECK(panel[1].frame.width == 110 && panel[2].frame.width == 314);
    }
    // An unsized window fits the view hierarchy, including safe insets.
    // A row with a flexible label keeps its button at the trailing edge.
    std::vector<l::View> v(6);
    for (int i = 1; i < 6; ++i) {
        v[i].parent = i == 1 ? 0 : i == 5 ? 4 : 1;
        v[i].use_frame = false;
    }
    v[2].intrinsic = {30, 19};
    v[2].hugging[0] = v[2].resistance[0] = 1;
    v[3].intrinsic = {20, 20};
    v[4].intrinsic = {150, 90};
    v[4].flipped = true;
    v[5].use_frame = true;
    v[5].frame = {7, 12, 100, 10};
    l::Insets safe{11, 2, 7, 2};
    std::vector<l::Constraint> c{
        {{1, l::top}, {0, l::top, safe}}, {{1, l::bottom}, {0, l::bottom, safe}},
        {{1, l::leading}, {0, l::leading, safe}}, {{1, l::trailing}, {0, l::trailing, safe}},
        {{2, l::leading}, {1, l::leading}, 8}, {{3, l::leading}, {2, l::trailing}, 4},
        {{1, l::trailing}, {3, l::trailing}, 8}, {{2, l::centerY}, {3, l::centerY}},
        {{3, l::top}, {1, l::top}, 1}, {{4, l::top}, {3, l::bottom}, 5},
        {{1, l::bottom}, {4, l::bottom}}, {{4, l::left}, {1, l::left}},
        {{1, l::right}, {4, l::right}}
    };
    CHECK(l::solve(v, c));
    CHECK(v[0].frame.width == 154 && v[0].frame.height == 134);
    CHECK(v[1].frame.y == 7 && v[1].frame.height == 116);
    CHECK(v[2].frame.x == 8 && v[2].frame.width == 110);
    CHECK(v[3].frame.x == 122 && v[3].frame.y == 95);
    CHECK(v[5].frame.x == 7 && v[5].frame.y == 12);
    c.push_back({{3, l::width}, {}, 35, 1, 1});
    CHECK(l::solve(v, c));
    CHECK(v[3].frame.width == 35 && v[2].frame.width == 95);
    c.push_back({{3, l::width}, {}, 32});
    CHECK(!l::solve(v, c));
    CHECK(v[3].frame.width == 35);
    c.back().first.view = 99;
    CHECK(!l::solve(v, c));
    return true;
}

bool test_main_nib() {
    using namespace finn::darwin;
    MainNib nib;
    MainNib::Node controller;
    controller.kind = MainNib::Kind::Controller;
    controller.id = 14;
    CHECK(nib.independent_controller(controller));
    nib.connections.push_back({10, 14, "run:", false});
    CHECK(!nib.independent_controller(controller));
    nib.connections[0] = {14, 10, "target", true};
    CHECK(!nib.independent_controller(controller));
    nib.connections.clear();
    nib.nodes.emplace_back().parent = 14;
    CHECK(!nib.independent_controller(controller));
    nib.nodes.clear();
    controller.kind = MainNib::Kind::WindowController;
    CHECK(!nib.independent_controller(controller));
    std::string error;
    const auto bytes = window_archive();
    CHECK(decode_main_nib(bytes, nib, error));
    CHECK(nib.nodes.size() == 4 && nib.connections.size() == 1);
    CHECK(nib.nodes[1].visible && nib.nodes[1].frame.width == 317.5);
    CHECK(nib.nodes[3].kind == MainNib::Kind::Button && nib.nodes[3].parent == 8);
    CHECK(nib.nodes[3].text == "Quit" && nib.nodes[3].frame.height == 30);
    CHECK(nib.connections[0].source == 10 && nib.connections[0].destination == 2);
    CHECK(nib.connections[0].label == "terminate:" && !nib.connections[0].outlet);
    auto numeric = [](const char* format, const char* binding) {
        return make_archive([&](auto object, auto ref, auto text, auto number) {
            object("NSObject", 1); ref("IB.objectdata", 1);
            object("NSIBObjectData", 2); ref("NSRoot", 2); ref("NSConnections", 20);
            object("NSCustomObject", 1); ref("NSClassName", 3);
            text("NSApplication");
            object("NSWindowTemplate", 3); ref("NSWindowClass", 5); ref("NSWindowRect", 6);
            ref("NSWindowView", 7);
            text("NSWindow");
            text("{{0, 0}, {240, 160}}");
            object("NSView", 1); ref("NSSubviews", 8);
            object("NSArray", 2); ref("UINibEncoderEmptyKey", 9); ref("UINibEncoderEmptyKey", 14);
            object("NSTextField", 2); ref("NSCell", 10); ref("NSFrameSize", 11);
            object("NSTextFieldCell", 3); ref("NSContents", 12); ref("NSFormatter", 13);
            number("NSCellFlags", 1u << 28);
            text("{40, 22}");
            object("NSNumber", 1); number("NS.intval", 7);
            object(format, 0);
            object("NSPopUpButton", 2); ref("NSCell", 15); ref("NSFrameSize", 11);
            object("NSPopUpButtonCell", 2); ref("NSMenu", 16); number("NSSelectedIndex", 0);
            object("NSMenu", 1); ref("NSMenuItems", 17);
            object("NSArray", 1); ref("UINibEncoderEmptyKey", 18);
            object("NSMenuItem", 1); ref("NSTitle", 19);
            text("Choose");
            object("NSArray", 1); ref("UINibEncoderEmptyKey", 21);
            object("NSNibBindingConnector", 4); ref("NSSource", 14); ref("NSDestination", 22);
            ref("NSBinding", 23); ref("NSKeyPath", 24);
            object("NSArrayController", 0);
            text(binding);
            text("arrangedObjects");
        });
    };
    CHECK(decode_main_nib(numeric("NSNumberFormatter", "content"), nib, error));
    CHECK(nib.nodes.size() == 6 && nib.nodes[3].text == "7" && nib.nodes[3].formatter == 13);
    CHECK(nib.number_formats.size() == 1 && nib.number_formats[0].id == 13);
    CHECK(nib.nodes[4].kind == MainNib::Kind::Popup && nib.nodes[4].titles.size() == 1);
    CHECK(nib.nodes[4].titles[0] == "Choose" && nib.nodes[4].selection == 0);
    CHECK(nib.bindings.size() == 1 && nib.bindings[0].control == 14 && nib.bindings[0].source == 22);
    CHECK(!decode_main_nib(numeric("OtherFormatter", "content"), nib, error));
    CHECK(!decode_main_nib(numeric("NSNumberFormatter", "sortDescriptors"), nib, error));
    for (std::size_t n : {0u, 9u, 49u, 51u, static_cast<unsigned>(bytes.size() - 1)}) {
        CHECK(!decode_main_nib(std::string_view(bytes).substr(0, n), nib, error));
        CHECK(nib.nodes.empty() && !error.empty());
    }
    CHECK(!decode_main_nib(window_archive(8), nib, error));  // Cyclic view graph.
    CHECK(!decode_main_nib(window_archive(9000), nib, error));
    CHECK(!decode_main_nib(window_archive(10, "NSTableView"), nib, error));
    CHECK(error.find("NSTableView") != std::string::npos);
    CHECK(decode_main_nib(window_archive(10, "NSBox"), nib, error));
    CHECK(nib.nodes.size() == 4 && nib.nodes.back().separator_box);
    auto group = [](std::string_view attribute, unsigned type = 0) {
        return make_archive([&](auto object, auto ref, auto text, auto number) {
            object("NSObject", 1); ref("IB.objectdata", 1);
            object("NSIBObjectData", 2); ref("NSRoot", 2); ref("NSConnections", 18);
            object("NSCustomObject", 1); ref("NSClassName", 3);
            text("NSApplication");
            object("NSWindowTemplate", 3); ref("NSWindowClass", 5); ref("NSWindowRect", 6); ref("NSWindowView", 7);
            text("NSWindow");
            text("{{1, 1}, {220, 260}}");
            object("NSView", 1); ref("NSSubviews", 8);
            object("NSArray", 1); ref("UINibEncoderEmptyKey", 9);
            object("NSBox", 4); ref("NSFrameSize", 10); ref("NSTitleCell", 11);
            ref("NSContentView", 13); number("NSBoxType", type);
            text("{180, 220}");
            object("NSTextFieldCell", 1); ref("NSContents", 12);
            text("Operators");
            object("NSView", 2); ref("NSSubviews", 14); ref("NSFrameSize", 10);
            object("NSArray", 2); ref("UINibEncoderEmptyKey", 15); ref("UINibEncoderEmptyKey", 26);
            object("NSButton", 2); ref("NSCell", 16); ref("NSFrameSize", 17);
            object("NSButtonCell", 0);
            text("{32, 28}");
            object("NSArray", 3); ref("UINibEncoderEmptyKey", 19); ref("UINibEncoderEmptyKey", 21);
            ref("UINibEncoderEmptyKey", 28);
            object("NSNibControlConnector", 3); ref("NSSource", 16); ref("NSDestination", 2); ref("NSLabel", 20);
            text("press:");
            object("NSIBUserDefinedRuntimeAttributesConnector", 3); ref("NSObject", 9);
            ref("NSKeyPaths", 22); ref("NSValues", 24);
            object("NSArray", 1); ref("UINibEncoderEmptyKey", 23);
            text(attribute);
            object("NSArray", 1); ref("UINibEncoderEmptyKey", 25);
            object("NSNumber", 1); number("NS.boolval", 0);
            object("NSTextField", 2); ref("NSFrameSize", 10); ref("NSCell", 27);
            object("NSTextFieldCell", 1); number("NSCellFlags", 1u << 28);
            object("NSNibOutletConnector", 3); ref("NSSource", 2); ref("NSDestination", 27); ref("NSLabel", 29);
            text("display");
        });
    };
    CHECK(decode_main_nib(group("autoresizesSubviews"), nib, error));
    CHECK(nib.nodes.size() == 7 && nib.nodes[3].kind == MainNib::Kind::Box);
    CHECK(nib.nodes[3].text == "Operators" && !nib.nodes[3].autoresizes_subviews);
    CHECK(nib.nodes[4].parent == 9 && nib.nodes[5].parent == 13);
    CHECK(nib.nodes[6].multiline && nib.nodes[6].editable);
    CHECK(nib.connections.size() == 2 && nib.connections[0].source == 15);
    CHECK(nib.connections[1].outlet && nib.connections[1].destination == 26);
    CHECK(!decode_main_nib(group("unknownKeyPath"), nib, error));
    CHECK(!decode_main_nib(group("autoresizesSubviews", 4), nib, error));
    CHECK(!decode_main_nib(group("autoresizesSubviews", 2), nib, error));
    auto invalid = bytes;
    invalid.replace(22, 4, 4, char(0xff));
    CHECK(!decode_main_nib(invalid, nib, error));
    invalid = bytes;
    invalid.replace(50, 5, 5, char(0));
    CHECK(!decode_main_nib(invalid, nib, error));

    TempDir app;
    fs::create_directories(app.path("Contents/Resources/Base.lproj"));
    auto info = [&](std::string_view key, std::string_view value) {
        std::ofstream(app.path("Contents/Info.plist")) << "<plist><dict><key>" << key
            << "</key><string>" << value << "</string></dict></plist>";
    };
    info("CFBundleName", "Programmatic");
    CHECK(read_main_nib(app.root().string(), nib, error) && nib.nodes.empty());
    info("NSMainNibFile", "MainMenu");
    CHECK(!read_main_nib(app.root().string(), nib, error));
    std::ofstream(app.path("Contents/Resources/Base.lproj/MainMenu.nib"), std::ios::binary) << bytes;
    CHECK(read_main_nib(app.root().string(), nib, error) && nib.nodes.size() == 4);
    std::ofstream(app.path("Contents/Resources/Info.nib"), std::ios::binary)
        << window_archive(10, "NSButton", "InfoController");
    CHECK(read_window_nib(app.root().string(), "Info", "InfoController", nib, error));
    CHECK(nib.nodes.size() == 4 && nib.nodes[0].kind == MainNib::Kind::Owner);
    CHECK(nib.nodes[1].kind == MainNib::Kind::Window && !nib.nodes[1].visible);
    CHECK(nib.connections[0].destination == nib.nodes[0].id);
    CHECK(!read_window_nib(app.root().string(), "Info.nib", "OtherController", nib, error));
    CHECK(!read_window_nib(app.root().string(), "Info", "", nib, error));
    CHECK(!read_window_nib(app.root().string(), "../Info", "InfoController", nib, error));
    CHECK(!read_window_nib(app.root().string(), "Missing", "InfoController", nib, error));
    CHECK(nib.nodes.empty() && error.find("Missing.nib") != std::string::npos);
    info("NSMainNibFile", "../MainMenu");
    CHECK(!read_main_nib(app.root().string(), nib, error));
    info("NSMainStoryboardFile", "Main");
    CHECK(!read_main_nib(app.root().string(), nib, error));
    return true;
}

bool test_plist_xml_and_binary() {
    using namespace finn::darwin;

    const std::string xml =
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
        "<plist version=\"1.0\"><dict>"
        "<key>CFBundleName</key><string>Finn &amp; Mac</string>"
        "<key>Count</key><integer>42</integer>"
        "<key>Enabled</key><true/>"
        "<key>Items</key><array><string>one</string><string>two</string></array>"
        "</dict></plist>";
    auto parsed = parse_plist_bytes(xml);
    CHECK(parsed.has_value());
    CHECK(parsed->get_string("CFBundleName") == "Finn & Mac");
    CHECK(parsed->get("Count")->int_val == 42);
    CHECK(parsed->get_bool("Enabled", false));
    CHECK(parsed->get("Items")->array_val.size() == 2);

    std::vector<std::uint8_t> bp = {'b', 'p', 'l', 'i', 's', 't', '0', '0'};
    const std::uint8_t off0 = static_cast<std::uint8_t>(bp.size());
    bp.push_back(0xd1);
    bp.push_back(1);
    bp.push_back(2);
    const std::uint8_t off1 = static_cast<std::uint8_t>(bp.size());
    bp.push_back(0x5c);
    const char* k = "CFBundleName";
    bp.insert(bp.end(), k, k + 12);
    const std::uint8_t off2 = static_cast<std::uint8_t>(bp.size());
    bp.push_back(0x59);
    const char* v = "BinaryApp";
    bp.insert(bp.end(), v, v + 9);

    const std::uint64_t off_table = bp.size();
    bp.push_back(off0);
    bp.push_back(off1);
    bp.push_back(off2);

    for (int i = 0; i < 6; ++i) bp.push_back(0);
    bp.push_back(1);
    bp.push_back(1);
    append_be64(bp, 3);
    append_be64(bp, 0);
    append_be64(bp, off_table);

    auto bparsed = parse_plist_bytes(
        std::string_view(reinterpret_cast<const char*>(bp.data()), bp.size()));
    CHECK(bparsed.has_value());
    CHECK(bparsed->get_string("CFBundleName") == "BinaryApp");
    return true;
}

bool test_icns_extraction() {
    using namespace finn::darwin;
    const auto icns = make_test_icns();
    const auto png = extract_best_png_from_icns(
        std::string_view(reinterpret_cast<const char*>(icns.data()), icns.size()));
    CHECK(png.size() == 14);
    CHECK(png[12] == 0x99 && png[13] == 0xaa);
    return true;
}

bool test_native_pkg_dmg_and_zip_installers() {
    using namespace finn::darwin;
    const TempDir tmp;

    // 1. Real XAR .pkg
    const std::vector<std::uint8_t> fake_bin = {0xcf, 0xfa, 0xed, 0xfe, 0x0c, 0, 0, 1};
    const auto pkg = build_pkg_bytes("DemoMac", "org.finnos.DemoMac", fake_bin);
    CHECK(!pkg.empty());

    const fs::path pkg_path = tmp.path("DemoMac.pkg");
    {
        std::ofstream out(pkg_path, std::ios::binary);
        out.write(reinterpret_cast<const char*>(pkg.data()),
                  static_cast<std::streamsize>(pkg.size()));
    }

    const auto insp = inspect_pkg_native(pkg_path.string());
    CHECK(insp.valid);
    CHECK(insp.entries.size() == 1);
    CHECK(insp.entries[0].name == "Payload");

    const fs::path apps_dir = tmp.path("Applications");
    const fs::path icons_dir = tmp.path("icons");
    const auto res = install_pkg_native(pkg_path.string(), apps_dir.string(), icons_dir.string());
    CHECK(res.ok);
    CHECK(res.installed_apps.size() == 1);
    CHECK(res.installed_apps[0].name == "DemoMac");
    CHECK(res.installed_apps[0].bundle_id == "org.finnos.DemoMac");
    CHECK(!res.installed_apps[0].icon_path.empty());
    CHECK(fs::is_regular_file(res.installed_apps[0].icon_path));

    const auto discovered = discover_installed_macos_apps(apps_dir.string(), icons_dir.string());
    CHECK(discovered.size() == 1);
    CHECK(discovered[0].id == "macos:org-finnos-demomac");

    // 2. Native .zip installer + uninstall_macos_app
    const std::string zip_plist =
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
        "<plist version=\"1.0\"><dict>"
        "<key>CFBundleName</key><string>ZipApp</string>"
        "<key>CFBundleIdentifier</key><string>org.finnos.ZipApp</string>"
        "<key>CFBundleExecutable</key><string>ZipApp</string>"
        "<key>CFBundleIconFile</key><string>AppIcon</string>"
        "</dict></plist>\n";
    const auto zip_bytes = build_zip_archive({
        {"ZipApp.app/", {}, 0040755, false},
        {"ZipApp.app/Contents/Info.plist",
         std::vector<std::uint8_t>(zip_plist.begin(), zip_plist.end()), 0100644, true},
        {"ZipApp.app/Contents/Resources/AppIcon.icns", make_test_icns(), 0100644, true},
        {"ZipApp.app/Contents/MacOS/ZipApp", fake_bin, 0100755, false},
    });
    const fs::path zip_path = tmp.path("ZipApp.zip");
    {
        std::ofstream out(zip_path, std::ios::binary);
        out.write(reinterpret_cast<const char*>(zip_bytes.data()),
                  static_cast<std::streamsize>(zip_bytes.size()));
    }
    const auto zres = install_from_url_or_path(zip_path.string(), apps_dir.string(), icons_dir.string());
    CHECK(zres.ok);
    CHECK(zres.installed_apps.size() == 1);
    CHECK(zres.installed_apps[0].name == "ZipApp");
    CHECK(fs::is_regular_file(zres.installed_apps[0].icon_path));

    std::string removed_desc;
    std::string rm_err;
    CHECK(uninstall_macos_app("macos:org-finnos-zipapp", &removed_desc, &rm_err,
                              apps_dir.string(), icons_dir.string()));
    CHECK(!fs::exists(zres.installed_apps[0].bundle_path));
    CHECK(!fs::exists(zres.installed_apps[0].icon_path));

    // 3. Real UDIF .dmg inspection
    std::vector<std::uint8_t> mish(204 + 40, 0);
    std::memcpy(mish.data(), "mish", 4);
    mish[23] = 64;
    mish[203] = 1;
    mish[204] = 0x80;
    mish[207] = 0x05;
    mish[204 + 39] = 128;

    static const char kB64[] = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    std::string b64;
    for (std::size_t i = 0; i < mish.size(); i += 3) {
        const std::uint32_t n =
            (static_cast<std::uint32_t>(mish[i]) << 16) |
            ((i + 1 < mish.size() ? static_cast<std::uint32_t>(mish[i + 1]) : 0u) << 8) |
            (i + 2 < mish.size() ? static_cast<std::uint32_t>(mish[i + 2]) : 0u);
        b64.push_back(kB64[(n >> 18) & 63]);
        b64.push_back(kB64[(n >> 12) & 63]);
        b64.push_back(i + 1 < mish.size() ? kB64[(n >> 6) & 63] : '=');
        b64.push_back(i + 2 < mish.size() ? kB64[n & 63] : '=');
    }

    const std::string dmg_xml =
        "<plist version=\"1.0\"><dict><key>resource-fork</key><dict><key>blkx</key><array>"
        "<dict><key>Name</key><string>Apple_HFS</string><key>Data</key><data>" +
        b64 + "</data></dict></array></dict></dict></plist>";

    std::vector<std::uint8_t> dmg(dmg_xml.begin(), dmg_xml.end());
    std::vector<std::uint8_t> koly(512, 0);
    std::memcpy(koly.data(), "koly", 4);
    std::uint64_t xlen = dmg_xml.size();
    for (int i = 0; i < 8; ++i) koly[224 + i] = static_cast<std::uint8_t>((xlen >> (56 - i * 8)) & 0xffu);
    koly[499] = 64;
    dmg.insert(dmg.end(), koly.begin(), koly.end());

    const fs::path dmg_path = tmp.path("DemoMac.dmg");
    {
        std::ofstream out(dmg_path, std::ios::binary);
        out.write(reinterpret_cast<const char*>(dmg.data()),
                  static_cast<std::streamsize>(dmg.size()));
    }
    const auto d_insp = inspect_dmg_native(dmg_path.string());
    CHECK(d_insp.valid);
    CHECK(d_insp.sector_count == 64);
    CHECK(d_insp.partitions.size() == 1);
    CHECK(d_insp.partitions[0].name == "Apple_HFS");
    CHECK(d_insp.partitions[0].compression == "UDZO (zlib)");

    // A codec failure requires a different remedy from a missing extractor.
    const auto bin = tmp.path("extractors");
    fs::create_directory(bin);
    const char* path = std::getenv("PATH");
    const std::string saved_path = path ? path : "";
    const bool had_path = path != nullptr;
    CHECK(::setenv("PATH", bin.c_str(), 1) == 0);
    const auto missing = install_dmg_package(dmg_path.string(), apps_dir.string(), icons_dir.string());
    std::ofstream(bin / "7zz") << "#!/bin/sh\nexit 2\n";
    fs::permissions(bin / "7zz", fs::perms::owner_exec, fs::perm_options::add);
    const auto broken = install_dmg_package(dmg_path.string(), apps_dir.string(), icons_dir.string());
    if (had_path) ::setenv("PATH", saved_path.c_str(), 1);
    else ::unsetenv("PATH");
    CHECK(!missing.ok && missing.error.find("requires 7z or 7zz") != std::string::npos);
    CHECK(!broken.ok && broken.error.find("7zz could not extract") != std::string::npos);
    CHECK(broken.error.find("exit 2") != std::string::npos);
    return true;
}

bool test_live_http_download_install_and_exec() {
    using namespace finn::darwin;
    const TempDir tmp;

    // Prepare payload executable (real compiled Mach-O on Apple arm64, stub elsewhere)
    bool has_real_macho = false;
    std::vector<std::uint8_t> exe_bytes = {0xcf, 0xfa, 0xed, 0xfe, 0x0c, 0, 0, 1};
    const fs::path marker_file = tmp.path("http_app_ran.txt");

#if defined(__APPLE__) && defined(__aarch64__)
    {
        const fs::path src_m = tmp.path("http_app.m");
        const fs::path bin_m = tmp.path("HttpDemo");
        {
            std::ofstream out(src_m);
            out << "#import <Foundation/Foundation.h>\n"
                << "int main(int argc, char **argv) {\n"
                << "  @autoreleasepool {\n"
                << "    NSString *bundleId = [[NSBundle mainBundle] objectForInfoDictionaryKey:@\"CFBundleIdentifier\"];\n"
                << "    if (![bundleId isEqualToString:@\"org.finnos.HttpDemo\"]) return 11;\n"
                << "    if (argc < 2) return 12;\n"
                << "    NSString *dst = [NSString stringWithUTF8String:argv[1]];\n"
                << "    NSError *err = nil;\n"
                << "    BOOL ok = [@\"HTTP_APP_OK\" writeToFile:dst atomically:YES encoding:NSUTF8StringEncoding error:&err];\n"
                << "    return (ok && err == nil) ? 0 : 13;\n"
                << "  }\n"
                << "}\n";
        }
        const std::string cmd =
            "clang -O2 -fobjc-arc -framework Foundation \"" + src_m.string() +
            "\" -o \"" + bin_m.string() + "\" 2>/dev/null";
        if (std::system(cmd.c_str()) == 0) {
            std::ifstream in(bin_m, std::ios::binary | std::ios::ate);
            const std::streamoff sz = in.tellg();
            exe_bytes.resize(static_cast<std::size_t>(sz));
            in.seekg(0, std::ios::beg);
            in.read(reinterpret_cast<char*>(exe_bytes.data()), sz);
            has_real_macho = true;
        }
    }
#endif

    const auto pkg_bytes = build_pkg_bytes("HttpDemo", "org.finnos.HttpDemo", exe_bytes);
    CHECK(!pkg_bytes.empty());

    // Start ephemeral localhost HTTP/1.1 server on 127.0.0.1:0
    const int srv_fd = ::socket(AF_INET, SOCK_STREAM, 0);
    CHECK(srv_fd >= 0);
    int opt = 1;
    (void)::setsockopt(srv_fd, SOL_SOCKET, SO_REUSEADDR, &opt, sizeof(opt));

    struct sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    addr.sin_port = 0;
    CHECK(::bind(srv_fd, reinterpret_cast<struct sockaddr*>(&addr), sizeof(addr)) == 0);
    CHECK(::listen(srv_fd, 4) == 0);

    socklen_t alen = sizeof(addr);
    CHECK(::getsockname(srv_fd, reinterpret_cast<struct sockaddr*>(&addr), &alen) == 0);
    const std::uint16_t port = ntohs(addr.sin_port);
    CHECK(port > 0);

    std::thread server_thread([srv_fd, &pkg_bytes]() {
        const int cfd = ::accept(srv_fd, nullptr, nullptr);
        if (cfd >= 0) {
            char req[1024] = {};
            (void)::recv(cfd, req, sizeof(req) - 1, 0);
            const std::string hdr =
                "HTTP/1.1 200 OK\r\n"
                "Content-Type: application/octet-stream\r\n"
                "Content-Length: " + std::to_string(pkg_bytes.size()) + "\r\n"
                "Connection: close\r\n\r\n";
            (void)::send(cfd, hdr.data(), hdr.size(), 0);
            std::size_t off = 0;
            while (off < pkg_bytes.size()) {
                const ssize_t n = ::send(cfd, pkg_bytes.data() + off, pkg_bytes.size() - off, 0);
                if (n <= 0) break;
                off += static_cast<std::size_t>(n);
            }
            ::close(cfd);
        }
        ::close(srv_fd);
    });

    const fs::path apps_dir = tmp.path("Applications");
    const fs::path icons_dir = tmp.path("icons");
    const std::string url = "http://127.0.0.1:" + std::to_string(port) + "/HttpDemo.pkg";
    const auto res = install_from_url_or_path(url, apps_dir.string(), icons_dir.string());
    server_thread.join();

    CHECK(res.ok);
    CHECK(res.installed_apps.size() == 1);
    CHECK(res.installed_apps[0].name == "HttpDemo");
    CHECK(res.installed_apps[0].bundle_id == "org.finnos.HttpDemo");
    CHECK(!res.installed_apps[0].icon_path.empty());
    CHECK(fs::is_regular_file(res.installed_apps[0].icon_path));

    if (has_real_macho) {
        CHECK(res.installed_apps[0].runnable);
        MachoLoader loader;
        std::string marker_arg = marker_file.string();
        char arg0[] = "HttpDemo";
        char* argv[] = {arg0, marker_arg.data(), nullptr};
        std::string run_err;
        const int rc = loader.load_and_run(res.installed_apps[0].bundle_path, 2, argv, &run_err);
        CHECK(rc == 0);
        CHECK(run_err.empty());
        CHECK(fs::is_regular_file(marker_file));
        std::ifstream mf(marker_file);
        std::string content;
        std::getline(mf, content);
        CHECK(content == "HTTP_APP_OK");
    }
    return true;
}

bool test_libsystem_expanded_symbols() {
    using namespace finn::darwin;
    std::unordered_map<std::string, void*> syms;
    register_libsystem_symbols(&syms);

    // Verify CommonCrypto SHA-256 against NIST FIPS 180-4 vectors
    CHECK(syms.count("_CC_SHA256") == 1);
    auto cc_sha256 = from_void_ptr<unsigned char*(*)(const void*, std::uint32_t, unsigned char*)>(
        syms["_CC_SHA256"]);
    unsigned char digest[32] = {};
    cc_sha256("abc", 3, digest);
    static constexpr unsigned char kExpectedAbc[32] = {
        0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea,
        0x41, 0x41, 0x40, 0xde, 0x5d, 0xae, 0x22, 0x23,
        0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c,
        0xb4, 0x10, 0xff, 0x61, 0xf2, 0x00, 0x15, 0xad};
    CHECK(std::memcmp(digest, kExpectedAbc, 32) == 0);

    // Verify arc4random_uniform & arc4random_buf
    auto arc4_u = from_void_ptr<std::uint32_t(*)(std::uint32_t)>(syms["_arc4random_uniform"]);
    for (int i = 0; i < 32; ++i) CHECK(arc4_u(10) < 10);
    auto arc4_buf = from_void_ptr<void(*)(void*, std::size_t)>(syms["_arc4random_buf"]);
    std::uint8_t rbuf[16] = {};
    arc4_buf(rbuf, sizeof(rbuf));

    // Exercise fcntl (F_GETFL/F_SETFL O_NONBLOCK), mmap/mprotect/munmap, opendir/readdir/closedir
    const TempDir tmp;
    {
        std::ofstream f(tmp.path("probe.txt"));
        f << "ok";
    }
    auto shim_opendir = from_void_ptr<void*(*)(const char*)>(syms["_opendir"]);
    auto shim_readdir = from_void_ptr<DarwinDirent64*(*)(void*)>(syms["_readdir"]);
    auto shim_closedir = from_void_ptr<int(*)(void*)>(syms["_closedir"]);
    void* dh = shim_opendir(tmp.root().c_str());
    CHECK(dh != nullptr);
    bool saw_probe = false;
    while (DarwinDirent64* ent = shim_readdir(dh)) {
        if (std::strcmp(ent->d_name, "probe.txt") == 0) saw_probe = true;
    }
    CHECK(shim_closedir(dh) == 0);
    CHECK(saw_probe);

    for (const char* name : {"_fts_open", "_fts_read", "_fts_close", "_statfs"}) {
        CHECK(syms.at(name) == syms.at(std::string(name) + "$INODE64"));
    }
    auto statfs_guest = from_void_ptr<int(*)(const char*, DarwinStatfs*)>(syms["_statfs$INODE64"]);
    DarwinStatfs stats{};
    CHECK(statfs_guest(tmp.root().c_str(), &stats) == 0);
    CHECK(stats.block_size > 0 && stats.blocks > 0 && stats.free_blocks <= stats.blocks);
    CHECK(statfs_guest(tmp.path("absent").c_str(), &stats) == -1);
    CHECK(statfs_guest(tmp.root().c_str(), nullptr) == -1);

    auto open_tree = from_void_ptr<void*(*)(char* const*, int, void*)>(syms["_fts_open$INODE64"]);
    auto read_tree = from_void_ptr<DarwinFtsEntry*(*)(void*)>(syms["_fts_read$INODE64"]);
    auto close_tree = from_void_ptr<int(*)(void*)>(syms["_fts_close$INODE64"]);
    fs::create_directory(tmp.path("nested"));
    std::ofstream(tmp.path("nested/child")) << "123";
    fs::create_symlink("../probe.txt", tmp.path("nested/link"));
    const auto original_dir = fs::current_path();
    std::string root = tmp.root().string();
    char* roots[]{root.data(), nullptr};
    CHECK(!open_tree(nullptr, 0x10, nullptr));
    CHECK(!open_tree(roots, 0x10, &stats));
    void* tree = open_tree(roots, 0x10, nullptr);  // FTS_PHYSICAL
    CHECK(tree);
    bool child = false, link = false, post = false;
    while (auto* entry = read_tree(tree)) {
        CHECK(entry->path_length == std::strlen(entry->path));
        CHECK(entry->name_length == std::strlen(entry->name));
        CHECK(fs::current_path() == original_dir);
        if (entry->level == 1 && entry->info == 1) entry->number = 42;
        if (entry->level == 2) {
            CHECK(entry->parent->number == 42);
            CHECK(std::string(entry->parent->name) == "nested");
            if (entry->info == 8) {
                CHECK(entry->status && entry->status->st_size == 3);
                CHECK(std::string(entry->access_path) == tmp.path("nested/child"));
                child = true;
            }
            if (entry->info == 12) link = true;
        }
        if (entry->level == 1 && entry->info == 6) post = entry->number == 42;
    }
    CHECK(child && link && post);
    CHECK(close_tree(tree) == 0);
    CHECK(!read_tree(nullptr) && close_tree(nullptr) == -1);

    int pipe_fds[2] = {-1, -1};
    CHECK(::pipe(pipe_fds) == 0);
    auto shim_fcntl = from_void_ptr<int(*)(int, int, ...)>(syms["_fcntl"]);
    const int orig_fl = shim_fcntl(pipe_fds[0], F_GETFL);
    CHECK(orig_fl >= 0);
    // fcntl flags here are Darwin values: the libSystem shim translates them
    // to the host and back, so Darwin O_NONBLOCK (0x0004) is the right mask.
    CHECK(shim_fcntl(pipe_fds[0], F_SETFL, orig_fl | 0x0004) == 0);
    const int new_fl = shim_fcntl(pipe_fds[0], F_GETFL);
#if defined(__APPLE__)
    // The F_SETFL shim consumes Darwin arm64 variadic register slots. On a
    // Darwin host a plain C variadic call reaches it with the right ABI, so
    // the translated O_NONBLOCK bit is observable through F_GETFL.
    CHECK((new_fl & 0x0004) != 0);
#else
    // On non-Darwin hosts the same call cannot supply Darwin's register
    // slots, so the bit cannot be observed this way. F_SETFL success above is
    // still a real check; the full ABI is exercised by the live Mach-O test.
    (void)new_fl;
#endif
    ::close(pipe_fds[0]);
    ::close(pipe_fds[1]);

    auto shim_mmap = from_void_ptr<void*(*)(void*, std::size_t, int, int, int, off_t)>(syms["_mmap"]);
    auto shim_mprotect = from_void_ptr<int(*)(void*, std::size_t, int)>(syms["_mprotect"]);
    auto shim_munmap = from_void_ptr<int(*)(void*, std::size_t)>(syms["_munmap"]);
    void* mem = shim_mmap(nullptr, 4096, 3 /* RW */, 0x1002 /* PRIVATE|ANON */, -1, 0);
    CHECK(mem != nullptr && mem != reinterpret_cast<void*>(-1));
    std::memset(mem, 0x5a, 64);
    CHECK(shim_mprotect(mem, 4096, 1 /* R */) == 0);
    CHECK(shim_munmap(mem, 4096) == 0);

    // Exercise pthread_create + pthread_join
    auto shim_pth_create = from_void_ptr<int(*)(pthread_t*, const pthread_attr_t*,
                                                void*(*)(void*), void*)>(syms["_pthread_create"]);
    auto shim_pth_join = from_void_ptr<int(*)(pthread_t, void**)>(syms["_pthread_join"]);
    pthread_t thr{};
    int worker_val = 0;
    auto worker_fn = [](void* p) -> void* {
        *static_cast<int*>(p) = 99;
        return nullptr;
    };
    CHECK(shim_pth_create(&thr, nullptr, worker_fn, &worker_val) == 0);
    CHECK(shim_pth_join(thr, nullptr) == 0);
    CHECK(worker_val == 99);

    // Verify remaining POSIX/socket/fortified symbols registered
    CHECK(syms.count("_pthread_cond_wait") == 1);
    CHECK(syms.count("_pthread_rwlock_rdlock") == 1);
    CHECK(syms.count("_sysconf") == 1);
    CHECK(syms.count("_realpath") == 1);
    CHECK(syms.count("_mkstemp") == 1);
    CHECK(syms.count("_chmod") == 1);
    CHECK(syms.count("_symlink") == 1);
    CHECK(syms.count("_readlink") == 1);
    CHECK(syms.count("_socket") == 1);
    CHECK(syms.count("_getaddrinfo") == 1);
    CHECK(syms.count("_freeaddrinfo") == 1);
    CHECK(syms.count("___memcpy_chk") == 1);
    CHECK(syms.count("___memmove_chk") == 1);
    CHECK(syms.count("___memset_chk") == 1);
    return true;
}

#if !defined(__linux__) || !defined(__aarch64__)
ObjcId format_using_list(ObjcId format, ...) {
    using namespace finn::darwin;
    va_list args;
    va_start(args, format);
    auto result = objc_send_name<ObjcId>(finn_objc_alloc_object(finn_objc_getClass("NSString")),
                                        "initWithFormat:arguments:", format, args);
    va_end(args);
    return result;
}
#endif

bool test_objc_foundation_cg_swift_and_appkit() {
    using namespace finn::darwin;
    const TempDir tmp;

    // Redirect HOME for isolated NSUserDefaults persistence verification
    const char* old_home_env = std::getenv("HOME");
    const std::string saved_home = old_home_env ? old_home_env : "";
    ::setenv("HOME", tmp.root().c_str(), 1);

    init_foundation();
    init_coregraphics();
    char arg0[] = "test_darwin";
    char arg1[] = "--flag";
    char* argv[] = {arg0, arg1, nullptr};
    set_foundation_process_args(2, argv);
    init_appkit(2, argv);

    void* pool = finn_objc_autoreleasePoolPush();

    // nil receiver must safely return 0 through objc_msgsend.S
    CHECK(objc_send_name<std::intptr_t>(nullptr, "length") == 0);
    auto* thread_class = reinterpret_cast<ObjcId>(finn_objc_getClass("NSThread"));
    auto* main_thread = objc_send_name<ObjcId>(thread_class, "mainThread");
    CHECK(main_thread && objc_send_name<ObjcId>(thread_class, "currentThread") == main_thread);
    CHECK(objc_send_name<signed char>(thread_class, "isMainThread"));
    CHECK(objc_send_name<signed char>(main_thread, "isMainThread"));
    std::unordered_map<std::string, void*> late_symbols;
    bool worker_checked = false;
    std::thread worker([&] {
        auto* current = objc_send_name<ObjcId>(thread_class, "currentThread");
        register_late_framework_symbols(&late_symbols);
        auto on_main = from_void_ptr<int(*)()>(late_symbols.at("_pthread_main_np"));
        worker_checked = current && current != main_thread && !on_main() &&
            !objc_send_name<signed char>(current, "isMainThread") &&
            !objc_send_name<signed char>(thread_class, "isMainThread") &&
            objc_send_name<ObjcId>(thread_class, "currentThread") == current &&
            objc_send_name<ObjcId>(thread_class, "mainThread") == main_thread &&
            objc_send_name<signed char>(main_thread, "isMainThread");
    });
    worker.join();
    CHECK(worker_checked);
    CHECK(from_void_ptr<int(*)()>(late_symbols.at("_pthread_main_np"))() == 1);
    ObjcId city = nsstring_from_utf8("İstanbul");
    CHECK(objc_send_name<std::size_t>(city, "length") == 8);
    auto format = nsstring_from_utf8("%@ %ld %.2f");
#if defined(__linux__) && defined(__aarch64__)
    struct { ObjcId city; long number; double fraction; } stack{city, 42, 0.25};
    auto formatted = objc_send_name<ObjcId>(finn_objc_alloc_object(finn_objc_getClass("NSString")),
                                            "initWithFormat:arguments:", format, static_cast<void*>(&stack));
#else
    auto formatted = format_using_list(format, city, 42L, 0.25);
#endif
    CHECK(nsstring_to_utf8(formatted) == "İstanbul 42 0.25");
    finn_objc_release(formatted);
    finn_objc_release(format);
    ObjcId mixed = nsstring_from_utf8("İ🐈ş");
    CHECK(objc_send_name<std::size_t>(mixed, "length") == 4);
    const auto match = objc_send_name<DarwinRange>(mixed, "rangeOfString:", nsstring_from_utf8("🐈"));
    CHECK(match.location == 1 && match.length == 2);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(mixed, "substringWithRange:", match)) == "🐈");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(mixed, "substringToIndex:", std::size_t{1})) == "İ");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(mixed, "substringFromIndex:", std::size_t{3})) == "ş");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(mixed, "substringWithRange:", DarwinRange{2, 1})) == "�");

    const char16_t wide_text[] = u"∑İ🐈";
    DarwinCFStringLiteral wide{get_cfstring_constant_class(), 0x7d0,
                               reinterpret_cast<const char*>(wide_text), 4};
    const auto literal = reinterpret_cast<ObjcId>(&wide);
    CHECK(nsstring_to_utf8(literal) == "∑İ🐈");
    CHECK(objc_send_name<std::size_t>(literal, "length") == 4);
    CHECK(std::string(objc_send_name<const char*>(literal, "UTF8String")) == "∑İ🐈");
    wide.length = 3;
    CHECK(nsstring_to_utf8(literal) == "∑İ�");
    DarwinCFStringLiteral narrow{get_cfstring_constant_class(), 0x7c8, "7\0x", 3};
    CHECK(nsstring_to_utf8(reinterpret_cast<ObjcId>(&narrow)) == std::string("7\0x", 3));

    // Expanded NSString
    ObjcId s = nsstring_from_utf8("/Users/finn/docs/notes.txt");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(s, "stringByDeletingLastPathComponent")) ==
          "/Users/finn/docs");
    ObjcId replaced = objc_send_name<ObjcId>(
        s, "stringByReplacingOccurrencesOfString:withString:",
        nsstring_from_utf8("notes"), nsstring_from_utf8("report"));
    CHECK(nsstring_to_utf8(replaced) == "/Users/finn/docs/report.txt");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(nsstring_from_utf8("abcdef"), "substringFromIndex:", 2)) == "cdef");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(nsstring_from_utf8("abcdef"), "substringToIndex:", 3)) == "abc");
    ObjcId parts = objc_send_name<ObjcId>(
        nsstring_from_utf8("a,b,c"), "componentsSeparatedByString:", nsstring_from_utf8(","));
    CHECK(objc_send_name<std::size_t>(parts, "count") == 3);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(parts, "objectAtIndex:", 1)) == "b");

    // NSURL parsing
    ObjcClass* url_cls = finn_objc_getClass("NSURL");
    ObjcId u = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(url_cls), "URLWithString:",
        nsstring_from_utf8("https://finnos.org/downloads/App.pkg"));
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(u, "scheme")) == "https");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(u, "host")) == "finnos.org");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(u, "lastPathComponent")) == "App.pkg");
    ObjcId u2 = objc_send_name<ObjcId>(u, "URLByAppendingPathComponent:", nsstring_from_utf8("extra"));
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(u2, "lastPathComponent")) == "extra");

    // NSJSONSerialization round-trip
    ObjcClass* json_cls = finn_objc_getClass("NSJSONSerialization");
    const std::string raw_json = R"({"name":"Finn","ver":2,"ok":true,"empty":null,"arr":[1,2,3]})";
    ObjcId jdata = nsdata_from_bytes(raw_json.data(), raw_json.size());
    ObjcId jerr = nullptr;
    ObjcId jobj = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(json_cls), "JSONObjectWithData:options:error:",
        jdata, std::uintptr_t{0}, &jerr);
    CHECK(jobj != nullptr && jerr == nullptr);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(jobj, "objectForKey:", nsstring_from_utf8("name"))) == "Finn");
    ObjcId re_encoded = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(json_cls), "dataWithJSONObject:options:error:",
        jobj, std::uintptr_t{0}, &jerr);
    CHECK(re_encoded != nullptr && jerr == nullptr);
    CHECK(objc_send_name<std::size_t>(re_encoded, "length") > 20);

    // NSUserDefaults disk persistence + removeObjectForKey
    ObjcClass* ud_cls = finn_objc_getClass("NSUserDefaults");
    ObjcId ud = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(ud_cls), "standardUserDefaults");
    const auto initial = nsstring_from_utf8("initial");
    const auto startup = nsstring_from_utf8("startup");
    const auto fallback = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSDictionary")),
        "dictionaryWithObject:forKey:", initial, startup);
    CHECK(fallback);
    objc_send_name<void>(ud, "registerDefaults:", fallback);
    CHECK(objc_send_name<ObjcId>(ud, "objectForKey:", startup) == initial);
    objc_send_name<void>(ud, "setObject:forKey:", nsstring_from_utf8("manual"), startup);
    objc_send_name<void>(ud, "registerDefaults:", fallback);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(ud, "objectForKey:", startup)) == "manual");
    objc_send_name<void>(ud, "removeObjectForKey:", startup);
    CHECK(objc_send_name<ObjcId>(ud, "objectForKey:", startup) == initial);
    objc_send_name<void>(ud, "setObject:forKey:", nsstring_from_utf8("dark"), nsstring_from_utf8("theme"));
    objc_send_name<void>(ud, "setInteger:forKey:", std::intptr_t{42}, nsstring_from_utf8("count"));
    objc_send_name<void>(ud, "setBool:forKey:", static_cast<signed char>(1), nsstring_from_utf8("enabled"));
    CHECK(objc_send_name<signed char>(ud, "synchronize") == 1);
    CHECK(fs::is_regular_file(user_defaults_file_path()));
    {
        std::ifstream prefs(user_defaults_file_path());
        const std::string raw{std::istreambuf_iterator<char>(prefs), std::istreambuf_iterator<char>()};
        CHECK(raw.find("startup") == std::string::npos);
    }
    reload_user_defaults();
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(ud, "stringForKey:", nsstring_from_utf8("theme"))) == "dark");
    CHECK(objc_send_name<std::intptr_t>(ud, "integerForKey:", nsstring_from_utf8("count")) == 42);
    CHECK(objc_send_name<signed char>(ud, "boolForKey:", nsstring_from_utf8("enabled")) == 1);
    auto blob_key = nsstring_from_utf8("payload");
    CHECK(!objc_send_name<ObjcId>(ud, "dataForKey:", nsstring_from_utf8("theme")));
    auto blob = nsdata_from_bytes("x\0y\xff", 4);
    objc_send_name<void>(ud, "setObject:forKey:", blob, blob_key);
    finn_objc_release(blob);
    CHECK(objc_send_name<signed char>(ud, "synchronize"));
    reload_user_defaults();
    auto stored_blob = objc_send_name<ObjcId>(ud, "dataForKey:", blob_key);
    CHECK(stored_blob && objc_send_name<std::size_t>(stored_blob, "length") == 4);
    CHECK(!std::memcmp(objc_send_name<const void*>(stored_blob, "bytes"), "x\0y\xff", 4));
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(ud, "stringForKey:", nsstring_from_utf8("theme"))) == "dark");
    objc_send_name<void>(ud, "removeObjectForKey:", blob_key);
    CHECK(objc_send_name<signed char>(ud, "synchronize"));
    reload_user_defaults();
    CHECK(!objc_send_name<ObjcId>(ud, "dataForKey:", blob_key));
    finn_objc_release(blob_key);
    objc_send_name<void>(ud, "removeObjectForKey:", nsstring_from_utf8("theme"));
    CHECK(objc_send_name<ObjcId>(ud, "stringForKey:", nsstring_from_utf8("theme")) == nullptr);

    {
        if (!finn_objc_getClass("NSUserDefaultsController")) register_carbon_classes();
        auto cls = [](const char* name) { return reinterpret_cast<ObjcId>(finn_objc_getClass(name)); };
        auto controller = objc_send_name<ObjcId>(cls("NSUserDefaultsController"), "sharedUserDefaultsController");
        CHECK(controller && objc_send_name<ObjcId>(controller, "values") == ud);
        auto box = objc_send_name<ObjcId>(cls("NSButton"), "checkboxWithTitle:target:action:",
                                          nsstring_from_utf8("Hide"), ObjcId{}, ObjcSel{});
        auto flag = nsstring_from_utf8("enabled");
        auto property = nsstring_from_utf8("value");
        auto path = nsstring_from_utf8("values.enabled");
        auto inverse = objc_send_name<ObjcId>(cls("NSDictionary"), "dictionaryWithObject:forKey:",
            nsstring_from_utf8("NSNegateBoolean"), nsstring_from_utf8("NSValueTransformerName"));
        auto bind = [&](ObjcId key, ObjcId model, ObjcId options = nullptr) {
            objc_send_name<void>(box, "bind:toObject:withKeyPath:options:", key, model, path, options);
        };
        auto enabled = [&] { return objc_send_name<signed char>(box, "isEnabled"); };
        auto checked = [&] { return objc_send_name<std::intptr_t>(box, "state"); };
        bind(property, controller);
        CHECK(checked() == 1);
        bind(property, controller, inverse);
        CHECK(checked() == 0);
        objc_send_name<void>(box, "performClick:", ObjcId{});
        CHECK(checked() == 1);
        reload_user_defaults();
        CHECK(!objc_send_name<signed char>(ud, "boolForKey:", flag));
        objc_send_name<void>(ud, "setBool:forKey:", static_cast<signed char>(1), flag);
        CHECK(checked() == 0);
        auto second = nsstring_from_utf8("enabled2");
        bind(flag, controller);
        bind(second, controller, inverse);
        CHECK(!enabled());
        objc_send_name<void>(box, "performClick:", ObjcId{});
        CHECK(checked() == 0 && objc_send_name<signed char>(ud, "boolForKey:", flag));
        objc_send_name<void>(box, "unbind:", second);
        CHECK(enabled());
        bind(property, nullptr);
        CHECK(!enabled());
        objc_send_name<void>(box, "unbind:", property);
        CHECK(enabled());
        objc_send_name<void>(ud, "setBool:forKey:", static_cast<signed char>(0), flag);
        CHECK(!enabled() && checked() == 0);
        objc_send_name<void>(box, "unbind:", flag);
        CHECK(enabled());

        auto menu = objc_send_name<ObjcId>(cls("NSPopUpButton"), "new");
        objc_send_name<void>(menu, "addItemWithTitle:", nsstring_from_utf8("First"));
        objc_send_name<void>(menu, "addItemWithTitle:", nsstring_from_utf8("Other"));
        auto other = objc_send_name<ObjcId>(menu, "itemAtIndex:", std::intptr_t{1});
        CHECK(other);
        objc_send_name<void>(other, "setTag:", std::intptr_t{42});
        objc_send_name<void>(menu, "bind:toObject:withKeyPath:options:", nsstring_from_utf8("selectedTag"),
                             controller, nsstring_from_utf8("values.count"), ObjcId{});
        CHECK(objc_send_name<ObjcId>(menu, "selectedItem") == other);
        // A panel can release its controls without individually unbinding them.
        finn_objc_release(menu);
        objc_send_name<void>(ud, "setInteger:forKey:", std::intptr_t{0}, nsstring_from_utf8("count"));
    }

    // NSMutableData + writeToFile / dataWithContentsOfFile
    ObjcClass* mdata_cls = finn_objc_getClass("NSMutableData");
    ObjcId md = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(mdata_cls), "dataWithCapacity:", std::size_t{16});
    objc_send_name<void>(md, "appendBytes:length:", "Finn", std::size_t{4});
    objc_send_name<void>(md, "appendBytes:length:", "OS!", std::size_t{3});
    CHECK(objc_send_name<std::size_t>(md, "length") == 7);
    const fs::path bin_file = tmp.path("mut.bin");
    CHECK(objc_send_name<signed char>(md, "writeToFile:atomically:",
                                      nsstring_from_utf8(bin_file.string()),
                                      static_cast<signed char>(1)) == 1);
    ObjcClass* data_cls = finn_objc_getClass("NSData");
    ObjcId rd = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(data_cls),
                                       "dataWithContentsOfFile:",
                                       nsstring_from_utf8(bin_file.string()));
    CHECK(objc_send_name<std::size_t>(rd, "length") == 7);
    CHECK(std::memcmp(objc_send_name<const void*>(rd, "bytes"), "FinnOS!", 7) == 0);

    auto decode64 = [&](ObjcId input, const char* selector, std::uintptr_t options) {
        ObjcId data = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(data_cls), "alloc");
        return objc_send_name<ObjcId>(data, selector, input, options);
    };
    auto decode_text = [&](std::string_view text, std::uintptr_t options = 0) {
        return decode64(nsstring_from_utf8(text), "initWithBase64EncodedString:options:", options);
    };
    auto encode_text = [](ObjcId data, std::uintptr_t options = 0) {
        return nsstring_to_utf8(objc_send_name<ObjcId>(data, "base64EncodedStringWithOptions:", options));
    };
    CHECK(encode_text(md) == "Rmlubk9TIQ==");
    CHECK(decode_text("") != nullptr);
    CHECK(encode_text(decode_text("AAH+/w==")) == "AAH+/w==");
    CHECK(encode_text(decode_text("Rmlu\r\nbk9T!IQ==", 1)) == "Rmlubk9TIQ==");
    for (auto invalid : {"A", "AA", "Zg=", "A===", "====", "Zg==Zg==", "Zm9v\n", "Zg!="})
        CHECK(!decode_text(invalid));
    const std::string block(58, '\0');
    auto zeroes = nsdata_from_bytes(block.data(), block.size(), false);
    CHECK(encode_text(zeroes, 1) == std::string(64, 'A') + "\r\nAAAAAAAAAAAAAA==");
    CHECK(encode_text(zeroes, 2 | 32) == std::string(76, 'A') + "\nAA==");
    auto encoded = objc_send_name<ObjcId>(md, "base64EncodedDataWithOptions:", std::uintptr_t{0});
    auto decoded = decode64(encoded, "initWithBase64EncodedData:options:", 0);
    CHECK(objc_send_name<signed char>(decoded, "isEqualToData:", rd));

    // CoreFoundation CFArray, CFDictionary, CFData, CFNumber
    std::unordered_map<std::string, void*> cf_syms;
    register_foundation_symbols(&cf_syms);
    auto cf_arr_new = from_void_ptr<ObjcId(*)(void*, std::intptr_t, const void*)>(cf_syms["_CFArrayCreateMutable"]);
    auto cf_arr_add = from_void_ptr<void(*)(ObjcId, const void*)>(cf_syms["_CFArrayAppendValue"]);
    auto cf_arr_cnt = from_void_ptr<std::intptr_t(*)(ObjcId)>(cf_syms["_CFArrayGetCount"]);
    auto cf_dict_new = from_void_ptr<ObjcId(*)(void*, std::intptr_t, const void*, const void*)>(cf_syms["_CFDictionaryCreateMutable"]);
    auto cf_dict_set = from_void_ptr<void(*)(ObjcId, const void*, const void*)>(cf_syms["_CFDictionarySetValue"]);
    auto cf_dict_get = from_void_ptr<const void*(*)(ObjcId, const void*)>(cf_syms["_CFDictionaryGetValue"]);
    auto cf_num_new = from_void_ptr<ObjcId(*)(void*, std::intptr_t, const void*)>(cf_syms["_CFNumberCreate"]);
    auto cf_num_get = from_void_ptr<unsigned char(*)(ObjcId, std::intptr_t, void*)>(cf_syms["_CFNumberGetValue"]);
    auto cf_data_new = from_void_ptr<ObjcId(*)(void*, const std::uint8_t*, std::intptr_t)>(cf_syms["_CFDataCreate"]);
    auto cf_data_len = from_void_ptr<std::intptr_t(*)(ObjcId)>(cf_syms["_CFDataGetLength"]);
    auto cf_release = from_void_ptr<void(*)(ObjcId)>(cf_syms["_CFRelease"]);

    ObjcId cfa = cf_arr_new(nullptr, 0, nullptr);
    ObjcId item_s = nsstring_from_utf8("cf-val");
    cf_arr_add(cfa, item_s);
    CHECK(cf_arr_cnt(cfa) == 1);

    std::int64_t num_in = 12345;
    std::int64_t num_out = 0;
    ObjcId cfn = cf_num_new(nullptr, 4 /* kCFNumberSInt64Type */, &num_in);
    CHECK(cf_num_get(cfn, 4, &num_out) == 1 && num_out == 12345);

    ObjcId cfd = cf_dict_new(nullptr, 0, nullptr, nullptr);
    ObjcId cf_key = nsstring_from_utf8("k");
    cf_dict_set(cfd, cf_key, cfn);
    CHECK(cf_dict_get(cfd, cf_key) == cfn);

    const std::uint8_t raw_b[3] = {1, 2, 3};
    ObjcId cfdata = cf_data_new(nullptr, raw_b, 3);
    CHECK(cf_data_len(cfdata) == 3);
    cf_release(cfdata);
    cf_release(cfd);
    cf_release(cf_key);
    cf_release(cfn);
    cf_release(cfa);
    cf_release(item_s);

    // NSRunLoop
    ObjcClass* rl_cls = finn_objc_getClass("NSRunLoop");
    CHECK(objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(rl_cls), "mainRunLoop") != nullptr);
    CHECK(objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(rl_cls), "currentRunLoop") != nullptr);

    // NSProcessInfo
    ObjcClass* pi_cls = finn_objc_getClass("NSProcessInfo");
    ObjcId pi = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(pi_cls), "processInfo");
    auto version = objc_send_name<DarwinOSVersion>(pi, "operatingSystemVersion");
    CHECK(version.major == 14 && version.minor == 0 && version.patch == 0);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(pi, "operatingSystemVersionString"))
              .find(version.short_name()) != std::string::npos);
    for (const auto& [identifier, country] : std::vector<std::pair<std::string, std::string>>{
             {"tr_TR", "TR"}, {"zh-Hant-TW", "TW"}, {"es-419", "419"}, {"en", ""}}) {
        auto locale = objc_send_name<ObjcId>(finn_objc_alloc_object(finn_objc_getClass("NSLocale")),
                                              "initWithLocaleIdentifier:", nsstring_from_utf8(identifier));
        CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(locale, "countryCode")) == country);
        finn_objc_release(locale);
    }
    auto indexes = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSIndexSet")),
                                          "indexSetWithIndexesInRange:", DarwinRange{3, 3});
    CHECK(objc_send_name<signed char>(indexes, "containsIndexesInRange:", DarwinRange{4, 2}));
    CHECK(!objc_send_name<signed char>(indexes, "containsIndexesInRange:", DarwinRange{5, 2}));
    CHECK(!objc_send_name<signed char>(indexes, "containsIndexesInRange:", DarwinRange{3, 0}));
    CHECK(!objc_send_name<signed char>(indexes, "containsIndexesInRange:", DarwinRange{3, SIZE_MAX}));
    finn_objc_release(indexes);
    auto bundles = reinterpret_cast<ObjcId>(finn_objc_getClass("NSBundle"));
    CHECK(objc_send_name<ObjcId>(bundles, "bundleForClass:", pi_cls) ==
          objc_send_name<ObjcId>(bundles, "mainBundle"));
    const auto framework = tmp.root() / "Test.framework";
    fs::create_directories(framework / "Resources");
    std::ofstream(framework / "Resources" / "Info.plist")
        << "<plist><dict><key>CFBundleIdentifier</key><string>test.bundle</string></dict></plist>";
    auto* embedded = finn_objc_allocateClassPair(finn_objc_getClass("NSObject"), "EmbeddedTest");
    embedded->framework_path = framework.string();
    finn_objc_registerClassPair(embedded);
    auto bundle = objc_send_name<ObjcId>(bundles, "bundleForClass:", embedded);
    CHECK(bundle && bundle == objc_send_name<ObjcId>(bundles, "bundleForClass:", embedded));
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(bundle, "bundleIdentifier")) == "test.bundle");
    auto fmgr = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSFileManager")), "defaultManager");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(fmgr, "displayNameAtPath:",
          objc_send_name<ObjcId>(bundle, "bundlePath"))) == "Test.framework");
    {
        const auto dir = tmp.path("Samples #1");
        fs::create_directory(dir);
        const auto file = dir / "İstanbul ? 50%.aiff";
        std::ofstream(file) << "test";
        std::ofstream(dir / ".hidden") << "test";
        const auto directory = [&](const fs::path& path) {
            return objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(url_cls), "fileURLWithPath:isDirectory:",
                                           nsstring_from_utf8(path.string()), static_cast<signed char>(1));
        };
        const auto list = [&](ObjcId url, std::uintptr_t options, ObjcId* error) {
            return objc_send_name<ObjcId>(fmgr,
                "contentsOfDirectoryAtURL:includingPropertiesForKeys:options:error:",
                url, nullptr, options, error);
        };
        auto* dir_url = directory(dir);
        auto* entries = list(dir_url, 0, nullptr);
        CHECK(entries && objc_send_name<std::size_t>(entries, "count") == 2);
        entries = list(dir_url, 4, nullptr);
        CHECK(entries && objc_send_name<std::size_t>(entries, "count") == 1);
        auto* item = objc_send_name<ObjcId>(entries, "firstObject");
        auto* link = objc_send_name<ObjcId>(item, "absoluteString");
        CHECK(nsstring_to_utf8(link).ends_with("/Samples%20%231/%C4%B0stanbul%20%3F%2050%25.aiff"));
        auto* parsed = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(url_cls), "URLWithString:", link);
        CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(parsed, "path")) == file.string());
        ObjcId error = nullptr;
        CHECK(!list(directory(dir / "absent"), 0, &error));
        CHECK(error && objc_send_name<std::intptr_t>(error, "code") == 260);
        CHECK(!list(directory(file), 0, &error) && error);
        fs::remove(file);
        entries = list(dir_url, 4, nullptr);
        CHECK(entries && objc_send_name<std::size_t>(entries, "count") == 0);
    }
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(pi, "processName")) == "test_darwin");
    ObjcId pargs = objc_send_name<ObjcId>(pi, "arguments");
    CHECK(objc_send_name<std::size_t>(pargs, "count") == 2);
    ObjcId penv = objc_send_name<ObjcId>(pi, "environment");
    CHECK(objc_send_name<std::size_t>(penv, "count") > 0);

    // CoreGraphics CGBitmapContext + CGRect geometry + QuartzCore CALayer
    std::unordered_map<std::string, void*> cg_syms;
    register_coregraphics_symbols(&cg_syms);
    auto cs_create = from_void_ptr<void*(*)()>(cg_syms["_CGColorSpaceCreateDeviceRGB"]);
    auto cs_release = from_void_ptr<void(*)(void*)>(cg_syms["_CGColorSpaceRelease"]);
    auto ctx_create = from_void_ptr<void*(*)(void*, std::size_t, std::size_t, std::size_t,
                                             std::size_t, void*, std::uint32_t)>(
        cg_syms["_CGBitmapContextCreate"]);
    auto ctx_data = from_void_ptr<void*(*)(void*)>(cg_syms["_CGBitmapContextGetData"]);
    auto ctx_fill_rgb = from_void_ptr<void(*)(void*, double, double, double, double)>(
        cg_syms["_CGContextSetRGBFillColor"]);
    using Rect = drawing::Rect;
    auto ctx_fill_rect = from_void_ptr<void(*)(void*, Rect)>(cg_syms["_CGContextFillRect"]);
    auto ctx_release = from_void_ptr<void(*)(void*)>(cg_syms["_CGContextRelease"]);
    auto rect_empty = from_void_ptr<bool(*)(Rect)>(cg_syms["_CGRectIsEmpty"]);
    auto rect_eq = from_void_ptr<bool(*)(Rect, Rect)>(cg_syms["_CGRectEqualToRect"]);
    auto rect_inter = from_void_ptr<Rect(*)(Rect, Rect)>(cg_syms["_CGRectIntersection"]);
    auto rect_union = from_void_ptr<Rect(*)(Rect, Rect)>(cg_syms["_CGRectUnion"]);

    CHECK(rect_empty({{0, 0}, {0, 10}}));
    CHECK(!rect_empty({{0, 0}, {10, 10}}));
    CHECK(rect_eq(rect_inter({{0, 0}, {10, 10}}, {{5, 5}, {10, 10}}), {{5, 5}, {5, 5}}));
    CHECK(rect_eq(rect_union({{0, 0}, {10, 10}}, {{5, 5}, {10, 10}}), {{0, 0}, {15, 15}}));

    void* cs = cs_create();
    void* ctx = ctx_create(nullptr, 4, 4, 8, 16, cs, 1u);
    CHECK(ctx != nullptr);
    ctx_fill_rgb(ctx, 1.0, 0.5, 0.0, 1.0);
    ctx_fill_rect(ctx, {{0.0, 0.0}, {4.0, 4.0}});
    const auto* px = static_cast<const std::uint8_t*>(ctx_data(ctx));
    CHECK(px[0] == 255 && px[1] == 128 && px[2] == 0 && px[3] == 255);
    ctx_release(ctx);
    cs_release(cs);

    auto cg_color_create = from_void_ptr<void*(*)(double, double, double, double)>(cg_syms["_CGColorCreateSRGB"]);
    auto cg_color_release = from_void_ptr<void(*)(void*)>(cg_syms["_CGColorRelease"]);
    void* bg = cg_color_create(0.2, 0.4, 0.8, 1.0);
    ObjcClass* layer_cls = finn_objc_getClass("CALayer");
    ObjcId layer = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(layer_cls), "layer");
    objc_send_name<void>(layer, "setCornerRadius:", 12.5);
    objc_send_name<void>(layer, "setBackgroundColor:", bg);
    CHECK(std::fabs(objc_send_name<double>(layer, "cornerRadius") - 12.5) < 1e-6);
    CHECK(objc_send_name<void*>(layer, "backgroundColor") == bg);
    cg_color_release(bg);

    // Swift runtime core ABI
    std::unordered_map<std::string, void*> sw_syms;
    register_swift_runtime_symbols(&sw_syms);
    auto sw_alloc = from_void_ptr<SwiftHeapObject*(*)(void*, std::size_t, std::size_t)>(sw_syms["_swift_allocObject"]);
    auto sw_retain = from_void_ptr<SwiftHeapObject*(*)(SwiftHeapObject*)>(sw_syms["_swift_retain"]);
    auto sw_release = from_void_ptr<void(*)(SwiftHeapObject*)>(sw_syms["_swift_release"]);
    auto sw_uniq = from_void_ptr<bool(*)(SwiftHeapObject*)>(sw_syms["_swift_isUniquelyReferenced_nonNull_native"]);
    auto sw_once = from_void_ptr<void(*)(std::intptr_t*, void(*)(void*), void*)>(sw_syms["_swift_once"]);

    const std::size_t base_live = swift_live_object_count();
    int dummy_meta = 0;
    auto* sobj = sw_alloc(&dummy_meta, 32, 7);
    CHECK(sobj != nullptr);
    CHECK(swift_live_object_count() == base_live + 1);
    CHECK(sw_uniq(sobj));
    sw_retain(sobj);
    CHECK(!sw_uniq(sobj));
    sw_release(sobj);
    CHECK(sw_uniq(sobj));
    sw_release(sobj);
    CHECK(swift_live_object_count() == base_live);

    std::intptr_t once_pred = 0;
    int once_calls = 0;
    auto once_fn = [](void* p) { (*static_cast<int*>(p))++; };
    sw_once(&once_pred, once_fn, &once_calls);
    sw_once(&once_pred, once_fn, &once_calls);
    CHECK(once_calls == 1);

    // AppKit NSMenu / NSTextView / NSSlider / NSButton / NSPasteboard
    ObjcClass* menu_cls = finn_objc_getClass("NSMenu");
    ObjcId menu = objc_send_name<ObjcId>(
        objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(menu_cls), "alloc"),
        "initWithTitle:", nsstring_from_utf8("File"));
    ObjcId item = objc_send_name<ObjcId>(
        menu, "addItemWithTitle:action:keyEquivalent:",
        nsstring_from_utf8("Quit"), finn_sel_registerName("terminate:"), nsstring_from_utf8("q"));
    CHECK(item != nullptr);
    CHECK(objc_send_name<std::intptr_t>(menu, "numberOfItems") == 1);

    ObjcId label = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSTextField")),
                                         "labelWithString:", nsstring_from_utf8("Initial"));
    CHECK(!objc_send_name<signed char>(label, "isEditable"));
    // Mach-O class_t and class_ro_t with an 8-byte opaque superclass and
    // one pointer-sized guest ivar. A class method can receive the raw class.
    static std::uintptr_t field_ro[9] = {
        std::uintptr_t{8} << 32, 16, 0, reinterpret_cast<std::uintptr_t>("TestGuestField")
    };
    auto* base_field = finn_objc_getClass("NSTextField");
    static std::uintptr_t raw_class[5] = {
        0, reinterpret_cast<std::uintptr_t>(base_field), 0, 0, reinterpret_cast<std::uintptr_t>(field_ro)
    };
    auto raw = reinterpret_cast<std::uintptr_t>(raw_class);
    ObjcImageSections image;
    image.classlist = {reinterpret_cast<std::uint8_t*>(&raw), sizeof(raw)};
    realize_objc_sections(image, {});
    auto* field_type = finn_objc_getClass("TestGuestField");
    CHECK(field_type && field_type->instance_size == base_field->instance_size + 8);
    auto field = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(field_type),
                                         "textFieldWithString:", nsstring_from_utf8(""));
    auto tagged = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(raw_class),
                                          "labelWithString:", nsstring_from_utf8("Link"));
    CHECK(finn_object_getClass(field) == field_type && finn_object_getClass(tagged) == field_type);
    CHECK(objc_send_name<signed char>(field, "isEditable"));
    auto hint = nsstring_from_utf8("Date format");
    objc_send_name<void>(field, "setPlaceholderString:", hint);
    objc_send_name<void>(field, "setRefusesFirstResponder:", static_cast<signed char>(1));
    CHECK(objc_send_name<signed char>(field, "refusesFirstResponder"));
    CHECK(objc_send_name<ObjcId>(field, "placeholderString") == hint);
    auto hints = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSDictionary")),
        "dictionaryWithObject:forKey:", hint, nsstring_from_utf8("NSNoSelectionPlaceholder"));
    objc_send_name<void>(field, "bind:toObject:withKeyPath:options:", nsstring_from_utf8("value"), ud,
                         nsstring_from_utf8("missing"), hints);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(field, "stringValue")).empty());
    objc_send_name<void>(field, "setDelegate:", tagged);
    CHECK(objc_send_name<ObjcId>(field, "delegate") == tagged);
    finn_objc_release(tagged);
    CHECK(!objc_send_name<ObjcId>(field, "delegate"));
    finn_objc_release(field);
    finn_objc_release(hint);
    objc_send_name<void>(label, "setIntValue:", -37);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(label, "stringValue")) == "-37");
    objc_send_name<void>(label, "setIntegerValue:", std::intptr_t{4294967297});
    CHECK(objc_send_name<std::intptr_t>(label, "integerValue") == 4294967297);
#if defined(__x86_64__)
    CHECK(layout::nib_alignment(1) == 2 && layout::nib_alignment(2) == 1);
#else
    CHECK(layout::nib_alignment(1) == 1 && layout::nib_alignment(2) == 2);
#endif
    for (std::int64_t n : {0, 1, 2, 3, 4}) {
        const auto alignment = layout::nib_alignment(n);
        objc_send_name<void>(label, "setAlignment:", alignment);
        CHECK(objc_send_name<std::int64_t>(label, "alignment") == alignment);
    }
    ObjcId shade = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSColor")),
                                         "secondaryLabelColor");
    objc_send_name<void>(label, "setTextColor:", shade);
    CHECK(shade && objc_send_name<ObjcId>(label, "textColor") == shade);
    auto* control = reinterpret_cast<ObjcId>(finn_objc_getClass("NSButton"));
    ObjcId fresh = objc_send_name<ObjcId>(control, "new");
    CHECK(objc_send_name<signed char>(fresh, "isEnabled"));
    CHECK(objc_send_name<signed char>(fresh, "translatesAutoresizingMaskIntoConstraints"));
    finn_objc_release(fresh);
    auto viewClass = reinterpret_cast<ObjcId>(finn_objc_getClass("NSView"));
    ObjcId container = objc_send_name<ObjcId>(objc_send_name<ObjcId>(viewClass, "alloc"),
                                               "initWithFrame:", Rect{{0, 0}, {130, 80}});
    ObjcId child = objc_send_name<ObjcId>(viewClass, "new");
    objc_send_name<void>(container, "addSubview:", child);
    auto datefield = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSDatePicker")), "new");
    auto date_cls_id = reinterpret_cast<ObjcId>(finn_objc_getClass("NSDate"));
    auto day = objc_send_name<ObjcId>(date_cls_id, "dateWithTimeIntervalSince1970:", 1835443200.25);
    objc_send_name<void>(datefield, "setDateValue:", day);
    objc_send_name<void>(datefield, "setDatePickerStyle:", std::uintptr_t{2});
    objc_send_name<void>(datefield, "setDatePickerElements:", std::uintptr_t{0xe0});
    finn_objc_release(day);
    CHECK(objc_send_name<std::uintptr_t>(datefield, "datePickerStyle") == 2);
    CHECK(objc_send_name<std::uintptr_t>(datefield, "datePickerElements") == 0xe0);
    CHECK(objc_send_name<double>(objc_send_name<ObjcId>(datefield, "dateValue"),
                                  "timeIntervalSince1970") == 1835443200.25);
    auto panel = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSPopover")), "new");
    auto panel_controller = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSViewController")), "new");
    objc_send_name<void>(panel, "setContentViewController:", panel_controller);
    finn_objc_release(panel_controller);
    objc_send_name<void>(panel, "setBehavior:", std::intptr_t{1});
    CHECK(objc_send_name<std::intptr_t>(panel, "behavior") == 1);
    CHECK(!objc_send_name<signed char>(panel, "isShown"));
    CHECK(objc_send_name<ObjcId>(panel, "contentViewController") == panel_controller);
    auto panel_root = objc_send_name<ObjcId>(panel_controller, "view");
    auto background = objc_send_name<ObjcId>(viewClass, "new");
    objc_send_name<void>(panel_root, "addSubview:", datefield);
    auto place = [&](std::intptr_t order, ObjcId relative) {
        objc_send_name<void>(panel_root, "addSubview:positioned:relativeTo:", background, order, relative);
        return objc_send_name<ObjcId>(panel_root, "subviews");
    };
    auto children = place(-1, nullptr);
    CHECK(objc_send_name<ObjcId>(children, "firstObject") == background);
    finn_objc_release(children);
    children = place(1, datefield);
    CHECK(objc_send_name<std::size_t>(children, "count") == 2);
    CHECK(objc_send_name<ObjcId>(children, "lastObject") == background);
    finn_objc_release(children);
    finn_objc_release(datefield);
    finn_objc_release(background);
    objc_send_name<void>(panel, "close");
    finn_objc_release(panel);
    objc_send_name<void>(child, "setTranslatesAutoresizingMaskIntoConstraints:", static_cast<signed char>(0));
    objc_send_name<void>(container, "setAdditionalSafeAreaInsets:", layout::Insets{8, 6, 2, 5});
    ObjcId guide = objc_send_name<ObjcId>(container, "safeAreaLayoutGuide");
    auto safeFrame = objc_send_name<Rect>(guide, "layoutFrame");
    CHECK(safeFrame.origin.x == 6 && safeFrame.origin.y == 2 && safeFrame.size.width == 119 && safeFrame.size.height == 70);
    ObjcId topEdge = objc_send_name<ObjcId>(objc_send_name<ObjcId>(child, "topAnchor"),
        "constraintEqualToAnchor:constant:", objc_send_name<ObjcId>(guide, "topAnchor"), 2.0);
    CHECK(objc_send_name<std::int64_t>(topEdge, "firstAttribute") == 3);
    objc_send_name<void>(topEdge, "setActive:", static_cast<signed char>(1));
    objc_send_name<void>(container, "addConstraint:", topEdge);
    CHECK(objc_send_name<std::size_t>(objc_send_name<ObjcId>(container, "constraints"), "count") == 1);
    ObjcId sizeRule = objc_send_name<ObjcId>(objc_send_name<ObjcId>(child, "heightAnchor"),
                                            "constraintEqualToConstant:", 20.0);
    objc_send_name<void>(sizeRule, "setActive:", static_cast<signed char>(1));
    objc_send_name<void>(container, "layoutSubtreeIfNeeded");
    auto placed = objc_send_name<Rect>(child, "frame");
    CHECK(placed.origin.y == 50 && placed.size.height == 20);
    objc_send_name<void>(sizeRule, "setConstant:", 30.0);
    objc_send_name<void>(child, "layoutSubtreeIfNeeded");
    placed = objc_send_name<Rect>(child, "frame");
    CHECK(placed.origin.y == 40 && placed.size.height == 30);
    objc_send_name<void>(topEdge, "setActive:", static_cast<signed char>(0));
    CHECK(!objc_send_name<signed char>(topEdge, "isActive"));
    CHECK(!objc_send_name<std::size_t>(objc_send_name<ObjcId>(container, "constraints"), "count"));
    finn_objc_release(container);
    CHECK(!objc_send_name<ObjcId>(child, "superview"));
    finn_objc_release(child);

    objc_send_name<void>(label, "setObjectValue:", nsstring_from_utf8("Ready"));
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(label, "stringValue")) == "Ready");
    finn_objc_release(label);

    ObjcClass* tv_cls = finn_objc_getClass("NSTextView");
    ObjcId tv = objc_send_name<ObjcId>(
        objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(tv_cls), "alloc"),
        "initWithFrame:", Rect{{0, 0}, {200, 100}});
    objc_send_name<void>(tv, "setString:", nsstring_from_utf8("Hello TextView"));
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(tv, "string")) == "Hello TextView");

    auto field_id = nsstring_from_utf8("editedText");
    objc_send_name<void>(tv, "setIdentifier:", field_id);
    finn_objc_release(field_id);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(tv, "identifier")) == "editedText");
    auto listener = finn_objc_alloc_object(finn_objc_getClass("NSObject"));
    objc_send_name<void>(tv, "setDelegate:", listener);
    CHECK(objc_send_name<ObjcId>(tv, "delegate") == listener);
    finn_objc_release(listener);
    CHECK(!objc_send_name<ObjcId>(tv, "delegate"));

    ObjcClass* sl_cls = finn_objc_getClass("NSSlider");
    ObjcId sl = objc_send_name<ObjcId>(
        objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(sl_cls), "alloc"),
        "initWithFrame:", Rect{{0, 0}, {120, 20}});
    objc_send_name<void>(sl, "setMinValue:", 0.0);
    objc_send_name<void>(sl, "setMaxValue:", 50.0);
    objc_send_name<void>(sl, "setDoubleValue:", 25.0);
    CHECK(std::fabs(objc_send_name<double>(sl, "doubleValue") - 25.0) < 1e-6);

    ObjcClass* pb_cls = finn_objc_getClass("NSPasteboard");
    ObjcId pb = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(pb_cls), "generalPasteboard");
    objc_send_name<std::intptr_t>(pb, "clearContents");
    objc_send_name<signed char>(pb, "setString:forType:",
                                nsstring_from_utf8("ClipboardVal"),
                                nsstring_from_utf8("public.utf8-plain-text"));
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(
              pb, "stringForType:", nsstring_from_utf8("public.utf8-plain-text"))) == "ClipboardVal");

    finn_objc_autoreleasePoolPop(pool);
    if (!saved_home.empty()) ::setenv("HOME", saved_home.c_str(), 1);
    reload_user_defaults();
    return true;
}

template <typename Fn>
ObjcImp test_to_imp(Fn fn) {
    ObjcImp out = nullptr;
    static_assert(sizeof(out) == sizeof(fn));
    std::memcpy(&out, &fn, sizeof(out));
    return out;
}

bool test_runtime_class_and_archive_support() {
    using namespace finn::darwin;
    init_foundation();
    std::unordered_map<std::string, void*> syms;
    register_objc_symbols(&syms);
    auto get_method = from_void_ptr<ObjcImp* (*)(ObjcClass*, ObjcSel)>(syms.at("_class_getInstanceMethod"));
    auto exchange = from_void_ptr<void (*)(ObjcImp*, ObjcImp*)>(syms.at("_method_exchangeImplementations"));
    auto* base = finn_objc_allocateClassPair(finn_objc_getClass("NSObject"), "FinnMethods");
    auto* child = finn_objc_allocateClassPair(base, "FinnMethodsChild");
    finn_objc_registerClassPair(base);
    finn_objc_registerClassPair(child);
    auto a = finn_sel_registerName("first");
    auto b = finn_sel_registerName("second");
    CHECK(finn_class_addMethod(base, a, test_to_imp(+[](ObjcId, ObjcSel) { return 11; })));
    CHECK(finn_class_addMethod(child, b, test_to_imp(+[](ObjcId, ObjcSel) { return 22; })));
    auto* first = get_method(child, a);
    auto* second = get_method(child, b);
    CHECK(first && second && first == get_method(base, a) && !get_method(base, b));
    CHECK(objc_send_name<ObjcClass*>(reinterpret_cast<ObjcId>(child), "class") == child);
    ObjcId receiver = finn_objc_alloc_object(child);
    auto query = from_void_ptr<ObjcClass* (*)(ObjcId)>(syms.at("_objc_opt_class"));
    CHECK(query(receiver) == child && !query(nullptr));
    CHECK(query(reinterpret_cast<ObjcId>(child)) == child);
    CHECK(finn_object_getClass(reinterpret_cast<ObjcId>(child)) == child->isa);
    CHECK(finn_objc_isKindOfClass(receiver, query(reinterpret_cast<ObjcId>(base))));
    exchange(first, second);
    CHECK(objc_send<int>(receiver, a) == 22 && objc_send<int>(receiver, b) == 11);
    exchange(second, nullptr);
    exchange(first, second);
    CHECK(objc_send<int>(receiver, a) == 11);
    finn_objc_release(receiver);

    // NSKeyedArchiver requiringSecureCoding archives of NSString, NSNumber
    // and NSData. A scalar integer must never be treated as a UID.
    auto* pool = finn_objc_autoreleasePoolPush();
    ObjcId decoder = reinterpret_cast<ObjcId>(finn_objc_getClass("NSKeyedUnarchiver"));
    CHECK(decoder);
    ObjcId error = nullptr;
    auto decode = [&](const char* name, const std::string& archive) {
        auto bytes = decode_base64(archive);
        auto data = nsdata_from_bytes(bytes.data(), bytes.size());
        error = nullptr;
        auto result = objc_send_name<ObjcId>(decoder, "unarchivedObjectOfClass:fromData:error:",
                                             finn_objc_getClass(name), data, &error);
        finn_objc_release(data);
        return result;
    };
    const std::string text =
        "YnBsaXN0MDDUAQIDBAUGBwpYJHZlcnNpb25ZJGFyY2hpdmVyVCR0b3BYJG9iamVjdHMSAAGGoF8QD05TS2V5"
        "ZWRBcmNoaXZlctEICVRyb290gAGiCwxVJG51bGxvEBIARgBpAG4AbgBPAFMAIAEwAHMAdABhAG4AYgB1AGwA"
        "INg93dMIERokKTI3SUxRU1ZcAAAAAAAAAQEAAAAAAAAADQAAAAAAAAAAAAAAAAAAAIM=";
    const std::string number =
        "YnBsaXN0MDDUAQIDBAUGBwpYJHZlcnNpb25ZJGFyY2hpdmVyVCR0b3BYJG9iamVjdHMSAAGGoF8QD05TS2V5"
        "ZWRBcmNoaXZlctEICVRyb290gAGiCwxVJG51bGwQKggRGiQpMjdJTFFTVlwAAAAAAAABAQAAAAAAAAANAAAA"
        "AAAAAAAAAAAAAAAAXg==";
    const std::string blob =
        "YnBsaXN0MDDUAQIDBAUGBwpYJHZlcnNpb25ZJGFyY2hpdmVyVCR0b3BYJG9iamVjdHMSAAGGoF8QD05TS2V5"
        "ZWRBcmNoaXZlctEICVRyb290gAGiCwxVJG51bGxDAGH/CBEaJCkyN0lMUVNWXAAAAAAAAAEBAAAAAAAAAA0A"
        "AAAAAAAAAAAAAAAAAABg";
    CHECK(nsstring_to_utf8(decode("NSString", text)) == "FinnOS İstanbul 🗓" && !error);
    CHECK(objc_send_name<int>(decode("NSNumber", number), "intValue") == 42 && !error);
    auto data = decode("NSData", blob);
    CHECK(data && !error && objc_send_name<std::size_t>(data, "length") == 3);
    CHECK(std::memcmp(objc_send_name<const void*>(data, "bytes"), "\0a\xff", 3) == 0);
    CHECK(!decode("NSNumber", text) && error);
    CHECK(!decode("NSString", "YmFk") && error);
    auto* secure = finn_objc_allocateClassPair(finn_objc_getClass("NSObject"), "FinnCoded");
    finn_objc_registerClassPair(secure);
    CHECK(finn_class_addClassMethod(secure, finn_sel_registerName("supportsSecureCoding"),
                                    test_to_imp(+[](ObjcId, ObjcSel) -> signed char { return 1; })));
    CHECK(finn_class_addMethod(secure, finn_sel_registerName("initWithCoder:"),
        test_to_imp(+[](ObjcId self, ObjcSel, ObjcId coder) -> ObjcId {
            auto key = finn_objc_autorelease(nsstring_from_utf8("value"));
            return objc_send_name<std::intptr_t>(coder, "decodeIntegerForKey:", key) == 42 ? self : nullptr;
        })));
    CHECK(decode("FinnCoded",
        "YnBsaXN0MDDUAQIDBAUGExZZJGFyY2hpdmVyWCRvYmplY3RzVCR0b3BYJHZlcnNpb25fEA9OU0tleWVkQXJj"
        "aGl2ZXKjBwgNVSRudWxs0gkKCwxWJGNsYXNzVXZhbHVlgAIQKtIODxARWCRjbGFzc2VzWiRjbGFzc25hbWWi"
        "ERJZRmlubkNvZGVkWE5TT2JqZWN00RQVVHJvb3SAARIAAYagCBEbJCkyREhOU1pgYmRpcn2AipOWm50AAAAA"
        "AAABAQAAAAAAAAAXAAAAAAAAAAAAAAAAAAAAog==") && !error);
    CHECK(!decode("FinnCoded",
        "YnBsaXN0MDDUAQIDBAUGExZZJGFyY2hpdmVyWCRvYmplY3RzVCR0b3BYJHZlcnNpb25fEA9OU0tleWVkQXJj"
        "aGl2ZXKjBwgNVSRudWxs0gkKCwxWJGNsYXNzVXZhbHVlgAIQKtIODxARWCRjbGFzc2VzWiRjbGFzc25hbWWi"
        "ERJZRmlubkNvZGVkWE5TT2JqZWN00RQVVHJvb3QQARIAAYagCBEbJCkyREhOU1pgYmRpcn2AipOWm50AAAAA"
        "AAABAQAAAAAAAAAXAAAAAAAAAAAAAAAAAAAAog==") && error);
    finn_objc_autoreleasePoolPop(pool);
    return true;
}

bool test_custom_view_geometry() {
    using namespace finn::darwin;
    struct Point { double x, y; };
    struct Rect { double x, y, w, h; };
    auto* pool = finn_objc_autoreleasePoolPush();
    auto* view = finn_objc_getClass("NSView");
    auto* flipped = finn_objc_allocateClassPair(view, "TestFlippedView");
    CHECK(finn_class_addMethod(flipped, finn_sel_registerName("isFlipped"),
                               test_to_imp(+[](ObjcId, ObjcSel) -> signed char { return 1; })));
    finn_objc_registerClassPair(flipped);
    auto make_view = [](ObjcClass* cls, Rect r) {
        return objc_send_name<ObjcId>(finn_objc_alloc_object(cls), "initWithFrame:", r);
    };
    auto parent = make_view(view, {10, 20, 100, 80});
    auto child = make_view(flipped, {5, 7, 50, 40});
#if defined(__x86_64__)
    // Check both exported entry points, including the hidden result pointer
    // and a superclass receiver that must be unwrapped before invocation.
    std::unordered_map<std::string, void*> symbols;
    register_objc_symbols(&symbols);
    auto send = from_void_ptr<Rect (*)(ObjcId, ObjcSel)>(symbols.at("_objc_msgSend_stret"));
    auto send_super = from_void_ptr<Rect (*)(ObjcSuper*, ObjcSel)>(
        symbols.at("_objc_msgSendSuper2_stret"));
    ObjcSuper info{child, flipped};
    const auto frame = finn_sel_registerName("frame");
    const auto first = send(parent, frame), second = send_super(&info, frame);
    CHECK(first.x == 10 && first.y == 20 && first.w == 100 && first.h == 80);
    CHECK(second.x == 5 && second.y == 7 && second.w == 50 && second.h == 40);
#endif
    objc_send_name<void>(parent, "addSubview:", child);
    const Point point{4, 7};
    const auto window = objc_send_name<Point>(child, "convertPoint:toView:", point, ObjcId{});
    CHECK(window.x == 19 && window.y == 60);
    const auto local = objc_send_name<Point>(child, "convertPoint:fromView:", window, ObjcId{});
    CHECK(local.x == point.x && local.y == point.y);
    const auto area = objc_send_name<Rect>(parent, "convertRect:fromView:", Rect{4, 7, 10, 8}, child);
    CHECK(area.x == 9 && area.y == 32 && area.w == 10 && area.h == 8);
    const auto inverse = objc_send_name<Rect>(parent, "convertRect:toView:", area, child);
    CHECK(inverse.x == 4 && inverse.y == 7 && inverse.w == 10 && inverse.h == 8);
    finn_objc_release(child);
    finn_objc_release(parent);

    if (!finn_objc_getClass("NSEvent")) register_carbon_classes();
    auto event = make_mouse_event(window.x, window.y, 2, 1, 1u << 17);
    CHECK(event);
    const auto position = objc_send_name<Point>(event, "locationInWindow");
    CHECK(position.x == window.x && position.y == window.y);
    CHECK(objc_send_name<std::int64_t>(event, "clickCount") == 2);
    CHECK(objc_send_name<std::uint64_t>(event, "modifierFlags") == (1u << 17));
    CHECK(objc_send_name<std::uint64_t>(event, "type") == 1);
    finn_objc_release(event);

    auto cls = reinterpret_cast<ObjcId>(finn_objc_getClass("NSBezierPath"));
    auto path = objc_send_name<ObjcId>(cls, "bezierPath");
    CHECK(path && objc_send_name<double>(path, "lineWidth") == 1);
    objc_send_name<void>(path, "setLineWidth:", 1.5);
    objc_send_name<void>(path, "setLineWidth:", -1.);
    CHECK(objc_send_name<double>(path, "lineWidth") == 1.5);
    objc_send_name<void>(path, "moveToPoint:", Point{0, 5});
    objc_send_name<void>(path, "appendBezierPathWithArcFromPoint:toPoint:radius:",
                         Point{0, 0}, Point{30, 0}, 3.);
    const auto tangent = objc_send_name<Point>(path, "currentPoint");
    CHECK(std::abs(tangent.x - 3) < 1e-9 && std::abs(tangent.y) < 1e-9);
    objc_send_name<void>(path, "lineToPoint:", Point{10, 0});
    objc_send_name<void>(path, "appendBezierPathWithArcFromPoint:toPoint:radius:",
                         Point{12, 0}, Point{12, -3}, 2.);
    objc_send_name<void>(path, "closePath");
    const auto start = objc_send_name<Point>(path, "currentPoint");
    CHECK(start.x == 0 && start.y == 5);
    const auto bounds = objc_send_name<Rect>(path, "bounds");
    CHECK(bounds.x == 0 && std::abs(bounds.y + 2) < 1e-9);
    CHECK(bounds.w == 12 && std::abs(bounds.h - 7) < 1e-9);
    objc_send_name<void>(path, "appendBezierPathWithRoundedRect:xRadius:yRadius:",
                         Rect{-2, -5, 12, 18}, 3., 3.);
    const auto expanded = objc_send_name<Rect>(path, "bounds");
    CHECK(expanded.x == -2 && expanded.y == -5 && expanded.w == 14 && expanded.h == 18);
    finn_objc_autoreleasePoolPop(pool);
    return true;
}

int g_notification_count = 0;
ObjcId g_last_notification = nullptr;
void test_notification_observer(ObjcId, ObjcSel, ObjcId notification) {
    ++g_notification_count;
    // Posted notifications are autoreleased; an observer that keeps one must
    // own it. Holding the raw pointer alone dangles after a pool drains.
    finn_objc_release(g_last_notification);
    g_last_notification = finn_objc_retain(notification);
}

bool test_ns_attributed_string() {
    using namespace finn::darwin;
    init_foundation();
    void* pool = finn_objc_autoreleasePoolPush();

    ObjcClass* cls = finn_objc_getClass("NSAttributedString");
    ObjcClass* mcls = finn_objc_getClass("NSMutableAttributedString");
    CHECK(cls != nullptr && mcls != nullptr);

    ObjcId keys[1] = {nsstring_from_utf8("NSColor")};
    ObjcId vals[1] = {nsstring_from_utf8("red")};
    ObjcId attrs = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSDictionary")),
                                          "dictionaryWithObjects:forKeys:count:", vals, keys,
                                          std::size_t{1});
    CHECK(attrs != nullptr && objc_send_name<std::size_t>(attrs, "count") == 1);

    ObjcId a = objc_send_name<ObjcId>(objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(cls), "alloc"),
                                      "initWithString:attributes:", nsstring_from_utf8("Hello"),
                                      attrs);
    CHECK(a != nullptr);
    CHECK(objc_send_name<std::size_t>(a, "length") == 5);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(a, "string")) == "Hello");

    DarwinRange effective{};
    ObjcId got = objc_send_name<ObjcId>(a, "attributesAtIndex:effectiveRange:", std::size_t{2},
                                        &effective);
    CHECK(got != nullptr && objc_send_name<std::size_t>(got, "count") == 1);
    CHECK(effective.location == 0 && effective.length == 5);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(got, "objectForKey:", keys[0])) == "red");

    ObjcId sub = objc_send_name<ObjcId>(a, "attributedSubstringFromRange:",
                                        DarwinRange{1, 3});
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(sub, "string")) == "ell");
    ObjcId sub_attrs = objc_send_name<ObjcId>(sub, "attributesAtIndex:effectiveRange:",
                                              std::size_t{0}, &effective);
    CHECK(objc_send_name<std::size_t>(sub_attrs, "count") == 1);

    ObjcId a2 = objc_send_name<ObjcId>(objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(cls), "alloc"),
                                       "initWithString:attributes:", nsstring_from_utf8("Hello"),
                                       attrs);
    CHECK(objc_send_name<signed char>(a, "isEqualToAttributedString:", a2) == 1);
    ObjcId plain = objc_send_name<ObjcId>(objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(cls), "alloc"),
                                          "initWithString:", nsstring_from_utf8("Hello"));
    CHECK(objc_send_name<signed char>(a, "isEqualToAttributedString:", plain) == 0);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(a, "description")) == "Hello");

    ObjcId m = objc_send_name<ObjcId>(objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(mcls), "alloc"),
                                      "initWithString:", nsstring_from_utf8("abcdef"));
    CHECK(objc_send_name<std::size_t>(m, "length") == 6);
    objc_send_name<void>(m, "addAttribute:value:range:", nsstring_from_utf8("NSUnderline"),
                         nsstring_from_utf8("single"), DarwinRange{1, 2});
    ObjcId at1 = objc_send_name<ObjcId>(m, "attributesAtIndex:effectiveRange:", std::size_t{1},
                                        &effective);
    CHECK(effective.location == 1 && effective.length == 2);
    CHECK(objc_send_name<std::size_t>(at1, "count") == 1);
    ObjcId at0 = objc_send_name<ObjcId>(m, "attributesAtIndex:effectiveRange:", std::size_t{0},
                                        &effective);
    CHECK(objc_send_name<std::size_t>(at0, "count") == 0);

    objc_send_name<void>(m, "removeAttribute:range:", nsstring_from_utf8("NSUnderline"),
                         DarwinRange{1, 2});
    at1 = objc_send_name<ObjcId>(m, "attributesAtIndex:effectiveRange:", std::size_t{1},
                                 &effective);
    CHECK(objc_send_name<std::size_t>(at1, "count") == 0);

    objc_send_name<void>(m, "setAttributes:range:", attrs, DarwinRange{0, 2});
    ObjcId at_02 = objc_send_name<ObjcId>(m, "attributesAtIndex:effectiveRange:", std::size_t{0},
                                          &effective);
    CHECK(objc_send_name<std::size_t>(at_02, "count") == 1 && effective.length == 2);

    objc_send_name<void>(m, "replaceCharactersInRange:withString:", DarwinRange{0, 1},
                         nsstring_from_utf8("ZZ"));
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(m, "string")) == "ZZbcdef");
    CHECK(objc_send_name<std::size_t>(m, "length") == 7);

    objc_send_name<void>(m, "appendAttributedString:", a);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(m, "string")) == "ZZbcdefHello");

    ObjcId unicode = objc_send_name<ObjcId>(
        objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(mcls), "alloc"),
        "initWithString:", nsstring_from_utf8("İ🐈ş"));
    CHECK(objc_send_name<std::size_t>(unicode, "length") == 4);
    objc_send_name<void>(unicode, "setAttributes:range:", attrs, DarwinRange{1, 2});
    objc_send_name<ObjcId>(unicode, "attributesAtIndex:effectiveRange:", std::size_t{2}, &effective);
    CHECK(effective.location == 1 && effective.length == 2);
    ObjcId cat = objc_send_name<ObjcId>(unicode, "attributedSubstringFromRange:", effective);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(cat, "string")) == "🐈");
    objc_send_name<void>(unicode, "replaceCharactersInRange:withString:", effective, nsstring_from_utf8("ü"));
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(unicode, "string")) == "İüş");
    CHECK(objc_send_name<std::size_t>(unicode, "length") == 3);

    finn_objc_autoreleasePoolPop(pool);
    return true;
}

bool test_ns_date_formatter_and_calendar() {
    using namespace finn::darwin;
    struct TestZone {
        const bool had_zone = std::getenv("TZ") != nullptr;
        const std::string saved = had_zone ? std::getenv("TZ") : "";
        void set(const char* name) {
            ::setenv("TZ", name, 1);
            ::tzset();
        }
        ~TestZone() {
            if (had_zone) ::setenv("TZ", saved.c_str(), 1);
            else ::unsetenv("TZ");
            ::tzset();
        }
    } zone;
    zone.set("UTC");
    init_foundation();
    void* pool = finn_objc_autoreleasePoolPush();

    ObjcId fmt = objc_send_name<ObjcId>(objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSDateFormatter")), "alloc"), "init");
    CHECK(fmt != nullptr);
    auto locale = [](const char* name) {
        return objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSLocale")),
            "localeWithLocaleIdentifier:", nsstring_from_utf8(name));
    };
    auto us = locale("en_US@calendar=gregorian");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(us, "languageCode")) == "en");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(us, "countryCode")) == "US");
#ifdef FINN_DARWIN_ICU
    objc_send_name<void>(fmt, "setLocale:", us);
    CHECK(objc_send_name<ObjcId>(fmt, "locale") == us);
#endif
    auto months = objc_send_name<ObjcId>(fmt, "shortMonthSymbols");
    auto weekdays = objc_send_name<ObjcId>(fmt, "veryShortWeekdaySymbols");
    CHECK(objc_send_name<std::size_t>(months, "count") == 12);
    CHECK(objc_send_name<std::size_t>(weekdays, "count") == 7);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(months, "objectAtIndex:", std::size_t{11})) == "Dec");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(weekdays, "objectAtIndex:", std::size_t{1})) == "M");
    objc_send_name<void>(fmt, "setDateFormat:", nsstring_from_utf8("yyyy-MM-dd HH:mm:ss"));
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(fmt, "dateFormat")) == "yyyy-MM-dd HH:mm:ss");

    ObjcId date = objc_send_name<ObjcId>(fmt, "dateFromString:",
                                         nsstring_from_utf8("2024-03-05 07:08:09"));
    CHECK(date != nullptr);
    const double expected = 1709622489.0;
    CHECK(std::fabs(objc_send_name<double>(date, "timeIntervalSince1970") - expected) < 1e-3);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(fmt, "stringFromDate:", date)) ==
          "2024-03-05 07:08:09");
    CHECK(objc_send_name<ObjcId>(fmt, "dateFromString:", nsstring_from_utf8("garbage")) == nullptr);
    CHECK(objc_send_name<ObjcId>(fmt, "stringFromDate:", nullptr) == nullptr);
#ifdef FINN_DARWIN_ICU
    auto pattern = [&](const char* skeleton, ObjcId language) {
        return objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSDateFormatter")),
            "dateFormatFromTemplate:options:locale:", nsstring_from_utf8(skeleton), std::uintptr_t{0}, language);
    };
    auto test_template = [&](ObjcId loc) {
        objc_send_name<void>(fmt, "setLocale:", loc);
        objc_send_name<void>(fmt, "setDateFormat:", pattern("dMMMEEE", loc));
        return nsstring_to_utf8(objc_send_name<ObjcId>(fmt, "stringFromDate:", date));
    };
    CHECK(test_template(us) == "Tue, Mar 5");
    CHECK(test_template(locale("tr_TR")) == "5 Mar Sal");
    CHECK(test_template(locale("ja_JP")) == "3月5日(火)");
    CHECK(nsstring_to_utf8(pattern("j", locale("de_DE"))).find("HH") != std::string::npos);
    CHECK(!pattern("", us));
    objc_send_name<void>(fmt, "setLocale:", us);
    objc_send_name<void>(fmt, "setDateFormat:", nsstring_from_utf8("yyyy-MM-dd HH:mm:ss"));
    CHECK(!objc_send_name<ObjcId>(fmt, "dateFromString:", nsstring_from_utf8("2023-02-29 12:34:56")));
#endif

    ObjcId cal = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSCalendar")),
                                        "currentCalendar");
    CHECK(cal != nullptr);
    const std::uintptr_t year = 1u << 2, month = 1u << 3, day = 1u << 4;
    const std::uintptr_t hour = 1u << 5, minute = 1u << 6, second = 1u << 7, weekday = 1u << 8;
    CHECK(objc_send_name<std::int64_t>(cal, "component:fromDate:", year, date) == 2024);
    CHECK(objc_send_name<std::int64_t>(cal, "component:fromDate:", month, date) == 3);
    CHECK(objc_send_name<std::int64_t>(cal, "component:fromDate:", day, date) == 5);
    CHECK(objc_send_name<std::int64_t>(cal, "component:fromDate:", hour, date) == 7);
    CHECK(objc_send_name<std::int64_t>(cal, "component:fromDate:", minute, date) == 8);
    CHECK(objc_send_name<std::int64_t>(cal, "component:fromDate:", second, date) == 9);
    CHECK(objc_send_name<std::int64_t>(cal, "component:fromDate:", weekday, date) == 3);

    const std::uintptr_t units = year | month | day | hour | minute | second;
    ObjcId comps = objc_send_name<ObjcId>(cal, "components:fromDate:", units, date);
    CHECK(comps != nullptr);
    CHECK(objc_send_name<std::int64_t>(comps, "year") == 2024);
    CHECK(objc_send_name<std::int64_t>(comps, "month") == 3);
    CHECK(objc_send_name<std::int64_t>(comps, "day") == 5);
    CHECK(objc_send_name<std::int64_t>(comps, "valueForComponent:", year) == 2024);
    ObjcId rebuilt = objc_send_name<ObjcId>(cal, "dateFromComponents:", comps);
    CHECK(std::fabs(objc_send_name<double>(rebuilt, "timeIntervalSince1970") - expected) < 1e-3);

    ObjcId later = objc_send_name<ObjcId>(cal, "dateByAddingUnit:value:toDate:options:", day,
                                          std::int64_t{10}, date, std::uintptr_t{0});
    CHECK(later != nullptr);
    CHECK(objc_send_name<std::int64_t>(cal, "component:fromDate:", day, later) == 15);
    CHECK(objc_send_name<ObjcId>(cal, "dateByAddingUnit:value:toDate:options:",
                                 std::uintptr_t{1} << 30, std::int64_t{1}, date,
                                 std::uintptr_t{0}) == nullptr);
    CHECK(objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSCalendar")),
                                 "calendarWithIdentifier:", nsstring_from_utf8("NoSuchCalendar")) ==
          nullptr);

    auto parse = [fmt](const char* s) {
        return objc_send_name<ObjcId>(fmt, "dateFromString:", nsstring_from_utf8(s));
    };
    auto format = [fmt](ObjcId when) {
        return nsstring_to_utf8(objc_send_name<ObjcId>(fmt, "stringFromDate:", when));
    };
    auto add = [cal](ObjcId when, std::uintptr_t unit) {
        return objc_send_name<ObjcId>(cal, "dateByAddingUnit:value:toDate:options:", unit,
                                      std::int64_t{1}, when, std::uintptr_t{0});
    };
    auto midnight = [cal](ObjcId when) {
        return objc_send_name<ObjcId>(cal, "startOfDayForDate:", when);
    };
    auto elapsed = [](ObjcId a, ObjcId b) {
        return objc_send_name<double>(b, "timeIntervalSinceDate:", a);
    };
    CHECK(format(add(parse("2024-01-31 08:30:10"), month)) == "2024-02-29 08:30:10");
    CHECK(format(add(parse("2024-02-29 08:30:10"), year)) == "2025-02-28 08:30:10");
    ObjcId nearMidnight = parse("2026-12-11 21:15:00");
    zone.set("Europe/Istanbul");
    CHECK(format(nearMidnight) == "2026-12-12 00:15:00");
    CHECK(objc_send_name<std::int64_t>(cal, "component:fromDate:", day, nearMidnight) == 12);
    CHECK(objc_send_name<std::int64_t>(cal, "component:fromDate:", 2ul, nearMidnight) == 1);
    CHECK(elapsed(midnight(nearMidnight), nearMidnight) == 900);
    auto midnightFromEra = objc_send_name<ObjcId>(cal,
        "dateWithEra:year:month:day:hour:minute:second:nanosecond:",
        1ll, 2026ll, 12ll, 12ll, 0ll, 0ll, 0ll, 0ll);
    CHECK(elapsed(midnightFromEra, nearMidnight) == 900);
    zone.set("America/New_York");
    auto spring = parse("2024-03-09 12:00:00");
    auto fall = parse("2024-11-02 12:00:00");
    CHECK(format(add(spring, day)) == "2024-03-10 12:00:00");
    CHECK(elapsed(spring, add(spring, day)) == 23 * 3600);
    CHECK(elapsed(fall, add(fall, day)) == 25 * 3600);
    CHECK(format(add(parse("2024-03-10 01:45:00"), hour)) == "2024-03-10 03:45:00");

    finn_objc_autoreleasePoolPop(pool);
    return true;
}

bool test_ns_search_paths_and_notifications() {
    using namespace finn::darwin;
    const TempDir tmp;
    const char* old_home = std::getenv("HOME");
    const std::string saved_home = old_home ? old_home : "";
    ::setenv("HOME", tmp.root().c_str(), 1);
    init_foundation();

    std::unordered_map<std::string, void*> syms;
    register_foundation_symbols(&syms);
    CHECK(syms.count("_NSSearchPathForDirectoriesInDomains") == 1);
    CHECK(syms.count("_NSCalendarIdentifierGregorian") == 1);
    CHECK(syms.count("_NSFontAttributeName") == 1);
    CHECK(syms.count("_NSHomeDirectory") == 1);

    auto paths_fn = from_void_ptr<ObjcId (*)(std::uintptr_t, std::uintptr_t, signed char)>(
        syms["_NSSearchPathForDirectoriesInDomains"]);
    ObjcId documents = paths_fn(9, 1, 0);
    CHECK(objc_send_name<std::size_t>(documents, "count") == 1);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(documents, "objectAtIndex:", std::size_t{0})) ==
          (tmp.root().string() + "/Documents"));
    ObjcId caches = paths_fn(13, 1, 0);
    CHECK(objc_send_name<std::size_t>(caches, "count") == 1);
    CHECK(objc_send_name<std::size_t>(paths_fn(4242, 1, 0), "count") == 0);
    CHECK(objc_send_name<std::size_t>(paths_fn(9, 0, 0), "count") == 0);

    auto home_fn = from_void_ptr<const char* (*)()>(syms["_NSHomeDirectory"]);
    CHECK(std::string(home_fn()) == tmp.root().string());

    ObjcClass* center_cls = finn_objc_getClass("NSNotificationCenter");
    ObjcId center = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(center_cls), "defaultCenter");
    CHECK(center != nullptr);
    ObjcClass* observer_cls = finn_objc_allocateClassPair(finn_objc_getClass("NSObject"),
                                                          "FinnTestObserver");
    CHECK(finn_class_addMethod(observer_cls, finn_sel_registerName("onPing:"),
                               test_to_imp(&test_notification_observer)));
    finn_objc_registerClassPair(observer_cls);
    ObjcId observer = finn_objc_alloc_object(observer_cls);

    ObjcId name = nsstring_from_utf8("FinnPing");
    objc_send_name<void>(center, "addObserver:selector:name:object:", observer,
                         finn_sel_registerName("onPing:"), name, nullptr);
    g_notification_count = 0;
    objc_send_name<void>(center, "postNotificationName:object:userInfo:", name, nullptr, nullptr);
    CHECK(g_notification_count == 1);
    CHECK(g_last_notification != nullptr);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(g_last_notification, "name")) == "FinnPing");
    CHECK(objc_send_name<ObjcId>(g_last_notification, "object") == nullptr);

    objc_send_name<void>(center, "removeObserver:name:object:", observer, name, nullptr);
    objc_send_name<void>(center, "postNotificationName:object:userInfo:", name, nullptr, nullptr);
    CHECK(g_notification_count == 1);

    ObjcId notification = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSNotification")),
        "notificationWithName:object:userInfo:", name, nullptr, nullptr);
    CHECK(notification != nullptr);
    CHECK(objc_send_name<ObjcId>(notification, "userInfo") == nullptr);
    objc_send_name<void>(center, "addObserver:selector:name:object:", observer,
                         finn_sel_registerName("onPing:"), name, nullptr);
    objc_send_name<void>(center, "postNotification:", notification);
    CHECK(g_notification_count == 2);
    objc_send_name<void>(center, "removeObserver:", observer);

    finn_objc_release(g_last_notification);
    g_last_notification = nullptr;
    if (!saved_home.empty()) ::setenv("HOME", saved_home.c_str(), 1);
    return true;
}

bool test_installer_symlink_and_apple_toc_regressions() {
    using namespace finn::darwin;
    const TempDir tmp;

    // BUG A: a self-referential "Applications" symlink must not abort the scan
    // before a sibling .app bundle is discovered.
    const fs::path stage = tmp.path("dmg-stage");
    fs::create_directories(stage / "Applications");
    fs::create_directories(stage / "Nightfall.app" / "Contents" / "MacOS");
    {
        std::ofstream plist(stage / "Nightfall.app" / "Contents" / "Info.plist");
        plist << "<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>"
              << "<key>CFBundleName</key><string>Nightfall</string>"
              << "<key>CFBundleIdentifier</key><string>org.finnos.Nightfall</string>"
              << "<key>CFBundleExecutable</key><string>Nightfall</string>"
              << "</dict></plist>";
    }
    std::error_code ec;
    fs::create_directory_symlink(stage / "Applications", stage / "ApplicationsLoop", ec);
    if (ec) {
        ec.clear();
        fs::create_symlink(stage / "Applications", stage / "ApplicationsLoop", ec);
    }
    CHECK(!ec);
    const auto found = discover_app_bundles_in_tree(stage.string());
    CHECK(found.size() == 1);
    CHECK(fs::path(found[0]).filename() == "Nightfall.app");

    // BUG B: Apple's XAR TOC writes <name> AFTER </data>. The real Payload
    // must still be parsed and installed.
    const std::string exe = "APP";
    const std::vector<std::uint8_t> exe_bytes(exe.begin(), exe.end());
    const auto pkg = build_pkg_bytes("AquaSKK", "com.finnos.AquaSKK", exe_bytes, true);
    CHECK(!pkg.empty());
    const fs::path pkg_path = tmp.path("apple-toc.pkg");
    {
        std::ofstream out(pkg_path, std::ios::binary);
        out.write(reinterpret_cast<const char*>(pkg.data()),
                  static_cast<std::streamsize>(pkg.size()));
    }
    const auto insp = inspect_pkg_native(pkg_path.string());
    CHECK(insp.valid);
    CHECK(insp.entries.size() == 1);
    CHECK(insp.entries[0].name == "Payload");
    CHECK(insp.entries[0].length > 0);

    const auto res = install_pkg_native(pkg_path.string(), (tmp.path("apps")).string(),
                                        (tmp.path("icons")).string());
    if (!res.ok) std::fprintf(stderr, "apple-toc install error: %s\n", res.error.c_str());
    CHECK(res.ok);
    CHECK(res.installed_apps.size() == 1);
    CHECK(res.installed_apps[0].name == "AquaSKK");
    return true;
}

bool test_framework_coverage_honesty() {
    using namespace finn::darwin;
    const auto& frameworks = unimplemented_frameworks();
    for (const char* n : {"SwiftUI", "Swift", "Metal", "WebKit", "CoreData"}) {
        CHECK(std::any_of(frameworks.begin(), frameworks.end(),
                          [n](const FrameworkGap& f) { return f.name == n; }));
    }
    CHECK(framework_reason("SwiftUI").find("partial") != std::string::npos);
    CHECK(framework_reason("Foundation").empty());
    CHECK(framework_reason("CoreGraphics").empty());
    CHECK(symbol_reason("_swift_getTypeByMangledNameInContext2").find("metadata") !=
          std::string::npos);
    CHECK(symbol_reason("$s7SwiftUI4TextVyACSScfC").find("SwiftUI") != std::string::npos);
    CHECK(symbol_reason("_$ss5print_9separator").find("Swift") != std::string::npos);
    CHECK(symbol_reason("_MTLCreateSystemDefaultDevice").find("Metal") != std::string::npos);
    CHECK(symbol_reason("_some_unknown_symbol").empty());
    CHECK(coverage_report().find("SwiftUI") != std::string::npos);
    return true;
}

#if defined(__APPLE__)
bool test_live_optional_import() {
    using namespace finn::darwin;
    const TempDir tmp;
    const auto source = tmp.path("weak.c");
    std::ofstream(source) << "extern int optional_feature(void) __attribute__((weak_import));\n"
                            "int main(void) { return optional_feature ? 21 : 0; }\n";
#if defined(__x86_64__)
    const std::string arch = "x86_64";
#else
    const std::string arch = "arm64";
#endif
    for (const auto* flag : {"fixup_chains", "no_fixup_chains"}) {
        const auto bin = tmp.path(flag);
        std::string command = "xcrun clang -arch " + arch + " -Wl,-" + flag +
                              " -Wl,-U,_optional_feature \"" + source.string() + "\" -o \"" +
                              bin.string() + "\"";
        CHECK(std::system(command.c_str()) == 0);
        MachoLoader loader;
        const auto diag = loader.diagnose(bin.string());
        CHECK(diag.runnable);
        CHECK(std::find(diag.imported_symbols.begin(), diag.imported_symbols.end(),
                        "_optional_feature") != diag.imported_symbols.end());
        char arg0[] = "optional";
        char* argv[] = {arg0, nullptr};
        std::string error;
        CHECK(loader.load_and_run(bin.string(), 1, argv, &error) == 0);
    }
    return true;
}
#endif

bool test_live_swift_honest_diagnosis() {
    using namespace finn::darwin;
    const TempDir tmp;
    const fs::path src = tmp.path("swift_probe.swift");
    const fs::path bin = tmp.path("swift_probe");
    {
        std::ofstream out(src);
        out << "print(\"hello from Swift\")\n";
    }
    // The test executable can run translated on a host with a different CPU.
    std::string swiftc = "xcrun swiftc -O ";
#if defined(__APPLE__) && defined(__x86_64__)
    swiftc += "-target x86_64-apple-macosx$(sw_vers -productVersion) ";
#endif
    const std::string cmd = swiftc + "\"" + src.string() + "\" -o \"" +
                            bin.string() + "\" 2>/dev/null";
    if (std::system(cmd.c_str()) != 0) return true;  // Skip when swiftc/SDK is unavailable.

    MachoLoader diag_loader;
    const auto d = diag_loader.diagnose(bin.string());
    CHECK(d.valid);
    CHECK(d.arch_compatible);
    // The InContext2 alias plus the corrected Swift `print` existential
    // decoding make this binary genuinely runnable (verified end to end:
    // it prints "hello from Swift" and returns 0).
    CHECK(d.runnable);
    CHECK(d.missing_symbols.empty());

    char arg0[] = "swift_probe";
    char* argv[] = {arg0, nullptr};
    MachoLoader runner;
    std::string err;
    const int rc = runner.load_and_run(bin.string(), 1, argv, &err);
    CHECK(rc == 0);

    // Variadic print across String/Int/Bool/Double plus print() over the
    // empty array storage must also run end to end.
    const fs::path src2 = tmp.path("swift_probe2.swift");
    const fs::path bin2 = tmp.path("swift_probe2");
    const auto sounds = tmp.path("Test #1");
    CHECK(fs::create_directory(sounds));
    for (const char* name : {"İstanbul ? 50%.aiff", ".hidden.aiff", "other.txt"})
        CHECK(std::ofstream(sounds / name).good());
    {
        std::ofstream out(src2);
        out << "import Foundation\n"
               "print(\"a\", 1, \"b\", separator: \"-\", terminator: \"!\")\n"
               "print()\n"
               "print(3.5, true, Float(1.25), false)\n"
               "print(Date(timeIntervalSince1970: 1234.5).timeIntervalSince1970)\n"
               "print(UUID().uuidString)\n"
               "let center = NotificationCenter.default\n"
               "let tname = Notification.Name(\"T.N\")\n"
               "let tok = center.addObserver(forName: tname, object: nil, queue: nil) { note in\n"
               "    print(note.name.rawValue)\n"
               "    print(note.object != nil)\n"
               "}\n"
               "center.post(name: tname, object: nil, userInfo: nil)\n"
               "_ = tok\n"

               "print(JSONEncoder.OutputFormatting.sortedKeys.rawValue)\n"
               "print(JSONEncoder.OutputFormatting.prettyPrinted.rawValue)\n"
               "print(String.Encoding.utf8.rawValue)\n"
               "print(Date.distantFuture.timeIntervalSince1970)\n"
               "print(Date.distantPast.timeIntervalSince1970)\n"
               "print(Date.now.timeIntervalSince1970 > 1700000000)\n"
               "print(Locale.current.identifier.isEmpty)\n"
               "print(NSNumber(integerLiteral: 42).intValue)\n"
               "print(CharacterSet.whitespaces.contains(\" \"))\n"
               "print(CharacterSet.alphanumerics.contains(\"!\"))\n"

               "let ourl = URL(string: \"https://example.com/a/b.txt?q=1\")!\n"
               "print(ourl.absoluteString)\n"
               "print(ourl.path)\n"
               "print(ourl.appendingPathComponent(\"c\").absoluteString)\n"
               "print(ourl.appendingPathComponent(\"d\", isDirectory: true).absoluteString)\n"
               "print(ourl.deletingLastPathComponent().absoluteString)\n"
               "print(ourl == ourl.appendingPathComponent(\"c\"))\n"
               "@inline(never) func number(_ a: Any) -> Int { a as? Int ?? -1 }\n"
               "@inline(never) func word(_ a: Any) -> String { a as? String ?? \"other\" }\n"
               "@inline(never) func real(_ a: Any) -> Double { a as? Double ?? -1 }\n"
               "print(number(42), number(true), number(\"12\"))\n"
               "print(word(\"FinnOS, İstanbul • macOS\"), word(42))\n"
               "print(real(1.2345678901234567), real(7), real(-0.0))\n"
               "print(Float(1.23456789), 1e-05, 1e16)\n"
               "@inline(never) func strings(_ a: [String]) -> NSArray { a as NSArray }\n"
               "@inline(never) func accept(_ a: NSArray) {\n"
               "  if let items = a as? [String] {\n"
               "    print(items.count); for item in items { print(item) }\n"
               "  } else { print(\"wrong type\") }\n"
               "}\n"
               "accept(strings([\"\", \"FinnOS\", \"İstanbul  •  €  •  日本語\"]))\n"
               "accept(strings([]))\n"
               "let nums: NSArray = [12, 42, -1]\n"
               "accept(nums)\n"
               "for n in nums as! [Int] { print(n) }\n"
               "let flags: NSArray = [true, false]\n"
               "for flag in flags as! [Bool] { print(flag) }\n"
               "@inline(never) func keys(_ s: String, _ other: String) {\n"
               "  let file = URLResourceKey(rawValue: s)\n"
               "  let key = file._toCustomAnyHashable()\n"
               "  let same = URLResourceKey(rawValue: s)._toCustomAnyHashable()\n"
               "  let different = URLResourceKey(rawValue: other)._toCustomAnyHashable()\n"
               "  let attribute = FileAttributeKey(rawValue: s)._toCustomAnyHashable()\n"
               "  print(key != nil, key == same, key == different, key == attribute)\n"
               "  print(file.hashValue == s.hashValue, s < other, s == other)\n"
               "}\n"
               "keys(\"one\", \"two\")\n"
               "keys(\"İstanbul  •  €  •  日本語\", \"İstanbul  •  €  •  日本語\")\n"
               "@inline(never) func names(_ path: String) -> [String] {\n"
               "  let url = NSURL.fileURL(withPath: path, isDirectory: true)\n"
               "  do {\n"
               "    let files = try FileManager.default.contentsOfDirectory(at: url,\n"
               "      includingPropertiesForKeys: [], options: [.skipsHiddenFiles])\n"
               "    var names = [String]()\n"
               "    for file in files {\n"
               "      if file.pathExtension == \"aiff\" {\n"
               "        names.append(file.deletingPathExtension().lastPathComponent)\n"
               "      }\n"
               "    }\n"
               "    return names\n"
               "  } catch { print(\"missing folder\"); return [] }\n"
               "}\n"
               "for name in names(#\"" << sounds.string() << "\"#) { print(name) }\n"
               "print(names(#\"" << tmp.path("absent").string() << "\"#).count)\n";
    }
    const std::string cmd2 = swiftc + "\"" + src2.string() + "\" -o \"" +
                             bin2.string() + "\" 2>/dev/null";
    CHECK(std::system(cmd2.c_str()) == 0);
    {
        MachoLoader diag2;
        const auto d2 = diag2.diagnose(bin2.string());
        CHECK(d2.runnable);
        char arg20[] = "swift_probe2";
        char* argv2[] = {arg20, nullptr};
        MachoLoader runner2;
        std::string err2;
        // A successful return alone missed empty notification names and
        // stale output buffers after a Foundation getter.
        const auto output = tmp.path("swift.out");
        std::fflush(stdout);
        const int saved = ::dup(STDOUT_FILENO);
        const int fd = ::open(output.c_str(), O_WRONLY | O_CREAT | O_TRUNC, 0600);
        CHECK(saved >= 0 && fd >= 0);
        CHECK(::dup2(fd, STDOUT_FILENO) >= 0);
        ::close(fd);
        const int rc2 = runner2.load_and_run(bin2.string(), 1, argv2, &err2);
        std::fflush(stdout);
        CHECK(::dup2(saved, STDOUT_FILENO) >= 0);
        ::close(saved);
        CHECK(rc2 == 0);
        std::ifstream read(output);
        std::vector<std::string> lines;
        for (std::string line; std::getline(read, line);) lines.push_back(line);
        CHECK(lines.size() == 44);
        CHECK(lines[0] == "a-1-b!" && lines[1] == "3.5 true 1.25 false");
        CHECK(lines[2] == "1234.5" && lines[3].size() == 36 && lines[3][14] == '4');
        CHECK(lines[4] == "T.N" && lines[5] == "false");
        CHECK(lines[6] == "2" && lines[7] == "1" && lines[8] == "4");
        CHECK(lines[9] == "64092211200.0" && lines[10] == "-62135769600.0");
        CHECK(lines[11] == "true" && lines[12] == "false" && lines[13] == "42");
        CHECK(lines[14] == "true" && lines[15] == "false");
        CHECK(lines[16] == "https://example.com/a/b.txt?q=1" && lines[17] == "/a/b.txt");
        CHECK(lines[18] == "https://example.com/a/b.txt/c?q=1");
        CHECK(lines[19] == "https://example.com/a/b.txt/d/?q=1");
        CHECK(lines[20] == "https://example.com/a/?q=1" && lines[21] == "false");
        CHECK(lines[22] == "42 -1 -1");
        CHECK(lines[23] == "FinnOS, İstanbul • macOS other");
        CHECK(lines[24] == "1.2345678901234567 -1.0 -0.0");
        CHECK(lines[25] == "1.2345679 1e-05 1e+16");
        CHECK(lines[26] == "3" && lines[27].empty() && lines[28] == "FinnOS");
        CHECK(lines[29] == "İstanbul  •  €  •  日本語");
        CHECK(lines[30] == "0" && lines[31] == "wrong type");
        CHECK(lines[32] == "12" && lines[33] == "42" && lines[34] == "-1");
        CHECK(lines[35] == "true" && lines[36] == "false");
        CHECK(lines[37] == "true true false true" && lines[38] == "true true false");
        CHECK(lines[39] == "true true true true" && lines[40] == "true false true");
        CHECK(lines[41] == "İstanbul ? 50%" && lines[42] == "missing folder" && lines[43] == "0");
    }
    return true;
}

#if defined(__APPLE__) && defined(__aarch64__)
bool test_live_macho_comprehensive() {
    using namespace finn::darwin;
    const TempDir tmp;

    const char* old_home_env = std::getenv("HOME");
    const std::string saved_home = old_home_env ? old_home_env : "";
    ::setenv("HOME", tmp.root().c_str(), 1);
    reload_user_defaults();

    // 1. Live unmodified Clang Mach-O exercising Foundation, CoreGraphics, QuartzCore,
    //    AppKit, CommonCrypto SHA-256, and Swift core runtime ABI!
    const fs::path src_m = tmp.path("live_full.m");
    const fs::path bin_m = tmp.path("live_full");
    {
        std::ofstream out(src_m);
        out << "#import <Foundation/Foundation.h>\n"
            << "#import <dispatch/dispatch.h>\n"
            << "#import <CoreGraphics/CoreGraphics.h>\n"
            << "#import <QuartzCore/QuartzCore.h>\n"
            << "#import <AppKit/AppKit.h>\n"
            << "#import <CommonCrypto/CommonDigest.h>\n"
            << "#include <stdint.h>\n"
            << "#include <string.h>\n"
            << "\n"
            << "extern void *swift_allocObject(void *meta, size_t size, size_t alignMask);\n"
            << "extern void *swift_retain(void *obj);\n"
            << "extern void swift_release(void *obj);\n"
            << "extern _Bool swift_isUniquelyReferenced_nonNull_native(void *obj);\n"
            << "\n"
            << "@interface WinDelegate : NSObject <NSWindowDelegate>\n"
            << "@property (nonatomic) int closedCount;\n"
            << "@end\n"
            << "@implementation WinDelegate\n"
            << "- (void)windowWillClose:(NSNotification *)n {\n"
            << "    if (n.object && n.name == NSWindowWillCloseNotification) self.closedCount += 1;\n"
            << "}\n"
            << "@end\n"
            << "\n"
            << "__attribute__((noinline)) static id observeTick(int *result, int initial) {\n"
            << "    __block int count = initial;\n"
            << "    return [NSNotificationCenter.defaultCenter addObserverForName:@\"Tick\" object:nil queue:nil\n"
            << "        usingBlock:^(NSNotification *n) { if ([n.name isEqualToString:@\"Tick\"]) *result = ++count; }];\n"
            << "}\n"
            << "__attribute__((noinline)) static int (^makeCounter(int n))(void) {\n"
            << "    __block int value = n;\n"
            << "    return ^{ return ++value; };\n"
            << "}\n"
            << "int main(int argc, char **argv) {\n"
            << "  @autoreleasepool {\n"
            << "    int (^counter)(void) = makeCounter(argc);\n"
            << "    int (^another)(void) = [counter copy];\n"
            << "    if(counter() != argc + 1 || another() != argc + 2) return 150;\n"
            << "    int left = 0, right = 0;\n"
            << "    id x = observeTick(&left, 10), y = observeTick(&right, 90);\n"
            << "    NSNotificationCenter *center = NSNotificationCenter.defaultCenter;\n"
            << "    [center postNotificationName:@\"Tick\" object:nil];\n"
            << "    if (left != 11 || right != 91) return 151;\n"
            << "    [center removeObserver:x name:@\"Tick\" object:nil];\n"
            << "    [center postNotification:[NSNotification notificationWithName:@\"Tick\" object:nil userInfo:nil]];\n"
            << "    [center removeObserver:y];\n"
            << "    if (left != 11 || right != 92) return 152;\n"
            << "    if (argc < 2) return 1;\n"
            << "    NSString *workDir = [NSString stringWithUTF8String:argv[1]];\n"
            << "\n"
            << "    // 1. NSJSONSerialization round-trip\n"
            << "    NSDictionary *orig = @{@\"os\": @\"FinnOS\", @\"ver\": @2, @\"ready\": @YES, @\"nilv\": [NSNull null]};\n"
            << "    NSError *err = nil;\n"
            << "    NSData *jdata = [NSJSONSerialization dataWithJSONObject:orig options:0 error:&err];\n"
            << "    if (!jdata || err) return 2;\n"
            << "    NSDictionary *decoded = [NSJSONSerialization JSONObjectWithData:jdata options:0 error:&err];\n"
            << "    if (!decoded || err) return 3;\n"
            << "    if (![decoded[@\"os\"] isEqualToString:@\"FinnOS\"]) return 4;\n"
            << "    if ([decoded[@\"ver\"] integerValue] != 2) return 5;\n"
            << "    if (![decoded[@\"ready\"] boolValue]) return 6;\n"
            << "    if (decoded[@\"nilv\"] != [NSNull null]) return 7;\n"
            << "\n"
            << "    // 2. NSFileManager create/write/list/remove\n"
            << "    NSFileManager *fm = [NSFileManager defaultManager];\n"
            << "    NSString *sub = [workDir stringByAppendingPathComponent:@\"nested/dir\"];\n"
            << "    if (![fm createDirectoryAtPath:sub withIntermediateDirectories:YES attributes:nil error:&err]) return 8;\n"
            << "    NSString *fpath = [sub stringByAppendingPathComponent:@\"hello.txt\"];\n"
            << "    if (![@\"Hello Darwin\" writeToFile:fpath atomically:YES encoding:NSUTF8StringEncoding error:&err]) return 9;\n"
            << "    NSString *readBack = [NSString stringWithContentsOfFile:fpath encoding:NSUTF8StringEncoding error:&err];\n"
            << "    if (![readBack isEqualToString:@\"Hello Darwin\"]) return 10;\n"
            << "    NSArray *entries = [fm contentsOfDirectoryAtPath:sub error:&err];\n"
            << "    if ([entries count] != 1 || ![entries[0] isEqualToString:@\"hello.txt\"]) return 11;\n"
            << "    if (![fm removeItemAtPath:fpath error:&err]) return 12;\n"
            << "\n"
            << "    // 3. NSUserDefaults disk persistence\n"
            << "    NSUserDefaults *ud = [NSUserDefaults standardUserDefaults];\n"
            << "    [ud setObject:@\"Nord\" forKey:@\"palette\"];\n"
            << "    [ud setInteger:77 forKey:@\"zoom\"];\n"
            << "    [ud setBool:YES forKey:@\"antialias\"];\n"
            << "    if (![ud synchronize]) return 13;\n"
            << "\n"
            << "    // 4. NSError & NSDate\n"
            << "    NSError *customErr = [NSError errorWithDomain:@\"org.finnos.test\" code:404 userInfo:@{NSLocalizedDescriptionKey: @\"Missing\"}];\n"
            << "    if (![[customErr domain] isEqualToString:@\"org.finnos.test\"] || [customErr code] != 404) return 14;\n"
            << "    if (![[customErr localizedDescription] isEqualToString:@\"Missing\"]) return 15;\n"
            << "    NSDate *now = [NSDate date];\n"
            << "    if ([now timeIntervalSince1970] < 1700000000.0) return 16;\n"
            << "\n"
            << "    // 5. CoreGraphics CGBitmapContextCreate + CGContextFillRect pixel verification\n"
            << "    uint8_t pixels[4 * 4 * 4];\n"
            << "    memset(pixels, 0, sizeof(pixels));\n"
            << "    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();\n"
            << "    CGContextRef ctx = CGBitmapContextCreate(pixels, 4, 4, 8, 16, cs, kCGImageAlphaPremultipliedLast);\n"
            << "    if (!ctx) return 17;\n"
            << "    CGContextSaveGState(ctx);\n"
            << "    CGContextSetRGBFillColor(ctx, 0.0, 1.0, 0.0, 1.0);\n"
            << "    CGContextFillRect(ctx, CGRectMake(0, 0, 4, 4));\n"
            << "    CGContextRestoreGState(ctx);\n"
            << "    if (pixels[0] != 0 || pixels[1] != 255 || pixels[2] != 0 || pixels[3] != 255) return 18;\n"
            << "    CGContextClearRect(ctx, CGRectMake(0, 3, 1, 1));\n"
            << "    if (pixels[1] != 0 || pixels[3] != 0) return 19;\n"
            << "    CGContextRelease(ctx);\n"
            << "    CGColorSpaceRelease(cs);\n"
            << "\n"
            << "    // 6. QuartzCore CALayer\n"
            << "    CALayer *rootLayer = [CALayer layer];\n"
            << "    [rootLayer setFrame:CGRectMake(0, 0, 100, 50)];\n"
            << "    [rootLayer setCornerRadius:8.0];\n"
            << "    CALayer *childLayer = [CALayer layer];\n"
            << "    [rootLayer addSublayer:childLayer];\n"
            << "    if ([rootLayer cornerRadius] != 8.0) return 20;\n"
            << "\n"
            << "    // 7. AppKit NSMenu, NSTextView, NSSlider, NSButton, NSWindow + delegate\n"
            << "    NSMenu *m = [[NSMenu alloc] initWithTitle:@\"App\"];\n"
            << "    NSMenuItem *mi = [m addItemWithTitle:@\"Open\" action:@selector(description) keyEquivalent:@\"o\"];\n"
            << "    if (![[mi title] isEqualToString:@\"Open\"]) return 21;\n"
            << "    NSTextView *tv = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, 200, 80)];\n"
            << "    [tv setString:@\"FinnOS Notes\"];\n"
            << "    [tv setEditable:YES];\n"
            << "    if (![[tv string] isEqualToString:@\"FinnOS Notes\"]) return 22;\n"
            << "    NSSlider *sl = [[NSSlider alloc] initWithFrame:NSMakeRect(0, 0, 100, 20)];\n"
            << "    [sl setMinValue:0.0];\n"
            << "    [sl setMaxValue:100.0];\n"
            << "    [sl setDoubleValue:64.0];\n"
            << "    if ([sl doubleValue] != 64.0) return 23;\n"
            << "    NSButton *btn = [[NSButton alloc] initWithFrame:NSMakeRect(0, 0, 80, 24)];\n"
            << "    [btn setButtonType:NSButtonTypeSwitch];\n"
            << "    [btn setState:NSControlStateValueOn];\n"
            << "    if ([btn state] != NSControlStateValueOn) return 24;\n"
            << "    NSWindow *win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 400, 300) styleMask:15 backing:2 defer:NO];\n"
            << "    WinDelegate *del = [[WinDelegate alloc] init];\n"
            << "    [win setDelegate:del];\n"
            << "    [win makeKeyAndOrderFront:nil];\n"
            << "    if (![win isVisible]) return 25;\n"
            << "    __block int closes = 0;\n"
            << "    id closing = [center addObserverForName:NSWindowWillCloseNotification object:win\n"
            << "          queue:nil usingBlock:^(NSNotification *n) { if (n.object == win) closes++; }];\n"
            << "    [win close];\n"
            << "    [win close];\n"
            << "    [center removeObserver:closing];\n"
            << "    if (closes != 1) return 153;\n"
            << "    if ([win isVisible] || del.closedCount != 1) return 26;\n"
            << "\n"
            << "    // 8. Swift core runtime ABI\n"
            << "    int fakeMeta = 0;\n"
            << "    void *sw = swift_allocObject(&fakeMeta, 48, 7);\n"
            << "    if (!sw || !swift_isUniquelyReferenced_nonNull_native(sw)) return 27;\n"
            << "    swift_retain(sw);\n"
            << "    if (swift_isUniquelyReferenced_nonNull_native(sw)) return 28;\n"
            << "    swift_release(sw);\n"
            << "    if (!swift_isUniquelyReferenced_nonNull_native(sw)) return 29;\n"
            << "    swift_release(sw);\n"
            << "\n"
            << "    // 9. CommonCrypto CC_SHA256\n"
            << "    unsigned char md[CC_SHA256_DIGEST_LENGTH];\n"
            << "    CC_SHA256(\"abc\", 3, md);\n"
            << "    if (md[0] != 0xba || md[1] != 0x78 || md[31] != 0xad) return 30;\n"
            << "    CC_SHA1_CTX hash;\n"
            << "    if (CC_SHA1_Init(&hash) != 1 || CC_SHA1_Update(&hash, \"abc\", 3) != 1 ||\n"
            << "        CC_SHA1_Final(md, &hash) != 1 || md[0] != 0xa9 || md[19] != 0x9d) return 91;\n"
            << "\n"
            << "    // 10. IndexSet ranges, NSSet, dict merge/enumeration, sort, defaults, timer init, screen, layout marks\n"
            << "    NSMutableIndexSet *iset = [NSMutableIndexSet indexSetWithIndexesInRange:NSMakeRange(2, 3)];\n"
            << "    [iset addIndex:10];\n"
            << "    if ([iset count] != 4) return 31;\n"
            << "    if ([iset firstIndex] != 2 || [iset lastIndex] != 10) return 32;\n"
            << "    [iset addIndexes:[NSMutableIndexSet indexSetWithIndexesInRange:NSMakeRange(20, 2)]];\n"
            << "    if ([iset count] != 6) return 33;\n"
            << "    [iset removeIndexesInRange:NSMakeRange(3, 2)];\n"
            << "    if ([iset count] != 4 || [iset containsIndex:3]) return 34;\n"
            << "    __block NSUInteger rangeTotal = 0;\n"
            << "    __block NSUInteger rangeCount = 0;\n"
            << "    [iset enumerateRangesUsingBlock:^(NSRange r, BOOL *stop) { rangeTotal += r.length; rangeCount++; (void)stop; }];\n"
            << "    if (rangeTotal != 4 || rangeCount != 3) return 35;\n"
            << "    NSSet *set = [NSSet setWithObjects:@\"a\", @\"b\", @\"a\", nil];\n"
            << "    if ([set count] != 2) return 36;\n"
            << "    if (![set containsObject:@\"a\"]) return 37;\n"
            << "    NSMutableSet *mset = [set mutableCopy];\n"
            << "    [mset addObject:@\"c\"];\n"
            << "    [mset removeObject:@\"a\"];\n"
            << "    if ([mset count] != 2 || [mset containsObject:@\"a\"]) return 38;\n"
            << "    NSSet *emptySet = [NSSet set];\n"
            << "    if ([emptySet count] != 0 || [emptySet anyObject] != nil) return 39;\n"
            << "    NSMutableDictionary *d1 = [@{@\"x\": @1} mutableCopy];\n"
            << "    [d1 addEntriesFromDictionary:@{@\"y\": @2}];\n"
            << "    if ([d1 count] != 2) return 40;\n"
            << "    NSUInteger seenKeys = 0;\n"
            << "    for (id k in d1) { if (![k isEqualToString:@\"x\"] && ![k isEqualToString:@\"y\"]) return 41; seenKeys++; }\n"
            << "    if (seenKeys != 2) return 42;\n"
            << "    NSMutableArray *nums = [@[@3, @1, @2] mutableCopy];\n"
            << "    [nums sortUsingComparator:^NSComparisonResult(id a, id b) { return [a compare:b]; }];\n"
            << "    if (![[nums objectAtIndex:0] isEqualToNumber:@1]) return 43;\n"
            << "    if (![[nums lastObject] isEqualToNumber:@3]) return 44;\n"
            << "    [[NSUserDefaults standardUserDefaults] setObject:@[@\"v\"] forKey:@\"finntest-arr\"];\n"
            << "    NSArray *defArr = [[NSUserDefaults standardUserDefaults] arrayForKey:@\"finntest-arr\"];\n"
            << "    if (!defArr || [defArr count] != 1) return 45;\n"
            << "    [[NSUserDefaults standardUserDefaults] removeObjectForKey:@\"finntest-arr\"];\n"
            << "    NSTimer *timer = [[NSTimer alloc] initWithTimeInterval:5 target:nil selector:nil userInfo:nil repeats:NO];\n"
            << "    if (!timer || [timer timeInterval] != 5.0) return 46;\n"
            << "    if (![timer isValid]) return 47;\n"
            << "    if (timer.fireDate.timeIntervalSinceNow < 1) return 148;\n"
            << "    timer.fireDate = [NSDate dateWithTimeIntervalSince1970:0];\n"
            << "    if (timer.fireDate.timeIntervalSince1970 != 0) return 149;\n"
            << "    [timer invalidate];\n"
            << "    if ([timer isValid]) return 48;\n"
            << "    if (![NSScreen mainScreen]) return 49;\n"
            << "    if ([[NSScreen screens] count] < 1) return 50;\n"
            << "    NSView *plainView = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 10, 10)];\n"
            << "    [plainView setNeedsLayout:YES];\n"
            << "    if (![plainView needsLayout]) return 51;\n"
            << "    [plainView layoutSubtreeIfNeeded];\n"
            << "    if ([plainView needsLayout]) return 52;\n"
            << "    NSMutableParagraphStyle *pstyle = [[NSMutableParagraphStyle alloc] init];\n"
            << "    [pstyle setAlignment:NSCenterTextAlignment];\n"
            << "    if ([pstyle alignment] != NSCenterTextAlignment) return 53;\n"
            << "    NSScrollView *scrollView = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 0, 10, 10)];\n"
            << "    [scrollView setDrawsBackground:YES];\n"
            << "    if (![scrollView drawsBackground]) return 54;\n"
            << "    NSStatusItem *statusItem = [[NSStatusBar systemStatusBar] statusItemWithLength:-1.0];\n"
            << "    if (!statusItem) return 55;\n"
            << "    [statusItem setAutosaveName:@\"FinnTestItem\"];\n"
            << "    if (![[statusItem autosaveName] isEqualToString:@\"FinnTestItem\"]) return 56;\n"
            << "    dispatch_group_t grp = dispatch_group_create();\n"
            << "    dispatch_group_enter(grp);\n"
            << "    __block BOOL groupNotified = NO;\n"
            << "    dispatch_group_notify(grp, dispatch_get_global_queue(0, 0), ^{ groupNotified = YES; });\n"
            << "    if (dispatch_group_wait(grp, DISPATCH_TIME_NOW) == 0) return 57;\n"
            << "    dispatch_group_leave(grp);\n"
            << "    if (dispatch_group_wait(grp, dispatch_time(DISPATCH_TIME_NOW, 1000000000ull)) != 0) return 58;\n"
            << "    if (!groupNotified) return 59;\n"
            << "    if (dispatch_walltime(NULL, 0) == 0) return 60;\n"
            << "    dispatch_source_t timerSrc = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, dispatch_get_global_queue(0, 0));\n"
            << "    if (!timerSrc) return 61;\n"
            << "    __block volatile int ticks = 0;\n"
            << "    dispatch_source_set_event_handler(timerSrc, ^{ ticks++; });\n"
            << "    dispatch_source_set_timer(timerSrc, dispatch_time(DISPATCH_TIME_NOW, 10ull * NSEC_PER_MSEC), 10ull * NSEC_PER_MSEC, 0);\n"
            << "    dispatch_resume(timerSrc);\n"
            << "    NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:2.0];\n"
            << "    while (ticks < 3 && [[NSDate date] timeIntervalSince1970] < [deadline timeIntervalSince1970]) { [NSThread sleepForTimeInterval:0.01]; }\n"
            << "    dispatch_source_cancel(timerSrc);\n"
            << "    if (ticks < 3) return 62;\n"
            << "    NSString *fmt = [@\"day \" stringByAppendingFormat:@\"%d %@ %.1f%%\", 7, @\"Dec\", 3.25];\n"
            << "    if (![fmt isEqualToString:@\"day 7 Dec 3.2%\"]) return 63;\n"
            << "    NSString *fmt2 = [@\"\" stringByAppendingFormat:@\"%05d-%lld\", 42, 9000000000LL];\n"
            << "    if (![fmt2 isEqualToString:@\"00042-9000000000\"]) return 64;\n"
            << "    NSWindow *win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 100, 50) styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];\n"
            << "    if (!win) return 65;\n"
            << "    [win makeFirstResponder:win];\n"
            << "    if ([win firstResponder] != win) return 66;\n"
            << "    if ([win occlusionState] & 2) return 67;\n"
            << "    [win makeKeyAndOrderFront:nil];\n"
            << "    if (!([win occlusionState] & 2)) return 68;\n"
            << "    NSRect winFrame = [win frame];\n"
            << "    if (winFrame.size.width != 100 || winFrame.size.height != 50) return 69;\n"
            << "    [win setFrameTopLeftPoint:NSMakePoint(30, 40)];\n"
            << "    NSRect movedFrame = [win frame];\n"
            << "    if (movedFrame.origin.x != 30) return 70;\n"
            << "    NSRect conv = [win convertRectFromScreen:NSMakeRect(movedFrame.origin.x, movedFrame.origin.y, 10, 10)];\n"
            << "    if (conv.origin.x != 0 || conv.origin.y != 0) return 71;\n"
            << "    [CATransaction begin];\n"
            << "    [CATransaction setDisableActions:YES];\n"
            << "    if (![CATransaction disableActions]) return 72;\n"
            << "    [CATransaction commit];\n"
            << "    NSBezierPath *bp = [NSBezierPath bezierPathWithRect:NSMakeRect(1, 2, 30, 40)];\n"
            << "    if (!NSEqualRect([bp bounds], NSMakeRect(1, 2, 30, 40))) return 73;\n"
            << "\n"
            << "    return 0;\n"
            << "  }\n"
            << "}\n";
    }

    const std::string cmd =
        "clang -O2 -fobjc-arc -framework Foundation -framework CoreGraphics "
        "-framework QuartzCore -framework AppKit -Wl,-undefined,dynamic_lookup \"" +
        src_m.string() + "\" -o \"" + bin_m.string() + "\" 2>/dev/null";
    if (std::system(cmd.c_str()) != 0) return true;  // Skip if clang unavailable

    MachoLoader loader;
    const auto diag = loader.diagnose(bin_m.string());
    if (!diag.runnable) {
        std::fprintf(stderr, "live_full diagnose not runnable: %s\n", diag.summary.c_str());
        for (const auto& ms : diag.missing_symbols) {
            std::fprintf(stderr, "  missing: %s\n", ms.c_str());
        }
    }
    CHECK(diag.valid);
    CHECK(diag.arch_compatible);
    CHECK(diag.runnable);
    CHECK(diag.objc_class_count == 1);

    std::string work_arg = tmp.path("work").string();
    char arg0[] = "live_full";
    char* argv[] = {arg0, work_arg.data(), nullptr};
    std::string err;
    const int rc = loader.load_and_run(bin_m.string(), 2, argv, &err);
    if (rc != 0) {
        std::fprintf(stderr, "live_full exited with code %d (err: %s)\n", rc, err.c_str());
    }
    CHECK(rc == 0);
    CHECK(err.empty());

    // Verify NSUserDefaults written by the live Mach-O persisted to disk and reloads cleanly!
    reload_user_defaults();
    ObjcClass* ud_cls = finn_objc_getClass("NSUserDefaults");
    ObjcId ud = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(ud_cls), "standardUserDefaults");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(ud, "stringForKey:", nsstring_from_utf8("palette"))) == "Nord");
    CHECK(objc_send_name<std::intptr_t>(ud, "integerForKey:", nsstring_from_utf8("zoom")) == 77);
    CHECK(objc_send_name<signed char>(ud, "boolForKey:", nsstring_from_utf8("antialias")) == 1);

    // 2. Verify honest diagnosis of unimplemented SwiftUI symbol (never faked!)
    const fs::path src_sui = tmp.path("swiftui_probe.c");
    const fs::path bin_sui = tmp.path("swiftui_probe");
    {
        std::ofstream out(src_sui);
        out << "extern void $s7SwiftUI4TextVyACSScfC(void) __asm__(\"_$s7SwiftUI4TextVyACSScfC\");\n"
            << "int main(void) { $s7SwiftUI4TextVyACSScfC(); return 0; }\n";
    }
    const std::string cmd_sui =
        "clang -O2 -Wl,-undefined,dynamic_lookup \"" + src_sui.string() +
        "\" -o \"" + bin_sui.string() + "\" 2>/dev/null";
    if (std::system(cmd_sui.c_str()) == 0) {
        MachoLoader diag_loader;
        const auto d_sui = diag_loader.diagnose(bin_sui.string());
        CHECK(d_sui.valid);
        CHECK(!d_sui.runnable);
        bool saw_swiftui = false;
        for (const auto& s : d_sui.missing_symbols) {
            if (s.find("SwiftUI") != std::string::npos) saw_swiftui = true;
        }
        CHECK(saw_swiftui);
    }

    if (!saved_home.empty()) ::setenv("HOME", saved_home.c_str(), 1);
    reload_user_defaults();
    return true;
}
#endif

// The real C/ObjC/C++/dispatch shims used by downloaded apps must behave, not
// merely exist as names in the loader table.
static bool test_compat_symbols() {
    using namespace finn::darwin;
    init_objc_runtime();
    init_foundation();

    std::unordered_map<std::string, void*> syms;
    register_compat_symbols(&syms);
    CHECK(compat_has_symbol("_NSEqualRects"));
    CHECK(compat_has_symbol("_dispatch_semaphore_create"));
    CHECK(compat_has_symbol("_objc_setAssociatedObject"));
    CHECK(compat_has_symbol("__Znwm"));
    CHECK(!compat_has_symbol("_MTLCreateSystemDefaultDevice"));
    CHECK(syms.count("_NSIntersectionRange") == 1);
    CHECK(syms.count("_NSViewNoIntrinsicMetric") == 1);
    auto keys = nsstring_from_utf8("first, second, third");
    auto one = nsstring_from_utf8("one"), two = nsstring_from_utf8("two"), three = nsstring_from_utf8("three");
    void* binding_symbol = syms["__NSDictionaryOfVariableBindings"];
#if defined(__linux__) && defined(__aarch64__)
    auto bindings = from_void_ptr<ObjcId(*)(ObjcId, ObjcId, std::uintptr_t, std::uintptr_t,
        std::uintptr_t, std::uintptr_t, std::uintptr_t, std::uintptr_t, ...)>(binding_symbol);
    auto named = bindings(keys, one, 0, 0, 0, 0, 0, 0, two, three, nullptr);
#else
    auto bindings = from_void_ptr<ObjcId(*)(ObjcId, ObjcId, ...)>(binding_symbol);
    auto named = bindings(keys, one, two, three, nullptr);
#endif
    CHECK(objc_send_name<ObjcId>(named, "objectForKey:", nsstring_from_utf8("first")) == one);
    CHECK(objc_send_name<ObjcId>(named, "objectForKey:", nsstring_from_utf8("second")) == two);
    CHECK(objc_send_name<ObjcId>(named, "objectForKey:", nsstring_from_utf8("third")) == three);

    // Foundation geometry is computed with real NS behaviour.
    using Point = drawing::Point;
    using Rect = drawing::Rect;
    using Range = DarwinRange;
    auto equal_rects = from_void_ptr<bool(*)(Rect, Rect)>(syms["_NSEqualRects"]);
    auto inset_rect = from_void_ptr<Rect(*)(Rect, double, double)>(syms["_NSInsetRect"]);
    auto union_rect = from_void_ptr<Rect(*)(Rect, Rect)>(syms["_NSUnionRect"]);
    auto point_in_rect = from_void_ptr<bool(*)(Point, Rect)>(syms["_NSPointInRect"]);
    auto intersect_range = from_void_ptr<Range(*)(Range, Range)>(syms["_NSIntersectionRange"]);
    auto string_from_range = from_void_ptr<ObjcId(*)(Range)>(syms["_NSStringFromRange"]);

    Rect a{{0, 0}, {10, 10}};
    Rect b{{5, 5}, {10, 10}};
    CHECK(equal_rects(a, {{0, 0}, {10, 10}}));
    CHECK(!equal_rects(a, b));
    Rect inset = inset_rect(a, 2, 3);
    CHECK(inset.origin.x == 2 && inset.origin.y == 3);
    CHECK(inset.size.width == 6 && inset.size.height == 4);
    Rect uni = union_rect(a, b);
    CHECK(uni.origin.x == 0 && uni.origin.y == 0);
    CHECK(uni.size.width == 15 && uni.size.height == 15);
    CHECK(point_in_rect({5, 5}, a));
    CHECK(!point_in_rect({10, 10}, a));
    Range ri = intersect_range({0, 10}, {5, 10});
    CHECK(ri.location == 5 && ri.length == 5);
    CHECK(intersect_range({0, 2}, {5, 2}).length == 0);
    ObjcId range_str = string_from_range({3, 7});
    CHECK(nsstring_to_utf8(range_str) == "{3, 7}");
    finn_objc_release(range_str);

    // Exported constants are real NSStrings / numbers, not placeholders.
    ObjcId* attr = reinterpret_cast<ObjcId*>(syms["_NSParagraphStyleAttributeName"]);
    CHECK(attr && *attr && nsstring_to_utf8(*attr) == "NSParagraphStyle");
    ObjcId* notif = reinterpret_cast<ObjcId*>(syms["_NSWindowDidResizeNotification"]);
    CHECK(notif && *notif && nsstring_to_utf8(*notif) == "NSWindowDidResizeNotification");
    double* weight = reinterpret_cast<double*>(syms["_NSFontWeightBold"]);
    CHECK(weight && std::fabs(*weight - 0.4) < 1e-6);
    double* light = reinterpret_cast<double*>(syms["_NSFontWeightLight"]);
    CHECK(light && std::fabs(*light + 0.4) < 1e-6);
    double* no_metric = reinterpret_cast<double*>(syms["_NSViewNoIntrinsicMetric"]);
    CHECK(no_metric && *no_metric == -1.0);
    Rect* zero = reinterpret_cast<Rect*>(syms["_NSZeroRect"]);
    CHECK(zero && zero->origin.x == 0 && zero->size.width == 0);

    // Associated objects, selector-backed properties and weak references.
    ObjcClass* obj_cls = finn_objc_getClass("NSObject");
    CHECK(obj_cls != nullptr);
    ObjcId owner = finn_objc_alloc_object(obj_cls);
    ObjcId value = nsstring_from_utf8("associated");
    auto set_assoc = from_void_ptr<void(*)(ObjcId, const void*, ObjcId, int)>(
        syms["_objc_setAssociatedObject"]);
    auto get_assoc = from_void_ptr<ObjcId(*)(ObjcId, const void*)>(
        syms["_objc_getAssociatedObject"]);
    static const char kKey = 'k';
    set_assoc(owner, &kKey, value, 1);
    CHECK(get_assoc(owner, &kKey) == value);
    set_assoc(owner, &kKey, nullptr, 0);
    CHECK(get_assoc(owner, &kKey) == nullptr);

    auto* base = finn_objc_allocateClassPair(obj_cls, "TestPropertyOwner", 2 * sizeof(ObjcId));
    const auto offset = static_cast<std::ptrdiff_t>(obj_cls->instance_size);
    base->object_ivars.emplace("_title", offset);
    finn_objc_registerClassPair(base);
    auto* child = finn_objc_allocateClassPair(base, "TestPropertyChild");
    finn_objc_registerClassPair(child);
    auto instance = finn_objc_alloc_object(child);
    auto* direct = reinterpret_cast<ObjcId*>(reinterpret_cast<char*>(instance) + offset);
    auto setter = finn_sel_registerName("setTitle:");
    auto getter = finn_sel_registerName("title");
    using Set = void (*)(ObjcId, ObjcSel, std::ptrdiff_t, ObjcId, signed char, signed char);
    using Get = ObjcId (*)(ObjcId, ObjcSel, std::ptrdiff_t, signed char);
    using FastSet = void (*)(ObjcId, ObjcSel, ObjcId, std::ptrdiff_t);
    auto set_prop = from_void_ptr<Set>(syms["_objc_setProperty"]);
    auto get_prop = from_void_ptr<Get>(syms["_objc_getProperty"]);
    set_prop(instance, setter, offset, value, 0, 0);
    CHECK(*direct == value && get_prop(instance, getter, offset, 0) == value);
    set_prop(instance, setter, offset, nullptr, 0, 0);
    CHECK(!*direct);
    for (auto key : {"_objc_setProperty_atomic", "_objc_setProperty_nonatomic",
                     "_objc_setProperty_atomic_copy", "_objc_setProperty_nonatomic_copy"}) {
        auto fast = from_void_ptr<FastSet>(syms[key]);
        CHECK(fast);
        fast(instance, setter, value, offset);
        auto pool = finn_objc_autoreleasePoolPush();
        CHECK(*direct == value && get_prop(instance, getter, offset, 1) == value);
        fast(instance, setter, nullptr, offset);
        finn_objc_autoreleasePoolPop(pool);
        CHECK(!*direct);
    }
    for (auto invalid : {-1, 0, 1, int(offset + 8), INT_MAX})
        set_prop(instance, setter, invalid, value, 1, 0);
    CHECK(instance->isa == child && !*direct && !direct[1]);
    auto temporary = finn_objc_alloc_object(obj_cls);
    ObjcId watched = nullptr;
    compat_weak_store(&watched, temporary);
    set_prop(instance, setter, offset, temporary, 1, 0);
    finn_objc_release(temporary);
    CHECK(watched && *direct == watched);
    finn_objc_release(instance);
    CHECK(!watched);

    auto copy_weak = from_void_ptr<void(*)(ObjcId*, ObjcId*)>(syms["_objc_copyWeak"]);
    ObjcId weak = nullptr;
    ObjcId strong = value;
    copy_weak(&weak, &strong);
    CHECK(weak == value);
    finn_objc_release(owner);
    finn_objc_release(value);
    // The weak slot must be zeroed when the object actually dies (checked with
    // a freshly allocated object whose only owner is released).
    ObjcId short_lived = finn_objc_alloc_object(obj_cls);
    ObjcId weak2 = nullptr;
    copy_weak(&weak2, &short_lived);
    CHECK(weak2 == short_lived);
    finn_objc_release(short_lived);
    CHECK(weak2 == nullptr);
    auto store_weak = from_void_ptr<ObjcId(*)(ObjcId*, ObjcId)>(syms["_objc_storeWeak"]);
    auto first = finn_objc_alloc_object(obj_cls);
    auto second = finn_objc_alloc_object(obj_cls);
    CHECK(store_weak(&weak2, first) == first);
    CHECK(store_weak(&weak2, second) == second);
    finn_objc_release(first);
    CHECK(weak2 == second);
    store_weak(&weak2, nullptr);
    auto replacement = finn_objc_alloc_object(obj_cls);
    weak2 = replacement;  // The old slot can be reused once it is unregistered.
    finn_objc_release(second);
    CHECK(weak2 == replacement);
    finn_objc_release(replacement);

    // libdispatch semaphores really block and really wake.
    auto sem_create = from_void_ptr<DispatchSemaphore*(*)(long)>(syms["_dispatch_semaphore_create"]);
    auto sem_signal = from_void_ptr<long(*)(DispatchSemaphore*)>(syms["_dispatch_semaphore_signal"]);
    auto sem_wait = from_void_ptr<long(*)(DispatchSemaphore*, std::uint64_t)>(syms["_dispatch_semaphore_wait"]);
    auto* sem = sem_create(0);
    CHECK(sem != nullptr);
    CHECK(sem_wait(sem, 1) != 0);  // immediate timeout on a zero-count semaphore
    CHECK(sem_signal(sem) == 0);
    CHECK(sem_wait(sem, 1) == 0);
    std::atomic<bool> woken{false};
    std::thread waiter([&] {
        woken.store(sem_wait(sem, ~std::uint64_t{0}) == 0, std::memory_order_relaxed);
    });
    std::this_thread::sleep_for(std::chrono::milliseconds(10));
    CHECK(sem_signal(sem) == 0);
    waiter.join();
    CHECK(woken.load(std::memory_order_relaxed));
    dispatch_semaphore_release(sem);

    // QuartzCore matrix math and monotonic clock.
    using Transform3D = CATransform3D;
    auto media_time = from_void_ptr<double(*)()>(syms["_CACurrentMediaTime"]);
    CHECK(media_time() > 0);
    auto make_scale = from_void_ptr<Transform3D(*)(double, double, double)>(
        syms["_CATransform3DMakeScale"]);
    auto make_translation = from_void_ptr<Transform3D(*)(double, double, double)>(
        syms["_CATransform3DMakeTranslation"]);
    auto concat = from_void_ptr<Transform3D(*)(Transform3D, Transform3D)>(
        syms["_CATransform3DConcat"]);
    CHECK(make_scale != nullptr && make_translation != nullptr && concat != nullptr);
    Transform3D s = make_scale(2, 3, 4);
    CHECK(s.m11 == 2 && s.m22 == 3 && s.m33 == 4 && s.m44 == 1);
    Transform3D t = make_translation(5, 6, 7);
    CHECK(t.m41 == 5 && t.m42 == 6 && t.m43 == 7);
    Transform3D identity = make_scale(1, 1, 1);
    Transform3D st = concat(identity, s);
    CHECK(st.m11 == 2 && st.m22 == 3 && st.m33 == 4 && st.m44 == 1);

    // Host libc / Itanium ABI entries are genuinely bound.
    CHECK(syms.count("_strerror") == 1 && syms["_strerror"] != nullptr);
    CHECK(syms.count("_fseeko") == 1 && syms["_fseeko"] != nullptr);
    CHECK(syms.count("__Znwm") == 1 && syms["__Znwm"] != nullptr);
    CHECK(syms.count("___cxa_throw") == 1 && syms["___cxa_throw"] != nullptr);
    CHECK(syms.count("__Unwind_Resume") == 1 && syms["__Unwind_Resume"] != nullptr);
    CHECK(syms.count("_objc_begin_catch") == 1);

    // Foundation reflection helpers use the real selector/class tables.
    auto class_from_string = from_void_ptr<ObjcId(*)(ObjcId)>(syms["_NSClassFromString"]);
    auto string_from_class = from_void_ptr<ObjcId(*)(ObjcClass*)>(syms["_NSStringFromClass"]);
    auto selector_from_string = from_void_ptr<ObjcSel(*)(ObjcId)>(syms["_NSSelectorFromString"]);
    auto string_from_selector = from_void_ptr<ObjcId(*)(ObjcSel)>(syms["_NSStringFromSelector"]);
    CHECK(class_from_string(nsstring_from_utf8("NSObject")) != nullptr);
    CHECK(class_from_string(nsstring_from_utf8("NoSuchClass")) == nullptr);
    CHECK(nsstring_to_utf8(string_from_class(finn_objc_getClass("NSObject"))) == "NSObject");
    ObjcSel sel = selector_from_string(nsstring_from_utf8("testProperty"));
    CHECK(sel != nullptr && nsstring_to_utf8(string_from_selector(sel)) == "testProperty");

    // NSDivideRect returns real slice/remainder rects.
    auto divide_rect = from_void_ptr<void(*)(Rect, Rect*, Rect*, double, std::size_t)>(
        syms["_NSDivideRect"]);
    Rect slice{}, remainder{};
    divide_rect({{0, 0}, {10, 10}}, &slice, &remainder, 3, 0);
    CHECK(slice.origin.x == 0 && slice.size.width == 3);
    CHECK(remainder.origin.x == 3 && remainder.size.width == 7);
    divide_rect({{3, 4}, {10, 20}}, &slice, &remainder, 24, 3);
    CHECK(slice.origin.y == 4 && slice.size.height == 20 && remainder.size.height == 0);
    divide_rect({{3, 4}, {10, 20}}, &slice, &remainder, -2, 2);
    CHECK(slice.origin.x == 15 && slice.size.width == -2 && remainder.size.width == 12);
    auto fpclass = from_void_ptr<int(*)(double)>(syms["__fpclassifyd"]);
    CHECK(fpclass(0.0) == FP_ZERO);
    CHECK(fpclass(1.0) == FP_NORMAL);
    return true;
}

bool test_window_toolbar() {
    using namespace finn::darwin;
    auto* pool = finn_objc_autoreleasePoolPush();
    static ObjcId identifiers;
    static std::intptr_t clicked;
    auto cls = [](const char* name) { return reinterpret_cast<ObjcId>(finn_objc_getClass(name)); };
    auto* delegate = finn_objc_allocateClassPair(finn_objc_getClass("NSObject"), "TestToolbarDelegate");
    CHECK(delegate);
    auto names = +[](ObjcId, ObjcSel, ObjcId) { return identifiers; };
    for (auto name : {"toolbarDefaultItemIdentifiers:", "toolbarSelectableItemIdentifiers:"})
        CHECK(finn_class_addMethod(delegate, finn_sel_registerName(name), test_to_imp(names)));
    auto build = +[](ObjcId self, ObjcSel, ObjcId, ObjcId id, signed char insert) -> ObjcId {
        if (!insert) return nullptr;
        auto entry = finn_objc_alloc_object(finn_objc_getClass("NSToolbarItem"));
        objc_send_name<ObjcId>(entry, "initWithItemIdentifier:", id);
        objc_send_name<void>(entry, "setTarget:", self);
        objc_send_name<void>(entry, "setAction:", finn_sel_registerName("pick:"));
        objc_send_name<void>(entry, "setTag:", objc_send_name<std::intptr_t>(identifiers, "indexOfObject:", id));
        return finn_objc_autorelease(entry);
    };
    CHECK(finn_class_addMethod(delegate,
        finn_sel_registerName("toolbar:itemForItemIdentifier:willBeInsertedIntoToolbar:"), test_to_imp(build)));
    CHECK(finn_class_addMethod(delegate, finn_sel_registerName("pick:"), test_to_imp(
        +[](ObjcId, ObjcSel, ObjcId sender) { clicked = objc_send_name<std::intptr_t>(sender, "tag"); })));
    finn_objc_registerClassPair(delegate);
    auto target = finn_objc_alloc_object(delegate);
    auto window = objc_send_name<ObjcId>(cls("NSWindow"), "new");
    auto bar = objc_send_name<ObjcId>(objc_send_name<ObjcId>(cls("NSToolbar"), "alloc"),
                                      "initWithIdentifier:", nsstring_from_utf8("preferences"));
    CHECK(bar && window);
    objc_send_name<void>(bar, "setDelegate:", target);
    CHECK(!objc_send_name<ObjcId>(bar, "visibleItems"));
    identifiers = objc_send_name<ObjcId>(cls("NSMutableArray"), "new");
    for (const char* name : {"Files", "Layout"})
        objc_send_name<void>(identifiers, "addObject:", nsstring_from_utf8(name));
    objc_send_name<void>(bar, "setSelectedItemIdentifier:", nsstring_from_utf8("Files"));
    objc_send_name<void>(window, "setToolbar:", bar);
    CHECK(objc_send_name<ObjcId>(window, "toolbar") == bar);
    auto entries = toolbar_entries(bar);
    CHECK(entries.size() == 2 && entries[0].selected && !entries[1].selected);
    CHECK(entries[1].label == "Layout" && entries[1].enabled);
    auto items = objc_send_name<ObjcId>(bar, "items");
    auto second = objc_send_name<ObjcId>(items, "objectAtIndex:", std::size_t{1});
    CHECK(second && objc_send_name<ObjcId>(second, "toolbar") == bar);
    clicked = -1;
    objc_send_name<void>(second, "setEnabled:", static_cast<signed char>(0));
    CHECK(!activate_toolbar_item(bar, 1) && clicked == -1);
    CHECK(!activate_toolbar_item(bar, 2));
    objc_send_name<void>(second, "setEnabled:", static_cast<signed char>(1));
    CHECK(activate_toolbar_item(bar, 1) && clicked == 1);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(bar, "selectedItemIdentifier")) == "Layout");
    objc_send_name<void>(bar, "setSelectedItemIdentifier:", nsstring_from_utf8("Files"));
    CHECK(toolbar_entries(bar)[0].selected && clicked == 1);
    finn_objc_release(target);
    CHECK(!activate_toolbar_item(bar, 0));
    objc_send_name<void>(window, "setToolbar:", ObjcId{});
    CHECK(!objc_send_name<ObjcId>(window, "toolbar"));
    for (auto obj : {bar, identifiers, window}) finn_objc_release(obj);
    identifiers = nullptr;
    finn_objc_autoreleasePoolPop(pool);
    return true;
}

bool test_appkit_boxes() {
    using namespace finn::darwin;
    auto* cls = finn_objc_getClass("NSBox");
    CHECK(cls && cls->superclass == finn_objc_getClass("NSView"));
    ObjcId box = objc_send_name<ObjcId>(finn_objc_alloc_object(cls), "initWithFrame:",
                                        drawing::Rect{{0, 0}, {80, 5}});
    CHECK(objc_send_name<double>(box, "borderWidth") == 1);
    CHECK(objc_send_name<double>(box, "cornerRadius") == 0);
    objc_send_name<void>(box, "setBoxType:", std::uintptr_t{2});
    CHECK(objc_send_name<std::uintptr_t>(box, "boxType") == 2);
    objc_send_name<void>(box, "setBoxType:", std::uintptr_t{4});
    objc_send_name<void>(box, "setCornerRadius:", 2.5);
    objc_send_name<void>(box, "setBorderWidth:", 0.5);
    CHECK(objc_send_name<double>(box, "cornerRadius") == 2.5);
    CHECK(objc_send_name<double>(box, "borderWidth") == 0.5);
    const auto fill = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSColor")),
                                             "blackColor");
    CHECK(fill);
    objc_send_name<void>(box, "setFillColor:", fill);
    CHECK(objc_send_name<ObjcId>(box, "fillColor") == fill);
    CHECK(objc_send_name<ObjcId>(box, "borderColor") != fill);
    finn_objc_release(fill);
    finn_objc_release(box);
    return true;
}

bool test_appkit_grid() {
    using namespace finn::darwin;
    using drawing::Rect;
    using drawing::Size;
    auto pool = finn_objc_autoreleasePoolPush();
    auto cls = [](const char* name) { return reinterpret_cast<ObjcId>(finn_objc_getClass(name)); };
    auto view = [&](double w, double h) {
        return objc_send_name<ObjcId>(objc_send_name<ObjcId>(cls("NSView"), "alloc"),
                                     "initWithFrame:", Rect{{0, 0}, {w, h}});
    };
    auto list = [&](std::initializer_list<ObjcId> values) {
        return objc_send_name<ObjcId>(cls("NSArray"), "arrayWithObjects:count:", values.begin(), values.size());
    };
    auto a = view(40, 20), b = view(24, 30), c = view(60, 10);
    auto grid = objc_send_name<ObjcId>(cls("NSGridView"), "gridViewWithViews:", list({list({a, b}), list({c})}));
    CHECK(grid && objc_send_name<std::intptr_t>(grid, "numberOfRows") == 2);
    CHECK(objc_send_name<std::intptr_t>(grid, "numberOfColumns") == 2);
    auto cell = [&](std::intptr_t x, std::intptr_t y) {
        return objc_send_name<ObjcId>(grid, "cellAtColumnIndex:rowIndex:", x, y);
    };
    auto first = cell(0, 0);
    CHECK(objc_send_name<ObjcId>(first, "contentView") == a);
    CHECK(cell(1, 1) && !objc_send_name<ObjcId>(cell(1, 1), "contentView"));
    CHECK(!cell(2, 0) && !cell(0, -1));
    CHECK(objc_send_name<Size>(grid, "intrinsicContentSize").width == 90);
    objc_send_name<void>(grid, "setColumnSpacing:", 8.);
    objc_send_name<void>(grid, "setRowSpacing:", 5.);
    auto size = objc_send_name<Size>(grid, "fittingSize");
    CHECK(size.width == 92 && size.height == 45);
    objc_send_name<void>(grid, "setFrame:", Rect{{0, 0}, size});
    auto frame = [](ObjcId s) { return objc_send_name<Rect>(s, "frame"); };
    CHECK(frame(a).origin.y == 20 && frame(b).origin.x == 68 && frame(c).origin.y == 0);
    objc_send_name<void>(grid, "moveColumnAtIndex:toIndex:", std::intptr_t{0}, std::intptr_t{1});
    CHECK(cell(1, 0) == first && frame(a).origin.x == 32 && frame(c).origin.x == 32);
    objc_send_name<void>(grid, "moveColumnAtIndex:toIndex:", std::intptr_t{1}, std::intptr_t{0});
    CHECK(cell(0, 0) == first && frame(c).origin.x == 0);
    CHECK(!objc_send_name<ObjcId>(cls("NSGridView"), "gridViewWithViews:", list({list({a, a})})));
    CHECK(objc_send_name<ObjcId>(a, "superview") == grid);
    auto checkbox = objc_send_name<ObjcId>(cls("NSButton"), "checkboxWithTitle:target:action:",
                                          nsstring_from_utf8("Sat"), ObjcId{}, ObjcSel{});
    objc_send_name<void>(checkbox, "setState:", std::intptr_t{64});
    CHECK(objc_send_name<std::intptr_t>(checkbox, "state") == 1);
    auto target = objc_send_name<ObjcId>(cls("NSMutableArray"), "new");
    CHECK(objc_send_name<signed char>(checkbox, "sendAction:to:", finn_sel_registerName("addObject:"), target));
    CHECK(objc_send_name<ObjcId>(target, "firstObject") == checkbox);
    CHECK(!objc_send_name<signed char>(checkbox, "sendAction:to:", finn_sel_registerName("missing:"), target));
    for (auto obj : {a, b, c, target}) finn_objc_release(obj);
    finn_objc_autoreleasePoolPop(pool);
    return true;
}

bool test_controller_hierarchy() {
    using namespace finn::darwin;
    init_foundation();
    auto* pool = finn_objc_autoreleasePoolPush();
    auto cls = [](const char* name) { return reinterpret_cast<ObjcId>(finn_objc_getClass(name)); };
    auto fresh = [&](const char* name) { return objc_send_name<ObjcId>(cls(name), "new"); };
    auto parent = fresh("NSViewController"), first = fresh("NSViewController");
    auto second = fresh("NSViewController");
    auto source = fresh("NSMutableArray");
    CHECK(parent && first && second && source);
    objc_send_name<void>(first, "setTitle:", nsstring_from_utf8("Pages"));
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(first, "title")) == "Pages");
    for (auto child : {first, second}) objc_send_name<void>(source, "addObject:", child);
    objc_send_name<void>(parent, "setChildViewControllers:", source);
    objc_send_name<void>(source, "removeAllObjects");
    auto children = objc_send_name<ObjcId>(parent, "childViewControllers");
    CHECK(objc_send_name<std::size_t>(children, "count") == 2);
    CHECK(objc_send_name<ObjcId>(first, "parentViewController") == parent);
    objc_send_name<void>(source, "addObject:", parent);
    objc_send_name<void>(first, "setChildViewControllers:", source);
    CHECK(!objc_send_name<ObjcId>(parent, "parentViewController"));
    auto view = objc_send_name<ObjcId>(first, "view");
    auto root = objc_send_name<ObjcId>(parent, "view");
    CHECK(view && root);
    objc_send_name<void>(root, "addSubview:", view);
    objc_send_name<void>(view, "setAlphaValue:", 0.5);
    CHECK(objc_send_name<double>(view, "alphaValue") == 0.5);
    CHECK(objc_send_name<ObjcId>(view, "superview") == root);
    objc_send_name<void>(view, "removeFromSuperview");
    CHECK(!objc_send_name<ObjcId>(view, "superview"));
    auto checkbox = objc_send_name<ObjcId>(cls("NSButton"), "checkboxWithTitle:target:action:",
                                           nsstring_from_utf8("Labels"), ObjcId{}, ObjcSel{});
    CHECK(checkbox && objc_send_name<std::uintptr_t>(checkbox, "buttonType") == 3);
    objc_send_name<void>(checkbox, "performClick:", ObjcId{});
    CHECK(objc_send_name<std::intptr_t>(checkbox, "state") == 1);
    objc_send_name<void>(checkbox, "setEnabled:", static_cast<signed char>(0));
    objc_send_name<void>(checkbox, "performClick:", ObjcId{});
    CHECK(objc_send_name<std::intptr_t>(checkbox, "state") == 1);
    auto format = fresh("NSNumberFormatter");
    auto numeric = fresh("NSTextField");
    objc_send_name<void>(numeric, "setFormatter:", format);
    finn_objc_release(format);
    CHECK(objc_send_name<ObjcId>(numeric, "formatter") == format);
    objc_send_name<void>(format, "setFormat:", nsstring_from_utf8("00"));
    objc_send_name<void>(format, "setFormatWidth:", std::size_t{2});
    objc_send_name<void>(format, "setPaddingCharacter:", nsstring_from_utf8("0"));
    objc_send_name<void>(format, "setAllowsFloats:", static_cast<signed char>(0));
    objc_send_name<void>(format, "setMaximumSignificantDigits:", std::size_t{2});
    objc_send_name<void>(format, "setMaximumIntegerDigits:", std::size_t{2});
    CHECK(!objc_send_name<signed char>(format, "allowsFloats"));
    auto formatted = [&](std::intptr_t n) {
        objc_send_name<void>(numeric, "setIntegerValue:", n);
        return nsstring_to_utf8(objc_send_name<ObjcId>(numeric, "stringValue"));
    };
    CHECK(formatted(0) == "00" && formatted(9) == "09" && formatted(59) == "59");
    CHECK(formatted(-3) == "-03" && formatted(123) == "20");
    objc_send_name<void>(numeric, "setFormatter:", ObjcId{});
    CHECK(formatted(9) == "9");
    finn_objc_release(numeric);

    auto popup = fresh("NSPopUpButton");
    auto names = fresh("NSMutableArray");
    for (auto text : {"Left", "Right"}) objc_send_name<void>(names, "addObject:", nsstring_from_utf8(text));
    auto bound = fresh("NSPopUpButton");
    auto items = fresh("NSArrayController");
    auto data = fresh("NSMutableDictionary");
    auto content = nsstring_from_utf8("choices");
    objc_send_name<void>(items, "bind:toObject:withKeyPath:options:",
        nsstring_from_utf8("contentArray"), data, content, ObjcId{});
    objc_send_name<void>(bound, "bind:toObject:withKeyPath:options:",
        nsstring_from_utf8("content"), items, nsstring_from_utf8("arrangedObjects"), ObjcId{});
    CHECK(!objc_send_name<signed char>(bound, "isEnabled"));
    objc_send_name<void>(data, "setValue:forKey:", names, content);
    CHECK(objc_send_name<signed char>(bound, "isEnabled"));
    CHECK(objc_send_name<std::intptr_t>(bound, "numberOfItems") == 2);
    objc_send_name<void>(bound, "setTitle:", nsstring_from_utf8("Right"));
    CHECK(objc_send_name<std::intptr_t>(bound, "indexOfSelectedItem") == 1);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(bound, "titleOfSelectedItem")) == "Right");
    objc_send_name<void>(items, "setContent:", ObjcId{});
    CHECK(!objc_send_name<signed char>(bound, "isEnabled"));
    CHECK(objc_send_name<std::intptr_t>(bound, "numberOfItems") == 0);
    finn_objc_release(bound);
    finn_objc_release(items);
    finn_objc_release(data);
    auto segments = objc_send_name<ObjcId>(cls("NSSegmentedControl"),
        "segmentedControlWithLabels:trackingMode:target:action:", names, std::intptr_t{0}, ObjcId{}, ObjcSel{});
    CHECK(segments && objc_send_name<std::intptr_t>(segments, "segmentCount") == 2);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(segments, "labelForSegment:", std::intptr_t{1})) == "Right");
    objc_send_name<void>(segments, "setSelectedSegment:", std::intptr_t{1});
    objc_send_name<void>(segments, "setSelectedSegment:", std::intptr_t{2});
    CHECK(objc_send_name<std::intptr_t>(segments, "selectedSegment") == 1);
    objc_send_name<void>(segments, "setWidth:forSegment:", 32., std::intptr_t{0});
    CHECK(objc_send_name<double>(segments, "widthForSegment:", std::intptr_t{0}) == 32.);
    objc_send_name<void>(segments, "setEnabled:forSegment:", static_cast<signed char>(0), std::intptr_t{1});
    CHECK(!objc_send_name<signed char>(segments, "isEnabledForSegment:", std::intptr_t{1}));
    auto model = fresh("NSMutableDictionary");
    auto key = nsstring_from_utf8("index");
    objc_send_name<void>(model, "setObject:forKey:",
        objc_send_name<ObjcId>(cls("NSNumber"), "numberWithInt:", 0), key);
    objc_send_name<void>(segments, "bind:toObject:withKeyPath:options:",
                         nsstring_from_utf8("selectedIndex"), model, key, ObjcId{});
    CHECK(objc_send_name<std::intptr_t>(segments, "selectedSegment") == 0);
    finn_objc_release(model);
    objc_send_name<void>(popup, "addItemsWithTitles:", names);
    CHECK(objc_send_name<std::intptr_t>(popup, "numberOfItems") == 2);
    auto option = objc_send_name<ObjcId>(popup, "itemAtIndex:", std::intptr_t{1});
    CHECK(option && !objc_send_name<signed char>(option, "isSeparatorItem"));
    objc_send_name<void>(option, "setTag:", std::intptr_t{42});
    CHECK(objc_send_name<signed char>(popup, "selectItemWithTag:", std::intptr_t{42}));
    CHECK(objc_send_name<ObjcId>(popup, "selectedItem") == option);
    CHECK(!objc_send_name<signed char>(popup, "selectItemWithTag:", std::intptr_t{77}));
    CHECK(objc_send_name<std::intptr_t>(popup, "selectedTag") == 42);
    CHECK(objc_send_name<std::intptr_t>(popup, "indexOfSelectedItem") == 1);
    objc_send_name<void>(option, "setPreferredImageVisibility:", std::intptr_t{2});
    CHECK(objc_send_name<std::intptr_t>(option, "preferredImageVisibility") == 2);
    finn_objc_release(popup);
    finn_objc_release(names);
    auto width = objc_send_name<ObjcId>(objc_send_name<ObjcId>(view, "widthAnchor"),
                                        "constraintEqualToConstant:", 170.);
    objc_send_name<void>(width, "setActive:", static_cast<signed char>(1));
    CHECK(objc_send_name<drawing::Size>(view, "fittingSize").width == 170);
    CHECK(objc_send_name<drawing::Rect>(view, "frame").size.width == 0);
    auto panel = objc_send_name<ObjcId>(objc_send_name<ObjcId>(cls("NSPanel"), "alloc"),
        "initWithContentRect:styleMask:backing:defer:", drawing::Rect{},
        std::uintptr_t{0}, std::uintptr_t{2}, static_cast<signed char>(0));
    objc_send_name<void>(panel, "setContentView:", view);
    for (double expected : {170., 195., 170.}) {
        objc_send_name<void>(width, "setConstant:", expected);
        objc_send_name<void>(panel, "layoutIfNeeded");
        CHECK(objc_send_name<drawing::Rect>(panel, "frame").size.width == expected);
    }
    finn_objc_release(panel);
    objc_send_name<void>(parent, "setChildViewControllers:", ObjcId{});
    CHECK(!objc_send_name<ObjcId>(second, "parentViewController"));
    for (auto obj : {parent, first, second, source}) finn_objc_release(obj);
    finn_objc_autoreleasePoolPop(pool);
    return true;
}

bool test_cocoa_alerts() {
    using namespace finn::darwin;
    auto* pool = finn_objc_autoreleasePoolPush();
    auto* klass = reinterpret_cast<ObjcId>(finn_objc_getClass("NSAlert"));
    auto alert = objc_send_name<ObjcId>(klass, "new");
    CHECK(alert);
    auto first = nsstring_from_utf8("Keep");
    auto second = nsstring_from_utf8("Discard");
    objc_send_name<void>(alert, "setMessageText:", first);
    objc_send_name<void>(alert, "setInformativeText:", second);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(alert, "messageText")) == "Keep");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(alert, "informativeText")) == "Discard");
    auto keep = objc_send_name<ObjcId>(alert, "addButtonWithTitle:", first);
    auto discard = objc_send_name<ObjcId>(alert, "addButtonWithTitle:", second);
    CHECK(keep && discard && keep != discard);
    objc_send_name<void>(discard, "setEnabled:", static_cast<signed char>(0));
    auto buttons = objc_send_name<ObjcId>(alert, "buttons");
    CHECK(objc_send_name<std::size_t>(buttons, "count") == 2);
    CHECK(objc_send_name<ObjcId>(buttons, "objectAtIndex:", std::size_t{0}) == keep);
    CHECK(objc_send_name<ObjcId>(buttons, "objectAtIndex:", std::size_t{1}) == discard);
    CHECK(objc_send_name<signed char>(keep, "isEnabled"));
    CHECK(!objc_send_name<signed char>(discard, "isEnabled"));
    finn_objc_release(first);
    finn_objc_release(second);
    finn_objc_release(alert);
    finn_objc_autoreleasePoolPop(pool);
    CHECK(!finn_objc_try_retain(discard));
    return true;
}

bool test_cocoa_timers() {
    using namespace finn::darwin;
    auto* pool = finn_objc_autoreleasePoolPush();
    auto* timer_class = reinterpret_cast<ObjcId>(finn_objc_getClass("NSTimer"));
    auto* date_class = reinterpret_cast<ObjcId>(finn_objc_getClass("NSDate"));
    auto* klass = finn_objc_allocateClassPair(finn_objc_getClass("NSObject"), "FinnTimerTarget");
    auto sel = finn_sel_registerName("tick:");
    static int fired = 0;
    CHECK(finn_class_addMethod(klass, sel, test_to_imp(+[](ObjcId target, ObjcSel, ObjcId timer) {
        objc_send_name<void>(timer, "invalidate");
        if (auto live = finn_objc_try_retain(target)) {
            ++fired;
            finn_objc_release(live);
        }
    })));
    finn_objc_registerClassPair(klass);
    auto target = finn_objc_alloc_object(klass);
    auto timer = objc_send_name<ObjcId>(timer_class, "scheduledTimerWithTimeInterval:target:selector:userInfo:repeats:",
                                       60.0, target, sel, ObjcId{}, static_cast<signed char>(1));
    finn_objc_release(target);
    auto first = objc_send_name<ObjcId>(timer, "fireDate");
    const double remaining = objc_send_name<double>(first, "timeIntervalSinceNow");
    CHECK(remaining > 50 && remaining <= 60);
    auto past = objc_send_name<ObjcId>(date_class, "dateWithTimeIntervalSince1970:", -125.25);
    objc_send_name<void>(timer, "setFireDate:", past);
    CHECK(objc_send_name<double>(objc_send_name<ObjcId>(timer, "fireDate"), "timeIntervalSince1970") == -125.25);
    CHECK(objc_send_name<double>(first, "timeIntervalSince1970") > 0);
    objc_send_name<void>(timer, "fire");
    CHECK(!objc_send_name<signed char>(timer, "isValid") && fired == 1);
    objc_send_name<void>(timer, "fire");
    CHECK(fired == 1 && !finn_objc_try_retain(target));
    auto once = objc_send_name<ObjcId>(timer_class, "alloc");
    once = objc_send_name<ObjcId>(once, "initWithFireDate:interval:target:selector:userInfo:repeats:",
                                 past, 3.0, ObjcId{}, ObjcSel{}, ObjcId{}, static_cast<signed char>(0));
    CHECK(objc_send_name<double>(objc_send_name<ObjcId>(once, "fireDate"), "timeIntervalSince1970") == -125.25);
    objc_send_name<void>(once, "fire");
    CHECK(!objc_send_name<signed char>(once, "isValid"));
    finn_objc_release(once);
    finn_objc_release(past);
    finn_objc_autoreleasePoolPop(pool);
    return true;
}

bool test_escaping_blocks() {
    using namespace finn::darwin;
    std::unordered_map<std::string, void*> symbols;
    register_objc_symbols(&symbols);
    register_workspace_shims(&symbols);
    auto copy = from_void_ptr<void* (*)(const void*)>(symbols.at("__Block_copy"));
    auto release = from_void_ptr<void (*)(const void*)>(symbols.at("__Block_release"));
    struct Closure {
        DarwinBlockLayout header;
        ObjcId value;
        int* owners;
        void (*action)(void*) = nullptr;
        void* context = nullptr;
        std::promise<int>* disposed = nullptr;
    };
    struct Descriptor {
        std::uintptr_t reserved;
        std::size_t size;
        void (*copy)(void*, const void*);
        void (*dispose)(const void*);
    } descriptor{0, sizeof(Closure),
        +[](void* p, const void*) {
            auto* c = static_cast<Closure*>(p);
            ++*c->owners;
            finn_objc_retain(c->value);
        },
        +[](const void* p) {
            auto* c = static_cast<const Closure*>(p);
            --*c->owners;
            finn_objc_release(c->value);
            if (c->disposed) c->disposed->set_value(*c->owners);
        }};
    int owners = 0;
    auto make = [&] {
        Closure local{{symbols.at("__NSConcreteStackBlock"), 1 << 25, 0, nullptr, &descriptor},
                      nsstring_from_utf8("Inside the callback"), &owners};
        auto handler = own_block(&local);
        finn_objc_release(local.value);
        return handler;
    };
    auto handler = make();
    CHECK(handler && owners == 1 && handler->isa == symbols.at("__NSConcreteMallocBlock"));
    auto* second = static_cast<Closure*>(copy(handler.get()));
    CHECK(second && &second->header == handler.get() && owners == 1);
    handler.reset();
    CHECK(owners == 1 && nsstring_to_utf8(second->value) == "Inside the callback");
    auto third = objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(second), "copy");
    CHECK(third == reinterpret_cast<ObjcId>(second));
    release(second);
    CHECK(owners == 1);
    finn_objc_release(third);
    CHECK(owners == 0);

    register_libsystem_symbols(&symbols);
    auto dispatch = [&](const char* name) {
        return from_void_ptr<void (*)(void*)>(symbols.at(name));
    };
    auto drop = dispatch("_dispatch_release");
    auto group_create = from_void_ptr<void* (*)()>(symbols.at("_dispatch_group_create"));
    auto notify = from_void_ptr<void (*)(void*, void*, void*)>(symbols.at("_dispatch_group_notify"));
    auto invoke = +[](void* p) {
        auto* c = static_cast<Closure*>(p);
        c->action(c->context);
    };
    int delivered = 0;
    Closure callback{{symbols.at("__NSConcreteStackBlock"), 1 << 25, 0,
                      reinterpret_cast<void (*)(void*, ...)>(invoke), &descriptor}, nullptr, &owners,
                     +[](void* n) { ++*static_cast<int*>(n); }, &delivered};
    auto* group = group_create();
    CHECK(group);
    notify(group, nullptr, &callback);
    CHECK(delivered == 1 && owners == 0);
    dispatch("_dispatch_group_enter")(group);
    notify(group, nullptr, &callback);
    CHECK(delivered == 1 && owners == 1);
    drop(group);
    dispatch("_dispatch_group_leave")(group);
    CHECK(delivered == 2 && owners == 0);

    auto source_create = from_void_ptr<void* (*)(const void*, std::uintptr_t, std::uint64_t, void*)>(
        symbols.at("_dispatch_source_create"));
    auto timer = [&] { return source_create(symbols.at("__dispatch_source_type_timer"), 0, 0, nullptr); };
    auto install = from_void_ptr<void (*)(void*, void*)>(symbols.at("_dispatch_source_set_event_handler"));
    auto arm = from_void_ptr<void (*)(void*, std::uint64_t, std::uint64_t, std::uint64_t)>(
        symbols.at("_dispatch_source_set_timer"));
    auto cancel = dispatch("_dispatch_source_cancel");
    auto resume = dispatch("_dispatch_resume");
    auto* src = timer();
    CHECK(src);
    install(src, &callback);
    install(src, &callback);
    CHECK(owners == 1);
    cancel(src);
    CHECK(owners == 0);
    install(src, &callback);
    CHECK(owners == 0);
    drop(src);

    src = timer();
    install(src, &callback);
    dispatch("_dispatch_retain")(src);
    drop(src);
    CHECK(owners == 1);
    finn_objc_release(static_cast<ObjcId>(src));
    CHECK(owners == 0);

    // A dormant timer can be armed after resume. Its handler may relinquish
    // the last handle even while the worker still uses the block's captures.
    std::promise<int> disposed;
    auto result = disposed.get_future();
    src = timer();
    callback.action = drop;
    callback.context = src;
    callback.disposed = &disposed;
    install(src, &callback);
    arm(src, ~std::uint64_t{0}, 0, 0);
    resume(src);
    CHECK(result.wait_for(std::chrono::milliseconds(10)) == std::future_status::timeout);
    arm(src, 0, ~std::uint64_t{0}, 0);
    CHECK(result.wait_for(std::chrono::seconds(3)) == std::future_status::ready);
    CHECK(result.get() == 0 && owners == 0);
    descriptor.size = sizeof(DarwinBlockLayout) - 1;
    Closure invalid{{symbols.at("__NSConcreteStackBlock"), 0, 0, nullptr, &descriptor}, nullptr, nullptr};
    CHECK(!copy(&invalid));
    invalid.header.isa = symbols.at("__NSConcreteGlobalBlock");
    CHECK(copy(&invalid) == &invalid);
    release(&invalid);

    auto assign = from_void_ptr<void (*)(void*, const void*, int)>(symbols.at("__Block_object_assign"));
    auto dispose = from_void_ptr<void (*)(const void*, int)>(symbols.at("__Block_object_dispose"));
    struct Byref {
        void* isa;
        Byref* forwarding;
        int flags;
        std::uint32_t size;
        void (*keep)(void*, void*);
        void (*destroy)(void*);
        int* owners;
        int value;
    } initial{nullptr, nullptr, 1 << 25, sizeof(Byref),
        +[](void* p, void*) { ++*static_cast<Byref*>(p)->owners; },
        +[](void* p) { --*static_cast<Byref*>(p)->owners; }, &owners, 9};
    initial.forwarding = &initial;
    Byref *first = nullptr, *other = nullptr;
    assign(&first, &initial, 8);
    CHECK(first && first != &initial && initial.forwarding == first);
    assign(&other, first, 8);
    CHECK(other == first && owners == 1);
    first->value++;
    dispose(&initial, 8);
    dispose(first, 8);
    CHECK(owners == 1 && other->value == 10);
    dispose(other, 8);
    CHECK(owners == 0);
    return true;
}

bool test_notification_blocks() {
    using namespace finn::darwin;
    init_foundation();
    auto cls = reinterpret_cast<ObjcId>(finn_objc_getClass("NSNotificationCenter"));
    auto center = objc_send_name<ObjcId>(cls, "new");
    auto other = objc_send_name<ObjcId>(cls, "defaultCenter");
    auto name = nsstring_from_utf8("Tick");
    auto sender = nsstring_from_utf8("Timer");
    auto pool = finn_objc_autoreleasePoolPush();
    int delivered = 0;
    ObjcId once = nullptr;
    struct Callback {
        DarwinBlockLayout block;
        ObjcId center;
        ObjcId* once;
        int* delivered;
    };
    auto invoke = +[](void* raw, ObjcId notification) {
        auto* cb = static_cast<Callback*>(raw);
        if (*cb->once) {
            objc_send_name<void>(cb->center, "removeObserver:", *cb->once);
            *cb->once = nullptr;
            objc_send_name<void>(cb->center, "postNotification:", notification);
        }
        if (nsstring_to_utf8(objc_send_name<ObjcId>(notification, "name")) == "Tick")
            ++*cb->delivered;
    };
    // Reusing the same heap block must still give independent tokens.
    std::uintptr_t descriptor[] = {0, sizeof(Callback)};
    Callback local{{}, center, &once, &delivered};
    local.block.descriptor = descriptor;
    std::memcpy(&local.block.invoke, &invoke, sizeof(invoke));
    auto heap = own_block(&local);
    CHECK(heap);
    auto add = [&](ObjcId queue) {
        return objc_send_name<ObjcId>(center, "addObserverForName:object:queue:usingBlock:",
                                     name, sender, queue, heap.get());
    };
    if (!finn_objc_getClass("NSOperationQueue")) register_carbon_classes();
    auto queues = reinterpret_cast<ObjcId>(finn_objc_getClass("NSOperationQueue"));
    auto main_queue = objc_send_name<ObjcId>(queues, "mainQueue");
    CHECK(main_queue && !add(sender));
    once = add(nullptr);
    auto second = add(main_queue);
    CHECK(once && second && once != second);
    heap.reset();
    finn_objc_autoreleasePoolPop(pool);
    pool = finn_objc_autoreleasePoolPush();
    objc_send_name<void>(other, "postNotificationName:object:", name, sender);
    objc_send_name<void>(center, "postNotificationName:object:", name, nullptr);
    CHECK(delivered == 0);
    objc_send_name<void>(center, "postNotificationName:object:", name, sender);
    CHECK(!once && delivered == 3);
    objc_send_name<void>(center, "removeObserver:name:object:", second, name, sender);
    objc_send_name<void>(center, "postNotificationName:object:", name, sender);
    CHECK(delivered == 3);
    bool ran = false, dispatched = false;
    std::thread worker([&] {
        dispatched = darwin_run_on_main_sync([&] { ran = true; });
    });
    worker.join();
    CHECK(!dispatched && !ran);
    finn_objc_autoreleasePoolPop(pool);
    finn_objc_release(center);
    finn_objc_release(sender);
    finn_objc_release(name);
    return true;
}

bool test_cocoa_blocks() {
    using namespace finn::darwin;
    init_foundation();
    auto* pool = finn_objc_autoreleasePoolPush();
    auto klass = reinterpret_cast<ObjcId>(finn_objc_getClass("NSAnimationContext"));
    CHECK(klass);
    auto context = objc_send_name<ObjcId>(klass, "currentContext");
    CHECK(context);
    struct Callback {
        DarwinBlockLayout block{};
        ObjcId klass;
        ObjcId outer;
        int stage;
    };
    Callback changes{{}, klass, context, 0}, done{{}, klass, context, 0};
    auto update = +[](void* raw, ObjcId current) {
        auto& info = *static_cast<Callback*>(raw);
        if (!current || current == info.outer ||
            objc_send_name<ObjcId>(info.klass, "currentContext") != current) return;
        objc_send_name<void>(current, "setDuration:", 0.5);
        if (objc_send_name<double>(current, "duration") == 0.5) ++info.stage;
    };
    auto completion = +[](void* raw) {
        auto& info = *static_cast<Callback*>(raw);
        if (objc_send_name<ObjcId>(info.klass, "currentContext") == info.outer) ++info.stage;
    };
    std::memcpy(&changes.block.invoke, &update, sizeof(update));
    std::memcpy(&done.block.invoke, &completion, sizeof(completion));
    objc_send_name<void>(klass, "runAnimationGroup:completionHandler:", &changes, &done);
    CHECK(changes.stage == 1 && done.stage == 1);
    objc_send_name<void>(klass, "runAnimationGroup:", &changes);
    CHECK(changes.stage == 2 && done.stage == 1);
    CHECK(objc_send_name<ObjcId>(klass, "currentContext") == context);
    auto* array = reinterpret_cast<ObjcId>(finn_objc_getClass("NSArray"));
    ObjcId names[] = {nsstring_from_utf8("first"), nsstring_from_utf8("other")};
    auto list = objc_send_name<ObjcId>(array, "arrayWithObjects:count:", names, std::size_t{2});
    CHECK(objc_send_name<std::size_t>(list, "indexOfObject:", nsstring_from_utf8("other")) == 1);
    CHECK(objc_send_name<std::size_t>(list, "indexOfObject:", nsstring_from_utf8("third")) == INTPTR_MAX);
    auto match = +[](void* raw, ObjcId obj, std::size_t i, signed char* stop) -> signed char {
        auto& info = *static_cast<Callback*>(raw);
        ++info.stage;
        if (!info.outer) *stop = 1;
        return obj == info.outer && i == 1;
    };
    Callback search{{}, nullptr, names[1], 0};
    std::memcpy(&search.block.invoke, &match, sizeof(match));
    CHECK(objc_send_name<std::size_t>(list, "indexOfObjectPassingTest:", &search) == 1);
    CHECK(search.stage == 2);
    search.outer = nullptr;
    CHECK(objc_send_name<std::size_t>(list, "indexOfObjectPassingTest:", &search) == INTPTR_MAX);
    CHECK(search.stage == 3);
    finn_objc_autoreleasePoolPop(pool);
    return true;
}

bool test_nsarray_fast_enumeration() {
    using namespace finn::darwin;
    init_foundation();
    void* pool = finn_objc_autoreleasePoolPush();
    ObjcId arr = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSArray")), "arrayWithObjects:count:",
        std::array<ObjcId, 3>{nsstring_from_utf8("a"), nsstring_from_utf8("b"),
                              nsstring_from_utf8("c")}.data(),
        std::size_t{3});
    CHECK(arr != nullptr);
    struct FastState {
        unsigned long state;
        ObjcId* items;
        unsigned long* mutations;
        unsigned long extra[5];
    };
    FastState state{};
    ObjcId buffer[2] = {};
    const std::size_t first = objc_send_name<std::size_t>(
        arr, "countByEnumeratingWithState:objects:count:", &state, buffer, std::size_t{2});
    CHECK(first == 2);
    CHECK(state.items == buffer && state.state == 2 && state.mutations == &state.extra[4]);
    CHECK(nsstring_to_utf8(buffer[0]) == "a" && nsstring_to_utf8(buffer[1]) == "b");
    const std::size_t second = objc_send_name<std::size_t>(
        arr, "countByEnumeratingWithState:objects:count:", &state, buffer, std::size_t{2});
    CHECK(second == 1 && nsstring_to_utf8(buffer[0]) == "c");
    const std::size_t done = objc_send_name<std::size_t>(
        arr, "countByEnumeratingWithState:objects:count:", &state, buffer, std::size_t{2});
    CHECK(done == 0);
    finn_objc_autoreleasePoolPop(pool);
    return true;
}

bool test_carbon_compat() {
    using namespace finn::darwin;
    std::unordered_map<std::string, void*> syms;
    register_carbon_symbols(&syms);
    auto uti = from_void_ptr<ObjcId (*)(ObjcId, ObjcId, ObjcId)>(
        syms.at("_UTTypeCreatePreferredIdentifierForTag"));
    auto ext = *static_cast<ObjcId*>(syms.at("_kUTTagClassFilenameExtension"));
    auto data_type = *static_cast<ObjcId*>(syms.at("_kUTTypeData"));
    CHECK(nsstring_to_utf8(uti(ext, nsstring_from_utf8("ICS"), data_type)) == "com.apple.ical.ics");
    CHECK(nsstring_to_utf8(uti(ext, nsstring_from_utf8("png"), nullptr)) == "public.png");
    CHECK(!uti(ext, nsstring_from_utf8("unknown"), data_type));
    CHECK(!uti(nullptr, nsstring_from_utf8("txt"), nullptr));
    static const char* kNames[] = {
        "_RegisterEventHotKey", "_UnregisterEventHotKey",
        "_GetEventDispatcherTarget", "_GetEventClass", "_GetEventParameter",
        "_InstallEventHandler", "_RemoveEventHandler", "_CopySymbolicHotKeys",
        "_LMGetKbdType", "_TISCopyCurrentASCIICapableKeyboardLayoutInputSource",
        "_TISGetInputSourceProperty", "_UCKeyTranslate",
        "___availability_version_check", "__availability_version_check",
        "_NSAccessibilityPostNotificationWithUserInfo", "_CGRectDivide",
        "_CC_SHA1_Init", "_CC_SHA1_Update", "_CC_SHA1_Final",
        "_CFPreferencesCopyAppValue", "_CFUUIDCreate", "_xar_open",
        "_SecCodeCopySigningInformation",
    };
    for (const char* n : kNames) {
        CHECK(syms.count(n) == 1 && syms[n] != nullptr);
    }

    auto register_hotkey = from_void_ptr<std::uint32_t (*)(std::uint32_t, std::uint32_t,
                                                          std::uint64_t, void*, std::uint32_t,
                                                          void**)>(syms["_RegisterEventHotKey"]);
    auto unregister_hotkey = from_void_ptr<std::uint32_t (*)(void*)>(
        syms["_UnregisterEventHotKey"]);
    void* ref = nullptr;
    const std::size_t before = carbon_registered_hotkey_count();
    CHECK(register_hotkey(0, 0, 42, nullptr, 0, &ref) == 0);
    CHECK(ref != nullptr && carbon_registered_hotkey_count() == before + 1);
    CHECK(unregister_hotkey(ref) == 0);
    CHECK(carbon_registered_hotkey_count() == before);

    auto translate = from_void_ptr<std::int32_t (*)(const void*, std::uint16_t, std::uint16_t,
                                                     std::uint32_t, std::uint32_t,
                                                     std::uint32_t, std::uint32_t*,
                                                     std::size_t, std::size_t*,
                                                     std::uint16_t*)>(syms["_UCKeyTranslate"]);
    auto source = from_void_ptr<void* (*)()>(syms["_TISCopyCurrentKeyboardLayoutInputSource"]);
    auto prop = from_void_ptr<void* (*)(void*, const void*)>(syms["_TISGetInputSourceProperty"]);
    auto key = *static_cast<ObjcId*>(syms["_kTISPropertyUnicodeKeyLayoutData"]);
    auto data = reinterpret_cast<ObjcId>(prop(source(), key));
    CHECK(finn_objc_isKindOfClass(data, finn_objc_getClass("NSData")));
    auto layout = objc_send_name<const void*>(data, "bytes");
    std::uint16_t out[4] = {};
    std::size_t len = 0;
    std::uint32_t state = 0;
    CHECK(translate(nullptr, 0, 0, 0, 0, 0, &state, 4, &len, out) == -50);
    CHECK(translate(layout, 0, 0, 0, 0, 0, &state, 0, &len, out) == -25340 && !len);
    CHECK(translate(layout, 0, 0, 0, 0, 0, &state, 4, &len, out) == 0);
    CHECK(len == 1 && out[0] == 'a');
    CHECK(translate(layout, 0, 3, 2, 0, 0, &state, 4, &len, out) == 0);
    CHECK(len == 1 && out[0] == 'A');
    CHECK(translate(layout, 18, 0, 2, 0, 0, &state, 4, &len, out) == 0 && out[0] == '!');
    CHECK(translate(layout, 0, 0, 4, 0, 0, &state, 4, &len, out) == 0 && out[0] == 'A');
    CHECK(translate(layout, 0, 0, 6, 0, 0, &state, 4, &len, out) == 0 && out[0] == 'a');
    CHECK(translate(layout, 127, 0, 0, 0, 0, &state, 4, &len, out) == 0 && !len);

    auto divide = from_void_ptr<void (*)(drawing::Rect, drawing::Rect*, drawing::Rect*, double, unsigned)>(
        syms["_CGRectDivide"]);
    drawing::Rect part{}, rest{};
    divide({{3, 4}, {10, 20}}, &part, &rest, 3, 2);
    CHECK(part.origin.x == 10 && part.size.width == 3 && rest.origin.x == 3 && rest.size.width == 7);
    divide({{3, 4}, {10, 20}}, &part, &rest, 12, 3);
    CHECK(part.origin.y == 12 && part.size.height == 12 && rest.origin.y == 4 && rest.size.height == 8);
    divide({{3, 4}, {10, 20}}, &part, &rest, -12, 3);
    CHECK(part.origin.y == 24 && part.size.height == 0 && rest.size.height == 20);

    auto keyboard_type = from_void_ptr<std::uint32_t (*)()>(syms["_LMGetKbdType"]);
    CHECK(keyboard_type() == 44);

    // SHA-1 must match the NIST FIPS 180-4 vector for "abc".
    auto sha1_init = from_void_ptr<int (*)(Sha1Context*)>(syms["_CC_SHA1_Init"]);
    auto sha1_update = from_void_ptr<int (*)(Sha1Context*, const void*, std::uint32_t)>(
        syms["_CC_SHA1_Update"]);
    auto sha1_final = from_void_ptr<int (*)(unsigned char*, Sha1Context*)>(
        syms["_CC_SHA1_Final"]);
    auto sha1 = from_void_ptr<unsigned char* (*)(const void*, std::uint32_t, unsigned char*)>(syms["_CC_SHA1"]);
    Sha1Context ctx{};
    unsigned char digest[20] = {};
    CHECK(sha1_init(&ctx) == 1);
    CHECK(sha1_update(&ctx, "a", 1) && sha1_update(&ctx, "bc", 2));
    CHECK(ctx.low == 24 && !ctx.high && ctx.used == 3);
    CHECK(sha1_final(digest, &ctx) == 1);
    static constexpr unsigned char kAbcSha1[20] = {
        0xa9, 0x99, 0x3e, 0x36, 0x47, 0x06, 0x81, 0x6a, 0xba, 0x3e,
        0x25, 0x71, 0x78, 0x50, 0xc2, 0x6c, 0x9c, 0xd0, 0xd8, 0x9d};
    CHECK(std::memcmp(digest, kAbcSha1, 20) == 0);
    CHECK(sha1 && sha1("abc", 3, digest) == digest && std::memcmp(digest, kAbcSha1, 20) == 0);
    // The 56-byte vector needs a second block for padding.
    constexpr char message[] = "abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
    constexpr unsigned char expected[20] = {
        0x84, 0x98, 0x3e, 0x44, 0x1c, 0x3b, 0xd2, 0x6e, 0xba, 0xae,
        0x4a, 0xa1, 0xf9, 0x51, 0x29, 0xe5, 0xe5, 0x46, 0x70, 0xf1};
    CHECK(sha1(message, sizeof(message) - 1, digest) == digest);
    CHECK(std::memcmp(digest, expected, 20) == 0);
    ctx.used = 64;
    CHECK(!sha1_update(&ctx, "a", 1) && !sha1_final(digest, &ctx));
    return true;
}

bool test_swiftui_symbols() {
    using namespace finn::darwin::swiftui;
    // The per-module self-tests exercise ASan-sensitive Swift block layouts
    // and are run in their standalone harnesses; here we verify integration.
    SymbolTable table;
    finn::darwin::register_swift_runtime_symbols(&table);
    register_all_swiftui_symbols(&table);
    SymbolTable again;
    register_abi_metadata(&again);
    CHECK(again.at("_$sytWV") == table.at("_$sytWV"));
    CHECK(again.at("_$sSSN") == table.at("_$sSSN"));

    // Every symbol the SwiftHello Mach-O imports must now have a real binding.
    static const char* kRequired[] = {
        "_$sytWV", "_$s7SwiftUI4ViewMp", "_$s7SwiftUI4ViewP4BodyAC_AaBTn",
        "_$s4Body7SwiftUI4ViewPTl",
        "_$s7SwiftUI4ViewP05_makeC04view6inputsAA01_C7OutputsVAA11_GraphValueVyxG_AA01_C6InputsVtFZTq",
        "_$s7SwiftUI4ViewP05_makeC4List4view6inputsAA01_cE7OutputsVAA11_GraphValueVyxG_AA01_cE6InputsVtFZTq",
        "_$s7SwiftUI4ViewP14_viewListCount6inputsSiSgAA01_ceF6InputsV_tFZTq",
        "_$s7SwiftUI4ViewP4body4BodyQzvgTq", "_$s7SwiftUI3AppMp",
        "_$s7SwiftUI3AppP4BodyAC_AA5SceneTn", "_$s4Body7SwiftUI3AppPTl",
        "_$s7SwiftUI3AppP4body4BodyQzvgTq", "_$s7SwiftUI3AppPxycfCTq",
        "_$s7SwiftUI5SceneMp", "___chkstk_darwin",
        "_$s7SwiftUI11WindowGroupV7contentACyxGxyXE_tcfC",
        "_$s7SwiftUI11WindowGroupVMn", "_$s7SwiftUI11WindowGroupVyxGAA5SceneAAMc",
        "_$s7SwiftUI12SceneBuilderV10buildBlockyxxAA0C0RzlFZ",
        "_$s7SwiftUI13_VStackLayoutVMn", "_$s7SwiftUI13_VariadicViewO4TreeVMn",
        "_$s7SwiftUI18LocalizedStringKeyV13stringLiteralACSS_tcfC",
        "_$s7SwiftUI19HorizontalAlignmentV6centerACvgZ",
        "_$s7SwiftUI3AppPAAE4mainyyFZ", "_$s7SwiftUI4TextVMn",
        "_$s7SwiftUI4TextV_9tableName6bundle7commentAcA18LocalizedStringKeyV_SSSgSo8NSBundleCSgs06StaticI0VSgtcfC",
        "_$s7SwiftUI4ViewPAAE05_makeC04view6inputsAA01_C7OutputsVAA11_GraphValueVyxG_AA01_C6InputsVtFZ",
        "_$s7SwiftUI4ViewPAAE05_makeC4List4view6inputsAA01_cE7OutputsVAA11_GraphValueVyxG_AA01_cE6InputsVtFZ",
        "_$s7SwiftUI4ViewPAAE14_viewListCount6inputsSiSgAA01_ceF6InputsV_tFZ",
        "_$s7SwiftUI6ButtonVA2A4TextVRszrlE_6actionACyAEGAA18LocalizedStringKeyV_yyctcfC",
        "_$s7SwiftUI6ButtonVMn", "_$s7SwiftUI6VStackVMn",
        "_$s7SwiftUI6VStackVyxGAA4ViewAAMc", "_$s7SwiftUI9TupleViewVMn",
        "_$sSSN", "_$ss23_ContiguousArrayStorageCMn",
        "_$ss26_stdlib_isOSVersionAtLeastyBi1_Bw_BwBwtF",
        "_$ss5print_9separator10terminatoryypd_S2StF",
        "_swift_getOpaqueTypeConformance", "_swift_getTypeByMangledNameInContext",
        "_swift_getTypeByMangledNameInContextInMetadataState",
        "_swift_getWitnessTable",
    };
    for (const char* sym : kRequired) {
        CHECK(table.count(sym) == 1);
        CHECK(table[sym] != nullptr);
    }
    CHECK(swiftui_available());

    // A failed conditional cast leaves a small destination untouched. A
    // successful one writes the actual value size, even for a one-byte Bool.
    using namespace finn::darwin;
    const auto* any = static_cast<const std::uintptr_t*>(table.at("_$sypN")) + 1;
    CHECK(any[0] == 0x303 && any[1] == 0x80000000);
    auto cast = from_void_ptr<decltype(&swift_dynamic_cast)>(table.at("_swift_dynamicCast"));
    SwiftAny storage{};
    std::uint64_t number = 42;
    CHECK(cast(&storage, &number, table.at("_$sSiN"), any, 0));
    CHECK(storage.type == table.at("_$sSiN") && storage.buffer[0] == number);
    std::uint64_t restored = 0;
    CHECK(!cast(&restored, &storage, any, table.at("_$sSuN"), 0));
    CHECK(restored == 0);
    CHECK(cast(&restored, &storage, any, table.at("_$sSiN"), 6));
    CHECK(restored == number);
    unsigned char guard[] = {0xaa, 0, 0xbb};
    storage = {{1, 0, 0}, table.at("_$sSbN")};
    CHECK(!cast(guard + 1, &storage, any, table.at("_$sSiN"), 0));
    CHECK(cast(guard + 1, &storage, any, table.at("_$sSbN"), 6));
    CHECK(guard[0] == 0xaa && guard[1] == 1 && guard[2] == 0xbb);
    const auto* boolean = swift_value_witnesses(storage.type);
    CHECK(boolean && boolean->size == 1 && boolean->extra_inhabitants == 254);
    boolean->store_tag(guard + 1, 1, 1, storage.type);
    CHECK(guard[1] == 2 && boolean->get_tag(guard + 1, 1, storage.type) == 1);
    CHECK(guard[2] == 0xbb);
    CHECK(swift_decimal(1e6) == "1000000.0" && swift_decimal(-0.0) == "-0.0");
    CHECK(swift_decimal(1.23456789f) == "1.2345679" && swift_decimal(1e-5) == "1e-05");
    std::string text;
    CHECK(swift_string_bytes(0xb0c4, 0xa200000000000000ull, &text) && text == "İ");
    const std::string literal = "FinnOS, İstanbul • macOS";
    const auto biased = reinterpret_cast<std::uintptr_t>(literal.data()) - 32;
    CHECK(swift_string_bytes(0x1000000000000000ull | literal.size(),
                             0x8000000000000000ull | biased, &text));
    CHECK(text == literal);
    CHECK(!swift_string_bytes(0x1000000000000010ull, 0, &text));

    // The demangler resolves real type names and rejects unknown grammar.
    CHECK(demangle_swift_type("$s7SwiftUI4TextV") == "SwiftUI.Text");
    CHECK(demangle_swift_type("$sSSN").find("String") != std::string::npos);
    CHECK(demangle_swift_type("$s??bad").empty());

    // Mangled-name lookup returns real metadata with the ABI field offsets.
    const void* meta = resolve_type_metadata("$s7SwiftUI4TextV", 16);
    CHECK(meta != nullptr);
    const auto* sm = static_cast<const SwiftStructMetadata*>(meta);
    CHECK(sm->kind == static_cast<std::uintptr_t>(MetadataKind::Struct));
    CHECK(offsetof(SwiftStructMetadata, fieldOffset0) == 0x2c);
    // Compressed symbolic-reference manglings we cannot decode resolve to a
    // documented, ABI-shaped opaque fallback (never a claimed type match).
    const void* fallback = resolve_type_metadata("$s7SwiftUIQzUnknown", 19);
    CHECK(fallback != nullptr);
    CHECK(resolve_type_metadata(nullptr, 0) == nullptr);

    // State/Binding and Combine primitives have real behaviour.
    auto slot = std::make_shared<StateSlot>("start");
    int notifications = 0;
    std::string last;
    const auto token = slot->subscribe([&](const std::string& v) {
        ++notifications;
        last = v;
    });
    Binding binding(slot);
    CHECK(binding.valid() && binding.get() == "start");
    binding.set("changed");
    CHECK(notifications == 1 && last == "changed" && slot->value() == "changed");
    slot->unsubscribe(token);
    binding.set("again");
    CHECK(notifications == 1);
    CurrentValueSubject subject("one");
    std::string delivered;
    subject.sink([&](const std::string& v) { delivered = v; });
    CHECK(delivered == "one");
    subject.send("two");
    CHECK(delivered == "two" && subject.value() == "two");
    return true;
}

int g_menu_action_count = 0;
void test_menu_action_counter(ObjcId, ObjcSel, ObjcId) { ++g_menu_action_count; }

bool test_macos_global_menu_bar() {
    using namespace finn::darwin;
    init_foundation();

    // Publish into a scratch dir, never the live compositor state dir.
    const fs::path dir = fs::temp_directory_path() /
                         ("finn-menu-test-" + std::to_string(::getpid()));
    std::error_code ec;
    fs::remove_all(dir, ec);
    fs::create_directories(dir, ec);
    CHECK(!ec);
    ::setenv("FINN_MACOS_MENU_DIR", dir.c_str(), 1);
    ::unsetenv("FINN_DARWIN_WINDOW_MENU");
    ::unsetenv("FINN_MACOS_MENU_BAR");

    ObjcClass* counter_cls =
        finn_objc_allocateClassPair(finn_objc_getClass("NSObject"), "FinnMenuCounter");
    CHECK(counter_cls != nullptr);
    CHECK(finn_class_addMethod(counter_cls, finn_sel_registerName("menuAction:"),
                               test_to_imp(&test_menu_action_counter)));
    finn_objc_registerClassPair(counter_cls);
    ObjcId counter = finn_objc_alloc_object(counter_cls);
    const ObjcSel sel = finn_sel_registerName("menuAction:");

    ObjcClass* menu_cls = finn_objc_getClass("NSMenu");
    ObjcClass* item_cls = finn_objc_getClass("NSMenuItem");
    auto make_menu = [&](const char* title) {
        return objc_send_name<ObjcId>(
            objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(menu_cls), "alloc"),
            "initWithTitle:", nsstring_from_utf8(title));
    };
    auto add_leaf = [&](ObjcId menu, const char* title, const char* key) {
        ObjcId leaf = objc_send_name<ObjcId>(
            menu, "addItemWithTitle:action:keyEquivalent:", nsstring_from_utf8(title),
            sel, nsstring_from_utf8(key));
        objc_send_name<void>(leaf, "setTarget:", counter);
        return leaf;
    };

    ObjcId app_menu = make_menu("TestApp");
    add_leaf(app_menu, "About TestApp", "");
    objc_send_name<void>(app_menu, "addItem:",
                         objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(item_cls),
                                                "separatorItem"));
    add_leaf(app_menu, "Quit TestApp", "q");

    ObjcId file_menu = make_menu("File");
    ObjcId new_item = add_leaf(file_menu, "New", "n");
    ObjcId disabled = add_leaf(file_menu, "Disabled", "");
    objc_send_name<void>(disabled, "setEnabled:", static_cast<signed char>(0));

    ObjcId main_menu = make_menu("");
    auto add_top = [&](ObjcId menu, const char* title) {
        ObjcId top_item = objc_send_name<ObjcId>(
            objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(item_cls), "alloc"),
            "initWithTitle:action:keyEquivalent:", nsstring_from_utf8(title), nullptr,
            nsstring_from_utf8(""));
        objc_send_name<void>(top_item, "setSubmenu:", menu);
        objc_send_name<void>(main_menu, "addItem:", top_item);
    };
    add_top(app_menu, "TestApp");
    add_top(file_menu, "File");

    ObjcId app = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSApplication")),
        "sharedApplication");
    CHECK(app != nullptr);
    objc_send_name<void>(app, "setMainMenu:", main_menu);

    // The serialized tree mirrors the NSMenu tree with dotted paths.
    const std::string serialized = darwin_serialize_main_menu();
    const auto parsed = finn::macos_menu::parse(serialized);
    CHECK(parsed.has_value());
    CHECK(parsed->pid == static_cast<int>(::getpid()));
    CHECK(parsed->items.size() == 2);
    CHECK(parsed->items[0].title == "TestApp");
    CHECK(parsed->items[0].children.size() == 3);
    CHECK(parsed->items[0].children[1].separator);
    const auto* new_parsed = finn::macos_menu::find_by_path(*parsed, "1.0");
    CHECK(new_parsed != nullptr && new_parsed->title == "New");
    CHECK(new_parsed->key_equivalent == "n");

    // Publishing writes the per-pid state file for finn-shell to render.
    CHECK(darwin_publish_macos_menu_bar());
    const std::string state_path =
        finn::macos_menu_state_path(static_cast<int>(::getpid()));
    CHECK(fs::exists(state_path));
    std::ifstream in(state_path);
    const std::string on_disk{std::istreambuf_iterator<char>(in),
                              std::istreambuf_iterator<char>()};
    in.close();
    const auto disk_parsed = finn::macos_menu::parse(on_disk);
    CHECK(disk_parsed.has_value() && disk_parsed->items.size() == 2);
    const std::uint64_t seq1 = disk_parsed->sequence;
    CHECK(seq1 > 0);

    // Coalescing: republishing an unchanged tree must not rewrite the file
    // (sequence in the bytes is the proof - a rewrite would bump it).
    CHECK(darwin_publish_macos_menu_bar());
    std::ifstream in2(state_path);
    const std::string on_disk2{std::istreambuf_iterator<char>(in2),
                               std::istreambuf_iterator<char>()};
    CHECK(on_disk == on_disk2);

    // A mutation republishes with a bumped sequence.
    objc_send_name<void>(new_item, "setTitle:", nsstring_from_utf8("New Event"));
    const auto reparsed = finn::macos_menu::parse(darwin_serialize_main_menu());
    CHECK(reparsed.has_value());
    const auto* renamed = finn::macos_menu::find_by_path(*reparsed, "1.0");
    CHECK(renamed != nullptr && renamed->title == "New Event");

    // Dispatch by path invokes the same action the QMenuBar would.
    g_menu_action_count = 0;
    CHECK(darwin_dispatch_macos_menu_action("1.0"));
    CHECK(g_menu_action_count == 1);
    CHECK(darwin_dispatch_macos_menu_action("0.0"));
    CHECK(g_menu_action_count == 2);
    CHECK(!darwin_dispatch_macos_menu_action("0.1"));   // separator
    CHECK(!darwin_dispatch_macos_menu_action("1.1"));   // disabled
    CHECK(!darwin_dispatch_macos_menu_action("0"));     // submenu parent
    CHECK(!darwin_dispatch_macos_menu_action("9.9"));   // out of range
    CHECK(!darwin_dispatch_macos_menu_action("bogus"));
    CHECK(g_menu_action_count == 2);
    objc_send_name<void>(new_item, "setAction:", finn_sel_registerName("unknownCommand:"));
    CHECK(!darwin_dispatch_macos_menu_action("1.0"));
    objc_send_name<void>(new_item, "setTarget:", nullptr);
    objc_send_name<void>(app, "setDelegate:", counter);
    objc_send_name<void>(new_item, "setAction:", sel);
    CHECK(darwin_dispatch_macos_menu_action("1.0") && g_menu_action_count == 3);
    objc_send_name<void>(app, "setDelegate:", nullptr);

    // Unpublish removes the state file so the shell bar hides.
    darwin_unpublish_macos_menu_bar();
    CHECK(!fs::exists(state_path));

    ::unsetenv("FINN_MACOS_MENU_DIR");
    fs::remove_all(dir, ec);
    return true;
}

bool test_macos_status_menu_bar() {
    using namespace finn::darwin;
    init_foundation();
    std::unordered_map<std::string, void*> symbols;
    register_workspace_shims(&symbols);

    const fs::path dir = fs::temp_directory_path() /
                         ("finn-status-test-" + std::to_string(::getpid()));
    std::error_code ec;
    fs::remove_all(dir, ec);
    fs::create_directories(dir, ec);
    CHECK(!ec);
    ::setenv("FINN_MACOS_MENU_DIR", dir.c_str(), 1);

    ObjcClass* counter_cls =
        finn_objc_allocateClassPair(finn_objc_getClass("NSObject"), "FinnStatusCounter");
    CHECK(counter_cls != nullptr);
    CHECK(finn_class_addMethod(counter_cls, finn_sel_registerName("statusAction:"),
                               test_to_imp(&test_menu_action_counter)));
    finn_objc_registerClassPair(counter_cls);
    ObjcId counter = finn_objc_alloc_object(counter_cls);

    ObjcClass* menu_cls = finn_objc_getClass("NSMenu");
    ObjcId menu = objc_send_name<ObjcId>(
        objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(menu_cls), "alloc"),
        "initWithTitle:", nsstring_from_utf8("Status"));
    ObjcId leaf = objc_send_name<ObjcId>(
        menu, "addItemWithTitle:action:keyEquivalent:", nsstring_from_utf8("Quit StatusApp"),
        finn_sel_registerName("statusAction:"), nsstring_from_utf8("q"));
    objc_send_name<void>(leaf, "setTarget:", counter);
    objc_send_name<void>(
        menu, "addItem:",
        objc_send_name<ObjcId>(reinterpret_cast<ObjcId>(finn_objc_getClass("NSMenuItem")),
                               "separatorItem"));

    auto graphics = reinterpret_cast<ObjcId>(finn_objc_getClass("NSGraphicsContext"));
    CHECK(graphics && !objc_send_name<ObjcId>(graphics, "currentContext"));
    auto images = reinterpret_cast<ObjcId>(finn_objc_getClass("NSImage"));
    CHECK(images && !objc_send_name<ObjcId>(images, "imageWithSize:flipped:drawingHandler:",
                                           drawing::Size{16, 16}, static_cast<signed char>(0), ObjcId{}));
    auto make_image = [&] {
        return objc_send_name<ObjcId>(objc_send_name<ObjcId>(images, "alloc"),
                                      "initWithSize:", drawing::Size{16, 16});
    };
    auto img = make_image(), second = make_image();
    CHECK(img && second && !objc_send_name<ObjcId>(img, "name"));
    auto icon_name = nsstring_from_utf8("Day 12");
    auto fonts = reinterpret_cast<ObjcId>(finn_objc_getClass("NSFont"));
    auto bold = objc_send_name<ObjcId>(fonts, "boldSystemFontOfSize:", 15.);
    CHECK(bold && objc_send_name<double>(bold, "pointSize") == 15.);
    finn_objc_release(bold);
    CHECK(objc_send_name<signed char>(img, "setName:", icon_name));
    CHECK(!objc_send_name<signed char>(second, "setName:", icon_name));
    auto duplicate = objc_send_name<ObjcId>(img, "copy");
    CHECK(duplicate && duplicate != img && !objc_send_name<ObjcId>(duplicate, "name"));
    objc_send_name<void>(duplicate, "setAccessibilityDescription:", icon_name);
    CHECK(objc_send_name<ObjcId>(duplicate, "accessibilityDescription") == icon_name);
    CHECK(!objc_send_name<ObjcId>(img, "accessibilityDescription"));
    CHECK(objc_send_name<drawing::Size>(duplicate, "size").width == 16);
    finn_objc_release(duplicate);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(img, "name")) == "Day 12");
    auto* pool = finn_objc_autoreleasePoolPush();
    CHECK(objc_send_name<ObjcId>(images, "imageNamed:", icon_name) == img);
    finn_objc_autoreleasePoolPop(pool);
    std::string source = "stale.png";
    CHECK(!darwin_status_image_source(menu, &source) && source.empty());
    CHECK(darwin_status_image_source(img, &source) && source.empty());
    finn_objc_release(img);
    CHECK(objc_send_name<signed char>(second, "setName:", icon_name));
    CHECK(objc_send_name<signed char>(second, "setName:", ObjcId{}));
    CHECK(!objc_send_name<ObjcId>(second, "name"));
    finn_objc_release(second);

    ObjcId bar = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSStatusBar")), "systemStatusBar");
    CHECK(bar != nullptr);
    ObjcId item = objc_send_name<ObjcId>(bar, "statusItemWithLength:", 24.0);
    CHECK(item != nullptr);
    ObjcId button = objc_send_name<ObjcId>(item, "button");
    CHECK(button != nullptr);
    objc_send_name<void>(button, "setTitle:", nsstring_from_utf8("Mon 7 Dec"));
    objc_send_name<void>(item, "setMenu:", menu);

    CHECK(darwin_publish_macos_status_menus());
    const std::string state_path =
        finn::macos_status_state_path(static_cast<int>(::getpid()));
    CHECK(fs::exists(state_path));
    std::ifstream in(state_path);
    const std::string text{std::istreambuf_iterator<char>(in),
                           std::istreambuf_iterator<char>()};
    in.close();
    const auto parsed = finn::macos_menu::parse_status(text);
    CHECK(parsed.has_value());
    CHECK(parsed->menus.size() == 1);
    CHECK(parsed->menus[0].title == "Mon 7 Dec");
    CHECK(parsed->menus[0].items.size() == 2);
    CHECK(parsed->menus[0].items[1].separator);

    g_menu_action_count = 0;
    CHECK(darwin_dispatch_macos_status_menu_action(0, "0"));
    CHECK(g_menu_action_count == 1);
    CHECK(!darwin_dispatch_macos_status_menu_action(0, "1"));  // separator
    CHECK(!darwin_dispatch_macos_status_menu_action(3, "0"));  // no such item
    CHECK(g_menu_action_count == 1);

    // Manual popup: popUpMenuPositioningItem: publishes the same menu as a
    // transient popup; dispatching its item clears the popup file.
    const signed char popped = objc_send_name<signed char>(
        menu, "popUpMenuPositioningItem:atLocation:inView:", nullptr,
        drawing::Point{10, 20}, nullptr);
    CHECK(popped == 1);
    const std::string popup_path =
        finn::macos_popup_state_path(static_cast<int>(::getpid()));
    CHECK(fs::exists(popup_path));
    {
        std::ifstream pin(popup_path);
        const std::string ptext{std::istreambuf_iterator<char>(pin),
                                std::istreambuf_iterator<char>()};
        const auto pparsed = finn::macos_menu::parse_popup(ptext);
        CHECK(pparsed.has_value());
        CHECK(pparsed->items.size() == 2);
    }
    CHECK(darwin_dispatch_macos_popup_menu_action("0"));
    CHECK(g_menu_action_count == 2);
    CHECK(!fs::exists(popup_path));

    // An indexed popup may exist only for the duration of its caller.
    // Its nil target resolves through the source window's delegate.
    ObjcId popup = objc_send_name<ObjcId>(finn_objc_alloc_object(menu_cls), "init");
    ObjcId window = objc_send_name<ObjcId>(
        finn_objc_alloc_object(finn_objc_getClass("NSWindow")),
        "initWithContentRect:styleMask:backing:defer:", drawing::Rect{{0, 0}, {150, 120}},
        std::uintptr_t{0}, std::uintptr_t{2}, static_cast<signed char>(0));
    objc_send_name<void>(window, "setDelegate:", counter);
    ObjcId view = objc_send_name<ObjcId>(window, "contentView");
    auto insert = [&](const char* title, const char* selector, std::intptr_t index) {
        return objc_send_name<ObjcId>(popup, "insertItemWithTitle:action:keyEquivalent:atIndex:",
            nsstring_from_utf8(title), finn_sel_registerName(selector), nullptr, index);
    };
    CHECK(!insert("Bad", "statusAction:", -1) && !insert("Bad", "statusAction:", 1));
    CHECK(insert("Unavailable", "unhandledMenuAction:", 0));
    ObjcId first = insert("Run", "statusAction:", 0);
    CHECK(first && objc_send_name<ObjcId>(popup, "itemAtIndex:", std::intptr_t{0}) == first);
    ObjcId separator = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSMenuItem")), "separatorItem");
    objc_send_name<void>(popup, "insertItem:atIndex:", separator, std::intptr_t{1});
    objc_send_name<void>(popup, "insertItem:atIndex:", separator, std::intptr_t{9});
    CHECK(objc_send_name<std::intptr_t>(popup, "numberOfItems") == 3);
    const auto present = [&] {
        return objc_send_name<signed char>(popup, "popUpMenuPositioningItem:atLocation:inView:",
                                            nullptr, drawing::Point{32, 18}, view);
    };
    CHECK(present());
    auto first_show = finn::macos_menu::parse_popup(darwin_serialize_popup_menu());
    CHECK(first_show && first_show->items.size() == 3 && first_show->items[0].enabled);
    CHECK(first_show->items[1].separator && !first_show->items[2].enabled);
    CHECK(present());
    auto second_show = finn::macos_menu::parse_popup(darwin_serialize_popup_menu());
    CHECK(second_show && second_show->sequence > first_show->sequence);
    const auto action_file = finn::macos_menu_action_path(static_cast<int>(::getpid()));
    std::ofstream(action_file) << finn::macos_menu::serialize_popup_action(second_show->pid, "0");
    darwin_unpublish_macos_menu_bar();
    CHECK(fs::exists(action_file));
    finn_objc_release(popup);
    CHECK(!darwin_dispatch_macos_popup_menu_action("1"));
    CHECK(!darwin_dispatch_macos_popup_menu_action("2"));
    CHECK(darwin_dispatch_macos_popup_menu_action("0"));
    CHECK(g_menu_action_count == 3 && darwin_serialize_popup_menu().empty());
    CHECK(!fs::exists(popup_path));
    auto wc = objc_send_name<ObjcId>(finn_objc_alloc_object(finn_objc_getClass("NSWindowController")),
                                     "initWithWindow:", window);
    auto vc = objc_send_name<ObjcId>(finn_objc_alloc_object(finn_objc_getClass("NSViewController")), "init");
    CHECK(objc_send_name<ObjcId>(window, "windowController") == wc);
    objc_send_name<void>(wc, "setContentViewController:", vc);
    finn_objc_release(vc);
    CHECK(objc_send_name<ObjcId>(wc, "contentViewController") == vc);
    CHECK(objc_send_name<ObjcId>(window, "contentViewController") == vc);
    auto root_view = objc_send_name<ObjcId>(vc, "view");
    CHECK(root_view && objc_send_name<ObjcId>(window, "contentView") == root_view);
    CHECK(objc_send_name<ObjcId>(root_view, "window") == window);
    objc_send_name<void>(wc, "setContentViewController:", nullptr);
    CHECK(!objc_send_name<ObjcId>(window, "contentView"));
    objc_send_name<void>(wc, "setWindow:", nullptr);
    CHECK(!objc_send_name<ObjcId>(window, "windowController"));
    finn_objc_release(wc);
    finn_objc_release(window);

    darwin_unpublish_macos_status_menus();
    CHECK(!fs::exists(state_path));
    ::unsetenv("FINN_MACOS_MENU_DIR");
    fs::remove_all(dir, ec);
    return true;
}

std::map<ObjcId, std::string> g_kvc_storage;
int g_kvo_seen = 0;
std::string g_kvo_last_new;

ObjcId test_kvc_get_name(ObjcId self, ObjcSel) {
    auto it = g_kvc_storage.find(self);
    return finn::darwin::nsstring_from_utf8(it == g_kvc_storage.end() ? "" : it->second);
}
void test_kvc_set_name(ObjcId self, ObjcSel, ObjcId value) {
    g_kvc_storage[self] = nsstring_to_utf8(value);
}
void test_kvc_observe(ObjcId, ObjcSel, ObjcId, ObjcId, ObjcId change, ObjcId) {
    ++g_kvo_seen;
    if (change) {
        ObjcId v = objc_send_name<ObjcId>(change, "objectForKey:",
                                          finn::darwin::nsstring_from_utf8("new"));
        g_kvo_last_new = v ? nsstring_to_utf8(v) : std::string{};
    }
}

bool test_kvc_bindings_and_kvo() {
    using namespace finn::darwin;
    init_foundation();
    ObjcClass* holder = finn_objc_allocateClassPair(finn_objc_getClass("NSObject"),
                                                    "FinnKvcHolder");
    CHECK(holder != nullptr);
    CHECK(finn_class_addMethod(holder, finn_sel_registerName("name"),
                               test_to_imp(&test_kvc_get_name)));
    CHECK(finn_class_addMethod(holder, finn_sel_registerName("setName:"),
                               test_to_imp(&test_kvc_set_name)));
    CHECK(finn_class_addMethod(
        holder,
        finn_sel_registerName("observeValueForKeyPath:ofObject:change:context:"),
        test_to_imp(&test_kvc_observe)));
    finn_objc_registerClassPair(holder);
    static std::intptr_t bound_count = -1;
    static double bound_weight = -1;
    static signed char bound_flag = -1;
    CHECK(finn_class_addMethod(holder, finn_sel_registerName("setCopies:"), test_to_imp(
        +[](ObjcId, ObjcSel, std::intptr_t n) { bound_count = n; }), "v24@0:8q16"));
    CHECK(finn_class_addMethod(holder, finn_sel_registerName("setWeight:"), test_to_imp(
        +[](ObjcId, ObjcSel, double n) { bound_weight = n; }), "v24@0:8d16"));
    CHECK(finn_class_addMethod(holder, finn_sel_registerName("setFlag:"), test_to_imp(
        +[](ObjcId, ObjcSel, signed char b) { bound_flag = b; }), "v@:B"));
    ObjcId src = finn_objc_alloc_object(holder);
    auto numbers = reinterpret_cast<ObjcId>(finn_objc_getClass("NSNumber"));
    auto number = objc_send_name<ObjcId>(numbers, "numberWithInt:", 27);
    auto decimal = objc_send_name<ObjcId>(numbers, "numberWithDouble:", 1.25);
    objc_send_name<void>(src, "setValue:forKey:", number, nsstring_from_utf8("copies"));
    objc_send_name<void>(src, "setValue:forKey:", decimal, nsstring_from_utf8("weight"));
    objc_send_name<void>(src, "setValue:forKey:", number, nsstring_from_utf8("flag"));
    CHECK(bound_count == 27 && bound_weight == 1.25 && bound_flag == 1);
    CHECK(finn_class_addMethod(holder, finn_sel_registerName("copies"), test_to_imp(
        +[](ObjcId, ObjcSel) { return bound_count; }), "q16@0:8"));
    CHECK(finn_class_addMethod(holder, finn_sel_registerName("weight"), test_to_imp(
        +[](ObjcId, ObjcSel) { return bound_weight; }), "d@:"));
    CHECK(finn_class_addMethod(holder, finn_sel_registerName("isFlag"), test_to_imp(
        +[](ObjcId, ObjcSel) { return bound_flag; }), "B16@0:8"));
    auto property = [src](const char* key) {
        return objc_send_name<ObjcId>(src, "valueForKey:", nsstring_from_utf8(key));
    };
    CHECK(objc_send_name<std::intptr_t>(property("copies"), "integerValue") == 27);
    CHECK(objc_send_name<double>(property("weight"), "doubleValue") == 1.25);
    CHECK(objc_send_name<signed char>(property("flag"), "boolValue") == 1);
    ObjcId dst = finn_objc_alloc_object(holder);
    ObjcId obs = finn_objc_alloc_object(holder);

    // KVC through explicit accessors (getName search order finds "name").
    objc_send_name<void>(src, "setValue:forKey:", nsstring_from_utf8("Alpha"),
                         nsstring_from_utf8("name"));
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(src, "valueForKey:",
                                                  nsstring_from_utf8("name"))) == "Alpha");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(
              src, "valueForKeyPath:", nsstring_from_utf8("name"))) == "Alpha");
    // NSDictionary KVC.
    ObjcId keys[1] = {nsstring_from_utf8("k")};
    ObjcId vals[1] = {nsstring_from_utf8("v")};
    ObjcId dict = objc_send_name<ObjcId>(
        reinterpret_cast<ObjcId>(finn_objc_getClass("NSDictionary")),
        "dictionaryWithObjects:forKeys:count:", vals, keys, std::size_t{1});
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(dict, "valueForKey:",
                                                  nsstring_from_utf8("k"))) == "v");

    // bind: performs the initial transfer synchronously.
    ObjcId bound = objc_send_name<ObjcId>(
        dst, "bind:toObject:withKeyPath:options:", nsstring_from_utf8("name"), src,
        nsstring_from_utf8("name"), nullptr);
    CHECK(bound == dst);
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(dst, "valueForKey:",
                                                  nsstring_from_utf8("name"))) == "Alpha");

    // KVO: observer sees the next setValue:forKey: with the new value, and
    // the binding propagates it to the destination.
    g_kvo_seen = 0;
    g_kvo_last_new.clear();
    objc_send_name<void>(src, "addObserver:forKeyPath:options:context:", obs,
                         nsstring_from_utf8("name"), std::uintptr_t{1}, nullptr);
    objc_send_name<void>(src, "setValue:forKey:", nsstring_from_utf8("Beta"),
                         nsstring_from_utf8("name"));
    CHECK(g_kvo_seen == 1);
    CHECK(g_kvo_last_new == "Beta");
    CHECK(nsstring_to_utf8(objc_send_name<ObjcId>(dst, "valueForKey:",
                                                  nsstring_from_utf8("name"))) == "Beta");

    objc_send_name<void>(src, "removeObserver:forKeyPath:", obs,
                         nsstring_from_utf8("name"));
    objc_send_name<void>(dst, "unregisterBinding:", nsstring_from_utf8("name"));
    return true;
}

bool test_swift_runtime_batch() {
    using namespace finn::darwin;
    std::unordered_map<std::string, void*> table;
    register_swift_runtime_symbols(&table);
    auto sym = [&](const char* n) { return table.at(n); };

    // Captured with SWIFT_DETERMINISTIC_HASHING=1 on macOS. Cover the
    // terminator on either side of a complete SipHash input word.
    auto digest = [](std::string_view text, std::uint64_t seed) {
        SwiftHasher h;
        hasher_seed(&h, seed, 0, 0);
        hasher_combine_string(&h, text);
        return hasher_finalize(&h);
    };
    CHECK(digest("", 0) == 3476900567878811119LL);
    CHECK(digest("x", 42) == -8646285354831556030LL);
    CHECK(digest("1234567", 0) == -5069660037085929404LL);
    CHECK(digest("12345678", 0) == 4669193037608055501LL);
    CHECK(digest("test & test", 42) == -6746186881375900975LL);
    CHECK(digest("İstanbul", 0) == -3691096124672851237LL);
#ifdef FINN_DARWIN_ICU
    CHECK(digest("I\u0307stanbul", 42) == -2304081649546451459LL);
#endif
    using AllocBoxFn = SwiftBoxPair (*)(const void*);
    using ProjectFn = void* (*)(SwiftHeapObject*);
    using MakeUniqueFn = SwiftBoxPair (*)(SwiftHeapObject**, const void*, std::size_t);
    using AllocObjFn = SwiftHeapObject* (*)(void*, std::size_t, std::size_t);
    using RetainFn = SwiftHeapObject* (*)(SwiftHeapObject*);
    using ReleaseFn = void (*)(SwiftHeapObject*);
    auto* alloc_box = from_void_ptr<AllocBoxFn>(sym("_swift_allocBox"));
    auto* project = from_void_ptr<ProjectFn>(sym("_swift_projectBox"));
    auto* make_unique = from_void_ptr<MakeUniqueFn>(sym("_swift_makeBoxUnique"));
    auto* dealloc_box = from_void_ptr<ReleaseFn>(sym("_swift_deallocBox"));
    auto* alloc_obj = from_void_ptr<AllocObjFn>(sym("_swift_allocObject"));
    auto* retain = from_void_ptr<RetainFn>(sym("_swift_retain"));
    auto* release = from_void_ptr<ReleaseFn>(sym("_swift_release"));
    const std::size_t live0 = swift_live_object_count();
    swiftui::register_abi_metadata(&table);
    const auto* int_type = sym("_$sSiN");
    const auto box = alloc_box(int_type);
    CHECK(box.object && box.buffer == reinterpret_cast<char*>(box.object) + 16);
    CHECK(project(box.object) == box.buffer);
    *static_cast<long*>(box.buffer) = 42;
    auto* work = box.object;
    const auto one = make_unique(&work, int_type, 7);
    CHECK(one.object == work && one.buffer == box.buffer);
    retain(work);
    const auto two = make_unique(&work, int_type, 7);
    CHECK(two.object && two.object == work && work != box.object && two.buffer != box.buffer);
    CHECK(*static_cast<long*>(two.buffer) == 42);
    *static_cast<long*>(two.buffer) = -41;
    CHECK(*static_cast<long*>(box.buffer) == 42);
    release(work);
    release(box.object);
    dealloc_box(alloc_box(int_type).object);

    // A String copy owns another reference. Its destructor can re-enter
    // the runtime to release its storage on the last box release.
    const auto* string_type = sym("_$sSSN");
    auto* storage = alloc_obj(nullptr, 64, 7);
    const auto str = alloc_box(string_type);
    CHECK(storage && str.buffer);
    auto* words = static_cast<std::uintptr_t*>(str.buffer);
    words[0] = 0xd000000000000010ull;
    words[1] = reinterpret_cast<std::uintptr_t>(storage);
    work = retain(str.object);
    auto clone = make_unique(&work, string_type, 7);
    CHECK(clone.object && clone.object != str.object);
    release(str.object);
    CHECK(swift_live_object_count() == live0 + 2);
    release(clone.object);
    CHECK(swift_live_object_count() == live0);
    CHECK(project(nullptr) == nullptr);

    // Both runtimes must clear moved slots, including when an object dies
    // concurrently with a guest attempting to promote its weak reference.
    init_foundation();
    auto* root = finn_objc_getClass("_TtCs12_SwiftObject");
    CHECK(root && !root->superclass && root != finn_objc_getClass("NSObject"));
    CHECK(resolve_objc_dynamic_symbol("_OBJC_CLASS_$__TtCs12_SwiftObject") == root);
    CHECK(resolve_objc_dynamic_symbol("_OBJC_METACLASS_$__TtCs12_SwiftObject") == root->isa);
    auto* swift_obj = reinterpret_cast<ObjcId>(alloc_obj(root, sizeof(SwiftHeapObject), 7));
    CHECK(objc_send_name<ObjcClass*>(swift_obj, "class") == root);
    CHECK(objc_send_name<signed char>(swift_obj, "isKindOfClass:", root));
    CHECK(objc_send_name<ObjcId>(swift_obj, "retain") == swift_obj);
    objc_send_name<void>(swift_obj, "release");
    CHECK(swift_live_object_count() == live0 + 1);
    objc_send_name<void>(swift_obj, "release");
    CHECK(swift_live_object_count() == live0);
    auto weak_init = from_void_ptr<ObjcId* (*)(ObjcId*, ObjcId)>(sym("_swift_weakInit"));
    auto weak_copy = from_void_ptr<ObjcId* (*)(ObjcId*, ObjcId*)>(sym("_swift_weakCopyInit"));
    auto weak_move = from_void_ptr<ObjcId* (*)(ObjcId*, ObjcId*)>(
        sym("_swift_unknownObjectWeakTakeAssign"));
    auto weak_load = from_void_ptr<ObjcId (*)(ObjcId*)>(sym("_swift_weakLoadStrong"));
    auto weak_take = from_void_ptr<ObjcId (*)(ObjcId*)>(sym("_swift_weakTakeStrong"));
    for (bool native : {false, true}) {
        auto object = native ? reinterpret_cast<ObjcId>(alloc_obj(nullptr, 32, 7))
                             : finn_objc_alloc_object(finn_objc_getClass("NSObject"));
        auto drop = [&](ObjcId value) {
            if (native) release(reinterpret_cast<SwiftHeapObject*>(value));
            else finn_objc_release(value);
        };
        ObjcId first, second, third = nullptr;
        CHECK(weak_init(&first, object) == &first);
        CHECK(weak_copy(&second, &first) == &second);
        CHECK(weak_move(&third, &second) == &third);
        CHECK(!second && third == object);
        CHECK(weak_take(&third) == object && !third);
        drop(object);
        CHECK(weak_load(&first) == object);
        drop(object);
        std::atomic<bool> ready = false;
        std::thread reader([&] {
            ready = true;
            for (int i = 0; i < 1000; ++i) {
                auto current = weak_load(&first);
                if (!current) break;
                drop(current);
            }
        });
        while (!ready) std::this_thread::yield();
        drop(object);
        reader.join();
        CHECK(!first && !weak_load(&first));
    }
    CHECK(swift_live_object_count() == live0);

    swiftui::register_swift_runtime(&table);
    using Foreign = swiftui::ForeignMetadataResponse (*)(std::uintptr_t, const void*);
    auto foreign_type = from_void_ptr<Foreign>(sym("_swift_getForeignTypeMetadata"));
    for (auto request : {0u, 0xffu, 0x100u}) {
        const auto result = foreign_type(request, int_type);
        CHECK(result.type == int_type && result.state == 0);
    }

    swiftui::register_swift_foundation_overlay(&table);
    const void* url_type = swiftui::find_metadata_by_mangled("$s10Foundation3URLV");
    const auto* url_ops = swift_value_witnesses(url_type);
    CHECK(url_ops && url_ops->size == 16 && url_ops->stride == 16);
    auto* original = nsurl_from_path("/tmp/İstanbul ? #1");
    ObjcId weak_url;
    weak_init(&weak_url, original);
    void* initial[] = {original, original->isa};
    void* copied[2] = {};
    void* moved[2] = {};
    CHECK(url_ops->initialize_copy(copied, initial, url_type) == copied);
    url_ops->destroy(initial, url_type);
    CHECK(weak_url && nsurl_absolute_string(weak_url) == url_from_file_path("/tmp/İstanbul ? #1"));
    CHECK(url_ops->initialize_take(moved, copied, url_type) == moved);
    CHECK(url_ops->get_tag(moved, 1, url_type) == 0);
    url_ops->destroy(moved, url_type);
    CHECK(!weak_url);
    url_ops->store_tag(moved, 1, 1, url_type);
    CHECK(!moved[0] && !moved[1] && url_ops->get_tag(moved, 1, url_type) == 1);

    using ArrayToObject = ObjcId (*)(SwiftArrayStorage*, const void*);
    using ArrayCast = bool (*)(ObjcId, SwiftArrayStorage**, const void*);
    auto array_object = from_void_ptr<ArrayToObject>(sym(
        "_$sSa10FoundationE19_bridgeToObjectiveCSo7NSArrayCyF"));
    auto array_cast = from_void_ptr<ArrayCast>(sym(
        "_$sSa10FoundationE34_conditionallyBridgeFromObjectiveC_6resultSbSo7NSArrayC_SayxGSgztFZ"));
    auto copy = from_void_ptr<void (*)(void*, const void*, std::size_t, const void*)>(
        sym("_swift_arrayInitWithCopy"));
    auto* list = swift_allocate_array(2, url_type);
    CHECK(list && !list->count && list->capacity_and_flags == 5);
    original = nsurl_from_path("/tmp/€");
    weak_init(&weak_url, original);
    void* values[] = {original, original->isa, original, original->isa};
    copy(list->elements(), values, 2, url_type);
    list->count = 2;
    finn_objc_release(original);
    auto* array = array_object(list, url_type);
    release(&list->heap);
    CHECK(weak_url && objc_send_name<std::size_t>(array, "count") == 2);
    SwiftArrayStorage* cast = nullptr;
    CHECK(!array_cast(array, &cast, string_type) && !cast);
    CHECK(array_cast(array, &cast, url_type) && cast && cast->count == 2);
    finn_objc_release(array);
    CHECK(weak_url && nsurl_absolute_string(weak_url) == url_from_file_path("/tmp/€"));
    release(&cast->heap);
    CHECK(!weak_url && swift_live_object_count() == live0);
    CHECK(!swift_allocate_array(SIZE_MAX, url_type));
    auto* empty = array_object(swift_empty_array(), nullptr);
    cast = nullptr;
    CHECK(array_cast(empty, &cast, url_type) && cast == swift_empty_array());
    finn_objc_release(empty);

    // An Any buffer occupies three words, while the full value needs four.
    // The buffer copy witness retains a box and only writes its pointer.
    const auto* any_type = static_cast<const std::uintptr_t*>(sym("_$sypN")) + 1;
    const auto large = alloc_box(any_type);
    CHECK(large.buffer);
    *static_cast<SwiftAny*>(large.buffer) = {{42, 0, 0}, int_type};
    SwiftHeapObject* boxed = nullptr;
    auto* any_witnesses = swift_value_witnesses(any_type);
    CHECK(any_witnesses && any_witnesses->size == 32);
    CHECK(any_witnesses->initialize_buffer(&boxed, &large.object, any_type) == large.buffer);
    CHECK(boxed == large.object);
    release(large.object);
    CHECK(static_cast<SwiftAny*>(project(boxed))->buffer[0] == 42);
    release(boxed);
    CHECK(swift_live_object_count() == live0);

    // dynamicCast walks the descriptor parent chain (fake metadata pair
    // in this runtime's layout: kind word, descriptor pointer, parent
    // as a relative pointer inside the descriptor).
    struct FakeDesc {
        std::uint32_t flags = 0;
        std::int32_t parent_rel = 0;
    };
    struct FakeMeta {
        std::uintptr_t kind = 0x200;
        const FakeDesc* desc = nullptr;
    };
    FakeMeta meta_b{};
    FakeDesc desc_b{};
    FakeMeta meta_a{};
    FakeDesc desc_a{};
    meta_a.desc = &desc_a;
    desc_a.parent_rel = static_cast<std::int32_t>(
        reinterpret_cast<std::int8_t*>(&meta_b) -
        reinterpret_cast<std::int8_t*>(&desc_a.parent_rel));
    FakeMeta meta_other{};
    auto* obj = alloc_obj(&meta_a, 32, 7);
    CHECK(obj != nullptr);
    using DynCastFn = void* (*)(void*, void*);
    auto* dyn_cast = from_void_ptr<DynCastFn>(sym("_swift_dynamicCastClass"));
    CHECK(dyn_cast(obj, &meta_a) == obj);
    CHECK(dyn_cast(obj, &meta_b) == obj);
    CHECK(dyn_cast(obj, &meta_other) == nullptr);
    release(obj);

    // Generic allocation copies the template kind/descriptor.
    using AllocGenFn = void* (*)(void*);
    auto* alloc_gen = from_void_ptr<AllocGenFn>(sym("_swift_allocateGenericValueMetadata"));
    meta_other.kind = 0x202;
    meta_other.desc = &desc_b;
    void* generic = alloc_gen(&meta_other);
    CHECK(generic != nullptr);
    CHECK(reinterpret_cast<std::uintptr_t*>(generic)[0] == 0x202);
    CHECK(reinterpret_cast<void**>(generic)[1] ==
          reinterpret_cast<void*>(const_cast<FakeDesc*>(&desc_b)));
    ::free(generic);

    // setDeallocating makes the next release free regardless of count.
    using SetDeallocFn = void (*)(SwiftHeapObject*);
    auto* obj2 = alloc_obj(&meta_a, 32, 7);
    CHECK(obj2 != nullptr);
    const std::size_t live1 = swift_live_object_count();
    from_void_ptr<SetDeallocFn>(sym("_swift_setDeallocating"))(obj2);
    release(obj2);
    CHECK(swift_live_object_count() == live1 - 1);

    // Unowned retain/release are no-ops; conformsToProtocol is honestly
    // false (no guest conformances are registered).
    using UnownedFn = void* (*)(void*);
    CHECK(from_void_ptr<UnownedFn>(sym("_swift_unownedRetain"))(obj2) == obj2);
    using ConformsFn = bool (*)(void*, const void*);
    CHECK(!from_void_ptr<ConformsFn>(sym("_swift_conformsToProtocol"))(obj2, &meta_a));

    // stdlib_random advances (splitmix64 outputs are a bijection).
    using RandomFn = std::uint64_t (*)();
    auto* rnd = from_void_ptr<RandomFn>(sym("_swift_stdlib_random"));
    CHECK(rnd() != rnd());

    // isClassType reads the kind word exactly.
    using IsClassFn = bool (*)(const void*);
    auto* is_class = from_void_ptr<IsClassFn>(sym("_swift_isClassType"));
    CHECK(is_class(&meta_other));
    CHECK(!is_class(&meta_a));
    return true;
}

}  // namespace

int main() {
    bool ok = true;
    ok &= test_catalog_image();
    ok &= test_appkit_layout();
    ok &= test_main_nib();
    ok &= test_storyboard();
    ok &= test_plist_xml_and_binary();
    ok &= test_icns_extraction();
    ok &= test_native_pkg_dmg_and_zip_installers();
    ok &= test_live_http_download_install_and_exec();
    ok &= test_libsystem_expanded_symbols();
    ok &= test_objc_foundation_cg_swift_and_appkit();
    ok &= test_runtime_class_and_archive_support();
    ok &= test_custom_view_geometry();
    ok &= test_ns_attributed_string();
    ok &= test_ns_date_formatter_and_calendar();
    ok &= test_ns_search_paths_and_notifications();
    ok &= test_installer_symlink_and_apple_toc_regressions();
    ok &= test_framework_coverage_honesty();
    ok &= test_controller_hierarchy();
    ok &= test_appkit_boxes();
    ok &= test_appkit_grid();
    ok &= test_window_toolbar();
    ok &= test_cocoa_alerts();
    ok &= test_cocoa_timers();
    ok &= test_escaping_blocks();
    ok &= test_notification_blocks();
    ok &= test_cocoa_blocks();
    ok &= test_nsarray_fast_enumeration();
    ok &= test_carbon_compat();
    ok &= test_swiftui_symbols();
    ok &= test_compat_symbols();
    ok &= test_macos_global_menu_bar();
    ok &= test_macos_status_menu_bar();
    ok &= test_kvc_bindings_and_kvo();
    ok &= test_swift_runtime_batch();
#if defined(__APPLE__)
    ok &= test_live_optional_import();
#endif
    ok &= test_live_swift_honest_diagnosis();
#if defined(__APPLE__) && defined(__aarch64__)
    ok &= test_live_macho_comprehensive();
#endif
    if (!ok) return 1;
    std::puts("test_darwin: ok");
    return 0;
}
