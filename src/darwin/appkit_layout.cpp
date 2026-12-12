#include "darwin/appkit_layout.hpp"

#include <algorithm>
#include <cctype>
#include <cmath>
#include <cstdlib>
#include <map>
#include <utility>

namespace finn::darwin::layout {
namespace {

constexpr double epsilon = 1e-7;
constexpr double limit = 1e6;
constexpr std::size_t max_views = 1024;
constexpr std::size_t max_rules = 8192;

int axis(std::int64_t a) {
    switch (a) {
    case left: case right: case leading: case trailing: case width: case centerX: return 0;
    case top: case bottom: case height: case centerY: case firstBaseline: case lastBaseline: return 1;
    default: return -1;
    }
}

// Work in absolute, top-down coordinates so an edge shared by two views
// stays the same even across flipped and unflipped superviews.
struct Row {
    std::map<int, double> terms;
    double rhs = 0;
    double priority = 1000;
    int relation = 0;

    void add(int column, double coefficient) {
        if (!coefficient) return;
        auto& value = terms[column];
        value += coefficient;
        if (std::abs(value) < epsilon) terms.erase(column);
    }

    void add_item(const Item& item, double factor) {
        const int pos = 2 * item.view;
        const auto a = item.attribute;
        const double start = axis(a) ? item.insets.top : item.insets.left;
        const double end = axis(a) ? item.insets.bottom : item.insets.right;
        if (a == width || a == height) {
            add(pos + 1, factor);
            rhs += (start + end) * factor;
            return;
        }
        const bool baseline = a == firstBaseline || a == lastBaseline;
        const double fraction = (a == right || a == trailing || a == bottom) ? 1 :
                                (a == centerX || a == centerY || baseline) ? 0.5 : 0;
        if (baseline) rhs -= item.baseline_from_center * factor;
        add(pos, factor);
        add(pos + 1, fraction * factor);
        rhs -= (start - (start + end) * fraction) * factor;
    }

    double violation(const std::vector<double>& x) const {
        double error = -rhs;
        for (const auto& [col, value] : terms) error += value * x[col];
        return relation < 0 ? error : -error;
    }
};

// Each accepted row fixes one degree of freedom. A lower-priority hint
// that conflicts with an earlier pivot can be dropped without moving it.
bool eliminate(const std::vector<Row>& rows, const std::vector<bool>& active,
               std::vector<double>& x) {
    std::vector<Row> pivots(x.size());
    for (std::size_t i = 0; i < rows.size(); ++i) {
        if (rows[i].relation && !active[i]) continue;
        auto row = rows[i];
        while (!row.terms.empty()) {
            const auto [col, weight] = *row.terms.begin();
            auto& pivot = pivots[col];
            if (!std::isfinite(weight) || !std::isfinite(row.rhs)) return false;
            if (pivot.terms.empty()) {
                for (auto& term : row.terms) term.second /= weight;
                row.rhs /= weight;
                pivot = std::move(row);
                break;
            }
            row.terms.erase(col);
            for (const auto& [k, v] : pivot.terms) {
                if (k != col) row.add(k, -weight * v);
            }
            row.rhs -= weight * pivot.rhs;
        }
    }
    for (int col = static_cast<int>(x.size()) - 1; col >= 0; --col) {
        const auto& pivot = pivots[col];
        double value = pivot.rhs;
        for (const auto& [k, v] : pivot.terms) {
            if (k != col) value -= v * x[k];
        }
        if (!std::isfinite(value) || std::abs(value) > limit) return false;
        x[col] = value;
    }
    return true;
}

bool solve_axis(std::vector<View>& views, const std::vector<Constraint>& rules, int dim) {
    std::vector<Row> rows;
    std::vector<bool> managed(views.size());
    for (const auto& c : rules) {
        if (axis(c.first.attribute) != dim) continue;
        Row row;
        row.rhs = c.constant;
        row.priority = c.priority;
        row.relation = c.relation;
        const int a = c.first.view;
        const int b = c.second.view;
        row.add_item(c.first, 1);
        if (b >= 0) row.add_item(c.second, -c.multiplier);
        if (b < 0 || views[b].parent != a) managed[a] = true;
        if (b >= 0 && views[a].parent != b) managed[b] = true;
        rows.push_back(std::move(row));
    }

    const int n = static_cast<int>(views.size());
    for (int i = 0; i < n; ++i) {
        const auto& v = views[i];
        const auto& frame = v.frame;
        double pos = dim ? frame.y : frame.x;
        double size = dim ? frame.height : frame.width;
        const int k = 2 * i;
        const int p = v.parent;
        const bool fixed = i == 0 || (v.use_frame && !managed[i]);
        Row position;
        position.add(k, 1);
        position.priority = fixed ? 1000 : i - 2 * n;
        if (p >= 0) {
            position.add(2 * p, -1);
            position.rhs = pos;
            if (dim && !views[p].flipped) {
                position.add(k + 1, 1);
                position.add(2 * p + 1, -1);
                position.rhs = -pos;
            }
        }
        rows.push_back(std::move(position));
        rows.push_back({{{k + 1, 1}}, 0, 1000, 1});
        // A previous layout may have given the container a nonzero size.
        // Prefer its children's frames even when a leaf is empty. Otherwise
        // a shrinking sibling can leave all the extra space in that leaf.
        const bool stretch = fixed && p >= 0 && v.fixed_margins[dim].has_value();
        if (stretch) {
            rows.push_back({{{k + 1, 1}, {2 * p + 1, -1}}, -*v.fixed_margins[dim], 999});
        }
        const double hint = size > 0 && fixed && !stretch ? 1000 : i - n;
        rows.push_back({{{k + 1, 1}}, size, hint});
        const double intrinsic = v.intrinsic[dim];
        if (intrinsic >= 0 && std::isfinite(intrinsic)) {
            rows.push_back({{{k + 1, 1}}, intrinsic, v.resistance[dim], 1});
            rows.push_back({{{k + 1, 1}}, intrinsic, v.hugging[dim], -1});
            rows.push_back({{{k + 1, 1}}, intrinsic, std::min(v.resistance[dim], v.hugging[dim])});
        }
    }

    std::stable_sort(rows.begin(), rows.end(), [](const auto& a, const auto& b) {
        return a.priority > b.priority;
    });
    std::vector<double> x(2 * n);
    std::vector<bool> active(rows.size());
    // Making every violated margin an equality in the first pass
    // forces unrelated labels to the same width. Start with the largest
    // shortfall at the highest priority and re-evaluate the others. Cap
    // independent pivots for large guest layouts, then settle in batches.
    for (int pass = 0; pass < 32; ++pass) {
        if (!eliminate(rows, active, x)) return false;
        double worst = epsilon;
        std::size_t candidate = rows.size();
        const bool batch = pass >= 20;
        for (std::size_t i = 0; i < rows.size(); ++i) {
            if (!rows[i].relation || active[i]) continue;
            if (!batch && candidate < rows.size() && rows[i].priority < rows[candidate].priority) break;
            const double gap = rows[i].violation(x);
            if (gap <= epsilon) continue;
            if (batch) active[i] = true;
            if (gap > worst) {
                candidate = i;
                worst = gap;
            }
        }
        if (candidate == rows.size()) break;
        active[candidate] = true;
    }
    for (const auto& row : rows) {
        if (row.priority < 1000) break;
        if (row.relation) {
            if (row.violation(x) > epsilon) return false;
        } else {
            double residual = -row.rhs;
            for (const auto& [col, coeff] : row.terms) residual += coeff * x[col];
            if (!std::isfinite(residual) || std::abs(residual) > epsilon) return false;
        }
    }
    for (int i = 0; i < n; ++i) {
        auto& v = views[i];
        const int p = v.parent;
        const double size = std::max(0.0, x[2 * i + 1]);
        double pos = x[2 * i];
        if (p >= 0) {
            pos -= x[2 * p];
            if (dim && !views[p].flipped) pos = x[2 * p + 1] - pos - size;
        }
        if (dim) {
            v.frame.y = pos;
            v.frame.height = size;
        } else {
            v.frame.x = pos;
            v.frame.width = size;
        }
    }
    return true;
}

}  // namespace

bool solve(std::vector<View>& views, const std::vector<Constraint>& constraints) {
    if (views.empty() || views.size() > max_views || constraints.empty() ||
        constraints.size() > max_rules || views[0].parent != -1) return false;
    for (int i = 1; i < static_cast<int>(views.size()); ++i) {
        if (views[i].parent < 0 || views[i].parent >= i) return false;
    }
    for (const auto& c : constraints) {
        const int n = static_cast<int>(views.size());
        if (c.first.view < 0 || c.first.view >= n || axis(c.first.attribute) < 0 ||
            c.second.view < -1 || c.second.view >= n ||
            (c.second.view >= 0 && axis(c.first.attribute) != axis(c.second.attribute)) ||
            !std::isfinite(c.first.baseline_from_center) ||
            !std::isfinite(c.second.baseline_from_center) ||
            !std::isfinite(c.priority) || !std::isfinite(c.constant) ||
            !std::isfinite(c.multiplier)) return false;
    }
    auto result = views;
    if (!solve_axis(result, constraints, 0) || !solve_axis(result, constraints, 1)) return false;
    views.swap(result);
    return true;
}

namespace {

std::optional<double> number(std::string_view token, const Metric& metric) {
    if (token.empty()) return {};
    const std::string str(token);
    char* end = nullptr;
    const double value = std::strtod(str.c_str(), &end);
    if (end == str.c_str() + str.size() && std::isfinite(value)) return value;
    return metric ? metric(token) : std::nullopt;
}

bool predicate(std::string_view token, VisualRule& rule, const Metric& metric, bool dimension) {
    if (token.starts_with('(') && token.ends_with(')')) token = token.substr(1, token.size() - 2);
    if (token.starts_with(">=") || token.starts_with("<=") || token.starts_with("==")) {
        rule.relation = token.front() == '>' ? 1 : token.front() == '<' ? -1 : 0;
        token.remove_prefix(2);
    }
    if (const auto pos = token.find('@'); pos != token.npos) {
        auto p = number(token.substr(pos + 1), metric);
        if (!p || !(*p > 0 && *p <= 1000)) return false;
        rule.priority = *p;
        token = token.substr(0, pos);
    }
    if (auto n = number(token, metric)) {
        rule.constant = *n;
        return true;
    }
    if (!dimension || token.empty()) return false;
    rule.second = token;
    rule.second_attribute = rule.first_attribute;
    return true;
}

}  // namespace

std::vector<VisualRule> parse_visual_format(std::string text, std::uint64_t options,
                                           const Metric& metric) {
    if (text.empty() || text.size() > 16384) return {};
    std::erase_if(text, [](unsigned char c) { return std::isspace(c); });
    std::string_view rest(text);
    const bool vertical = rest.starts_with("V:");
    if (vertical || rest.starts_with("H:")) rest.remove_prefix(2);
    const Attribute start = vertical ? top : leading;
    const Attribute end = vertical ? bottom : trailing;
    std::vector<VisualRule> rules;
    std::string first, previous;
    while (!rest.empty()) {
        if (rules.size() > max_rules) return {};
        double gap = 0;
        std::string_view spacing;
        if (rest.starts_with('-')) {
            if (previous.empty()) return {};
            rest.remove_prefix(1);
            if (rest.starts_with('[') || rest.starts_with('|')) {
                gap = 8;
            } else {
                const auto delim = rest.starts_with('(') ? rest.find(")-") : rest.find('-');
                if (delim == rest.npos || delim == 0) return {};
                const auto len = delim + static_cast<int>(rest.starts_with('('));
                spacing = rest.substr(0, len);
                rest.remove_prefix(len + 1);
            }
        }
        std::string current;
        if (rest.starts_with('|')) {
            if (previous == "|" || (!previous.empty() && rest.size() > 1)) return {};
            current = "|";
            rest.remove_prefix(1);
        } else if (rest.starts_with('[')) {
            const auto close = rest.find(']');
            if (close == rest.npos || close == 1) return {};
            const auto item = rest.substr(1, close - 1);
            rest.remove_prefix(close + 1);
            const auto open = item.find('(');
            current = item.substr(0, open);
            if (current.empty()) return {};
            if (open != item.npos) {
                if (!item.ends_with(')')) return {};
                auto sizes = item.substr(open + 1, item.size() - open - 2);
                for (;;) {
                    auto comma = sizes.find(',');
                    VisualRule size{current, {}, vertical ? height : width, none};
                    if (!predicate(sizes.substr(0, comma), size, metric, true)) return {};
                    rules.push_back(std::move(size));
                    if (comma == sizes.npos) break;
                    sizes.remove_prefix(comma + 1);
                }
            }
            if (first.empty()) {
                first = current;
            } else {
                for (auto a : {left, right, top, bottom, leading, trailing, centerX, centerY,
                               firstBaseline, lastBaseline}) {
                    if (options & (1u << a)) rules.push_back({current, first, a, a});
                }
            }
        } else {
            return {};
        }
        if (!previous.empty()) {
            VisualRule edge{current, previous, current == "|" ? end : start,
                            previous == "|" ? start : end, gap};
            if (!spacing.empty() && !predicate(spacing, edge, metric, false)) return {};
            rules.push_back(std::move(edge));
        }
        previous = std::move(current);
    }
    return rules;
}

}  // namespace finn::darwin::layout
