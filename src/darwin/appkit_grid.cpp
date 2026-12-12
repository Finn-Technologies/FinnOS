#include "darwin/appkit_grid.hpp"

#include "darwin/appkit_path.hpp"
#include "darwin/compat_symbols.hpp"

#include <algorithm>
#include <bit>
#include <unordered_set>

namespace finn::darwin {
namespace {

struct Cell {
    ObjcObject base;
    ObjcId content;
};

using Index = std::intptr_t;
using drawing::Rect;
using drawing::Size;

std::size_t row_count(const Grid& g) {
    return g.columns ? g.cells.size() / g.columns : 0;
}

ObjcId content(ObjcId cell) {
    return reinterpret_cast<Cell*>(cell)->content;
}

ObjcId create_grid(ObjcId cls, ObjcSel, ObjcId rows) {
    auto count = [](ObjcId array) { return objc_send_name<std::size_t>(array, "count"); };
    auto at = [](ObjcId array, std::size_t n) { return objc_send_name<ObjcId>(array, "objectAtIndex:", n); };
    const auto height = count(rows);
    if (height > 1024) return nullptr;
    auto* view_class = finn_objc_getClass("NSView");
    std::vector<std::vector<ObjcId>> lines;
    std::size_t width = 0;
    std::unordered_set<ObjcId> found;
    for (std::size_t y = 0; y < height; ++y) {
        auto row = at(rows, y);
        auto n = count(row);
        width = std::max(width, n);
        if (width > 1024 / height) return nullptr;
        auto& line = lines.emplace_back();
        for (std::size_t x = 0; x < n; ++x) {
            auto child = at(row, x);
            if (!finn_objc_isKindOfClass(child, view_class) || !found.insert(child).second) return nullptr;
            line.push_back(child);
        }
    }
    // Validate the whole table before reparenting any existing views.
    auto self = objc_send_name<ObjcId>(cls, "new");
    if (!self) return nullptr;
    auto* grid = view_grid(self) = new Grid;
    grid->columns = width;
    auto* cell_class = finn_objc_getClass("NSGridCell");
    for (const auto& row : lines) {
        for (std::size_t x = 0; x < width; ++x) {
            auto cell = finn_objc_alloc_object(cell_class);
            if (!cell) {
                finn_objc_release(self);
                return nullptr;
            }
            grid->cells.push_back(cell);
            if (x >= row.size()) continue;
            auto child = row[x];
            compat_weak_store(&reinterpret_cast<Cell*>(cell)->content, child);
            objc_send_name<void>(self, "addSubview:", child);
        }
    }
    return finn_objc_autorelease(self);
}

Size measure(ObjcId self, bool apply) {
    auto* g = view_grid(self);
    if (!g || g->cells.empty()) return {};
    std::vector<double> widths(g->columns), heights(row_count(*g));
    std::vector<Size> sizes(g->cells.size());
    for (std::size_t i = 0; i < g->cells.size(); ++i) {
        auto child = content(g->cells[i]);
        if (!child || objc_send_name<ObjcId>(child, "superview") != self) continue;
        auto size = objc_send_name<Size>(child, "intrinsicContentSize");
        const auto frame = objc_send_name<Rect>(child, "frame");
        if (size.width < 0) size.width = frame.size.width;
        if (size.height < 0) size.height = frame.size.height;
        if (!(size.width >= 0 && size.height >= 0 && size.width <= 1e6 && size.height <= 1e6)) continue;
        auto& w = widths[i % g->columns];
        auto& h = heights[i / g->columns];
        w = std::max(w, size.width);
        h = std::max(h, size.height);
        sizes[i] = size;
    }
    // Grid rows run from the top down even in an unflipped content view.
    const auto bounds = objc_send_name<Rect>(self, "bounds");
    const bool flipped = objc_send_name<signed char>(self, "isFlipped");
    double x = 0, y = 0;
    for (std::size_t row = 0; row < heights.size(); ++row) {
        x = 0;
        for (std::size_t col = 0; col < widths.size(); ++col) {
            const auto i = row * g->columns + col;
            auto child = content(g->cells[i]);
            if (apply && child && objc_send_name<ObjcId>(child, "superview") == self) {
                const auto size = sizes[i];
                const double extra = heights[row] - size.height;
                const double top = y + (g->alignment == 2 ? 0 : g->alignment == 3 ? extra : extra / 2);
                const Rect rect{{x, flipped ? top : bounds.size.height - top - size.height}, size};
                objc_send_name<void>(child, "setFrame:", rect);
            }
            x += widths[col] + g->horizontal;
        }
        y += heights[row] + g->vertical;
    }
    return {x - g->horizontal, y - g->vertical};
}

void move_column(ObjcId self, ObjcSel, Index from, Index to) {
    auto* g = view_grid(self);
    if (!g || from < 0 || to < 0 || from == to ||
        std::size_t(std::max(from, to)) >= g->columns) return;
    for (auto row = g->cells.begin(); row != g->cells.end(); row += g->columns) {
        if (from < to) std::rotate(row + from, row + from + 1, row + to + 1);
        else std::rotate(row + to, row + from, row + from + 1);
    }
    arrange_grid(self);
}

void invalidate(ObjcId self) {
    objc_send_name<void>(self, "invalidateIntrinsicContentSize");
    arrange_grid(self);
}

}  // namespace

Grid::~Grid() {
    for (auto cell : cells) finn_objc_release(cell);
}

void arrange_grid(ObjcId view) {
    measure(view, true);
}

void register_grid_classes(ObjcClass* view) {
    auto add = [](ObjcClass* cls, const char* name, auto method) {
        finn_class_addMethod(cls, finn_sel_registerName(name), std::bit_cast<ObjcImp>(method));
    };
    auto* cell = finn_objc_allocateClassPair(finn_objc_getClass("NSObject"), "NSGridCell",
                                             sizeof(Cell) - sizeof(ObjcObject));
    cell->cpp_destructor = [](ObjcId s) { compat_weak_store(&reinterpret_cast<Cell*>(s)->content, nullptr); };
    add(cell, "contentView", +[](ObjcId s, ObjcSel) { return content(s); });
    finn_objc_registerClassPair(cell);
    auto* grid = finn_objc_allocateClassPair(view, "NSGridView");
    finn_class_addClassMethod(grid, finn_sel_registerName("gridViewWithViews:"),
                              std::bit_cast<ObjcImp>(&create_grid));
    add(grid, "numberOfRows", +[](ObjcId s, ObjcSel) -> Index {
        return view_grid(s) ? row_count(*view_grid(s)) : 0;
    });
    add(grid, "numberOfColumns", +[](ObjcId s, ObjcSel) -> Index {
        return view_grid(s) ? view_grid(s)->columns : 0;
    });
    add(grid, "cellAtColumnIndex:rowIndex:", +[](ObjcId s, ObjcSel, Index x, Index y) -> ObjcId {
        auto* g = view_grid(s);
        if (!g || x < 0 || y < 0 || std::size_t(x) >= g->columns || std::size_t(y) >= row_count(*g))
            return nullptr;
        return g->cells[y * g->columns + x];
    });
    add(grid, "moveColumnAtIndex:toIndex:", &move_column);
    add(grid, "intrinsicContentSize", +[](ObjcId s, ObjcSel) { return measure(s, false); });
    add(grid, "rowAlignment", +[](ObjcId s, ObjcSel) -> Index {
        return view_grid(s) ? view_grid(s)->alignment : 1;
    });
    add(grid, "setRowAlignment:", +[](ObjcId s, ObjcSel, Index value) {
        if (auto* g = view_grid(s); g && value >= 0 && value <= 3) {
            g->alignment = value;
            invalidate(s);
        }
    });
    add(grid, "columnSpacing", +[](ObjcId s, ObjcSel) { return view_grid(s) ? view_grid(s)->horizontal : 6.; });
    add(grid, "rowSpacing", +[](ObjcId s, ObjcSel) { return view_grid(s) ? view_grid(s)->vertical : 6.; });
    add(grid, "setColumnSpacing:", +[](ObjcId s, ObjcSel, double value) {
        if (auto* g = view_grid(s); g && value >= 0 && value <= 1e6) {
            g->horizontal = value;
            invalidate(s);
        }
    });
    add(grid, "setRowSpacing:", +[](ObjcId s, ObjcSel, double value) {
        if (auto* g = view_grid(s); g && value >= 0 && value <= 1e6) {
            g->vertical = value;
            invalidate(s);
        }
    });
    finn_objc_registerClassPair(grid);
}

}  // namespace finn::darwin
