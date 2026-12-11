#include "darwin/lzfse.hpp"

#include <array>
#include <bit>
#include <cstddef>
#include <cstring>

namespace finn::darwin {
namespace {

// Format reference: https://github.com/lzfse/lzfse/blob/master/src/lzfse_internal.h
using Bytes = std::span<const std::uint8_t>;

struct Bits {
    Bytes data;
    std::size_t pos = 0;
    bool valid = true;

    unsigned take(unsigned count) {
        if (pos + count > data.size() * 8) {
            valid = false;
            return 0;
        }
        unsigned value = 0;
        for (unsigned i = 0; i < count; ++i, ++pos)
            value |= unsigned((data[pos / 8] >> (pos % 8)) & 1u) << i;
        return value;
    }

    // The encoder appends low bits first. Entropy symbols are popped in
    // reverse order, while the bit order *within* each field stays intact.
    unsigned pop(unsigned count) {
        if (pos < count) {
            valid = false;
            return 0;
        }
        pos -= count;
        const unsigned value = take(count);
        pos -= count;
        return value;
    }

    unsigned frequency() {
        if (!take(1)) return take(1);
        if (!take(1)) return 2 + take(1);
        if (!take(1)) return 4 + take(2);
        return take(1) ? 24 + take(10) : 8 + take(4);
    }
};

struct Transition {
    unsigned symbol, bits, offset;
};

template <unsigned States, unsigned Symbols>
struct Model {
    std::array<Transition, States> table;

    bool read(Bits& header) {
        unsigned index = 0;
        for (unsigned symbol = 0; symbol < Symbols; ++symbol) {
            const unsigned count = header.frequency();
            if (!header.valid || count > States - index) return false;
            for (unsigned range = count; range < 2 * count; ++range) {
                const unsigned bits = std::bit_width(States) - std::bit_width(range);
                table[index++] = {symbol, bits, (range << bits) - States};
            }
        }
        return index == States;
    }

    unsigned next(Bits& stream, unsigned& state) const {
        if (state >= States) {
            stream.valid = false;
            return 0;
        }
        const auto& row = table[state];
        state = row.offset + stream.pop(row.bits);
        return row.symbol;
    }
};

unsigned length(Bits& bits, unsigned symbol, bool match) {
    if (symbol < 16) return symbol;
    // The final four symbols select successively larger length ranges.
    constexpr unsigned widths[2][4] = {{2, 3, 5, 8}, {3, 5, 8, 11}};
    unsigned start = 16;
    for (unsigned i = 0; i < symbol - 16; ++i) start += 1u << widths[match][i];
    return start + bits.pop(widths[match][symbol - 16]);
}

unsigned distance(Bits& bits, unsigned symbol) {
    const unsigned exponent = symbol / 4;
    return ((4 + symbol % 4) << exponent) - 4 + bits.pop(exponent);
}

bool block(Bytes& input, std::vector<std::uint8_t>& output, std::size_t end) {
    if (input.size() < 32) return false;
    Bits header{input, 64};
    const unsigned literals = header.take(20);
    const unsigned literal_bytes = header.take(20);
    const unsigned matches = header.take(20);
    const unsigned literal_padding = 7 - header.take(3);
    header.take(1);
    std::array<unsigned, 4> states{};
    for (auto& s : states) s = header.take(10);
    const unsigned match_bytes = header.take(20);
    const unsigned match_padding = 7 - header.take(3);
    header.take(1);
    const std::size_t header_bytes = header.take(32);
    unsigned l = header.take(10), m = header.take(10), d = header.take(10);
    if (header_bytes < 32 || header_bytes + literal_bytes + match_bytes > input.size() ||
        literals > 40000 || matches > 10000 || literal_bytes * 8 < literal_padding ||
        match_bytes * 8 < match_padding) return false;
    Bits frequencies{input.subspan(32, header_bytes - 32)};
    Model<64, 20> run, copy;
    Model<256, 64> dist;
    Model<1024, 256> alphabet;
    if (!run.read(frequencies) || !copy.read(frequencies) || !dist.read(frequencies) ||
        !alphabet.read(frequencies)) return false;

    input = input.subspan(header_bytes);
    Bits literal_stream{input.first(literal_bytes), literal_bytes * 8 - literal_padding};
    input = input.subspan(literal_bytes);
    Bits match_stream{input.first(match_bytes), match_bytes * 8 - match_padding};
    input = input.subspan(match_bytes);
    std::vector<std::uint8_t> decoded(literals);
    for (unsigned i = 0; i < literals; ++i) {
        decoded[i] = static_cast<std::uint8_t>(alphabet.next(literal_stream, states[i % 4]));
        if (!literal_stream.valid) return false;
    }
    unsigned at = 0, back = 0;
    for (unsigned i = 0; i < matches; ++i) {
        const unsigned n = length(match_stream, run.next(match_stream, l), false);
        const unsigned len = length(match_stream, copy.next(match_stream, m), true);
        const unsigned offset = distance(match_stream, dist.next(match_stream, d));
        if (offset) back = offset;
        if (!match_stream.valid || n > literals - at || n + len > end - output.size()) return false;
        output.insert(output.end(), decoded.begin() + at, decoded.begin() + at + n);
        at += n;
        if (len && (!back || back > output.size())) return false;
        for (unsigned j = 0; j < len; ++j) output.push_back(output[output.size() - back]);
    }
    return output.size() == end;
}

}  // namespace

std::vector<std::uint8_t> decode_lzfse(Bytes bytes, std::size_t expected_size) {
    if (!expected_size || expected_size > 32 * 1024 * 1024 || bytes.size() > 64 * 1024 * 1024) return {};
    std::vector<std::uint8_t> out;
    out.reserve(expected_size);
    while (bytes.size() >= 4) {
        if (std::memcmp(bytes.data(), "bvx$", 4) == 0) {
            if (bytes.size() == 4 && out.size() == expected_size) return out;
            return {};
        }
        if (bytes.size() < 8) return {};
        const auto n = Bits{bytes, 32}.take(32);
        if (!n || n > expected_size - out.size()) return {};
        if (std::memcmp(bytes.data(), "bvx-", 4) == 0) {
            bytes = bytes.subspan(8);
            if (n > bytes.size()) return {};
            out.insert(out.end(), bytes.begin(), bytes.begin() + n);
            bytes = bytes.subspan(n);
        } else if (std::memcmp(bytes.data(), "bvx2", 4) == 0) {
            if (!block(bytes, out, out.size() + n)) return {};
        } else {
            return {};
        }
    }
    return {};
}

}  // namespace finn::darwin
