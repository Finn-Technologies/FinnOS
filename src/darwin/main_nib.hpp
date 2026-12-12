#pragma once

#include <cstdint>
#include <string>
#include <string_view>
#include <vector>

namespace finn::darwin {

// Preflight must never instantiate a guest class or send it a message. IDs
// preserve identity across connections, including forward references.
struct MainNib {
    using Id = std::uint32_t;
    struct Frame { double x{}, y{}, width{}, height{}; };
    enum class Kind { Application, Owner, Controller, WindowController, ViewController,
                      Window, Content, View, Box, Button, Field, Label, Tabs, Page, Split, Scroll, TextView,
                      Menu, Item, Separator };
    struct Node {
        Id id{};
        Kind kind{};
        Id parent{};
        Frame frame{};
        std::string text;
        std::string key;
        std::string identifier;
        std::string tooltip;
        std::string description;
        bool enabled = true;
        bool visible = true;
        bool selected = false;
        bool vertical = false;
        bool separator_box = false;
        bool editable = true;
        bool multiline = false;
        bool autoresizes_subviews = true;
        unsigned resize_mask = 0;
        int alignment = 0;
    };
    struct Connection {
        Id source;
        Id destination;
        std::string label;
        bool outlet;
    };
    std::vector<Node> nodes;
    std::vector<Connection> connections;
    bool independent_controller(const Node& node) const;
};

bool decode_main_nib(std::string_view bytes, MainNib& result, std::string& error);
bool read_main_nib(const std::string& bundle, MainNib& result, std::string& error);
bool read_window_nib(const std::string& bundle, std::string name, std::string_view controller,
                     MainNib& result, std::string& error);

}  // namespace finn::darwin
