// Shared wire format for the macOS global menu bar.
//
// finn-darwin publishes the focused guest app's NSMenu tree here and
// finn-shell renders it in the screen-top menu bar; finn-shell writes an
// action file back and finn-darwin dispatches it. Both processes include
// this header so the format cannot drift, the same way windows.tsv is the
// compositor -> shell contract. Pure C++20, no Qt, line-oriented TSV: JSON
// belongs at external boundaries, never in this IPC (see AGENTS.md).
//
// State file (per finn-darwin pid, written atomically via tmp+rename):
//   finn-macos-menu\t1\t<pid>\t<sequence>\t<app name, escaped>
//   item\t<path>\t<depth>\t<flags>\t<key equivalent, escaped>\t<title, escaped>
//     ... one line per item, depth-first. <path> is dotted indexes from the
//     top level ("0.2.1"); <flags> is "-" or any of S (separator), D
//     (disabled), M (has submenu). Titles/keys escape % \t \n \r as
//     %25 %09 %0A %0D so a title can never forge a field or a line.
//
// Action file (per finn-darwin pid, written by finn-shell, removed after
// dispatch by finn-darwin):
//   finn-macos-menu-action\t1\t<pid>\t<kind>\t<status index>\t<path>\n
// kind is 'm' (main menu; status index 0), 's' (the statusIndex-th
// published NSStatusItem menu, 0-based in the status file's order), 'b'
// (click on that status item's button itself; path is the dummy "0"), or
// 'p' (the transient `popUpMenuPositioningItem:` popup, status index 0).
//
// Status file (per finn-darwin pid, same lifecycle as the main file):
//   finn-macos-status\t1\t<pid>\t<sequence>\n
//   status\t<index>\t<escaped button title>\t<has-image 0/1>\t<image source, escaped>
//     (the last two fields are omitted by older publishers)
//   item\t<path>\t<depth>\t<flags>\t<key equivalent, escaped>\t<title, escaped>
//     ... item lines restart paths per status item (raw menu order,
//     separators included, unlike the filtered main-menu top level).
//
// Popup file (per finn-darwin pid, written when the guest calls
// popUpMenuPositioningItem:atLocation:inView: or popUpContextMenu:):
//   finn-macos-popup\t1\t<pid>\t<sequence>\t<x>\t<y>\n
//   item\t...   (raw menu order, as status)
// Version 1 uses screen coordinates. Version 2 appends the width and
// height of the guest window and measures x/y from its top left. Wayland
// clients know the local position, while the shell knows the frame on
// screen. The action file carries a pick after the popUp* call returns.
//
// A menu with no main menu publishes nothing (no file), and finn-darwin
// removes its file when its window loses activation or the process exits,
// so the shell never shows a stale app's menus.

#ifndef FINN_COMMON_MACOS_MENU_BAR_HPP
#define FINN_COMMON_MACOS_MENU_BAR_HPP

#include <algorithm>
#include <cerrno>
#include <charconv>
#include <csignal>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace finn::macos_menu {

// An abrupt exit can leave the last atomic publication behind. Signal
// zero checks the process without delivering a signal or removing a file
// that a new publisher could already have replaced.
inline bool publisher_alive(int pid) {
    return pid > 0 && (::kill(pid, 0) == 0 || errno == EPERM);
}

inline constexpr std::string_view kMenuMagic = "finn-macos-menu";
inline constexpr std::string_view kStatusMagic = "finn-macos-status";
inline constexpr std::string_view kPopupMagic = "finn-macos-popup";
inline constexpr std::string_view kActionMagic = "finn-macos-menu-action";
inline constexpr int kMenuFormatVersion = 1;
// Menu trees are shallow in practice; cap recursion so a cyclic or absurd
// guest tree cannot make publisher or parser loop.
inline constexpr int kMaxDepth = 8;
inline constexpr std::size_t kMaxItems = 4096;

// Small guest-drawn icons travel in the same atomic publication as the
// title. The base64 payload contains two unsigned bytes (width, height)
// followed by RGBA pixels or a template mask tinted by the shell. An
// application can have a different appearance from the menu bar.
inline constexpr std::string_view kStatusBitmap = "rgba8:";
inline constexpr std::string_view kStatusMask = "alpha8:";
// A locale may spell out the weekday and month in the same 2x image.
inline constexpr int kStatusMaxWidth = 192;
inline constexpr int kStatusMaxHeight = 48;
inline constexpr std::size_t kStatusEncodedLimit =
    ((2 + 4 * kStatusMaxWidth * kStatusMaxHeight + 2) / 3) * 4;

inline bool valid_status_pixels(std::string_view raw, bool mask) {
    if (raw.size() < 2) return false;
    const auto w = static_cast<unsigned char>(raw[0]);
    const auto h = static_cast<unsigned char>(raw[1]);
    return w && h && w <= kStatusMaxWidth && h <= kStatusMaxHeight &&
           raw.size() == 2u + (mask ? 1u : 4u) * w * h;
}

struct Item {
    std::string title;
    std::string key_equivalent;
    bool enabled = true;
    bool separator = false;
    std::vector<Item> children;
};

struct MenuBar {
    std::string app_name;
    int pid = 0;
    std::uint64_t sequence = 0;
    // Top-level menus (the main menu's items: app menu, File, Edit, ...).
    std::vector<Item> items;
};

struct StatusMenu {
    std::string title;
    std::vector<Item> items;
    // Button image (icon-only status items): has_image marks presence;
    // image_path holds a local path or a kStatusBitmap or kStatusMask payload.
    bool has_image = false;
    std::string image_path;
};

struct StatusMenuBar {
    int pid = 0;
    std::uint64_t sequence = 0;
    std::vector<StatusMenu> menus;
};

struct PopupMenu {
    int pid = 0;
    std::uint64_t sequence = 0;
    int x = 0;
    int y = 0;
    std::vector<Item> items;
    int window_width = 0;
    int window_height = 0;
};

struct Action {
    int pid = 0;
    bool status = false;       // false: main menu; true: NSStatusItem menu
    bool popup = false;        // true: transient popUpMenu* menu
    bool status_button = false;  // true: click on the status button itself
    int status_index = 0;      // valid when status is true
    std::string path;
    std::vector<int> indexes;
};

inline std::string escape_field(std::string_view in) {
    std::string out;
    out.reserve(in.size());
    for (char c : in) {
        switch (c) {
            case '%': out += "%25"; break;
            case '\t': out += "%09"; break;
            case '\n': out += "%0A"; break;
            case '\r': out += "%0D"; break;
            default: out.push_back(c); break;
        }
    }
    return out;
}

inline std::optional<std::string> unescape_field(std::string_view in) {
    std::string out;
    out.reserve(in.size());
    for (std::size_t i = 0; i < in.size(); ++i) {
        if (in[i] != '%') {
            out.push_back(in[i]);
            continue;
        }
        if (i + 2 >= in.size()) return std::nullopt;
        const char a = in[i + 1];
        const char b = in[i + 2];
        if (a == '2' && b == '5') out.push_back('%');
        else if (a == '0' && b == '9') out.push_back('\t');
        else if (a == '0' && b == 'A') out.push_back('\n');
        else if (a == '0' && b == 'D') out.push_back('\r');
        else return std::nullopt;
        i += 2;
    }
    return out;
}

inline std::vector<std::string_view> split_tabs(std::string_view line) {
    std::vector<std::string_view> cols;
    std::size_t start = 0;
    while (true) {
        const std::size_t pos = line.find('\t', start);
        if (pos == std::string_view::npos) {
            cols.push_back(line.substr(start));
            break;
        }
        cols.push_back(line.substr(start, pos - start));
        start = pos + 1;
    }
    return cols;
}

inline std::string join_path(const std::string& parent, int index) {
    if (parent.empty()) return std::to_string(index);
    return parent + "." + std::to_string(index);
}

inline std::optional<std::vector<int>> parse_path(std::string_view path) {
    if (path.empty() || path.size() > 64) return std::nullopt;
    std::vector<int> out;
    std::size_t start = 0;
    while (start <= path.size()) {
        const std::size_t dot = path.find('.', start);
        const std::string_view tok =
            path.substr(start, dot == std::string_view::npos ? std::string_view::npos
                                                             : dot - start);
        if (tok.empty() || tok.size() > 6) return std::nullopt;
        int value = 0;
        for (char c : tok) {
            if (c < '0' || c > '9') return std::nullopt;
            value = value * 10 + (c - '0');
        }
        if (tok.size() > 1 && tok[0] == '0') return std::nullopt;  // canonical form
        out.push_back(value);
        if (dot == std::string_view::npos) break;
        start = dot + 1;
        if (static_cast<int>(out.size()) > kMaxDepth) return std::nullopt;
    }
    if (out.empty()) return std::nullopt;
    return out;
}

inline const Item* find_item(const std::vector<Item>& items,
                             const std::vector<int>& indexes) {
    const std::vector<Item>* level = &items;
    const Item* found = nullptr;
    for (int idx : indexes) {
        if (idx < 0 || static_cast<std::size_t>(idx) >= level->size()) return nullptr;
        found = &(*level)[static_cast<std::size_t>(idx)];
        level = &found->children;
    }
    return found;
}

inline const Item* find_by_path(const MenuBar& bar, std::string_view path) {
    const auto indexes = parse_path(path);
    if (!indexes) return nullptr;
    return find_item(bar.items, *indexes);
}

namespace detail {
inline void serialize_items(const std::vector<Item>& items, const std::string& parent,
                            int depth, std::string& out, std::size_t& count) {
    for (std::size_t i = 0; i < items.size() && count < kMaxItems; ++i) {
        const Item& item = items[i];
        const std::string path = join_path(parent, static_cast<int>(i));
        std::string flags;
        if (item.separator) flags.push_back('S');
        if (!item.enabled) flags.push_back('D');
        if (!item.children.empty()) flags.push_back('M');
        if (flags.empty()) flags = "-";
        out += "item\t";
        out += path;
        out.push_back('\t');
        out += std::to_string(depth);
        out.push_back('\t');
        out += flags;
        out.push_back('\t');
        out += escape_field(item.key_equivalent);
        out.push_back('\t');
        out += escape_field(item.title);
        out.push_back('\n');
        ++count;
        if (depth < kMaxDepth) {
            serialize_items(item.children, path, depth + 1, out, count);
        }
    }
}
}  // namespace detail

inline std::string serialize(const MenuBar& bar) {
    std::string out = std::string(kMenuMagic) + "\t1\t" + std::to_string(bar.pid) + "\t" +
                      std::to_string(bar.sequence) + "\t" + escape_field(bar.app_name) + "\n";
    std::size_t count = 0;
    detail::serialize_items(bar.items, "", 0, out, count);
    return out;
}

inline std::optional<MenuBar> parse(std::string_view text) {
    MenuBar bar;
    std::vector<std::string_view> lines;
    std::size_t start = 0;
    while (start < text.size()) {
        const std::size_t nl = text.find('\n', start);
        if (nl == std::string_view::npos) {
            lines.push_back(text.substr(start));
            break;
        }
        lines.push_back(text.substr(start, nl - start));
        start = nl + 1;
    }
    if (lines.empty()) return std::nullopt;

    const auto head = split_tabs(lines[0]);
    if (head.size() != 5 || head[0] != kMenuMagic || head[1] != "1") return std::nullopt;
    {
        auto to_uint = [](std::string_view s, std::uint64_t& out) {
            if (s.empty() || s.size() > 18) return false;
            std::uint64_t v = 0;
            for (char c : s) {
                if (c < '0' || c > '9') return false;
                v = v * 10 + static_cast<std::uint64_t>(c - '0');
            }
            out = v;
            return true;
        };
        std::uint64_t pid = 0;
        if (!to_uint(head[2], pid) || pid == 0 || pid > 0x7fffffffu) return std::nullopt;
        if (!to_uint(head[3], bar.sequence)) return std::nullopt;
        bar.pid = static_cast<int>(pid);
    }
    const auto app = unescape_field(head[4]);
    if (!app) return std::nullopt;
    bar.app_name = *app;

    // Rebuild the tree with an explicit stack of open parents. Each line's
    // path must be exactly the path its position implies; anything else is a
    // torn or forged file and is rejected whole rather than half-rendered.
    struct Frame {
        std::vector<Item>* level;
        std::string path;
    };
    std::vector<Frame> stack{{&bar.items, ""}};
    int prev_depth = -1;
    std::size_t total = 0;
    for (std::size_t li = 1; li < lines.size(); ++li) {
        if (lines[li].empty()) continue;
        const auto cols = split_tabs(lines[li]);
        if (cols.size() != 6 || cols[0] != "item") return std::nullopt;
        if (++total > kMaxItems) return std::nullopt;
        const auto indexes = parse_path(cols[1]);
        if (!indexes) return std::nullopt;
        int depth = 0;
        if (cols[2].empty() || cols[2].size() > 2) return std::nullopt;
        for (char c : cols[2]) {
            if (c < '0' || c > '9') return std::nullopt;
            depth = depth * 10 + (c - '0');
        }
        if (static_cast<int>(indexes->size()) - 1 != depth) return std::nullopt;
        if (depth > kMaxDepth || depth > prev_depth + 1) return std::nullopt;

        while (static_cast<int>(stack.size()) - 1 > depth) stack.pop_back();
        if (static_cast<int>(stack.size()) - 1 != depth) return std::nullopt;
        Frame& frame = stack.back();
        const std::string expected =
            join_path(frame.path, static_cast<int>(frame.level->size()));
        if (cols[1] != std::string_view(expected)) return std::nullopt;

        Item item;
        item.enabled = true;
        bool has_children_flag = false;
        if (cols[3] != "-") {
            for (char c : cols[3]) {
                if (c == 'S') item.separator = true;
                else if (c == 'D') item.enabled = false;
                else if (c == 'M') has_children_flag = true;
                else return std::nullopt;
            }
        }
        (void)has_children_flag;  // 'M' is advisory; children lines are the truth.
        const auto key = unescape_field(cols[4]);
        const auto title = unescape_field(cols[5]);
        if (!key || !title) return std::nullopt;
        item.key_equivalent = *key;
        item.title = *title;
        frame.level->push_back(std::move(item));
        // A following deeper line attaches to this item. Resolve its
        // children vector fresh from the tree (find_by_path) rather than
        // caching a pointer across pushes: a push into an ancestor level
        // may reallocate that level and move the item. Frames above the
        // current depth are popped before any such push, and the level-0
        // frame points at bar.items itself, so no frame is ever used
        // after the item it points into has moved.
        if (depth < kMaxDepth) {
            const auto* self_item = find_by_path(bar, expected);
            if (!self_item) return std::nullopt;
            stack.push_back({const_cast<std::vector<Item>*>(&self_item->children),
                             expected});
        }
        prev_depth = depth;
    }
    return bar;
}

inline std::string serialize_status(const StatusMenuBar& bar) {
    std::string out = std::string(kStatusMagic) + "\t1\t" + std::to_string(bar.pid) +
                      "\t" + std::to_string(bar.sequence) + "\n";
    std::size_t count = 0;
    for (std::size_t i = 0; i < bar.menus.size(); ++i) {
        out += "status\t" + std::to_string(i) + "\t" + escape_field(bar.menus[i].title) +
               "\t" + (bar.menus[i].has_image ? "1" : "0") + "\t" +
               escape_field(bar.menus[i].image_path) + "\n";
        detail::serialize_items(bar.menus[i].items, "", 0, out, count);
    }
    return out;
}

inline std::optional<StatusMenuBar> parse_status(std::string_view text) {
    std::vector<std::string_view> lines;
    std::size_t start = 0;
    while (start < text.size()) {
        const std::size_t nl = text.find('\n', start);
        if (nl == std::string_view::npos) {
            lines.push_back(text.substr(start));
            break;
        }
        lines.push_back(text.substr(start, nl - start));
        start = nl + 1;
    }
    if (lines.empty()) return std::nullopt;
    const auto head = split_tabs(lines[0]);
    if (head.size() != 4 || head[0] != kStatusMagic || head[1] != "1") return std::nullopt;
    StatusMenuBar bar;
    {
        auto to_uint = [](std::string_view s, std::uint64_t& out) {
            if (s.empty() || s.size() > 18) return false;
            std::uint64_t v = 0;
            for (char c : s) {
                if (c < '0' || c > '9') return false;
                v = v * 10 + static_cast<std::uint64_t>(c - '0');
            }
            out = v;
            return true;
        };
        std::uint64_t pid = 0;
        if (!to_uint(head[2], pid) || pid == 0 || pid > 0x7fffffffu) return std::nullopt;
        if (!to_uint(head[3], bar.sequence)) return std::nullopt;
        bar.pid = static_cast<int>(pid);
    }
    // Rebuild each section through parse(): synthesize a main-menu text
    // per status item so path/depth validation stays in exactly one place.
    std::size_t li = 1;
    while (li < lines.size()) {
        if (lines[li].empty()) {
            ++li;
            continue;
        }
        const auto cols = split_tabs(lines[li]);
        if ((cols.size() != 3 && cols.size() != 5) || cols[0] != "status") return std::nullopt;
        if (cols[1] != std::to_string(bar.menus.size())) return std::nullopt;
        const auto title = unescape_field(cols[2]);
        if (!title) return std::nullopt;
        bool has_image = false;
        std::string image_path;
        if (cols.size() == 5) {
            has_image = cols[3] == "1";
            const auto path = unescape_field(cols[4]);
            if (!path) return std::nullopt;
            image_path = *path;
        }
        ++li;
        std::string synth = std::string(kMenuMagic) + "\t1\t" + std::to_string(bar.pid) +
                            "\t" + std::to_string(bar.sequence) + "\t" +
                            escape_field(*title) + "\n";
        while (li < lines.size()) {
            const auto peek = split_tabs(lines[li]);
            if (!peek.empty() && peek[0] == "status") break;
            if (!lines[li].empty()) {
                synth += lines[li];
                synth.push_back('\n');
            }
            ++li;
        }
        const auto section = parse(synth);
        if (!section) return std::nullopt;
        StatusMenu menu;
        menu.title = *title;
        menu.items = section->items;
        menu.has_image = has_image;
        menu.image_path = image_path;
        bar.menus.push_back(std::move(menu));
    }
    return bar;
}

inline std::string serialize_popup(const PopupMenu& popup) {
    const bool local = popup.window_width > 0 && popup.window_height > 0;
    std::string out = std::string(kPopupMagic) + (local ? "\t2\t" : "\t1\t") +
                      std::to_string(popup.pid) + "\t" + std::to_string(popup.sequence) +
                      "\t" + std::to_string(popup.x) + "\t" + std::to_string(popup.y);
    if (local) {
        out += "\t" + std::to_string(popup.window_width) +
               "\t" + std::to_string(popup.window_height);
    }
    out += "\n";
    std::size_t count = 0;
    detail::serialize_items(popup.items, "", 0, out, count);
    return out;
}

inline std::optional<PopupMenu> parse_popup(std::string_view text) {
    const auto nl = text.find('\n');
    const auto head = split_tabs(text.substr(0, nl));
    const bool local = head.size() == 8 && head[1] == "2";
    if ((!local && (head.size() != 6 || head[1] != "1")) || head[0] != kPopupMagic)
        return std::nullopt;
    auto number = [](std::string_view s, int& value) {
        const auto end = s.data() + s.size();
        const auto [pos, error] = std::from_chars(s.data(), end, value);
        return error == std::errc{} && pos == end;
    };
    PopupMenu popup;
    if (!number(head[4], popup.x) || !number(head[5], popup.y)) return std::nullopt;
    if (local && (!number(head[6], popup.window_width) || popup.window_width <= 0 ||
                  !number(head[7], popup.window_height) || popup.window_height <= 0))
        return std::nullopt;

    // Share pid, sequence, path and depth checks with the main menu.
    std::string synth = std::string(kMenuMagic) + "\t1\t" + std::string(head[2]) + "\t" +
                        std::string(head[3]) + "\t\n";
    if (nl < text.size()) synth += text.substr(nl + 1);
    auto parsed = parse(synth);
    if (!parsed) return std::nullopt;
    popup.pid = parsed->pid;
    popup.sequence = parsed->sequence;
    popup.items = std::move(parsed->items);
    return popup;
}

inline int popup_output_axis(int offset, int guest_extent, int origin, int window_extent,
                             int output_extent) {
    if (guest_extent <= 0 || output_extent <= 0) return 0;
    const auto scaled = static_cast<std::int64_t>(offset) * window_extent / guest_extent;
    return static_cast<int>(std::clamp<std::int64_t>(origin + scaled, 0, output_extent));
}

inline std::string serialize_action(bool status, int pid, int status_index,
                                    std::string_view path) {
    return std::string(kActionMagic) + "\t1\t" + std::to_string(pid) + "\t" +
           (status ? "s" : "m") + "\t" + std::to_string(status ? status_index : 0) +
           "\t" + std::string(path) + "\n";
}

inline std::string serialize_popup_action(int pid, std::string_view path) {
    return std::string(kActionMagic) + "\t1\t" + std::to_string(pid) + "\tp\t0\t" +
           std::string(path) + "\n";
}

inline std::string serialize_status_button_action(int pid, int status_index) {
    return std::string(kActionMagic) + "\t1\t" + std::to_string(pid) + "\tb\t" +
           std::to_string(status_index) + "\t0\n";
}

inline std::string serialize_action(int pid, std::string_view path) {
    return serialize_action(false, pid, 0, path);
}

inline std::optional<Action> parse_action(std::string_view text) {
    std::string_view line = text;
    const std::size_t nl = line.find('\n');
    if (nl != std::string_view::npos) line = line.substr(0, nl);
    if (!line.empty() && line.back() == '\r') line.remove_suffix(1);
    const auto cols = split_tabs(line);
    if (cols.size() != 4 && cols.size() != 6) return std::nullopt;
    if (cols[0] != kActionMagic || cols[1] != "1") return std::nullopt;
    if (cols[2].empty() || cols[2].size() > 10) return std::nullopt;
    long pid = 0;
    for (char c : cols[2]) {
        if (c < '0' || c > '9') return std::nullopt;
        pid = pid * 10 + (c - '0');
    }
    if (pid <= 0) return std::nullopt;
    Action action;
    action.pid = static_cast<int>(pid);
    std::string_view path_field = cols[3];
    if (cols.size() == 6) {
        if (cols[3] == "s") action.status = true;
        else if (cols[3] == "p") action.popup = true;
        else if (cols[3] == "b") action.status_button = true;
        else if (cols[3] != "m") return std::nullopt;
        if (cols[4].empty() || cols[4].size() > 6) return std::nullopt;
        long idx = 0;
        for (char c : cols[4]) {
            if (c < '0' || c > '9') return std::nullopt;
            idx = idx * 10 + (c - '0');
        }
        action.status_index = static_cast<int>(idx);
        path_field = cols[5];
    }
    const auto indexes = parse_path(path_field);
    if (!indexes) return std::nullopt;
    action.path = std::string(path_field);
    action.indexes = *indexes;
    return action;
}

// macOS key equivalents ride Cmd; on FinnOS they dispatch as Ctrl (see the
// QAction shortcut in finn-darwin's populate_qt_menu), so display Ctrl.
inline std::string format_shortcut(std::string_view key_equivalent) {
    if (key_equivalent.empty()) return {};
    if (key_equivalent.size() == 1) {
        char c = key_equivalent[0];
        if (c >= 'a' && c <= 'z') c = static_cast<char>(c - 'a' + 'A');
        return std::string("Ctrl+") + c;
    }
    return "Ctrl+" + std::string(key_equivalent);
}

}  // namespace finn::macos_menu

#endif
