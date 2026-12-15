// SPDX-License-Identifier: MIT
// Pure C++20 Apple Silicon (M1 through M6 & A18 Pro MacBook Neo) hardware classifier.
// Maps Device Tree compatible blobs (e.g. "apple,j713\0apple,t8132\0apple,arm-platform\0"),
// Apple board IDs (e.g. j713, J715AP, j700), and macOS model IDs (e.g. Mac16,12)
// to honest support tiers, display notch geometry, kernel tracks, and subsystem status.

#ifndef FINN_SYSTEM_APPLE_SILICON_PROFILE_HPP
#define FINN_SYSTEM_APPLE_SILICON_PROFILE_HPP

#include <cctype>
#include <string>
#include <string_view>
#include <vector>

namespace finn::hw {

enum class AppleSiliconSoC {
    Unknown,
    M1_T8103,
    M1Pro_T6000,
    M1Max_T6001,
    M1Ultra_T6002,
    M2_T8112,
    M2Pro_T6020,
    M2Max_T6021,
    M2Ultra_T6022,
    M3_T8122,
    M3Pro_T6030,
    M3Max_T6031,
    M4_T8132,
    M4Pro_T6040,
    M4Max_T6041,
    M3Ultra_T6032,
    M3Max_T6034,
    M5_T8142,
    M5Family_T6050,
    M6_T8152,
    A18Pro_T8140,
};

enum class AppleSiliconSupportTier {
    Unsupported,
    Experimental,
    Beta,
    Supported,
};

enum class SubsystemStatus {
    Unsupported,
    Experimental,
    Working,
};

struct AppleSiliconProfile {
    bool is_apple_silicon = false;
    AppleSiliconSoC soc = AppleSiliconSoC::Unknown;
    AppleSiliconSupportTier support_tier = AppleSiliconSupportTier::Unsupported;

    std::string board_id;        // e.g. "j713", "j715", "j700", "j313", "j413"
    std::string marketing_name;  // e.g. "MacBook Air (13-inch, M4)"
    std::string dtb_name;        // e.g. "t8132-j713.dtb"
    std::string kernel_track;    // e.g. "aurora-edge", "aurora-stable", "asahi-stable"

    bool is_laptop = false;
    bool has_notch = false;
    int notch_height_px = 0;     // Physical pixels (logical dp = notch_height_px / recommended_scale)
    int notch_width_px = 0;      // Physical pixels (e.g. 400 at 2x -> 200dp)
    double recommended_scale = 2.0;
    int page_size_kb = 16;

    bool has_fan = false;
    bool needs_speaker_safety = false;  // Internal laptop speakers require the board's protection service
    bool needs_apple_firmware = true;

    SubsystemStatus gpu_status = SubsystemStatus::Unsupported;
    SubsystemStatus audio_status = SubsystemStatus::Unsupported;
    SubsystemStatus wifi_status = SubsystemStatus::Unsupported;
    SubsystemStatus bluetooth_status = SubsystemStatus::Unsupported;
    SubsystemStatus sleep_status = SubsystemStatus::Unsupported;
    SubsystemStatus touch_id_status = SubsystemStatus::Unsupported;
    SubsystemStatus camera_status = SubsystemStatus::Unsupported;
};

inline constexpr std::string_view to_string(AppleSiliconSoC soc) {
    switch (soc) {
        case AppleSiliconSoC::M1_T8103:      return "t8103";
        case AppleSiliconSoC::M1Pro_T6000:  return "t6000";
        case AppleSiliconSoC::M1Max_T6001:  return "t6001";
        case AppleSiliconSoC::M1Ultra_T6002:return "t6002";
        case AppleSiliconSoC::M2_T8112:     return "t8112";
        case AppleSiliconSoC::M2Pro_T6020:  return "t6020";
        case AppleSiliconSoC::M2Max_T6021:  return "t6021";
        case AppleSiliconSoC::M2Ultra_T6022:return "t6022";
        case AppleSiliconSoC::M3_T8122:     return "t8122";
        case AppleSiliconSoC::M3Pro_T6030:  return "t6030";
        case AppleSiliconSoC::M3Max_T6031:  return "t6031";
        case AppleSiliconSoC::M4_T8132:     return "t8132";
        case AppleSiliconSoC::M4Pro_T6040:  return "t6040";
        case AppleSiliconSoC::M4Max_T6041:  return "t6041";
        case AppleSiliconSoC::M3Ultra_T6032: return "t6032";
        case AppleSiliconSoC::M3Max_T6034: return "t6034";
        case AppleSiliconSoC::M5_T8142: return "t8142";
        case AppleSiliconSoC::M5Family_T6050: return "t6050";
        case AppleSiliconSoC::M6_T8152: return "t8152";
        case AppleSiliconSoC::A18Pro_T8140: return "t8140";
        case AppleSiliconSoC::Unknown:      return "unknown";
    }
    return "unknown";
}

inline constexpr std::string_view to_string(AppleSiliconSupportTier tier) {
    switch (tier) {
        case AppleSiliconSupportTier::Supported:    return "supported";
        case AppleSiliconSupportTier::Beta:         return "beta";
        case AppleSiliconSupportTier::Experimental: return "experimental";
        case AppleSiliconSupportTier::Unsupported:  return "unsupported";
    }
    return "unsupported";
}

inline constexpr std::string_view to_string(SubsystemStatus status) {
    switch (status) {
        case SubsystemStatus::Working:      return "working";
        case SubsystemStatus::Experimental: return "experimental";
        case SubsystemStatus::Unsupported:  return "unsupported";
    }
    return "unsupported";
}

namespace detail {

inline std::string ascii_lower_trim(std::string_view raw) {
    while (!raw.empty() &&
           (raw.front() == '\0' || std::isspace(static_cast<unsigned char>(raw.front())))) {
        raw.remove_prefix(1);
    }
    while (!raw.empty() &&
           (raw.back() == '\0' || std::isspace(static_cast<unsigned char>(raw.back())))) {
        raw.remove_suffix(1);
    }
    std::string out;
    out.reserve(raw.size());
    for (char c : raw) {
        out.push_back(static_cast<char>(std::tolower(static_cast<unsigned char>(c))));
    }
    return out;
}

inline AppleSiliconSoC parse_soc_token(std::string_view tok) {
    if (tok == "t8103") return AppleSiliconSoC::M1_T8103;
    if (tok == "t6000") return AppleSiliconSoC::M1Pro_T6000;
    if (tok == "t6001") return AppleSiliconSoC::M1Max_T6001;
    if (tok == "t6002") return AppleSiliconSoC::M1Ultra_T6002;
    if (tok == "t8112") return AppleSiliconSoC::M2_T8112;
    if (tok == "t6020") return AppleSiliconSoC::M2Pro_T6020;
    if (tok == "t6021") return AppleSiliconSoC::M2Max_T6021;
    if (tok == "t6022") return AppleSiliconSoC::M2Ultra_T6022;
    if (tok == "t8122") return AppleSiliconSoC::M3_T8122;
    if (tok == "t6030") return AppleSiliconSoC::M3Pro_T6030;
    if (tok == "t6031") return AppleSiliconSoC::M3Max_T6031;
    if (tok == "t8132") return AppleSiliconSoC::M4_T8132;
    if (tok == "t6040") return AppleSiliconSoC::M4Pro_T6040;
    if (tok == "t6041") return AppleSiliconSoC::M4Max_T6041;
    if (tok == "t6032") return AppleSiliconSoC::M3Ultra_T6032;
    if (tok == "t6034") return AppleSiliconSoC::M3Max_T6034;
    if (tok == "t8142") return AppleSiliconSoC::M5_T8142;
    if (tok == "t6050") return AppleSiliconSoC::M5Family_T6050;
    if (tok == "t8152") return AppleSiliconSoC::M6_T8152;
    if (tok == "t8140") return AppleSiliconSoC::A18Pro_T8140;
    return AppleSiliconSoC::Unknown;
}

inline void apply_tier_subsystems(AppleSiliconProfile& p) {
    // An Aurora laptop still needs SEP, fprintd and an enrolled user.
    // A board match alone can never establish working biometrics.
    p.touch_id_status = SubsystemStatus::Unsupported;

    switch (p.soc) {
        case AppleSiliconSoC::M1_T8103:
        case AppleSiliconSoC::M1Pro_T6000:
        case AppleSiliconSoC::M1Max_T6001:
        case AppleSiliconSoC::M1Ultra_T6002:
        case AppleSiliconSoC::M2_T8112:
        case AppleSiliconSoC::M2Pro_T6020:
        case AppleSiliconSoC::M2Max_T6021:
        case AppleSiliconSoC::M2Ultra_T6022:
            p.support_tier = AppleSiliconSupportTier::Supported;
            p.kernel_track = "asahi-stable";
            p.gpu_status = SubsystemStatus::Working;
            p.audio_status = SubsystemStatus::Working;
            p.wifi_status = SubsystemStatus::Working;
            p.bluetooth_status = SubsystemStatus::Working;
            p.sleep_status = SubsystemStatus::Working;
            p.camera_status = SubsystemStatus::Working;
            break;

        case AppleSiliconSoC::A18Pro_T8140:
            p.support_tier = AppleSiliconSupportTier::Supported;
            p.kernel_track = "aurora-stable";
            p.gpu_status = SubsystemStatus::Working;
            p.audio_status = SubsystemStatus::Working;
            p.wifi_status = SubsystemStatus::Working;
            p.bluetooth_status = SubsystemStatus::Working;
            p.sleep_status = SubsystemStatus::Working;
            p.camera_status = SubsystemStatus::Experimental;
            break;

        case AppleSiliconSoC::M3Ultra_T6032:
        case AppleSiliconSoC::M3Max_T6034:
        case AppleSiliconSoC::M3_T8122:
        case AppleSiliconSoC::M3Pro_T6030:
        case AppleSiliconSoC::M3Max_T6031:
            p.support_tier = AppleSiliconSupportTier::Beta;
            p.kernel_track = "aurora-stable";
            p.gpu_status = SubsystemStatus::Experimental;
            p.audio_status = SubsystemStatus::Working;
            p.wifi_status = SubsystemStatus::Working;
            p.bluetooth_status = SubsystemStatus::Working;
            p.sleep_status = SubsystemStatus::Experimental;
            p.camera_status = SubsystemStatus::Experimental;
            break;

        case AppleSiliconSoC::M5_T8142:
        case AppleSiliconSoC::M5Family_T6050:
        case AppleSiliconSoC::M6_T8152:
        case AppleSiliconSoC::M4_T8132:
        case AppleSiliconSoC::M4Pro_T6040:
        case AppleSiliconSoC::M4Max_T6041:
            // Basic boot/DT is upstream; GPU, audio, Wi-Fi, Bluetooth, and sleep
            // are tracked via the Aurora Silicon edge kernel and remain experimental.
            p.support_tier = AppleSiliconSupportTier::Experimental;
            p.kernel_track = "aurora-edge";
            p.gpu_status = SubsystemStatus::Experimental;
            p.audio_status = SubsystemStatus::Experimental;
            p.wifi_status = SubsystemStatus::Experimental;
            p.bluetooth_status = SubsystemStatus::Experimental;
            p.sleep_status = SubsystemStatus::Experimental;
            p.camera_status = SubsystemStatus::Unsupported;
            break;

        case AppleSiliconSoC::Unknown:
            break;
    }
    if (p.is_laptop && p.kernel_track.starts_with("aurora-"))
        p.touch_id_status = SubsystemStatus::Experimental;
}

// Match the kernel's root compatible. Aurora uses t6050 across M5 Pro,
// Max and Ultra, including boards with distinct physical chip IDs.
struct AppleBoard {
    std::string_view tag;
    std::string_view model;
    AppleSiliconSoC soc;
    std::string_view name;
    bool laptop;
    int notch_height;
    bool fan;
};

inline constexpr AppleBoard kAppleBoards[] = {
    {"j313", "macbookair10,1", AppleSiliconSoC::M1_T8103, "MacBook Air (13-inch, M1)", true, 0, false},
    {"j293", "macbookpro17,1", AppleSiliconSoC::M1_T8103, "MacBook Pro (13-inch, M1)", true, 0, true},
    {"j274", "macmini9,1", AppleSiliconSoC::M1_T8103, "Mac mini (M1)", false, 0, true},
    {"j456", "imac21,1", AppleSiliconSoC::M1_T8103, "iMac (24-inch, M1, 4-port)", false, 0, true},
    {"j457", "imac21,2", AppleSiliconSoC::M1_T8103, "iMac (24-inch, M1, 2-port)", false, 0, true},
    {"j314s", "macbookpro18,3", AppleSiliconSoC::M1Pro_T6000, "MacBook Pro (14-inch, M1 Pro)", true, 74, true},
    {"j314c", "macbookpro18,4", AppleSiliconSoC::M1Max_T6001, "MacBook Pro (14-inch, M1 Max)", true, 74, true},
    {"j316s", "macbookpro18,1", AppleSiliconSoC::M1Pro_T6000, "MacBook Pro (16-inch, M1 Pro)", true, 74, true},
    {"j316c", "macbookpro18,2", AppleSiliconSoC::M1Max_T6001, "MacBook Pro (16-inch, M1 Max)", true, 74, true},
    {"j375c", "mac13,1", AppleSiliconSoC::M1Max_T6001, "Mac Studio (M1 Max)", false, 0, true},
    {"j375d", "mac13,2", AppleSiliconSoC::M1Ultra_T6002, "Mac Studio (M1 Ultra)", false, 0, true},
    {"j413", "mac14,2", AppleSiliconSoC::M2_T8112, "MacBook Air (13-inch, M2)", true, 64, false},
    {"j415", "mac14,15", AppleSiliconSoC::M2_T8112, "MacBook Air (15-inch, M2)", true, 64, false},
    {"j493", "mac14,7", AppleSiliconSoC::M2_T8112, "MacBook Pro (13-inch, M2)", true, 0, true},
    {"j473", "mac14,3", AppleSiliconSoC::M2_T8112, "Mac mini (M2)", false, 0, true},
    {"j474s", "mac14,12", AppleSiliconSoC::M2Pro_T6020, "Mac mini (M2 Pro)", false, 0, true},
    {"j414s", "mac14,9", AppleSiliconSoC::M2Pro_T6020, "MacBook Pro (14-inch, M2 Pro)", true, 74, true},
    {"j414c", "mac14,5", AppleSiliconSoC::M2Max_T6021, "MacBook Pro (14-inch, M2 Max)", true, 74, true},
    {"j416s", "mac14,10", AppleSiliconSoC::M2Pro_T6020, "MacBook Pro (16-inch, M2 Pro)", true, 74, true},
    {"j416c", "mac14,6", AppleSiliconSoC::M2Max_T6021, "MacBook Pro (16-inch, M2 Max)", true, 74, true},
    {"j475c", "mac14,13", AppleSiliconSoC::M2Max_T6021, "Mac Studio (M2 Max)", false, 0, true},
    {"j475d", "mac14,14", AppleSiliconSoC::M2Ultra_T6022, "Mac Studio (M2 Ultra)", false, 0, true},
    {"j613", "mac15,12", AppleSiliconSoC::M3_T8122, "MacBook Air (13-inch, M3)", true, 64, false},
    {"j615", "mac15,13", AppleSiliconSoC::M3_T8122, "MacBook Air (15-inch, M3)", true, 64, false},
    {"j504", "mac15,3", AppleSiliconSoC::M3_T8122, "MacBook Pro (14-inch, M3)", true, 74, true},
    {"j514s", "mac15,6", AppleSiliconSoC::M3Pro_T6030, "MacBook Pro (14-inch, M3 Pro)", true, 74, true},
    {"j514c", "mac15,8", AppleSiliconSoC::M3Max_T6031, "MacBook Pro (14-inch, M3 Max)", true, 74, true},
    {"j516s", "mac15,7", AppleSiliconSoC::M3Pro_T6030, "MacBook Pro (16-inch, M3 Pro)", true, 74, true},
    {"j516c", "mac15,9", AppleSiliconSoC::M3Max_T6031, "MacBook Pro (16-inch, M3 Max)", true, 74, true},
    {"j433", "mac15,4", AppleSiliconSoC::M3_T8122, "iMac (24-inch, M3)", false, 0, true},
    {"j434", "mac15,5", AppleSiliconSoC::M3_T8122, "iMac (24-inch, M3)", false, 0, true},
    {"j713", "mac16,12", AppleSiliconSoC::M4_T8132, "MacBook Air (13-inch, M4)", true, 64, false},
    {"j715", "mac16,13", AppleSiliconSoC::M4_T8132, "MacBook Air (15-inch, M4)", true, 64, false},
    {"j604", "mac16,1", AppleSiliconSoC::M4_T8132, "MacBook Pro (14-inch, M4)", true, 74, true},
    {"j614s", "mac16,8", AppleSiliconSoC::M4Pro_T6040, "MacBook Pro (14-inch, M4 Pro)", true, 74, true},
    {"j614c", "mac16,6", AppleSiliconSoC::M4Max_T6041, "MacBook Pro (14-inch, M4 Max)", true, 74, true},
    {"j616s", "mac16,7", AppleSiliconSoC::M4Pro_T6040, "MacBook Pro (16-inch, M4 Pro)", true, 74, true},
    {"j616c", "mac16,5", AppleSiliconSoC::M4Max_T6041, "MacBook Pro (16-inch, M4 Max)", true, 74, true},
    {"j773g", "mac16,10", AppleSiliconSoC::M4_T8132, "Mac mini (M4)", false, 0, true},
    {"j773s", "mac16,11", AppleSiliconSoC::M4Pro_T6040, "Mac mini (M4 Pro)", false, 0, true},
    {"j623", "mac16,2", AppleSiliconSoC::M4_T8132, "iMac (24-inch, M4)", false, 0, true},
    {"j624", "mac16,3", AppleSiliconSoC::M4_T8132, "iMac (24-inch, M4)", false, 0, true},
    {"j180d", "mac14,8", AppleSiliconSoC::M2Ultra_T6022, "Mac Pro (M2 Ultra)", false, 0, true},
    {"j575d", "mac15,14", AppleSiliconSoC::M3Ultra_T6032, "Mac Studio (M3 Ultra)", false, 0, true},
    {"j514m", "mac15,10", AppleSiliconSoC::M3Max_T6034, "MacBook Pro (14-inch, M3 Max, 14 CPU cores)", true, 74, true},
    {"j516m", "mac15,11", AppleSiliconSoC::M3Max_T6034, "MacBook Pro (16-inch, M3 Max, 14 CPU cores)", true, 74, true},
    {"j575c", "mac16,9", AppleSiliconSoC::M4Max_T6041, "Mac Studio (M4 Max)", false, 0, true},
    {"j714c", "mac17,7", AppleSiliconSoC::M5Family_T6050, "MacBook Pro (14-inch, M5 Max)", true, 74, true},
    {"j714s", "mac17,9", AppleSiliconSoC::M5Family_T6050, "MacBook Pro (14-inch, M5 Pro)", true, 74, true},
    {"j716c", "mac17,6", AppleSiliconSoC::M5Family_T6050, "MacBook Pro (16-inch, M5 Max)", true, 74, true},
    {"j716s", "mac17,8", AppleSiliconSoC::M5Family_T6050, "MacBook Pro (16-inch, M5 Pro)", true, 74, true},
    {"j775c", "mac17,14", AppleSiliconSoC::M5Family_T6050, "Mac Studio (M5 Max)", false, 0, true},
    {"j775d", "mac17,15", AppleSiliconSoC::M5Family_T6050, "Mac Studio (M5 Ultra)", false, 0, true},
    {"j873s", "mac17,16", AppleSiliconSoC::M5Family_T6050, "Mac mini (M5 Pro)", false, 0, true},
    {"k114c", "mac17,11", AppleSiliconSoC::M5Family_T6050, "MacBook Pro (14-inch PROLED XDR, M5 Max)", true, 0, true},
    {"k114s", "mac17,13", AppleSiliconSoC::M5Family_T6050, "MacBook Pro (14-inch PROLED XDR, M5 Pro)", true, 0, true},
    {"k116c", "mac17,10", AppleSiliconSoC::M5Family_T6050, "MacBook Pro (16-inch PROLED XDR, M5 Max)", true, 0, true},
    {"k116s", "mac17,12", AppleSiliconSoC::M5Family_T6050, "MacBook Pro (16-inch PROLED XDR, M5 Pro)", true, 0, true},
    {"j704", "mac17,2", AppleSiliconSoC::M5_T8142, "MacBook Pro (14-inch, M5)", true, 74, true},
    {"j813", "mac17,3", AppleSiliconSoC::M5_T8142, "MacBook Air (13-inch, M5)", true, 64, false},
    {"j815", "mac16,4", AppleSiliconSoC::M5_T8142, "MacBook Air (15-inch, M5)", true, 64, false},
    {"j804", "mac18,1", AppleSiliconSoC::M6_T8152, "MacBook Pro (14-inch, M6)", true, 74, true},
    {"j833ct", "", AppleSiliconSoC::M6_T8152, "iMac (24-inch, M6)", false, 0, true},
    {"j873g", "mac18,5", AppleSiliconSoC::M6_T8152, "Mac mini (M6)", false, 0, true},
    {"j700", "mac17,5", AppleSiliconSoC::A18Pro_T8140, "MacBook Neo", true, 0, false},
};

inline std::string_view map_macos_model_to_board(std::string_view model) {
    if (!model.empty()) {
        for (const auto& entry : kAppleBoards)
            if (entry.model == model) return entry.tag;
    }
    return {};
}

inline bool populate_known_board(std::string_view board, AppleSiliconProfile& p) {
    // Retain legacy shorthand only for the original ambiguous targets.
    constexpr std::string_view aliases[] = {
        "j314s", "j316s", "j414s", "j416s", "j514s", "j516s", "j614s", "j616s", "j773g"
    };
    for (const auto tag : aliases)
        if (tag.substr(0, 4) == board) board = tag;

    for (const auto& entry : kAppleBoards) {
        if (entry.tag != board) continue;
        p.is_apple_silicon = true;
        p.soc = entry.soc;
        p.board_id = entry.tag;
        p.marketing_name = entry.name;
        p.dtb_name = std::string(to_string(p.soc)) + "-" + p.board_id + ".dtb";
        p.is_laptop = entry.laptop;
        p.has_notch = entry.notch_height > 0;
        p.notch_height_px = entry.notch_height;
        p.notch_width_px = p.has_notch ? 400 : 0;
        p.has_fan = entry.fan;
        p.needs_speaker_safety = entry.laptop;
        apply_tier_subsystems(p);
        return true;
    }
    return false;
}

inline std::string normalize_board_token(std::string_view raw) {
    std::string s = ascii_lower_trim(raw);
    if (s.starts_with("apple,")) {
        s.erase(0, 6);
    }
    // Apple bootloaders / ioreg expose board IDs with an "AP" suffix (e.g. J713AP).
    if (s.size() >= 4 && s.ends_with("ap")) {
        s.erase(s.size() - 2);
    }
    return s;
}

}  // namespace detail

inline AppleSiliconProfile classify_apple_silicon_board(std::string_view board_or_target) {
    AppleSiliconProfile p;
    const std::string lower = detail::ascii_lower_trim(board_or_target);
    if (lower.empty()) {
        return p;
    }

    // 1. Try macOS model identifier (e.g. "Mac16,12", "MacBookAir10,1").
    const auto mapped = detail::map_macos_model_to_board(lower);
    if (!mapped.empty()) {
        detail::populate_known_board(mapped, p);
        return p;
    }

    // 2. Reject non-Apple vendor-prefixed compatible strings (e.g. "vendor,j713").
    if (const std::size_t comma = lower.find(','); comma != std::string::npos) {
        if (lower.substr(0, comma) != "apple") {
            return p;
        }
    }

    // 3. Try normalized board ID (e.g. "j713", "J713AP", "apple,j713").
    const std::string norm = detail::normalize_board_token(lower);
    if (detail::populate_known_board(norm, p)) {
        return p;
    }

    return p;
}

inline AppleSiliconProfile classify_apple_silicon_compatible(std::string_view compatible_blob) {
    AppleSiliconProfile p;
    if (compatible_blob.empty()) {
        return p;
    }

    // Split on NUL, whitespace, and semicolons first so "apple,j713" stays paired
    // with its vendor prefix. Also handle comma-chained strings like
    // "apple,j713,apple,t8132" or bare "j713,t8132".
    std::vector<std::string> tokens;
    std::size_t i = 0;
    while (i < compatible_blob.size()) {
        while (i < compatible_blob.size() &&
               (compatible_blob[i] == '\0' || compatible_blob[i] == ';' ||
                std::isspace(static_cast<unsigned char>(compatible_blob[i])))) {
            ++i;
        }
        if (i >= compatible_blob.size()) break;
        std::size_t j = i;
        while (j < compatible_blob.size() &&
               compatible_blob[j] != '\0' && compatible_blob[j] != ';' &&
               !std::isspace(static_cast<unsigned char>(compatible_blob[j]))) {
            ++j;
        }
        std::string chunk = detail::ascii_lower_trim(compatible_blob.substr(i, j - i));
        i = j;
        if (chunk.empty()) continue;

        // If the chunk has multiple commas (e.g. "apple,j713,apple,t8132") or is a
        // bare comma-separated list ("j713,t8132"), split on commas while preserving
        // vendor prefixes when "apple," precedes a token.
        std::size_t comma_count = 0;
        for (char c : chunk) {
            if (c == ',') ++comma_count;
        }
        if (comma_count == 0) {
            tokens.push_back(chunk);
        } else if (comma_count == 1) {
            const std::size_t pos = chunk.find(',');
            const std::string_view lhs(chunk.data(), pos);
            const std::string_view rhs(chunk.data() + pos + 1, chunk.size() - pos - 1);
            if (lhs == "apple") {
                tokens.push_back(chunk);
            } else if (!detail::map_macos_model_to_board(chunk).empty()) {
                tokens.push_back(chunk);
            } else if (detail::parse_soc_token(rhs) != AppleSiliconSoC::Unknown &&
                       !lhs.empty() && lhs[0] == 'j') {
                // Bare "j713,t8132"
                tokens.emplace_back(lhs);
                tokens.emplace_back(rhs);
            } else {
                // Non-Apple "vendor,model" pair; keep intact so it is rejected.
                tokens.push_back(chunk);
            }
        } else {
            // Multiple commas: walk parts; pair "apple" with its following part.
            std::size_t p0 = 0;
            std::vector<std::string> parts;
            while (p0 <= chunk.size()) {
                const std::size_t p1 = chunk.find(',', p0);
                if (p1 == std::string::npos) {
                    parts.push_back(chunk.substr(p0));
                    break;
                }
                parts.push_back(chunk.substr(p0, p1 - p0));
                p0 = p1 + 1;
            }
            for (std::size_t k = 0; k < parts.size(); ++k) {
                if (parts[k] == "apple" && k + 1 < parts.size()) {
                    tokens.push_back("apple," + parts[k + 1]);
                    ++k;
                } else if (!parts[k].empty()) {
                    tokens.push_back(parts[k]);
                }
            }
        }
    }

    AppleSiliconSoC detected_soc = AppleSiliconSoC::Unknown;
    bool found_board = false;

    for (const std::string& tok : tokens) {
        if (!found_board) {
            AppleSiliconProfile candidate = classify_apple_silicon_board(tok);
            if (candidate.is_apple_silicon) {
                p = candidate;
                found_board = true;
            }
        }
        std::string_view soc_sv = tok;
        if (soc_sv.starts_with("apple,")) {
            soc_sv.remove_prefix(6);
        } else if (soc_sv.find(',') != std::string_view::npos) {
            // Non-Apple vendor prefix: ignore for SoC detection.
            continue;
        }
        const AppleSiliconSoC soc = detail::parse_soc_token(soc_sv);
        if (soc != AppleSiliconSoC::Unknown && detected_soc == AppleSiliconSoC::Unknown) {
            detected_soc = soc;
        }
    }

    if (found_board) {
        // If DT also provided an explicit SoC (e.g. t6041 with bare j614), refine SoC/DTB.
        if (detected_soc != AppleSiliconSoC::Unknown && detected_soc != p.soc) {
            // Only legacy unsuffixed aliases may be refined by a second token.
            for (const auto& token : tokens) {
                const auto base = detail::normalize_board_token(token);
                if (base.size() != 4 || !p.board_id.starts_with(base)) continue;
                for (const char suffix : {'s', 'c', 'm'}) {
                    auto refined = classify_apple_silicon_board(base + suffix);
                    if (refined.soc == detected_soc) return refined;
                }
            }
            return {};
        }
        return p;
    }

    // Fallback: recognized Apple Silicon SoC in DT without a known board ID.
    if (detected_soc != AppleSiliconSoC::Unknown) {
        p.is_apple_silicon = true;
        p.soc = detected_soc;
        p.marketing_name = std::string("Apple Silicon (") + std::string(to_string(detected_soc)) + ")";
        p.recommended_scale = 2.0;
        p.page_size_kb = 16;
        p.needs_apple_firmware = true;
        detail::apply_tier_subsystems(p);
        // Unknown board on a supported SoC is conservatively Experimental until profiled.
        if (p.support_tier == AppleSiliconSupportTier::Supported) {
            p.support_tier = AppleSiliconSupportTier::Experimental;
        }
    }

    return p;
}

}  // namespace finn::hw

#endif  // FINN_SYSTEM_APPLE_SILICON_PROFILE_HPP
