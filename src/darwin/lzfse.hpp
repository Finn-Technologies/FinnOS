#pragma once

#include <cstdint>
#include <span>
#include <vector>

namespace finn::darwin {

// Only raw and v2 FSE blocks. Input must end in a stream terminator.
// The caller supplies an exact decoded size from the image dimensions.
std::vector<std::uint8_t> decode_lzfse(std::span<const std::uint8_t> bytes,
                                       std::size_t expected_size);

}  // namespace finn::darwin
