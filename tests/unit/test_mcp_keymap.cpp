#include "mcp_keymap.hpp"

#include <cassert>

int main() {
    finn::mcp::Keymap map;
    map.load("us", "");
    assert(map.lookup('y').code == 21);
    assert(map.lookup('Z').code == 44 && map.lookup('Z').mask == 1);
    assert(map.lookup('@').code == 3 && map.lookup('@').mask == 1);
    map.load("de", "");
    assert(map.lookup('y').code == 44);
    assert(map.lookup('Z').code == 21 && map.lookup('Z').mask == 1);
    assert(map.lookup('@').code == 16 && map.lookup('@').mask == 16);
    assert(map.lookup(U'ü').code == 26);
    map.load("us", "");
    try {
        map.lookup(U'ü');
        return 1;
    } catch (const std::runtime_error&) {
        return 0;
    }
}
