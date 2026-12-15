// SPDX-License-Identifier: MIT
// Unit tests for pre-Apple Silicon Intel MacBook hardware profile classification.

#include "system/macbook_profile.hpp"

#include <cassert>
#include <cstdio>

using namespace finn::hw;

int main() {
    // 2016-2017 MacBook Pro 13" non-Touch Bar (SPI keyboard/trackpad + CS8409 audio)
    for (const char* model : {"MacBookPro13,1", "MacBookPro14,1"}) {
        const auto p = classify_intel_macbook(model);
        assert(p.supported_intel_macbook);
        assert(p.family == MacBookFamily::MacBookPro);
        assert(p.generation == MacBookGeneration::NonTouchBar_2016_2017);
        assert(!p.has_touch_bar);
        assert(p.touch_bar_kind == TouchBarKind::None);
        assert(p.retina_display && p.recommended_scale == 2.0);
        assert(p.input_driver == "applespi");
        assert(p.audio_driver == "snd_hda_cs8409");
        assert(p.wifi_tier == "brcmfmac");
        assert(p.needs_acpi_wakeup_fix);
        assert(p.needs_mbpfan);
        assert(!p.needs_tiny_dfr);
    }

    // 2016-2017 MacBook Pro 13"/15" Touch Bar (T1 iBridge + CS8409 audio + tiny-dfr)
    for (const char* model : {"MacBookPro13,2", "MacBookPro13,3",
                              "MacBookPro14,2", "MacBookPro14,3"}) {
        const auto p = classify_intel_macbook(model);
        assert(p.supported_intel_macbook);
        assert(p.generation == MacBookGeneration::TouchBarT1_2016_2017);
        assert(p.has_touch_bar);
        assert(p.touch_bar_kind == TouchBarKind::T1_iBridge);
        assert(p.retina_display && p.recommended_scale == 2.0);
        assert(p.input_driver == "bcm5974");
        assert(p.audio_driver == "snd_hda_cs8409");
        assert(p.needs_tiny_dfr);
        assert(p.needs_acpi_wakeup_fix);
    }

    // 2018-2020 Intel MacBook Pro (Apple T2 + Touch Bar + t2bce_vhci + tiny-dfr)
    for (const char* model : {"MacBookPro15,1", "MacBookPro15,2", "MacBookPro15,3",
                              "MacBookPro15,4", "MacBookPro16,1", "MacBookPro16,2",
                              "MacBookPro16,3", "MacBookPro16,4"}) {
        const auto p = classify_intel_macbook(model);
        assert(p.supported_intel_macbook);
        assert(p.generation == MacBookGeneration::T2_2018_2020);
        assert(p.has_touch_bar);
        assert(p.touch_bar_kind == TouchBarKind::T2_BCE);
        assert(p.input_driver == "t2bce_vhci");
        assert(p.audio_driver == "t2bce_audio");
        assert(p.wifi_tier == "brcmfmac-t2");
        const auto id = std::string_view(model);
        assert(p.bluetooth_driver == (id == "MacBookPro15,4" || id == "MacBookPro16,3" ? "hci_bcm4377" : ""));
        assert(p.needs_tiny_dfr);
        assert(p.initramfs_modules == "t2bce_dma t2bce_core t2bce_vhci hid-apple hid-magicmouse hid-appletb-bl hid-appletb-kbd");
        assert(p.kernel_params.find("pm_async=off") != std::string::npos);
    }

    // 2018-2020 Intel MacBook Air (Apple T2, no Touch Bar)
    assert(classify_intel_macbook(" MacBookAir9,1\n").bluetooth_driver == "hci_bcm4377");
    for (const char* model : {"MacBookAir8,1", "MacBookAir8,2", "MacBookAir9,1"}) {
        const auto p = classify_intel_macbook(model);
        assert(p.supported_intel_macbook);
        assert(p.generation == MacBookGeneration::T2_2018_2020);
        assert(!p.has_touch_bar);
        assert(p.retina_display && p.recommended_scale == 2.0);
        assert(p.input_driver == "t2bce_vhci");
        assert(p.audio_driver == "t2bce_audio");
        assert(p.wifi_tier == "brcmfmac-t2");
        assert(p.bluetooth_driver == (std::string_view(model) == "MacBookAir9,1" ? "hci_bcm4377" : ""));
        assert(p.initramfs_modules == "t2bce_dma t2bce_core t2bce_vhci hid-apple hid-magicmouse");
        assert(p.kernel_params == "intel_iommu=on iommu=pt pm_async=off brcmfmac.feature_disable=0x82000");
        assert(!p.needs_mbpfan);
        assert(!p.needs_tiny_dfr);
    }

    // 2015-2017 MacBook 12" Retina (SPI keyboard/trackpad)
    for (const char* model : {"MacBook8,1", "MacBook9,1", "MacBook10,1"}) {
        const auto p = classify_intel_macbook(model);
        assert(p.supported_intel_macbook);
        assert(p.generation == MacBookGeneration::MacBook12_SPI);
        assert(p.input_driver == "applespi");
        assert(p.retina_display && p.recommended_scale == 2.0);
    }

    // 2012-2015 Retina MacBook Pro & 2013-2017 MacBook Air
    {
        const auto p = classify_intel_macbook("MacBookPro11,3");
        assert(p.supported_intel_macbook);
        assert(p.generation == MacBookGeneration::Retina2012_2015);
        assert(p.wifi_tier == "broadcom-wl");
        assert(p.retina_display && p.recommended_scale == 2.0);

        const auto p12 = classify_intel_macbook("MacBookPro12,1");
        assert(p12.supported_intel_macbook && p12.wifi_tier == "brcmfmac");

        const auto air = classify_intel_macbook("MacBookAir7,2");
        assert(air.supported_intel_macbook && !air.retina_display && air.recommended_scale == 1.0);
    }

    // Legacy 2008-2012 Unibody
    {
        const auto p = classify_intel_macbook("MacBookPro5,5");
        assert(p.supported_intel_macbook);
        assert(p.generation == MacBookGeneration::LegacyUnibody);
        assert(p.wifi_tier == "b43");
        assert(p.recommended_scale == 1.0);
    }

    // Apple Silicon & non-Apple machines must NOT be classified as Intel MacBooks
    for (const char* model : {"MacBookPro17,1", "MacBookPro18,3", "MacBookAir10,1",
                              "MacBookAir9,2", "MacBookAir8,0", "MacBookPro16,5",
                              "Mac14,5", "iMac14,2", "ThinkPad X1 Carbon", ""}) {
        const auto p = classify_intel_macbook(model);
        assert(!p.supported_intel_macbook);
        assert(!p.has_touch_bar);
        assert(!p.needs_tiny_dfr);
    }

    std::puts("test_macbook_profile: ok");
    return 0;
}
