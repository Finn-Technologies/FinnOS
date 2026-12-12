#pragma once

#include "darwin/objc_runtime.hpp"

#include <vector>

namespace finn::darwin {

struct Grid {
    std::vector<ObjcId> cells;
    std::size_t columns = 0;
    double horizontal = 6;
    double vertical = 6;
    std::intptr_t alignment = 1;
    ~Grid();
};

Grid*& view_grid(ObjcId view);
void arrange_grid(ObjcId view);
void register_grid_classes(ObjcClass* view);

}  // namespace finn::darwin
