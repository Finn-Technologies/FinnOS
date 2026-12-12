// Carbon/HIToolbox and late AppKit compatibility for finn-darwin.
//
// Implements the real entry points real macOS menu-bar apps import: global
// hotkey registration, keyboard-layout translation and the small AppKit helper
// classes they rely on.  Every symbol has a real implementation; unsupported
// key/property queries return an honest empty result.

#ifndef FINN_DARWIN_CARBON_COMPAT_HPP
#define FINN_DARWIN_CARBON_COMPAT_HPP

#include <cstdint>
#include <string>
#include <unordered_map>

namespace finn::darwin {

struct ObjcObject;
// The caller allocates this structure using the Darwin SDK, including
// a 32-bit split bit count and a 32-bit pending-byte count.
struct Sha1Context {
    std::uint32_t h[5] = {0x67452301u, 0xefcdab89u, 0x98badcfeu, 0x10325476u, 0xc3d2e1f0u};
    std::uint32_t low = 0, high = 0;
    std::uint8_t block[64] = {};
    std::uint32_t used = 0;
};
static_assert(sizeof(Sha1Context) == 96 && alignof(Sha1Context) == 4);

ObjcObject* make_mouse_event(double x, double y, int clicks, int type, unsigned modifiers);

void register_carbon_classes();
void register_carbon_symbols(std::unordered_map<std::string, void*>* table);

// Number of currently registered global hotkeys (unit-test observability).
std::size_t carbon_registered_hotkey_count();

}  // namespace finn::darwin

#endif  // FINN_DARWIN_CARBON_COMPAT_HPP
