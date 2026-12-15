// SPDX-License-Identifier: MIT
// Unit tests for Apple Silicon (M1 through M6 & MacBook Neo) hardware classification.

#include "system/apple_silicon_profile.hpp"

#include <cassert>
#include <cstdio>
#include <string_view>

using namespace finn::hw;

int main() {
    for (const auto& entry : detail::kAppleBoards) {
        auto id = std::string(entry.tag);
        const auto p = classify_apple_silicon_board(id + "AP");
        assert(p.board_id == id && p.soc == entry.soc);
        if (!entry.model.empty())
            assert(classify_apple_silicon_board(entry.model).board_id == id);
        const auto soc = std::string(to_string(entry.soc));
        const auto blob = "apple," + id + '\0' + "apple," + soc + '\0' + "apple,arm-platform";
        assert(classify_apple_silicon_compatible(blob).dtb_name == soc + "-" + id + ".dtb");
    }
    assert(classify_apple_silicon_board("Mac17,2").dtb_name == "t8142-j704.dtb");
    assert(classify_apple_silicon_board("Mac18,1").dtb_name == "t8152-j804.dtb");
    assert(classify_apple_silicon_board("Mac17,7").dtb_name == "t6050-j714c.dtb");
    assert(!classify_apple_silicon_compatible("apple,j704 apple,t8152").is_apple_silicon);
    assert(!classify_apple_silicon_board("apple,j833ct").is_laptop);

    // M4 MacBook Air 13" (j713, J713AP, apple,j713, Mac16,12, null-separated DT)
    for (std::string_view id : {"j713", "J713AP", "apple,j713", "Mac16,12"}) {
        const auto p = classify_apple_silicon_board(id);
        assert(p.is_apple_silicon);
        assert(p.soc == AppleSiliconSoC::M4_T8132);
        assert(p.support_tier == AppleSiliconSupportTier::Experimental);
        assert(p.board_id == "j713");
        assert(p.marketing_name == "MacBook Air (13-inch, M4)");
        assert(p.dtb_name == "t8132-j713.dtb");
        assert(p.kernel_track == "aurora-edge");
        assert(p.is_laptop);
        assert(p.has_notch && p.notch_height_px == 64 && p.notch_width_px == 400);
        assert(p.recommended_scale == 2.0);
        assert(p.page_size_kb == 16);
        assert(!p.has_fan);
        assert(p.needs_speaker_safety);
        assert(p.needs_apple_firmware);
        assert(p.gpu_status == SubsystemStatus::Experimental);
        assert(p.audio_status == SubsystemStatus::Experimental);
        assert(p.wifi_status == SubsystemStatus::Experimental);
        assert(p.bluetooth_status == SubsystemStatus::Experimental);
        assert(p.sleep_status == SubsystemStatus::Experimental);
        assert(p.touch_id_status == SubsystemStatus::Experimental);
        assert(p.camera_status == SubsystemStatus::Unsupported);
    }

    // Null-separated DT compatible blob for M4 MacBook Air 13"
    {
        using namespace std::string_view_literals;
        const auto blob = "apple,j713\0apple,t8132\0apple,arm-platform\0"sv;
        const auto p = classify_apple_silicon_compatible(blob);
        assert(p.is_apple_silicon);
        assert(p.soc == AppleSiliconSoC::M4_T8132);
        assert(p.support_tier == AppleSiliconSupportTier::Experimental);
        assert(p.board_id == "j713");
        assert(p.has_notch && !p.has_fan);
        assert(p.kernel_track == "aurora-edge");
    }

    // M4 MacBook Air 15" (j715, J715AP, Mac16,13, null-separated DT)
    for (std::string_view id : {"j715", "J715AP", "apple,j715", "Mac16,13"}) {
        const auto p = classify_apple_silicon_board(id);
        assert(p.is_apple_silicon);
        assert(p.soc == AppleSiliconSoC::M4_T8132);
        assert(p.support_tier == AppleSiliconSupportTier::Experimental);
        assert(p.board_id == "j715");
        assert(p.marketing_name == "MacBook Air (15-inch, M4)");
        assert(p.dtb_name == "t8132-j715.dtb");
        assert(p.kernel_track == "aurora-edge");
        assert(p.is_laptop && p.has_notch && !p.has_fan && p.needs_speaker_safety);
    }
    {
        using namespace std::string_view_literals;
        const auto blob = "apple,j715\0apple,t8132\0apple,arm-platform\0"sv;
        const auto p = classify_apple_silicon_compatible(blob);
        assert(p.is_apple_silicon && p.board_id == "j715" && p.soc == AppleSiliconSoC::M4_T8132);
    }

    // M4 MacBook Pro 14"/16" (j604, j614, j616) & M4 Mac mini (j773)
    {
        const auto p604 = classify_apple_silicon_board("j604");
        assert(p604.is_apple_silicon && p604.soc == AppleSiliconSoC::M4_T8132);
        assert(p604.support_tier == AppleSiliconSupportTier::Experimental);
        assert(p604.is_laptop && p604.has_notch && p604.notch_height_px == 74 && p604.has_fan);
        assert(p604.needs_speaker_safety && p604.kernel_track == "aurora-edge");

        const auto p614 = classify_apple_silicon_board("j614");
        assert(p614.is_apple_silicon && p614.soc == AppleSiliconSoC::M4Pro_T6040);
        assert(p614.has_notch && p614.has_fan && p614.support_tier == AppleSiliconSupportTier::Experimental);

        using namespace std::string_view_literals;
        const auto p616_max = classify_apple_silicon_compatible("apple,j616\0apple,t6041\0apple,arm-platform\0"sv);
        assert(p616_max.is_apple_silicon && p616_max.board_id == "j616c");
        assert(p616_max.soc == AppleSiliconSoC::M4Max_T6041);
        assert(p616_max.has_notch && p616_max.has_fan);

        const auto mini = classify_apple_silicon_board("j773");
        assert(mini.is_apple_silicon && mini.soc == AppleSiliconSoC::M4_T8132);
        assert(!mini.is_laptop && !mini.has_notch && mini.has_fan && !mini.needs_speaker_safety);
        assert(mini.support_tier == AppleSiliconSupportTier::Experimental);
        assert(mini.kernel_track == "aurora-edge");
    }

    // MacBook Neo (j700, J700AP, t8140) — no notch, fanless, Supported via aurora-stable
    for (std::string_view id : {"j700", "J700AP", "apple,j700"}) {
        const auto p = classify_apple_silicon_board(id);
        assert(p.is_apple_silicon);
        assert(p.soc == AppleSiliconSoC::A18Pro_T8140);
        assert(p.support_tier == AppleSiliconSupportTier::Supported);
        assert(p.board_id == "j700");
        assert(p.marketing_name == "MacBook Neo");
        assert(p.dtb_name == "t8140-j700.dtb");
        assert(p.kernel_track == "aurora-stable");
        assert(p.is_laptop && !p.has_notch && p.notch_height_px == 0);
        assert(!p.has_fan && p.needs_speaker_safety);
        assert(p.gpu_status == SubsystemStatus::Working);
        assert(p.audio_status == SubsystemStatus::Working);
        assert(p.wifi_status == SubsystemStatus::Working);
        assert(p.touch_id_status == SubsystemStatus::Experimental);
    }
    {
        using namespace std::string_view_literals;
        const auto p = classify_apple_silicon_compatible("apple,j700\0apple,t8140\0apple,arm-platform\0"sv);
        assert(p.is_apple_silicon && p.board_id == "j700" && p.soc == AppleSiliconSoC::A18Pro_T8140);
        assert(p.support_tier == AppleSiliconSupportTier::Supported);
    }

    // M3 MacBook Air 13"/15" (j613/j615, Mac15,12/Mac15,13) — Beta, aurora-stable
    for (std::string_view id : {"j613", "Mac15,12", "j615", "Mac15,13"}) {
        const auto p = classify_apple_silicon_board(id);
        assert(p.is_apple_silicon);
        assert(p.soc == AppleSiliconSoC::M3_T8122);
        assert(p.support_tier == AppleSiliconSupportTier::Beta);
        assert(p.kernel_track == "aurora-stable");
        assert(p.is_laptop && p.has_notch && !p.has_fan && p.needs_speaker_safety);
    }

    // M2 MacBook Air 13"/15" (j413/j415, Mac14,2/Mac14,15) — Supported, asahi-stable
    for (std::string_view id : {"j413", "Mac14,2", "j415", "Mac14,15"}) {
        const auto p = classify_apple_silicon_board(id);
        assert(p.is_apple_silicon);
        assert(p.soc == AppleSiliconSoC::M2_T8112);
        assert(p.support_tier == AppleSiliconSupportTier::Supported);
        assert(p.kernel_track == "asahi-stable");
        assert(p.is_laptop && p.has_notch && !p.has_fan && p.needs_speaker_safety);
        assert(p.gpu_status == SubsystemStatus::Working);
    }

    // M1 MacBook Air 13" (j313, MacBookAir10,1) — NO notch, fanless, Supported, asahi-stable
    for (std::string_view id : {"j313", "MacBookAir10,1"}) {
        const auto p = classify_apple_silicon_board(id);
        assert(p.is_apple_silicon);
        assert(p.soc == AppleSiliconSoC::M1_T8103);
        assert(p.support_tier == AppleSiliconSupportTier::Supported);
        assert(p.kernel_track == "asahi-stable");
        assert(p.is_laptop && !p.has_notch && p.notch_height_px == 0);
        assert(!p.has_fan && p.needs_speaker_safety);
    }

    // M1/M2/M3 MacBook Pro 14"/16" (notched, fan) and 13" (no notch, fan)
    for (std::string_view id : {"j314", "j316", "j414", "j416", "j514", "j516"}) {
        const auto p = classify_apple_silicon_board(id);
        assert(p.is_apple_silicon && p.is_laptop && p.has_notch && p.has_fan && p.needs_speaker_safety);
    }
    for (std::string_view id : {"j293", "j493"}) {
        const auto p = classify_apple_silicon_board(id);
        assert(p.is_apple_silicon && p.is_laptop && !p.has_notch && p.has_fan && p.needs_speaker_safety);
        assert(p.support_tier == AppleSiliconSupportTier::Supported);
    }

    // Comma/whitespace separated DT strings
    {
        const auto p1 = classify_apple_silicon_compatible("apple,j713 apple,t8132 apple,arm-platform");
        assert(p1.is_apple_silicon && p1.board_id == "j713" && p1.soc == AppleSiliconSoC::M4_T8132);

        const auto p2 = classify_apple_silicon_compatible("apple,j715,apple,t8132,apple,arm-platform");
        assert(p2.is_apple_silicon && p2.board_id == "j715" && p2.soc == AppleSiliconSoC::M4_T8132);
    }

    // Intel MacBooks and non-Apple / garbage inputs MUST be rejected
    for (std::string_view bad : {"MacBookPro14,2", "MacBookPro16,1", "MacBookAir9,1",
                                 "MacBook10,1", "iMac14,2", "ThinkPad X1 Carbon",
                                 "raspberrypi,5-model-b", "apple,arm-platform",
                                 "vendor,j713", "", "   "}) {
        const auto p1 = classify_apple_silicon_board(bad);
        assert(!p1.is_apple_silicon);
        assert(p1.soc == AppleSiliconSoC::Unknown);
        assert(p1.support_tier == AppleSiliconSupportTier::Unsupported);

        const auto p2 = classify_apple_silicon_compatible(bad);
        assert(!p2.is_apple_silicon);
        assert(p2.soc == AppleSiliconSoC::Unknown);
        assert(p2.support_tier == AppleSiliconSupportTier::Unsupported);
    }

    std::puts("test_apple_silicon_profile: ok");
    return 0;
}
