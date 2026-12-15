// SPDX-License-Identifier: MIT
// Pure C++20 Intel MacBook (pre-Apple Silicon, 2008-2020) hardware classifier.
// Maps DMI product_name strings (e.g. MacBookPro14,2, MacBookPro14,1,
// MacBookPro15,1, MacBookAir7,2, MacBook10,1) to exact Linux driver, Touch Bar,
// audio, Wi-Fi, HiDPI scale, and power/thermal quirk requirements.

#ifndef FINN_SYSTEM_MACBOOK_PROFILE_HPP
#define FINN_SYSTEM_MACBOOK_PROFILE_HPP

#include <cctype>
#include <cstdlib>
#include <string>
#include <string_view>

namespace finn::hw {

enum class MacBookFamily {
    None,
    MacBook,
    MacBookAir,
    MacBookPro,
};

enum class MacBookGeneration {
    Unsupported,
    LegacyUnibody,        // 2008-2012 non-Retina (USB bcm5974, HDA, b43/wl)
    Retina2012_2015,      // 2012-2015 Retina MBP / 2013-2017 Air (bcm5974, HDA, wl/brcmfmac)
    MacBook12_SPI,        // 2015-2017 MacBook 12" (MacBook8,1 / 9,1 / 10,1: applespi)
    NonTouchBar_2016_2017,// 2016-2017 MacBook Pro 13" non-Touch Bar (MacBookPro13,1 / 14,1: applespi + CS8409)
    TouchBarT1_2016_2017, // 2016-2017 MacBook Pro 13"/15" Touch Bar (MacBookPro13,2-3 / 14,2-3: T1 iBridge + CS8409)
    T2_2018_2020,         // 2018-2020 Intel MacBook Pro / Air with Apple T2 (t2bce_vhci + tiny-dfr on TB models)
};

enum class TouchBarKind {
    None,
    T1_iBridge,
    T2_BCE,
};

struct MacBookProfile {
    bool supported_intel_macbook = false;
    MacBookFamily family = MacBookFamily::None;
    MacBookGeneration generation = MacBookGeneration::Unsupported;
    int major = 0;
    int minor = 0;

    bool has_touch_bar = false;
    TouchBarKind touch_bar_kind = TouchBarKind::None;
    bool retina_display = false;
    double recommended_scale = 1.0;

    std::string input_driver;       // bcm5974 | applespi | t2bce_vhci
    std::string audio_driver;       // snd_hda_intel | snd_hda_cs8409 | t2bce_audio
    std::string wifi_tier;          // b43 | broadcom-wl | brcmfmac | brcmfmac-t2
    std::string bluetooth_driver;   // PCIe Bluetooth models need local firmware.
    std::string initramfs_modules;  // Space-separated modules for early keyboard/trackpad
    std::string kernel_params;      // Recommended kernel cmdline additions

    bool needs_acpi_wakeup_fix = false;
    bool needs_mbpfan = false;
    bool needs_tiny_dfr = false;
};

namespace detail {

inline bool parse_apple_model_id(std::string_view raw, MacBookFamily& family,
                                 int& major, int& minor) {
    // Trim leading/trailing whitespace.
    while (!raw.empty() && std::isspace(static_cast<unsigned char>(raw.front()))) {
        raw.remove_prefix(1);
    }
    while (!raw.empty() && std::isspace(static_cast<unsigned char>(raw.back()))) {
        raw.remove_suffix(1);
    }

    std::string_view rest;
    if (raw.starts_with("MacBookPro")) {
        family = MacBookFamily::MacBookPro;
        rest = raw.substr(10);
    } else if (raw.starts_with("MacBookAir")) {
        family = MacBookFamily::MacBookAir;
        rest = raw.substr(10);
    } else if (raw.starts_with("MacBook")) {
        family = MacBookFamily::MacBook;
        rest = raw.substr(7);
    } else {
        return false;
    }

    const std::size_t comma = rest.find(',');
    if (comma == std::string_view::npos || comma == 0 || comma + 1 >= rest.size()) {
        return false;
    }
    const std::string_view maj_s = rest.substr(0, comma);
    const std::string_view min_s = rest.substr(comma + 1);
    for (char c : maj_s) {
        if (!std::isdigit(static_cast<unsigned char>(c))) return false;
    }
    for (char c : min_s) {
        if (!std::isdigit(static_cast<unsigned char>(c))) return false;
    }
    major = std::atoi(std::string(maj_s).c_str());
    minor = std::atoi(std::string(min_s).c_str());
    return major > 0 && minor >= 0;
}

}  // namespace detail

inline MacBookProfile classify_intel_macbook(std::string_view product_name) {
    MacBookProfile p;
    MacBookFamily fam = MacBookFamily::None;
    int maj = 0;
    int min = 0;
    if (!detail::parse_apple_model_id(product_name, fam, maj, min)) {
        return p;
    }

    // Apple Silicon Macs use MacBookPro17,1+ / MacBookAir10,1+ / Mac14,x+.
    if ((fam == MacBookFamily::MacBookPro && maj >= 17) ||
        (fam == MacBookFamily::MacBookAir && maj >= 10) ||
        (fam == MacBookFamily::MacBook && maj >= 11)) {
        return p;
    }

    if ((fam == MacBookFamily::MacBookPro && (maj == 15 || maj == 16) && (min < 1 || min > 4)) ||
        (fam == MacBookFamily::MacBookAir && ((maj == 8 && (min < 1 || min > 2)) ||
                                              (maj == 9 && min != 1)))) {
        return p;
    }

    p.supported_intel_macbook = true;
    p.family = fam;
    p.major = maj;
    p.minor = min;
    p.needs_mbpfan = true;

    if ((fam == MacBookFamily::MacBookPro && (maj == 15 || maj == 16)) ||
        (fam == MacBookFamily::MacBookAir && (maj == 8 || maj == 9))) {
        p.generation = MacBookGeneration::T2_2018_2020;
        p.retina_display = true;
        p.recommended_scale = 2.0;
        p.input_driver = "t2bce_vhci";
        p.audio_driver = "t2bce_audio";
        p.wifi_tier = "brcmfmac-t2";
        if ((maj == 9 && min == 1) || (maj == 15 && min == 4) || (maj == 16 && min == 3)) {
            p.bluetooth_driver = "hci_bcm4377";
        }
        p.initramfs_modules = "t2bce_dma t2bce_core t2bce_vhci hid-apple hid-magicmouse";
        p.kernel_params = "intel_iommu=on iommu=pt pm_async=off brcmfmac.feature_disable=0x82000";
        p.needs_acpi_wakeup_fix = true;
        p.needs_mbpfan = false;
        if (fam == MacBookFamily::MacBookPro) {
            p.has_touch_bar = true;
            p.touch_bar_kind = TouchBarKind::T2_BCE;
            p.needs_tiny_dfr = true;
            p.initramfs_modules += " hid-appletb-bl hid-appletb-kbd";
        }
        return p;
    }

    if (fam == MacBookFamily::MacBookPro) {
        if (maj == 13 || maj == 14) {
            // 2016 (13,x) and 2017 (14,x) MacBook Pro:
            //   13,1 and 14,1 = 13" non-Touch Bar (SPI keyboard/trackpad + CS8409 audio)
            //   13,2 / 13,3 / 14,2 / 14,3 = 13"/15" Touch Bar (T1 iBridge + CS8409 audio)
            p.retina_display = true;
            p.recommended_scale = 2.0;
            p.audio_driver = "snd_hda_cs8409";
            p.wifi_tier = "brcmfmac";
            p.needs_acpi_wakeup_fix = true;
            if (min == 1) {
                p.generation = MacBookGeneration::NonTouchBar_2016_2017;
                p.has_touch_bar = false;
                p.touch_bar_kind = TouchBarKind::None;
                p.input_driver = "applespi";
                p.initramfs_modules = "applespi spi_pxa2xx_platform intel_lpss_pci";
                p.needs_tiny_dfr = false;
            } else {
                p.generation = MacBookGeneration::TouchBarT1_2016_2017;
                p.has_touch_bar = true;
                p.touch_bar_kind = TouchBarKind::T1_iBridge;
                p.input_driver = "bcm5974";
                p.initramfs_modules = "hid_apple bcm5974 apple-ibridge apple-ib-tb";
                p.needs_tiny_dfr = true;
            }
        } else if (maj >= 10 && maj <= 12) {
            // 2012-2015 Retina MacBook Pro
            p.generation = MacBookGeneration::Retina2012_2015;
            p.retina_display = true;
            p.recommended_scale = 2.0;
            p.input_driver = "bcm5974";
            p.audio_driver = "snd_hda_intel";
            p.wifi_tier = (maj == 12) ? "brcmfmac" : "broadcom-wl";
            p.initramfs_modules = "hid_apple bcm5974";
            p.needs_acpi_wakeup_fix = true;
        } else {
            // 2006-2012 Unibody / Pre-Retina MacBook Pro (MacBookPro1,1..9,2)
            p.generation = MacBookGeneration::LegacyUnibody;
            p.retina_display = false;
            p.recommended_scale = 1.0;
            p.input_driver = "bcm5974";
            p.audio_driver = "snd_hda_intel";
            p.wifi_tier = (maj >= 8) ? "broadcom-wl" : "b43";
            p.initramfs_modules = "hid_apple bcm5974";
            p.needs_acpi_wakeup_fix = (maj >= 8);
        }
    } else if (fam == MacBookFamily::MacBookAir) {
        if (maj >= 6 && maj <= 7) {
            // 2013-2017 MacBook Air
            p.generation = MacBookGeneration::Retina2012_2015;
            p.retina_display = false;
            p.recommended_scale = 1.0;
            p.input_driver = "bcm5974";
            p.audio_driver = "snd_hda_intel";
            p.wifi_tier = "broadcom-wl";
            p.initramfs_modules = "hid_apple bcm5974";
            p.needs_acpi_wakeup_fix = true;
        } else {
            // 2008-2012 MacBook Air (MacBookAir1,1..5,2)
            p.generation = MacBookGeneration::LegacyUnibody;
            p.retina_display = false;
            p.recommended_scale = 1.0;
            p.input_driver = "bcm5974";
            p.audio_driver = "snd_hda_intel";
            p.wifi_tier = (maj >= 4) ? "broadcom-wl" : "b43";
            p.initramfs_modules = "hid_apple bcm5974";
            p.needs_acpi_wakeup_fix = false;
        }
    } else if (fam == MacBookFamily::MacBook) {
        if (maj >= 8 && maj <= 10) {
            // 2015-2017 MacBook 12" Retina (SPI keyboard/trackpad)
            p.generation = MacBookGeneration::MacBook12_SPI;
            p.retina_display = true;
            p.recommended_scale = 2.0;
            p.input_driver = "applespi";
            p.audio_driver = "snd_hda_intel";
            p.wifi_tier = "brcmfmac";
            p.initramfs_modules = "applespi spi_pxa2xx_platform intel_lpss_pci";
            p.needs_acpi_wakeup_fix = true;
        } else {
            // 2006-2010 Polycarbonate / Aluminum MacBook
            p.generation = MacBookGeneration::LegacyUnibody;
            p.retina_display = false;
            p.recommended_scale = 1.0;
            p.input_driver = "bcm5974";
            p.audio_driver = "snd_hda_intel";
            p.wifi_tier = "b43";
            p.initramfs_modules = "hid_apple bcm5974";
            p.needs_acpi_wakeup_fix = false;
        }
    }

    return p;
}

}  // namespace finn::hw

#endif  // FINN_SYSTEM_MACBOOK_PROFILE_HPP
