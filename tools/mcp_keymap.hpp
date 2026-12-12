#pragma once

#include <xkbcommon/xkbcommon.h>

#include <memory>
#include <stdexcept>
#include <string>
#include <unordered_map>

namespace finn::mcp {
struct Stroke {
    int code;
    int mask;
};

class Keymap {
public:
    void load(const std::string& layout, const std::string& variant) {
        if (!keys_.empty() && layout == layout_ && variant == variant_) return;
        if (layout.empty()) throw std::runtime_error("Missing desktop keyboard layout");
        constexpr auto flags = XKB_CONTEXT_NO_ENVIRONMENT_NAMES;
        std::unique_ptr<xkb_context, decltype(&xkb_context_unref)> context(xkb_context_new(flags),
                                                                          xkb_context_unref);
        if (!context) throw std::runtime_error("Cannot initialize XKB");
        const xkb_rule_names names{nullptr, nullptr, layout.c_str(), variant.c_str(), ""};
        std::unique_ptr<xkb_keymap, decltype(&xkb_keymap_unref)> map(
            xkb_keymap_new_from_names(context.get(), &names, XKB_KEYMAP_COMPILE_NO_FLAGS), xkb_keymap_unref);
        if (!map) throw std::runtime_error("Cannot load desktop keyboard layout");
        std::unique_ptr<xkb_state, decltype(&xkb_state_unref)> state(xkb_state_new(map.get()), xkb_state_unref);
        if (!state) throw std::runtime_error("Cannot resolve keyboard state");

        keys_.clear();
        // Prefer ordinary keys to Shift, then AltGr. Avoid keypad and
        // function keys whose meaning can change with lock state.
        for (int mask : {0, 1, 16, 17}) {
            if (mask & 1) xkb_state_update_key(state.get(), 42 + 8, XKB_KEY_DOWN);
            if (mask & 16) xkb_state_update_key(state.get(), 100 + 8, XKB_KEY_DOWN);
            for (int code = 2; code <= 86; ++code) {
                if (code > 53 && code != 57 && code != 86) continue;
                const auto c = xkb_state_key_get_utf32(state.get(), code + 8);
                if (c >= 32 && c != 127) keys_.try_emplace(c, Stroke{code, mask});
            }
            if (mask & 16) xkb_state_update_key(state.get(), 100 + 8, XKB_KEY_UP);
            if (mask & 1) xkb_state_update_key(state.get(), 42 + 8, XKB_KEY_UP);
        }
        keys_['\n'] = {28, 0};
        keys_['\t'] = {15, 0};
        layout_ = layout;
        variant_ = variant;
    }

    Stroke lookup(char32_t c) const {
        auto it = keys_.find(c);
        if (it == keys_.end()) throw std::runtime_error("Character unavailable on the desktop keyboard layout");
        return it->second;
    }

private:
    std::string layout_, variant_;
    std::unordered_map<char32_t, Stroke> keys_;
};
}  // namespace finn::mcp
