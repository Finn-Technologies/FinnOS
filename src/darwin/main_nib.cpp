#include "darwin/main_nib.hpp"
#include "darwin/plist.hpp"

#include <algorithm>
#include <array>
#include <charconv>
#include <cmath>
#include <filesystem>
#include <fstream>
#include <map>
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
    MainNib& plan;
    Id base;
    std::map<Id, Id> bindings;
    std::size_t remaining = max_bytes;

    // Each file in a storyboard starts numbering at zero. Only declared
    // external placeholders may refer to objects in another archive.
    Id resolved(Id id) const {
        if (auto it = bindings.find(id); it != bindings.end()) return it->second;
        return id ? base + id : 0;
    }

    Archive(Text bytes, MainNib& out, Id offset = 0) : plan(out), base(offset) {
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

    std::string string_at(Id id) {
        if (!id) return {};
        const auto* data = objects[id].field("NS.bytes");
        require((objects[id].type == "NSString" || objects[id].type == "NSMutableString" ||
                 objects[id].type == "NSLocalizableString") &&
                data && data->data.size() <= 65536 && data->data.size() <= remaining &&
                data->data.find('\0') == Text::npos, "unsupported NIB string");
        remaining -= data->data.size();
        return std::string(data->data);
    }

    std::string string(Id index, Text key) { return string_at(objects[index].ref(key)); }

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
        require(id && used.insert(id).second && plan.nodes.size() < 4096,
                "duplicate or excessive NIB objects");
        auto& node = plan.nodes.emplace_back();
        node.id = resolved(id);
        node.kind = kind;
        node.parent = resolved(parent);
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

    Id number_format(Id id) {
        require(objects[id].type == "NSNumberFormatter", "unsupported NIB field formatter");
        if (used.contains(id)) return resolved(id);
        used.insert(id);
        MainNib::NumberFormat format;
        format.id = resolved(id);
        const auto attrs = objects[id].ref("NS.attributes");
        if (attrs) {
            const auto& dict = objects[attrs];
            require((dict.type == "NSDictionary" || dict.type == "NSMutableDictionary") &&
                    dict.number("NSInlinedValue"), "unsupported number formatter attributes");
            Id key = 0;
            for (const auto& field : dict.fields) {
                if (field.key != "UINibEncoderEmptyKey") continue;
                require(field.object, "invalid number formatter attribute");
                if (!key) { key = field.object; continue; }
                const auto name = string_at(key);
                key = 0;
                const auto& value = objects[field.object];
                if (name == "allowsFloats") format.allows_floats = value.number("NS.boolval");
                if (name != "minimumIntegerDigits" && name != "maximumIntegerDigits" &&
                    name != "formatWidth") continue;
                const auto digits = value.number("NS.intval", UINT64_MAX);
                require(digits <= 1024, "invalid NIB integer format");
                if (name == "minimumIntegerDigits") format.minimum_digits = digits;
                if (name == "maximumIntegerDigits") format.maximum_digits = digits;
                if (name == "formatWidth") format.width = digits;
            }
            require(!key, "missing number formatter value");
        }
        plan.number_formats.push_back(format);
        return format.id;
    }

    void view(Id id, Id parent, unsigned depth, Id page = 0) {
        require(depth <= 64, "NIB view tree too deep");
        const auto& obj = objects[id];
        const auto cell = obj.ref("NSCell");
        Kind kind;
        if (obj.type == "NSView" || (obj.type == "NSClassSwapper" &&
            string(id, "NSOriginalClassName") == "NSView" && string(id, "NSClassName") == "NSView"))
            kind = page ? Kind::Page : depth ? Kind::View : Kind::Content;
        else if (obj.type == "NSBox") kind = Kind::Box;
        else if (obj.type == "NSTabView") kind = Kind::Tabs;
        else if (obj.type == "NSSplitView") kind = Kind::Split;
        else if (obj.type == "NSScrollView") kind = Kind::Scroll;
        else if (obj.type == "NSTextView") kind = Kind::TextView;
        else if (obj.type == "NSPopUpButton") {
            require(objects[cell].type == "NSPopUpButtonCell", "unsupported NIB popup cell");
            kind = Kind::Popup;
        } else if (obj.type == "NSButton") {
            require(objects[cell].type == "NSButtonCell", "unsupported NIB button cell");
            kind = Kind::Button;
        } else if (obj.type == "NSTextField") {
            require(objects[cell].type == "NSTextFieldCell", "unsupported NIB text cell");
            constexpr unsigned editable = 1u << 28;
            kind = (objects[cell].number("NSCellFlags") & editable) || objects[cell].number("NSDrawsBackground")
                   ? Kind::Field : Kind::Label;
        } else throw std::runtime_error("unsupported NIB view " + std::string(obj.type));
        require(depth || kind == Kind::Content, "unsupported NIB content view");
        require(!page || kind == Kind::Page, "unsupported NIB tab content");
        auto& n = add(id, kind, parent);
        if (depth) n.frame = frame(id, false);
        if (kind == Kind::Button || kind == Kind::Popup || kind == Kind::Field || kind == Kind::Label) {
            // Interface Builder can attach actions and value outlets to
            // either the control or its cell. Both use the same Qt widget.
            require(bindings.emplace(cell, resolved(id)).second, "shared NIB control cell");
            const auto& contents = objects[objects[cell].ref("NSContents")];
            if (contents.type == "NSNumber" && contents.field("NS.intval"))
                n.text = std::to_string(static_cast<std::int64_t>(contents.number("NS.intval")));
            else if (kind != Kind::Popup)
                n.text = string(cell, "NSContents");
            if (const auto formatter = objects[cell].ref("NSFormatter"))
                n.formatter = number_format(formatter);
        }
        n.enabled = obj.number("NSEnabled", 1) && !(objects[cell].number("NSCellFlags") & (1u << 29));
        if (kind == Kind::Popup) {
            const auto menu = objects[cell].ref("NSMenu");
            require(objects[menu].type == "NSMenu", "missing NIB popup menu");
            for (auto item : members(menu, "NSMenuItems")) {
                require(objects[item].type == "NSMenuItem" && !objects[item].number("NSIsSeparator"),
                        "unsupported NIB popup item");
                n.titles.push_back(string(item, "NSTitle"));
            }
            const auto selected = static_cast<std::int64_t>(
                objects[cell].number("NSSelectedIndex", n.titles.empty() ? UINT64_MAX : 0));
            require(selected >= -1 && selected < static_cast<std::int64_t>(n.titles.size()),
                    "invalid NIB popup selection");
            n.selection = static_cast<int>(selected);
        }
        n.alignment = obj.number("NSControlTextAlignment");
        n.visible = !(obj.number("NSvFlags") & 0x80000000);
        n.resize_mask = obj.number("NSvFlags") & 63;
        n.identifier = string(id, "NSReuseIdentifierKey");
        if (kind == Kind::Field) {
            n.editable = objects[cell].number("NSCellFlags") & (1u << 28);
            n.multiline = !obj.number("NSControlUsesSingleLineMode") && n.frame.height >= 40;
        }
        if (page) {
            n.text = string(page, "NSLabel");
            n.selected = objects[parent].ref("NSSelectedTabViewItem") == page;
        }
        if (kind == Kind::Box) {
            const auto content = obj.ref("NSContentView");
            if (obj.number("NSBoxType") == 2) {
                require(!content && members(id, "NSSubviews").empty(),
                        "unsupported NIB separator content");
                n.separator_box = true;
                return;
            }
            require(!obj.number("NSBoxType") && content && objects[content].type == "NSView",
                    "unsupported NIB box");
            if (obj.number("NSTitlePosition", 2)) n.text = string(obj.ref("NSTitleCell"), "NSContents");
            view(content, id, depth + 1);
            return;
        }
        if (kind == Kind::Tabs) {
            const auto items = members(id, "NSTabViewItems");
            require(!items.empty(), "empty NIB tab view");
            // NSSubviews contains only the selected page. Each item owns
            // its page, including those that will become visible later.
            for (auto item : items) {
                require(objects[item].type == "NSTabViewItem", "invalid NIB tab item");
                view(objects[item].ref("NSView"), id, depth + 1, item);
            }
            return;
        }
        if (kind == Kind::Split) {
            n.vertical = obj.number("NSIsVertical");
            const auto children = members(id, obj.ref("NSArrangedSubviews") ? "NSArrangedSubviews" : "NSSubviews");
            for (auto child : children) view(child, id, depth + 1);
            return;
        }
        if (kind == Kind::Scroll) {
            const auto& clip = objects[obj.ref("NSContentView")];
            const auto doc = clip.ref("NSDocView");
            require(clip.type == "NSClipView" && objects[doc].type == "NSTextView",
                    "unsupported NIB scroll document");
            view(doc, id, depth + 1);
            return;
        }
        if (kind == Kind::TextView) {
            const auto& shared = objects[obj.ref("NSSharedData")];
            n.editable = shared.number("NSFlags", 2) & 2;
            const auto& container = objects[obj.ref("NSTextContainer")];
            const auto& manager = objects[container.ref("NSLayoutManager")];
            n.text = string(manager.ref("NSTextStorage"), "NSString");
        }
        // Paired parent-edge constraints have the same resize behavior as
        // flexible width or height. Keep the archived insets as the baseline.
        std::map<Id, unsigned> edges;
        std::map<Id, Id> below;
        for (auto constraint : members(id, "NSViewConstraints")) {
            const auto& c = objects[constraint];
            const Id a = c.ref("NSFirstItem"), b = c.ref("NSSecondItem");
            const auto attr = c.number("NSFirstAttribute");
            if ((a == id || b == id) && attr > 0 && attr <= 10 &&
                attr == c.number("NSSecondAttribute") && c.number("NSRelation") == 0)
                edges[a == id ? b : a] |= (1u << attr);
            if (objects[a].type == "NSBox" && attr == 3 && c.number("NSSecondAttribute") == 4 &&
                c.number("NSRelation") == 0 && string(constraint, "NSSymbolicConstant") == "NSSpace")
                below[a] = b;
        }
        std::map<Id, std::size_t> siblings;
        for (auto sub : members(id, "NSSubviews")) {
            const auto start = plan.nodes.size();
            view(sub, id, depth + 1);
            siblings[sub] = start;
            auto& child = plan.nodes[start];
            const unsigned e = edges[sub];
            const bool left = e & ((1u << 1) | (1u << 5)), right = e & ((1u << 2) | (1u << 6));
            const bool top = e & (1u << 3), bottom = e & (1u << 4);
            if ((left && right) || ((left || right) && (e & (1u << 9)))) child.resize_mask |= 2;
            if ((top && bottom) || ((top || bottom) && (e & (1u << 10)))) child.resize_mask |= 16;
        }
        // A box can be archived at its design position even though its
        // title should follow the preceding row with standard spacing.
        for (auto [box, above] : below) {
            if (!siblings.contains(box) || !siblings.contains(above)) continue;
            auto& f = plan.nodes[siblings.at(box)].frame;
            const auto top = plan.nodes[siblings.at(above)].frame.y - 8;
            if (top <= f.y) continue;
            if (edges[box] & (1u << 4)) f.height = top - f.y;
            else f.y = top - f.height;
        }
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

    Id object_data() const {
        auto root = objects[0].ref("IB.objectdata");
        require(objects[root].type == "NSIBObjectData", "missing Interface Builder object data");
        require(objects[objects[root].ref("NSRoot")].type == "NSCustomObject", "missing NIB owner");
        return root;
    }

    void window(Id id, bool shown) {
        require(objects[id].type == "NSWindowTemplate" && string(id, "NSWindowClass") == "NSWindow",
                "unsupported NIB window class");
        auto& n = add(id, Kind::Window);
        n.frame = frame(id, true);
        n.text = string(id, "NSWindowTitle");
        n.visible = shown;
    }

    void connection(Id id) {
        const auto& obj = objects[id];
        const auto src = obj.ref("NSSource"), dst = obj.ref("NSDestination");
        if (obj.type == "NSIBUserDefinedRuntimeAttributesConnector") {
            const auto target = obj.ref("NSObject");
            const auto keys = members(id, "NSKeyPaths"), values = members(id, "NSValues");
            require(keys.size() == 1 && values.size() == 1 &&
                    string_at(keys.front()) == "autoresizesSubviews" &&
                    objects[values.front()].type == "NSNumber" &&
                    objects[values.front()].field("NS.boolval"), "unsupported NIB runtime attribute");
            for (auto& n : plan.nodes) {
                if (n.id != resolved(target)) continue;
                n.autoresizes_subviews = objects[values.front()].number("NS.boolval");
                return;
            }
            throw std::runtime_error("unknown NIB runtime attribute target");
        }
        if (obj.type == "NSIBHelpConnector" && string(id, "NSFile") == "NSToolTipHelpKey") {
            for (auto& n : plan.nodes)
                if (n.id == resolved(dst)) n.tooltip = string(id, "NSMarker");
            return;
        }
        if (obj.type == "NSNibBindingConnector") {
            auto name = string(id, "NSBinding");
            auto path = string(id, "NSKeyPath");
            require(src && dst && used.contains(src) && used.contains(dst) &&
                    !path.empty() && path.size() <= 256 && !obj.ref("NSOptions") &&
                    plan.bindings.size() < 8192, "invalid NIB binding");
            const auto control = objects[src].type;
            require((name == "content" && control == "NSPopUpButton") ||
                    (name == "contentArray" && control == "NSArrayController"),
                    "unsupported NIB binding");
            plan.bindings.push_back({resolved(src), resolved(dst), std::move(name), std::move(path)});
            return;
        }
        const bool outlet = obj.type == "NSNibOutletConnector";
        require(outlet || obj.type == "NSNibControlConnector", "unsupported NIB connector");
        auto label = string(id, "NSLabel");
        require(src && !label.empty() && label.size() <= 256 && plan.connections.size() < 8192);
        const auto colon = label.find(':');
        require(colon == std::string::npos || (!outlet && colon == label.size() - 1),
                "unsupported NIB connector signature");
        plan.connections.push_back({resolved(src), resolved(dst), std::move(label), outlet});
    }

    void decode(bool storyboard_menu = false, Text controller = {}) {
        const auto root = object_data(), owner = objects[root].ref("NSRoot");
        const auto cls = string(owner, "NSClassName");
        if (controller.empty()) {
            require(cls == (storyboard_menu ? "NSObject" : "NSApplication"), "unsupported NIB owner");
        } else {
            require(cls == controller || cls == "NSWindowController", "wrong NIB window controller");
            add(owner, Kind::Owner);
        }
        Id owned_window = 0;
        auto visible = members(root, "NSVisibleWindows");
        std::unordered_set<Id> shown(visible.begin(), visible.end());
        for (Id i = 1; i < objects.size(); ++i) {
            const auto& obj = objects[i];
            if (i == owner && (storyboard_menu || !controller.empty())) continue;
            if (obj.type == "NSCustomObject" ||
                (obj.type == "NSClassSwapper" && string(i, "NSOriginalClassName") == "NSObject")) {
                auto name = string(i, "NSClassName");
                if (name == "NSFontManager") continue;
                require(!name.empty() && name.size() < 256);
                add(i, name == "NSApplication" ? Kind::Application : Kind::Controller).text = name;
            } else if (obj.type == "NSArrayController") {
                add(i, Kind::ArrayController);
            } else if (obj.type == "NSWindowTemplate") {
                require(!storyboard_menu, "unexpected window in storyboard menu");
                if (!controller.empty()) {
                    require(!owned_window, "multiple windows in controller nib");
                    owned_window = i;
                }
                window(i, controller.empty() && shown.contains(i));
                view(obj.ref("NSWindowView"), i, 0);
            } else if (obj.type == "NSMenu" && string(i, "NSName") == "_NSMainMenu") {
                require(controller.empty(), "unexpected main menu in controller nib");
                menu(i);
            }
        }
        require(controller.empty() || owned_window, "missing window in controller nib");
        for (auto id : members(root, "NSConnections")) {
            const auto& obj = objects[id];
            if (owned_window && obj.type == "NSNibOutletConnector" && obj.ref("NSSource") == owner &&
                string(id, "NSLabel") == "window") {
                require(obj.ref("NSDestination") == owned_window, "invalid controller window outlet");
                continue;
            }
            connection(id);
        }
    }

    Id outlet(Id source, Text label) {
        Id target = 0;
        for (auto id : members(object_data(), "NSConnections")) {
            const auto& obj = objects[id];
            if (obj.type == "NSNibOutletConnector" && obj.ref("NSSource") == source &&
                string(id, "NSLabel") == label) {
                require(!target, "duplicate storyboard outlet");
                target = obj.ref("NSDestination");
            }
        }
        require(target, "missing storyboard outlet");
        return target;
    }

    struct Scene {
        Id window, controller;
        std::string view_nib;
        std::map<std::string, Id> external;
    };

    std::string controller_name(Id id, Text expected) {
        if (objects[id].type == expected) return std::string(expected);
        require(objects[id].type == "NSClassSwapper", "unsupported storyboard controller");
        auto original = string(id, "NSOriginalClassName");
        require(original == expected || (expected == "NSWindowController" && original == "IBNSWindowController"),
                "unsupported storyboard controller class");
        auto name = string(id, "NSClassName");
        require(!name.empty() && name.size() < 256, "invalid storyboard controller class");
        return name;
    }

    Scene window_scene() {
        const auto root = object_data(), owner = objects[root].ref("NSRoot");
        const Id wc = outlet(owner, "sceneController");
        const Id win = objects[wc].ref("IBWindowTemplate");
        const Id vc = objects[wc].ref("IBWindowTemplateContentViewController");
        require(win && vc, "expected a storyboard window with a content view controller");
        window(win, true);
        add(wc, Kind::WindowController, win).text = controller_name(wc, "NSWindowController");
        add(vc, Kind::ViewController, win).text = controller_name(vc, "NSViewController");
        Scene scene{resolved(win), resolved(vc), string(vc, "NSNibName"), {}};
        if (auto table = objects[vc].ref("NSExternalObjectsTableForViewLoading")) {
            require(objects[table].type == "NSDictionary", "invalid storyboard object table");
            Id key = 0;
            for (const auto& f : objects[table].fields) {
                if (f.key != "UINibEncoderEmptyKey") continue;
                require(f.object, "missing storyboard external object");
                if (!key) key = f.object;
                else {
                    require(f.object == vc || f.object == wc || f.object == win,
                            "unsupported storyboard external object");
                    require(scene.external.emplace(string_at(key), resolved(f.object)).second,
                            "duplicate storyboard external object");
                    key = 0;
                }
            }
            require(!key, "incomplete storyboard object table");
        }
        for (auto id : members(root, "NSConnections")) {
            const auto& obj = objects[id];
            if (obj.type == "NSIBUserDefinedRuntimeAttributesConnector" && obj.ref("NSObject") == win) {
                auto keys = members(id, "NSKeyPaths"), targets = members(id, "NSValues");
                require(keys.size() == 1 && string_at(keys.front()) == "contentViewController" &&
                        targets.size() == 1 && targets.front() == vc,
                        "unsupported storyboard window attributes");
                continue;
            }
            require(obj.type == "NSNibOutletConnector", "unsupported storyboard window connector");
            const Id src = obj.ref("NSSource"), dst = obj.ref("NSDestination");
            const auto label = string(id, "NSLabel");
            if ((src == owner && dst == wc && label == "sceneController") ||
                (src == wc && dst == win && label == "window")) continue;
            if ((src == wc || src == vc) && label == "storyboard" &&
                string(dst, "NSExternalObjectPlaceholderIdentifier") == "NSStoryboardPlaceholder") continue;
            require(src == win && label == "delegate" && (dst == wc || dst == vc),
                    "unsupported storyboard window outlet");
            connection(id);
        }
        return scene;
    }

    void content_scene(const Scene& scene) {
        const auto root = object_data(), owner = objects[root].ref("NSRoot");
        const auto content = outlet(owner, "view");
        bindings[owner] = scene.controller;
        for (Id i = 1; i < objects.size(); ++i) {
            if (objects[i].type == "NSNibExternalObjectPlaceholder") {
                auto ref = scene.external.find(string(i, "NSExternalObjectPlaceholderIdentifier"));
                require(ref != scene.external.end(), "unresolved storyboard external object");
                bindings[i] = ref->second;
            } else if (objects[i].type == "NSCustomObject" && string(i, "NSClassName") == "NSApplication") {
                add(i, Kind::Application);
            }
        }
        const auto start = plan.nodes.size();
        view(content, 0, 0);
        plan.nodes[start].parent = scene.window;
        plan.nodes[start].frame = frame(content, false);
        for (auto id : members(root, "NSConnections")) {
            if (objects[id].ref("NSSource") == owner && string(id, "NSLabel") == "view") continue;
            connection(id);
        }
        for (auto id : members(root, "NSAccessibilityConnectors")) {
            if (objects[id].type != "NSNibAXAttributeConnector" ||
                string(id, "AXAttributeTypeArchiveKey") != "AXDescription") continue;
            const Id destination = resolved(objects[id].ref("AXDestinationArchiveKey"));
            for (auto& n : plan.nodes)
                if (n.id == destination) n.description = string(id, "AXAttributeValueArchiveKey");
        }
    }
};

namespace fs = std::filesystem;

void valid_name(Text name) {
    require(!name.empty() && name.size() <= 255 && name != "." && name != ".." &&
            name.find_first_of("/\\") == Text::npos && name.find('\0') == Text::npos,
            "invalid main interface path");
}

std::string resource(const fs::path& path, std::size_t& budget) {
    std::error_code ec;
    if (fs::is_regular_file(path, ec) && !fs::is_symlink(path, ec)) {
        const auto size = fs::file_size(path, ec);
        if (!ec && size <= budget) {
            budget -= size;
            std::string bytes(size, '\0');
            std::ifstream file(path, std::ios::binary);
            if (file.read(bytes.data(), bytes.size())) return bytes;
        }
    }
    throw std::runtime_error("missing, unreadable or oversized interface resource " + path.filename().string());
}

void storyboard(const fs::path& dir, MainNib& plan) {
    std::size_t budget = max_bytes;
    const auto info = parse_plist_bytes(resource(dir / "Info.plist", budget));
    require(info.has_value(), "invalid storyboard Info.plist");
    const auto* version = info->get("NSStoryboardVersion");
    require(version && version->kind == PlistValue::Kind::Int && version->int_val == 1,
            "unsupported storyboard version");
    const auto* names = info->get("NSViewControllerIdentifiersToNibNames");
    const auto initial = info->get_string("NSStoryboardDesignatedEntryPointIdentifier");
    require(names && !initial.empty(), "missing initial storyboard controller");
    auto nib = [&](std::string name) {
        valid_name(name);
        if (!name.ends_with(".nib")) name += ".nib";
        return resource(dir / name, budget);
    };
    Id offset = 0;
    if (auto menu = info->get_string("NSStoryboardMainMenu"); !menu.empty()) {
        const auto bytes = nib(names->get_string(menu, menu));
        Archive archive(bytes, plan);
        archive.decode(true);
        offset = static_cast<Id>(archive.objects.size());
    }
    Archive::Scene scene;
    {
        const auto bytes = nib(names->get_string(initial));
        Archive archive(bytes, plan, offset);
        scene = archive.window_scene();
        offset += static_cast<Id>(archive.objects.size());
    }
    const auto bytes = nib(scene.view_nib);
    Archive(bytes, plan, offset).content_scene(scene);
}

}  // namespace

bool MainNib::independent_controller(const Node& node) const {
    return node.kind == Kind::Controller && node.id && !node.parent &&
           std::none_of(nodes.begin(), nodes.end(),
               [&](const auto& child) { return child.parent == node.id; }) &&
           std::none_of(bindings.begin(), bindings.end(),
               [&](const auto& b) { return b.control == node.id || b.source == node.id; }) &&
           std::none_of(connections.begin(), connections.end(),
               [&](const auto& c) { return c.source == node.id || c.destination == node.id; });
}

bool decode_main_nib(Text bytes, MainNib& result, std::string& error) {
    result = {};
    error.clear();
    try {
        MainNib plan;
        Archive(bytes, plan).decode();
        result = std::move(plan);
        return true;
    } catch (const std::runtime_error& e) {
        error = e.what();
        return false;
    }
}

static bool read_interface(const std::string& bundle, std::string name, Text controller,
                           MainNib& result, std::string& error) {
    result = {};
    error.clear();
    if (bundle.empty() && controller.empty()) return true;
    if (bundle.empty()) {
        error = "missing window nib bundle";
        return false;
    }
    const auto contents = fs::path(bundle) / "Contents";
    const auto info = parse_plist_file((contents / "Info.plist").string(), &error);
    if (!info) return false;
    bool board = false;
    if (controller.empty()) {
        name = info->get_string("NSMainStoryboardFile");
        board = !name.empty();
        if (!board) name = info->get_string("NSMainNibFile");
        if (name.empty()) return true;
    }
    try {
        valid_name(name);
        const auto suffix = board ? ".storyboardc" : ".nib";
        if (!name.ends_with(suffix)) name += suffix;
        auto region = info->get_string("CFBundleDevelopmentRegion", "en") + ".lproj";
        valid_name(region);
        for (const auto& dir : std::array<std::string, 4>{"", "Base.lproj", region, "en.lproj"}) {
            const auto path = contents / "Resources" / dir / name;
            std::error_code ec;
            if (fs::is_symlink(path, ec)) continue;
            if (board) {
                if (!fs::is_directory(path, ec)) continue;
                MainNib plan;
                storyboard(path, plan);
                result = std::move(plan);
                return true;
            }
            if (!fs::is_regular_file(path, ec)) continue;
            std::size_t budget = max_bytes;
            MainNib plan;
            Archive(resource(path, budget), plan).decode(false, controller);
            result = std::move(plan);
            return true;
        }
        error = (board ? "missing or unsupported main storyboard " :
                 controller.empty() ? "missing or unsupported main nib " : "missing window nib ") + name;
    } catch (const std::runtime_error& e) {
        error = e.what();
    }
    return false;
}

bool read_main_nib(const std::string& bundle, MainNib& result, std::string& error) {
    return read_interface(bundle, {}, {}, result, error);
}

bool read_window_nib(const std::string& bundle, std::string name, Text controller,
                     MainNib& result, std::string& error) {
    if (controller.empty()) {
        result = {};
        error = "missing window controller class";
        return false;
    }
    return read_interface(bundle, std::move(name), controller, result, error);
}

}  // namespace finn::darwin
