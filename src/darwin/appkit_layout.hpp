#pragma once

#include <array>
#include <cstdint>
#include <functional>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

namespace finn::darwin::layout {

// macOS uses the iOS NSTextAlignment values on Apple Silicon and
// the older AppKit values on Intel.
enum class TextAlignment : std::int64_t {
    left = 0,
#if defined(__x86_64__)
    right = 1, center = 2,
#else
    center = 1, right = 2,
#endif
    justified = 3, natural = 4
};

// Compiled interfaces use the same wire values for both slices.
constexpr std::int64_t nib_alignment(std::int64_t value) {
    if (value == 1) return static_cast<std::int64_t>(TextAlignment::center);
    if (value == 2) return static_cast<std::int64_t>(TextAlignment::right);
    return value;
}

// AppKit's public NSLayoutAttribute values are part of the guest ABI.
enum Attribute : std::int64_t {
    none, left, right, top, bottom, leading, trailing, width, height, centerX, centerY,
    lastBaseline, firstBaseline
};

struct Insets {
    double top, left, bottom, right;
};

struct Frame {
    double x = 0, y = 0, width = 0, height = 0;
};

struct View {
    int parent = -1;
    Frame frame;
    bool flipped = false;
    bool use_frame = true;
    // A flexible width or height preserves the combined margins on that axis.
    std::array<std::optional<double>, 2> fixed_margins{};
    std::array<double, 2> intrinsic{-1, -1};
    std::array<float, 2> hugging{250, 250};
    std::array<float, 2> resistance{750, 750};
};

struct Item {
    int view = -1;
    std::int64_t attribute = none;
    Insets insets{};
    double baseline_from_center = 0;
};

struct Constraint {
    Item first;
    Item second;
    double constant = 0;
    double multiplier = 1;
    int relation = 0;
    double priority = 1000;
};

// The first view is the content view. Parents precede their children.
// Invalid or conflicting required rules leave the supplied tree untouched.
bool solve(std::vector<View>& views, const std::vector<Constraint>& constraints);

struct VisualRule {
    std::string first, second; // "|" denotes a superview, "" a constant.
    Attribute first_attribute, second_attribute;
    double constant = 0;
    int relation = 0;
    double priority = 1000;
};

using Metric = std::function<std::optional<double>(std::string_view)>;
std::vector<VisualRule> parse_visual_format(std::string text, std::uint64_t options,
                                           const Metric& metric = {});

}  // namespace finn::darwin::layout
