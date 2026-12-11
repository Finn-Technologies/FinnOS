#pragma once

#include <cstdint>
#include <optional>
#include <string_view>
#include <vector>

namespace finn::darwin {

struct CatalogImage {
    unsigned width, height;
    double scale;
    bool is_template;
    std::vector<std::uint8_t> rgba;
};

struct CatalogColor { double red, green, blue, alpha; };

std::optional<CatalogColor> catalog_color(std::string_view bytes,
                                          std::string_view name, bool dark);

// Extract a linked grayscale rendition from a compiled asset catalog.
// Returns no image for unsupported formats and ambiguous atlas references.
std::optional<CatalogImage> catalog_image(std::string_view bytes, std::string_view name);

}  // namespace finn::darwin
