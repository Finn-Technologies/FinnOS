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
    enum class Kind { Application, Controller, Window, Content, View, Button, Field, Label,
                      Menu, Item, Separator };
    struct Node {
        Id id{};
        Kind kind{};
        Id parent{};
        Frame frame{};
        std::string text;
        std::string key;
        bool enabled = true;
        bool visible = true;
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
};

bool decode_main_nib(std::string_view bytes, MainNib& result, std::string& error);
bool read_main_nib(const std::string& bundle, MainNib& result, std::string& error);

}  // namespace finn::darwin
