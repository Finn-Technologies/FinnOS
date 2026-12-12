#pragma once

#include "darwin/objc_runtime.hpp"

#include <string>
#include <vector>

namespace finn::darwin {

struct ToolbarEntry {
    std::string label;
    ObjcId image;
    bool enabled;
    bool selectable;
    bool selected;
};

void register_toolbar_classes(ObjcClass* object);
void attach_toolbar(ObjcId bar, ObjcId window);
std::vector<ToolbarEntry> toolbar_entries(ObjcId bar);
bool activate_toolbar_item(ObjcId bar, std::size_t index);

// The window owns the presentation and knows which actions fit on screen.
void refresh_window_toolbar(ObjcId window);
bool window_toolbar_item_visible(ObjcId window, std::size_t index);

}  // namespace finn::darwin
