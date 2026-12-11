#include "darwin/main_nib.hpp"
#include "darwin/plist.hpp"

#include <algorithm>
#include <array>
#include <charconv>
#include <cmath>
#include <filesystem>
#include <fstream>
#include <span>
#include <stdexcept>
#include <unordered_set>
#include <utility>

namespace finn::darwin {
namespace {

using Id = MainNib::Id;
using Kind = MainNib::Kind;
using Text = std::string_view;
constexpr std::size_t max_bytes = 16 * 1024 * 1024;

void require(bool ok, const char* why = "malformed NIBArchive") {
    if (!ok) throw std::runtime_error(why);
}

struct Reader {
    Text data;
    Text take(std::size_t n) {
        require(n <= data.size());
        auto out = data.substr(0, n);
        data.remove_prefix(n);
        return out;
    }
    std::uint64_t little(unsigned n) {
        const auto bytes = take(n);
        std::uint64_t result = 0;
        for (unsigned i = 0; i < n; ++i)
            result |= std::uint64_t(static_cast<unsigned char>(bytes[i])) << (i * 8);
        return result;
    }
    Id index() {
        // NIBArchive sets the high bit on the *last* group.
        Id result = 0;
        for (unsigned shift = 0; shift <= 28; shift += 7) {
            const auto byte = little(1);
            require(shift < 28 || (byte & 0x70) == 0);
            result |= Id(byte & 0x7f) << shift;
            if (byte & 0x80) return result;
        }
        throw std::runtime_error("invalid NIBArchive index");
    }
};

struct Value {
    Text key;
    std::uint64_t number{};
    Text data;
    Id object{};
};
struct Object {
    Text type;
    std::span<const Value> fields;
    const Value* field(Text key) const {
        for (const auto& f : fields) if (f.key == key) return &f;
        return nullptr;
    }
    Id ref(Text key) const {
        auto* f = field(key);
        return f ? f->object : 0;
    }
    std::uint64_t number(Text key, std::uint64_t fallback = 0) const {
        auto* f = field(key);
        return f ? f->number : fallback;
    }
};

struct Archive {
    std::vector<Value> values;
    std::vector<Object> objects;
    std::unordered_set<Id> used;
    MainNib plan;
    std::size_t remaining = max_bytes;

    explicit Archive(Text bytes) {
        Reader header{bytes};
        require(bytes.size() <= max_bytes && header.take(10) == "NIBArchive" &&
                header.little(4) == 1, "expected a compiled NIBArchive v1");
        header.take(4); // Interface Builder's coder version varies between SDKs.
        std::array<std::size_t, 4> counts{};
        std::array<std::size_t, 5> offsets{};
        offsets.back() = bytes.size();
        for (unsigned i = 0; i < 4; ++i) {
            counts[i] = header.little(4);
            offsets[i] = header.little(4);
            require(counts[i] <= (i == 2 ? 500000u : 100000u));
        }
        require(counts[0] > 0 && offsets.front() >= 50 &&
                std::is_sorted(offsets.begin(), offsets.end()));
        auto table = [&](unsigned i) {
            return Reader{bytes.substr(offsets[i], offsets[i + 1] - offsets[i])};
        };
        std::vector<Text> classes, keys;
        auto c = table(3);
        for (std::size_t i = 0; i < counts[3]; ++i) {
            const auto length = c.index();
            c.take(std::size_t(c.index()) * 4);
            const auto name = c.take(length);
            require(length > 1 && length <= 1024 && name.back() == 0);
            classes.push_back(name.substr(0, length - 1));
        }
        auto k = table(1);
        for (std::size_t i = 0; i < counts[1]; ++i) {
            auto key = k.take(k.index());
            require(key.size() <= 1024);
            keys.push_back(key);
        }
        auto v = table(2);
        for (std::size_t i = 0; i < counts[2]; ++i) {
            const auto key = v.index();
            require(key < keys.size());
            Value field{};
            field.key = keys[key];
            const auto type = v.little(1);
            switch (type) {
                case 0: case 1: case 2: case 3: field.number = v.little(1u << type); break;
                case 4: case 5: field.number = type == 5; break;
                case 6: case 7: v.take(type == 6 ? 4 : 8); break;
                case 8: field.data = v.take(v.index()); break;
                case 9: break;
                case 10:
                    field.object = v.little(4);
                    require(field.object < counts[0]);
                    break;
                default: throw std::runtime_error("unsupported NIBArchive value type");
            }
            values.push_back(field);
        }
        auto o = table(0);
        std::size_t budget = 2 * values.size();
        for (std::size_t i = 0; i < counts[0]; ++i) {
            const auto type = o.index(), start = o.index(), length = o.index();
            require(type < classes.size() && start <= values.size() &&
                    length <= values.size() - start && length <= budget);
            budget -= length;
            objects.push_back({classes[type], std::span<const Value>(values).subspan(start, length)});
        }
    }

    std::string string(Id index, Text key) {
        const auto id = objects[index].ref(key);
        if (!id) return {};
        const auto* data = objects[id].field("NS.bytes");
        require((objects[id].type == "NSString" || objects[id].type == "NSMutableString") &&
                data && data->data.size() <= 65536 && data->data.size() <= remaining &&
                data->data.find('\0') == Text::npos, "unsupported NIB string");
        remaining -= data->data.size();
        return std::string(data->data);
    }

    std::vector<Id> members(Id index, Text key) const {
        std::vector<Id> ids;
        if (Id list = objects[index].ref(key)) {
            const auto& collection = objects[list];
            require(collection.type == "NSArray" || collection.type == "NSMutableArray" ||
                    collection.type == "NSSet" || collection.type == "NSMutableSet",
                    "unsupported NIB collection");
            for (const auto& f : collection.fields) {
                if (f.key != "UINibEncoderEmptyKey") continue;
                require(f.object && ids.size() < 8192, "invalid NIB collection member");
                ids.push_back(f.object);
            }
        }
        return ids;
    }

    MainNib::Node& add(Id id, Kind kind, Id parent = 0) {
        require(id && used.insert(id).second && used.size() <= 4096,
                "duplicate or excessive NIB objects");
        auto& node = plan.nodes.emplace_back();
        node.id = id;
        node.kind = kind;
        node.parent = parent;
        return node;
    }

    MainNib::Frame frame(Id id, bool window) {
        auto text = string(id, window ? "NSWindowRect" : "NSFrame");
        const bool size_only = !window && text.empty();
        if (size_only) text = string(id, "NSFrameSize");
        Text s(text);
        auto token = [&](char c) {
            while (s.starts_with(' ')) s.remove_prefix(1);
            require(s.starts_with(c), "invalid NIB frame");
            s.remove_prefix(1);
        };
        auto coordinate = [&] {
            while (s.starts_with(' ')) s.remove_prefix(1);
            double x{};
            auto parsed = std::from_chars(s.data(), s.data() + s.size(), x);
            require(parsed.ec == std::errc{} && std::isfinite(x) && std::abs(x) <= 16384,
                    "invalid NIB coordinate");
            s.remove_prefix(parsed.ptr - s.data());
            return x;
        };
        MainNib::Frame f;
        if (!size_only) {
            token('{'); token('{'); f.x = coordinate(); token(','); f.y = coordinate();
            token('}'); token(',');
        }
        token('{'); f.width = coordinate(); token(','); f.height = coordinate(); token('}');
        if (!size_only) token('}');
        require(s.empty() && f.width > 0 && f.height > 0, "invalid NIB size");
        return f;
    }

    void view(Id id, Id parent, unsigned depth) {
        require(depth <= 64, "NIB view tree too deep");
        const auto& obj = objects[id];
        const auto cell = obj.ref("NSCell");
        Kind kind;
        if (obj.type == "NSView") kind = depth ? Kind::View : Kind::Content;
        else if (obj.type == "NSButton") {
            require(objects[cell].type == "NSButtonCell", "unsupported NIB button cell");
            kind = Kind::Button;
        } else if (obj.type == "NSTextField") {
            require(objects[cell].type == "NSTextFieldCell", "unsupported NIB text cell");
            constexpr unsigned editable = 1u << 28;
            kind = objects[cell].number("NSCellFlags") & editable ? Kind::Field : Kind::Label;
        } else throw std::runtime_error("unsupported NIB view " + std::string(obj.type));
        require(depth || kind == Kind::Content, "unsupported NIB content view");
        auto& n = add(id, kind, parent);
        if (depth) n.frame = frame(id, false);
        if (cell) n.text = string(cell, "NSContents");
        n.enabled = obj.number("NSEnabled", 1);
        n.alignment = obj.number("NSControlTextAlignment");
        n.visible = !(obj.number("NSvFlags") & 0x80000000);
        for (auto sub : members(id, "NSSubviews")) view(sub, id, depth + 1);
    }

    void menu(Id id, Id parent = 0, unsigned depth = 0) {
        require(depth <= 32 && objects[id].type == "NSMenu", "invalid NIB menu");
        add(id, Kind::Menu, parent).text = string(id, "NSTitle");
        for (auto item : members(id, "NSMenuItems")) {
            const auto& obj = objects[item];
            require(obj.type == "NSMenuItem");
            auto& n = add(item, obj.number("NSIsSeparator") ? Kind::Separator : Kind::Item, id);
            n.text = string(item, "NSTitle");
            // The shell's single-key shortcuts map Command to Control.
            constexpr unsigned command = 1u << 20;
            if (obj.number("NSKeyEquivModMask", command) == command)
                n.key = string(item, "NSKeyEquiv");
            n.enabled = !obj.number("NSIsDisabled");
            if (auto sub = obj.ref("NSSubmenu")) menu(sub, item, depth + 1);
        }
    }

    MainNib decode() {
        auto root = objects[0].ref("IB.objectdata");
        require(objects[root].type == "NSIBObjectData", "missing Interface Builder object data");
        auto visible = members(root, "NSVisibleWindows");
        std::unordered_set<Id> shown(visible.begin(), visible.end());
        for (Id i = 1; i < objects.size(); ++i) {
            const auto& obj = objects[i];
            if (obj.type == "NSCustomObject") {
                auto name = string(i, "NSClassName");
                if (name == "NSFontManager") continue;
                require(!name.empty() && name.size() < 256);
                add(i, name == "NSApplication" ? Kind::Application : Kind::Controller).text = name;
            } else if (obj.type == "NSWindowTemplate") {
                require(string(i, "NSWindowClass") == "NSWindow", "unsupported NIB window class");
                auto& n = add(i, Kind::Window);
                n.frame = frame(i, true);
                n.text = string(i, "NSWindowTitle");
                n.visible = shown.contains(i);
                view(obj.ref("NSWindowView"), i, 0);
            } else if (obj.type == "NSMenu" && string(i, "NSName") == "_NSMainMenu") {
                menu(i);
            }
        }
        const auto owner = objects[root].ref("NSRoot");
        require(used.contains(owner) && objects[owner].type == "NSCustomObject" &&
                string(owner, "NSClassName") == "NSApplication", "unsupported NIB owner");
        for (auto id : members(root, "NSConnections")) {
            const auto& obj = objects[id];
            const auto src = obj.ref("NSSource"), dst = obj.ref("NSDestination");
            const bool outlet = obj.type == "NSNibOutletConnector";
            require(outlet || obj.type == "NSNibControlConnector", "unsupported NIB connector");
            auto label = string(id, "NSLabel");
            require(src && !label.empty() && label.size() <= 256 && plan.connections.size() < 8192);
            const auto colon = label.find(':');
            require(colon == std::string::npos || (!outlet && colon == label.size() - 1),
                    "unsupported NIB connector signature");
            plan.connections.push_back({src, dst, std::move(label), outlet});
        }
        return std::move(plan);
    }
};

}  // namespace

bool decode_main_nib(Text bytes, MainNib& result, std::string& error) {
    result = {};
    error.clear();
    try {
        result = Archive(bytes).decode();
        return true;
    } catch (const std::runtime_error& e) {
        error = e.what();
        return false;
    }
}

bool read_main_nib(const std::string& bundle, MainNib& result, std::string& error) {
    namespace fs = std::filesystem;
    result = {};
    error.clear();
    if (bundle.empty()) return true;
    const auto contents = fs::path(bundle) / "Contents";
    const auto info = parse_plist_file((contents / "Info.plist").string(), &error);
    if (!info) return false;
    if (!info->get_string("NSMainStoryboardFile").empty()) {
        error = "main storyboards are unsupported";
        return false;
    }
    auto name = info->get_string("NSMainNibFile");
    if (name.empty()) return true;
    if (!name.ends_with(".nib")) name += ".nib";
    auto region = info->get_string("CFBundleDevelopmentRegion", "en") + ".lproj";
    if (name.find_first_of("/\\") != std::string::npos || region.find_first_of("/\\") != std::string::npos ||
        name.find('\0') != std::string::npos || region.find('\0') != std::string::npos) {
        error = "invalid main nib path";
        return false;
    }
    for (const auto& dir : std::array<std::string, 4>{"", "Base.lproj", region, "en.lproj"}) {
        const auto path = contents / "Resources" / dir / name;
        std::error_code ec;
        if (!fs::is_regular_file(path, ec)) continue;
        const auto size = fs::file_size(path, ec);
        if (!ec && size <= max_bytes) {
            std::string bytes(size, '\0');
            std::ifstream stream(path, std::ios::binary);
            if (stream.read(bytes.data(), bytes.size())) return decode_main_nib(bytes, result, error);
        }
        error = "unreadable or oversized main nib " + name;
        return false;
    }
    error = "missing or unsupported main nib " + name;
    return false;
}

}  // namespace finn::darwin
