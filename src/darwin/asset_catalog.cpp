#include "darwin/asset_catalog.hpp"
#include "darwin/lzfse.hpp"

#include <algorithm>
#include <bit>
#include <cmath>
#include <map>
#include <set>
#include <string>
#include <utility>

namespace finn::darwin {
namespace {

// BOM containers are big-endian. CoreUI rendition headers, keys and
// image metadata inside individual blocks are little-endian.
using Bytes = std::string_view;
unsigned u16(Bytes b, std::size_t i) {
    if (i + 2 > b.size()) return 0;
    return static_cast<unsigned char>(b[i]) | (unsigned(static_cast<unsigned char>(b[i+1])) << 8);
}
unsigned u32(Bytes b, std::size_t i) {
    return u16(b, i) | (u16(b, i + 2) << 16);
}
unsigned be16(Bytes b, std::size_t i) {
    if (i + 2 > b.size()) return 0;
    return (unsigned(static_cast<unsigned char>(b[i])) << 8) | static_cast<unsigned char>(b[i + 1]);
}
unsigned be32(Bytes b, std::size_t i) {
    return (be16(b, i) << 16) | be16(b, i + 2);
}
Bytes slice(Bytes b, std::size_t offset, std::size_t n) {
    if (offset > b.size() || n > b.size() - offset) return {};
    return b.substr(offset, n);
}

class Store {
    Bytes data, index;
    unsigned count = 0;
    std::map<Bytes, unsigned> names;
public:
    explicit Store(Bytes bytes) : data(bytes) {
        if (!data.starts_with("BOMStore") || data.size() < 32) return;
        index = slice(data, be32(data, 16), be32(data, 20));
        count = be32(index, 0);
        if (count > 262144 || index.size() < 4 + 8 * count) return;
        auto vars = slice(data, be32(data, 24), be32(data, 28));
        const auto n = be32(vars, 0);
        if (n > 1024) return;
        std::size_t pos = 4;
        for (unsigned i = 0; i < n; ++i) {
            if (pos + 5 > vars.size()) return;
            const auto name = slice(vars, pos + 5, static_cast<unsigned char>(vars[pos + 4]));
            if (name.empty()) return;
            names.emplace(name, be32(vars, pos));
            pos += 5 + name.size();
        }
    }
    Bytes block(unsigned number) const {
        if (!number || number >= count) return {};
        return slice(data, be32(index, 4 + number * 8), be32(index, 8 + number * 8));
    }
    Bytes named(Bytes name) const {
        const auto it = names.find(name);
        return it == names.end() ? Bytes{} : block(it->second);
    }

    std::vector<std::pair<Bytes, Bytes>> entries(Bytes name) const {
        auto tree = named(name);
        if (!tree.starts_with("tree")) return {};
        auto ref = be32(tree, 8);
        std::set<unsigned> seen;
        std::vector<std::pair<Bytes, Bytes>> result;
        while (ref) {
            if (!seen.insert(ref).second || seen.size() > 4096) return {};
            auto node = block(ref);
            const auto n = be16(node, 2);
            if (!n || node.size() < 12 + 8 * n || result.size() + n > 65536) return {};
            if (!be16(node, 0)) {
                ref = be32(node, 12);
                continue;
            }
            for (unsigned i = 0; i < n; ++i) {
                auto value = block(be32(node, 12 + 8 * i));
                auto key = block(be32(node, 16 + 8 * i));
                if (!value.empty() && !key.empty()) result.emplace_back(key, value);
            }
            ref = be32(node, 4);
        }
        return result;
    }
};

// A facet or link supplies only the key fields relevant to this image.
// Their order in the full rendition key is described by KEYFORMAT.
using Fields = std::map<unsigned, unsigned>;
Fields fields(Bytes b) {
    const unsigned n = u16(b, 4);
    if (!n || n > 64 || b.size() < 6 + 4 * n) return {};
    Fields result;
    for (unsigned i = 0; i < n; ++i) {
        result[u16(b, 6 + 4 * i)] = u16(b, 8 + 4 * i);
    }
    return result;
}
Fields facet_fields(const Store& store, Bytes name) {
    for (const auto& [key, value] : store.entries("FACETKEYS"))
        if (name == key) return fields(value);
    return {};
}
bool matches(Bytes format, Bytes key, const Fields& wanted) {
    const auto n = u32(format, 8);
    if (wanted.empty() || n > 64 || key.size() < 2 * n || format.size() < 12 + 4 * n) return false;
    unsigned found = 0;
    for (unsigned i = 0; i < n; ++i) {
        auto f = wanted.find(u32(format, 12 + 4 * i));
        if (f == wanted.end()) continue;
        if (u16(key, i * 2) != f->second) return false;
        ++found;
    }
    return found == wanted.size();
}

Bytes linked_rect(Bytes image) {
    auto metadata = slice(image, 184, u32(image, 168));
    while (metadata.size() >= 8) {
        const auto length = u32(metadata, 4);
        auto field = slice(metadata, 8, length);
        if (field.empty()) return {};
        if (u32(metadata, 0) == 1010 && field.starts_with("KLNI")) return field;
        metadata.remove_prefix(8 + length);
    }
    return {};
}

std::optional<CatalogImage> read_atlas(Bytes atlas, Bytes crop, bool is_template) {
    const auto aw = u32(atlas, 12), ah = u32(atlas, 16);
    const auto x = u32(crop, 8), y = u32(crop, 12), w = u32(crop, 16), h = u32(crop, 20);
    if (!w || !h || aw > 4096 || ah > 4096 || x >= aw || y >= ah ||
        w > aw - x || h > ah - y) return {};
    const auto pixel_scale = u32(atlas, 20);
    if (!pixel_scale || pixel_scale > 400) return {};
    auto blob = slice(atlas, 184ull + u32(atlas, 168), u32(atlas, 180));
    if (!blob.starts_with("MLEC") || u32(blob, 8) != 11 || u32(blob, 16) != 1) return {};
    auto packed = slice(blob, 32, u32(blob, 24));
    if (packed.size() < 16 || !packed.starts_with("dmp2") || u16(packed, 4) != 0x103 ||
        u16(packed, 6) != 0x20a || u16(packed, 8) != aw || u16(packed, 10) != ah) return {};
    auto stream = slice(packed, 16, u32(packed, 12));
    if (stream.empty()) return {};
    auto pixels = decode_lzfse({reinterpret_cast<const std::uint8_t*>(stream.data()), stream.size()},
                               2 * aw * ah);
    if (pixels.empty()) return {};
    CatalogImage result{w, h, pixel_scale / 100.0, is_template, {}};
    result.rgba.reserve(w * h * 4);
    // Link origins are measured from the bottom of the atlas. Rows in
    // both the decoded atlas and the returned bitmap run top to bottom.
    for (unsigned row = 0; row < h; ++row) {
        unsigned at = ((ah - y - h + row) * aw + x) * 2;
        for (unsigned col = 0; col < w; ++col, at += 2) {
            const auto gray = pixels[at];
            result.rgba.insert(result.rgba.end(), {gray, gray, gray, pixels[at + 1]});
        }
    }
    return result;
}

}  // namespace

std::optional<CatalogColor> catalog_color(Bytes bytes, Bytes name, bool dark) {
    if (name.empty() || name.size() > 1024 || bytes.size() > 64 * 1024 * 1024) return {};
    const Store store(bytes);
    const auto format = store.named("KEYFORMAT");
    const auto n = u32(format, 8);
    if (!format.starts_with("tmfk") || n > 64 || format.size() < 12 + 4 * n) return {};
    const auto facet = facet_fields(store, name);
    if (facet.empty()) return {};
    unsigned system = 0, preferred = 0;
    for (const auto& [key, value] : store.entries("APPEARANCEKEYS")) {
        if (value.size() != 2) continue;
        if (key == "NSAppearanceNameSystem") system = u16(value, 0);
        if (key == (dark ? "NSAppearanceNameDarkAqua" : "NSAppearanceNameAqua"))
            preferred = u16(value, 0);
    }
    // Appearance identifiers are catalog-local. A missing dark variant
    // falls back to the system rendition, never a different named theme.
    Bytes candidate;
    int rank = 0;
    bool ambiguous = false;
    for (const auto& [key, data] : store.entries("RENDITIONS")) {
        if (!data.starts_with("ISTC") || u16(data, 36) != 1009 || !matches(format, key, facet))
            continue;
        unsigned appearance = system;
        for (unsigned i = 0; i < n; ++i)
            if (u32(format, 12 + i * 4) == 7) appearance = u16(key, 2 * i);
        const int priority = preferred && appearance == preferred ? 2 : appearance == system ? 1 : 0;
        if (!priority || priority < rank) continue;
        ambiguous = priority == rank;
        rank = priority;
        candidate = data;
    }
    if (candidate.empty() || ambiguous) return {};
    auto color = slice(candidate, 184ull + u32(candidate, 168), u32(candidate, 180));
    if (color.size() != 48 || !color.starts_with("RLOC") || u32(color, 4) != 1 ||
        u32(color, 8) != 1 || u32(color, 12) != 4) return {};
    double rgba[4];
    for (unsigned i = 0; i < 4; ++i) {
        const auto bits = u32(color, 16 + 8 * i) |
                          (std::uint64_t(u32(color, 20 + 8 * i)) << 32);
        rgba[i] = std::bit_cast<double>(bits);
        if (!std::isfinite(rgba[i]) || rgba[i] < 0 || rgba[i] > 1) return {};
    }
    return CatalogColor{rgba[0], rgba[1], rgba[2], rgba[3]};
}

std::optional<CatalogImage> catalog_image(std::string_view bytes, std::string_view name) {
    if (name.empty() || name.size() > 1024 || bytes.size() > 64 * 1024 * 1024) return {};
    const Store store(bytes);
    const auto format = store.named("KEYFORMAT");
    if (!format.starts_with("tmfk")) return {};
    const auto facet = facet_fields(store, name);
    if (facet.empty()) return {};
    const auto images = store.entries("RENDITIONS");
    std::vector<Bytes> candidates;
    for (const auto& [key, image] : images) {
        if (image.starts_with("ISTC") && u16(image, 36) == 1003 &&
            slice(image, 24, 4) == " 8AG" && matches(format, key, facet))
            candidates.push_back(image);
    }
    if (candidates.size() > 16) return {};
    std::stable_sort(candidates.begin(), candidates.end(), [](auto a, auto b) {
        return u32(a, 20) > u32(b, 20);
    });
    for (auto image : candidates) {
        auto crop = linked_rect(image);
        if (crop.size() < 30 || u32(crop, 16) != u32(image, 12) || u32(crop, 20) != u32(image, 16))
            continue;
        auto attributes = slice(crop, 30, u16(crop, 26));
        Fields link;
        while (attributes.size() >= 4 && u16(attributes, 0)) {
            link[u16(attributes, 0)] = u16(attributes, 2);
            attributes.remove_prefix(4);
        }
        Bytes atlas;
        for (const auto& [key, data] : images) {
            if (!data.starts_with("ISTC") || u16(data, 36) != 1004 ||
                u32(data, 20) != u32(image, 20) || slice(data, 24, 4) != " 8AG" ||
                !matches(format, key, link)) continue;
            if (!atlas.empty()) return {};
            atlas = data;
        }
        if (auto out = read_atlas(atlas, crop, (u32(image, 8) & 8) != 0)) return out;
    }
    return {};
}

}  // namespace finn::darwin
