//! Apple Silicon (M1–M6 & A18 Pro MacBook Neo) and Intel MacBook (2008–2020)
//! hardware classifiers ported from `apple_silicon_profile.hpp` and `macbook_profile.hpp`.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub const DEVICE_TREE_COMPATIBLE: &str = "/proc/device-tree/compatible";
pub const DMI_PRODUCT_NAME: &str = "/sys/class/dmi/id/product_name";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AppleSiliconSoC {
    #[default]
    Unknown,
    M1T8103,
    M1ProT6000,
    M1MaxT6001,
    M1UltraT6002,
    M2T8112,
    M2ProT6020,
    M2MaxT6021,
    M2UltraT6022,
    M3T8122,
    M3ProT6030,
    M3MaxT6031,
    M4T8132,
    M4ProT6040,
    M4MaxT6041,
    M3UltraT6032,
    M3MaxT6034,
    M5T8142,
    M5FamilyT6050,
    M6T8152,
    A18ProT8140,
}

impl AppleSiliconSoC {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::M1T8103 => "t8103",
            Self::M1ProT6000 => "t6000",
            Self::M1MaxT6001 => "t6001",
            Self::M1UltraT6002 => "t6002",
            Self::M2T8112 => "t8112",
            Self::M2ProT6020 => "t6020",
            Self::M2MaxT6021 => "t6021",
            Self::M2UltraT6022 => "t6022",
            Self::M3T8122 => "t8122",
            Self::M3ProT6030 => "t6030",
            Self::M3MaxT6031 => "t6031",
            Self::M4T8132 => "t8132",
            Self::M4ProT6040 => "t6040",
            Self::M4MaxT6041 => "t6041",
            Self::M3UltraT6032 => "t6032",
            Self::M3MaxT6034 => "t6034",
            Self::M5T8142 => "t8142",
            Self::M5FamilyT6050 => "t6050",
            Self::M6T8152 => "t8152",
            Self::A18ProT8140 => "t8140",
            Self::Unknown => "unknown",
        }
    }

    fn from_token(tok: &str) -> Self {
        match tok {
            "t8103" => Self::M1T8103,
            "t6000" => Self::M1ProT6000,
            "t6001" => Self::M1MaxT6001,
            "t6002" => Self::M1UltraT6002,
            "t8112" => Self::M2T8112,
            "t6020" => Self::M2ProT6020,
            "t6021" => Self::M2MaxT6021,
            "t6022" => Self::M2UltraT6022,
            "t8122" => Self::M3T8122,
            "t6030" => Self::M3ProT6030,
            "t6031" => Self::M3MaxT6031,
            "t8132" => Self::M4T8132,
            "t6040" => Self::M4ProT6040,
            "t6041" => Self::M4MaxT6041,
            "t6032" => Self::M3UltraT6032,
            "t6034" => Self::M3MaxT6034,
            "t8142" => Self::M5T8142,
            "t6050" => Self::M5FamilyT6050,
            "t8152" => Self::M6T8152,
            "t8140" => Self::A18ProT8140,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AppleSiliconSupportTier {
    #[default]
    Unsupported,
    Experimental,
    Beta,
    Supported,
}

impl AppleSiliconSupportTier {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Supported => "supported",
            Self::Beta => "beta",
            Self::Experimental => "experimental",
            Self::Unsupported => "unsupported",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SubsystemStatus {
    #[default]
    Unsupported,
    Experimental,
    Working,
}

impl SubsystemStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Experimental => "experimental",
            Self::Unsupported => "unsupported",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppleSiliconProfile {
    pub is_apple_silicon: bool,
    pub soc: AppleSiliconSoC,
    pub support_tier: AppleSiliconSupportTier,
    pub board_id: String,
    pub marketing_name: String,
    pub dtb_name: String,
    pub kernel_track: String,
    pub is_laptop: bool,
    pub has_notch: bool,
    pub notch_height_px: i32,
    pub notch_width_px: i32,
    pub recommended_scale: f64,
    pub page_size_kb: i32,
    pub has_fan: bool,
    pub needs_speaker_safety: bool,
    pub needs_apple_firmware: bool,
    pub gpu_status: SubsystemStatus,
    pub audio_status: SubsystemStatus,
    pub wifi_status: SubsystemStatus,
    pub bluetooth_status: SubsystemStatus,
    pub sleep_status: SubsystemStatus,
    pub touch_id_status: SubsystemStatus,
    pub camera_status: SubsystemStatus,
}

impl Default for AppleSiliconProfile {
    fn default() -> Self {
        Self {
            is_apple_silicon: false,
            soc: AppleSiliconSoC::Unknown,
            support_tier: AppleSiliconSupportTier::Unsupported,
            board_id: String::new(),
            marketing_name: String::new(),
            dtb_name: String::new(),
            kernel_track: String::new(),
            is_laptop: false,
            has_notch: false,
            notch_height_px: 0,
            notch_width_px: 0,
            recommended_scale: 2.0,
            page_size_kb: 16,
            has_fan: false,
            needs_speaker_safety: false,
            needs_apple_firmware: true,
            gpu_status: SubsystemStatus::Unsupported,
            audio_status: SubsystemStatus::Unsupported,
            wifi_status: SubsystemStatus::Unsupported,
            bluetooth_status: SubsystemStatus::Unsupported,
            sleep_status: SubsystemStatus::Unsupported,
            touch_id_status: SubsystemStatus::Unsupported,
            camera_status: SubsystemStatus::Unsupported,
        }
    }
}

struct AppleBoard {
    tag: &'static str,
    model: &'static str,
    soc: AppleSiliconSoC,
    name: &'static str,
    laptop: bool,
    notch_height: i32,
    fan: bool,
}

const APPLE_BOARDS: &[AppleBoard] = &[
    AppleBoard { tag: "j313", model: "macbookair10,1", soc: AppleSiliconSoC::M1T8103, name: "MacBook Air (13-inch, M1)", laptop: true, notch_height: 0, fan: false },
    AppleBoard { tag: "j293", model: "macbookpro17,1", soc: AppleSiliconSoC::M1T8103, name: "MacBook Pro (13-inch, M1)", laptop: true, notch_height: 0, fan: true },
    AppleBoard { tag: "j274", model: "macmini9,1", soc: AppleSiliconSoC::M1T8103, name: "Mac mini (M1)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j456", model: "imac21,1", soc: AppleSiliconSoC::M1T8103, name: "iMac (24-inch, M1, 4-port)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j457", model: "imac21,2", soc: AppleSiliconSoC::M1T8103, name: "iMac (24-inch, M1, 2-port)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j314s", model: "macbookpro18,3", soc: AppleSiliconSoC::M1ProT6000, name: "MacBook Pro (14-inch, M1 Pro)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j314c", model: "macbookpro18,4", soc: AppleSiliconSoC::M1MaxT6001, name: "MacBook Pro (14-inch, M1 Max)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j316s", model: "macbookpro18,1", soc: AppleSiliconSoC::M1ProT6000, name: "MacBook Pro (16-inch, M1 Pro)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j316c", model: "macbookpro18,2", soc: AppleSiliconSoC::M1MaxT6001, name: "MacBook Pro (16-inch, M1 Max)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j375c", model: "mac13,1", soc: AppleSiliconSoC::M1MaxT6001, name: "Mac Studio (M1 Max)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j375d", model: "mac13,2", soc: AppleSiliconSoC::M1UltraT6002, name: "Mac Studio (M1 Ultra)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j413", model: "mac14,2", soc: AppleSiliconSoC::M2T8112, name: "MacBook Air (13-inch, M2)", laptop: true, notch_height: 64, fan: false },
    AppleBoard { tag: "j415", model: "mac14,15", soc: AppleSiliconSoC::M2T8112, name: "MacBook Air (15-inch, M2)", laptop: true, notch_height: 64, fan: false },
    AppleBoard { tag: "j493", model: "mac14,7", soc: AppleSiliconSoC::M2T8112, name: "MacBook Pro (13-inch, M2)", laptop: true, notch_height: 0, fan: true },
    AppleBoard { tag: "j473", model: "mac14,3", soc: AppleSiliconSoC::M2T8112, name: "Mac mini (M2)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j474s", model: "mac14,12", soc: AppleSiliconSoC::M2ProT6020, name: "Mac mini (M2 Pro)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j414s", model: "mac14,9", soc: AppleSiliconSoC::M2ProT6020, name: "MacBook Pro (14-inch, M2 Pro)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j414c", model: "mac14,5", soc: AppleSiliconSoC::M2MaxT6021, name: "MacBook Pro (14-inch, M2 Max)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j416s", model: "mac14,10", soc: AppleSiliconSoC::M2ProT6020, name: "MacBook Pro (16-inch, M2 Pro)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j416c", model: "mac14,6", soc: AppleSiliconSoC::M2MaxT6021, name: "MacBook Pro (16-inch, M2 Max)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j475c", model: "mac14,13", soc: AppleSiliconSoC::M2MaxT6021, name: "Mac Studio (M2 Max)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j475d", model: "mac14,14", soc: AppleSiliconSoC::M2UltraT6022, name: "Mac Studio (M2 Ultra)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j180d", model: "mac14,8", soc: AppleSiliconSoC::M2UltraT6022, name: "Mac Pro (M2 Ultra)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j613", model: "mac15,12", soc: AppleSiliconSoC::M3T8122, name: "MacBook Air (13-inch, M3)", laptop: true, notch_height: 64, fan: false },
    AppleBoard { tag: "j615", model: "mac15,13", soc: AppleSiliconSoC::M3T8122, name: "MacBook Air (15-inch, M3)", laptop: true, notch_height: 64, fan: false },
    AppleBoard { tag: "j504", model: "mac15,3", soc: AppleSiliconSoC::M3T8122, name: "MacBook Pro (14-inch, M3)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j514s", model: "mac15,6", soc: AppleSiliconSoC::M3ProT6030, name: "MacBook Pro (14-inch, M3 Pro)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j514c", model: "mac15,8", soc: AppleSiliconSoC::M3MaxT6031, name: "MacBook Pro (14-inch, M3 Max)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j514m", model: "mac15,10", soc: AppleSiliconSoC::M3MaxT6034, name: "MacBook Pro (14-inch, M3 Max, 14 CPU cores)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j516s", model: "mac15,7", soc: AppleSiliconSoC::M3ProT6030, name: "MacBook Pro (16-inch, M3 Pro)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j516c", model: "mac15,9", soc: AppleSiliconSoC::M3MaxT6031, name: "MacBook Pro (16-inch, M3 Max)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j516m", model: "mac15,11", soc: AppleSiliconSoC::M3MaxT6034, name: "MacBook Pro (16-inch, M3 Max, 14 CPU cores)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j433", model: "mac15,4", soc: AppleSiliconSoC::M3T8122, name: "iMac (24-inch, M3)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j434", model: "mac15,5", soc: AppleSiliconSoC::M3T8122, name: "iMac (24-inch, M3)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j575d", model: "mac15,14", soc: AppleSiliconSoC::M3UltraT6032, name: "Mac Studio (M3 Ultra)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j713", model: "mac16,12", soc: AppleSiliconSoC::M4T8132, name: "MacBook Air (13-inch, M4)", laptop: true, notch_height: 64, fan: false },
    AppleBoard { tag: "j715", model: "mac16,13", soc: AppleSiliconSoC::M4T8132, name: "MacBook Air (15-inch, M4)", laptop: true, notch_height: 64, fan: false },
    AppleBoard { tag: "j604", model: "mac16,1", soc: AppleSiliconSoC::M4T8132, name: "MacBook Pro (14-inch, M4)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j614s", model: "mac16,8", soc: AppleSiliconSoC::M4ProT6040, name: "MacBook Pro (14-inch, M4 Pro)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j614c", model: "mac16,6", soc: AppleSiliconSoC::M4MaxT6041, name: "MacBook Pro (14-inch, M4 Max)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j616s", model: "mac16,7", soc: AppleSiliconSoC::M4ProT6040, name: "MacBook Pro (16-inch, M4 Pro)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j616c", model: "mac16,5", soc: AppleSiliconSoC::M4MaxT6041, name: "MacBook Pro (16-inch, M4 Max)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j773g", model: "mac16,10", soc: AppleSiliconSoC::M4T8132, name: "Mac mini (M4)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j773s", model: "mac16,11", soc: AppleSiliconSoC::M4ProT6040, name: "Mac mini (M4 Pro)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j623", model: "mac16,2", soc: AppleSiliconSoC::M4T8132, name: "iMac (24-inch, M4)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j624", model: "mac16,3", soc: AppleSiliconSoC::M4T8132, name: "iMac (24-inch, M4)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j575c", model: "mac16,9", soc: AppleSiliconSoC::M4MaxT6041, name: "Mac Studio (M4 Max)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j714c", model: "mac17,7", soc: AppleSiliconSoC::M5FamilyT6050, name: "MacBook Pro (14-inch, M5 Max)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j714s", model: "mac17,9", soc: AppleSiliconSoC::M5FamilyT6050, name: "MacBook Pro (14-inch, M5 Pro)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j716c", model: "mac17,6", soc: AppleSiliconSoC::M5FamilyT6050, name: "MacBook Pro (16-inch, M5 Max)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j716s", model: "mac17,8", soc: AppleSiliconSoC::M5FamilyT6050, name: "MacBook Pro (16-inch, M5 Pro)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j775c", model: "mac17,14", soc: AppleSiliconSoC::M5FamilyT6050, name: "Mac Studio (M5 Max)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j775d", model: "mac17,15", soc: AppleSiliconSoC::M5FamilyT6050, name: "Mac Studio (M5 Ultra)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j873s", model: "mac17,16", soc: AppleSiliconSoC::M5FamilyT6050, name: "Mac mini (M5 Pro)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "k114c", model: "mac17,11", soc: AppleSiliconSoC::M5FamilyT6050, name: "MacBook Pro (14-inch PROLED XDR, M5 Max)", laptop: true, notch_height: 0, fan: true },
    AppleBoard { tag: "k114s", model: "mac17,13", soc: AppleSiliconSoC::M5FamilyT6050, name: "MacBook Pro (14-inch PROLED XDR, M5 Pro)", laptop: true, notch_height: 0, fan: true },
    AppleBoard { tag: "k116c", model: "mac17,10", soc: AppleSiliconSoC::M5FamilyT6050, name: "MacBook Pro (16-inch PROLED XDR, M5 Max)", laptop: true, notch_height: 0, fan: true },
    AppleBoard { tag: "k116s", model: "mac17,12", soc: AppleSiliconSoC::M5FamilyT6050, name: "MacBook Pro (16-inch PROLED XDR, M5 Pro)", laptop: true, notch_height: 0, fan: true },
    AppleBoard { tag: "j704", model: "mac17,2", soc: AppleSiliconSoC::M5T8142, name: "MacBook Pro (14-inch, M5)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j813", model: "mac17,3", soc: AppleSiliconSoC::M5T8142, name: "MacBook Air (13-inch, M5)", laptop: true, notch_height: 64, fan: false },
    AppleBoard { tag: "j815", model: "mac16,4", soc: AppleSiliconSoC::M5T8142, name: "MacBook Air (15-inch, M5)", laptop: true, notch_height: 64, fan: false },
    AppleBoard { tag: "j804", model: "mac18,1", soc: AppleSiliconSoC::M6T8152, name: "MacBook Pro (14-inch, M6)", laptop: true, notch_height: 74, fan: true },
    AppleBoard { tag: "j833ct", model: "", soc: AppleSiliconSoC::M6T8152, name: "iMac (24-inch, M6)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j873g", model: "mac18,5", soc: AppleSiliconSoC::M6T8152, name: "Mac mini (M6)", laptop: false, notch_height: 0, fan: true },
    AppleBoard { tag: "j700", model: "mac17,5", soc: AppleSiliconSoC::A18ProT8140, name: "MacBook Neo", laptop: true, notch_height: 0, fan: false },
];

fn apply_tier_subsystems(p: &mut AppleSiliconProfile) {
    // A board match alone never establishes working biometrics.
    p.touch_id_status = SubsystemStatus::Unsupported;
    match p.soc {
        AppleSiliconSoC::M1T8103
        | AppleSiliconSoC::M1ProT6000
        | AppleSiliconSoC::M1MaxT6001
        | AppleSiliconSoC::M1UltraT6002
        | AppleSiliconSoC::M2T8112
        | AppleSiliconSoC::M2ProT6020
        | AppleSiliconSoC::M2MaxT6021
        | AppleSiliconSoC::M2UltraT6022 => {
            p.support_tier = AppleSiliconSupportTier::Supported;
            p.kernel_track = "asahi-stable".into();
            p.gpu_status = SubsystemStatus::Working;
            p.audio_status = SubsystemStatus::Working;
            p.wifi_status = SubsystemStatus::Working;
            p.bluetooth_status = SubsystemStatus::Working;
            p.sleep_status = SubsystemStatus::Working;
            p.camera_status = SubsystemStatus::Working;
        }
        AppleSiliconSoC::A18ProT8140 => {
            p.support_tier = AppleSiliconSupportTier::Supported;
            p.kernel_track = "aurora-stable".into();
            p.gpu_status = SubsystemStatus::Working;
            p.audio_status = SubsystemStatus::Working;
            p.wifi_status = SubsystemStatus::Working;
            p.bluetooth_status = SubsystemStatus::Working;
            p.sleep_status = SubsystemStatus::Working;
            p.camera_status = SubsystemStatus::Experimental;
        }
        AppleSiliconSoC::M3UltraT6032
        | AppleSiliconSoC::M3MaxT6034
        | AppleSiliconSoC::M3T8122
        | AppleSiliconSoC::M3ProT6030
        | AppleSiliconSoC::M3MaxT6031 => {
            p.support_tier = AppleSiliconSupportTier::Beta;
            p.kernel_track = "aurora-stable".into();
            p.gpu_status = SubsystemStatus::Experimental;
            p.audio_status = SubsystemStatus::Working;
            p.wifi_status = SubsystemStatus::Working;
            p.bluetooth_status = SubsystemStatus::Working;
            p.sleep_status = SubsystemStatus::Experimental;
            p.camera_status = SubsystemStatus::Experimental;
        }
        AppleSiliconSoC::M4T8132
        | AppleSiliconSoC::M4ProT6040
        | AppleSiliconSoC::M4MaxT6041
        | AppleSiliconSoC::M5T8142
        | AppleSiliconSoC::M5FamilyT6050
        | AppleSiliconSoC::M6T8152 => {
            p.support_tier = AppleSiliconSupportTier::Experimental;
            p.kernel_track = "aurora-edge".into();
            p.gpu_status = SubsystemStatus::Experimental;
            p.audio_status = SubsystemStatus::Experimental;
            p.wifi_status = SubsystemStatus::Experimental;
            p.bluetooth_status = SubsystemStatus::Experimental;
            p.sleep_status = SubsystemStatus::Experimental;
            p.camera_status = SubsystemStatus::Unsupported;
        }
        AppleSiliconSoC::Unknown => {}
    }
    if p.is_laptop && p.kernel_track.starts_with("aurora-") {
        p.touch_id_status = SubsystemStatus::Experimental;
    }
}

fn normalize_board_token(raw: &str) -> String {
    let mut s = raw.trim_matches(|c: char| c == '\0' || c.is_ascii_whitespace()).to_ascii_lowercase();
    if let Some(rest) = s.strip_prefix("apple,") {
        s = rest.to_owned();
    }
    if s.len() >= 4 && s.ends_with("ap") {
        s.truncate(s.len() - 2);
    }
    s
}

fn populate_known_board(mut board: &str, p: &mut AppleSiliconProfile) -> bool {
    const ALIASES: &[&str] = &[
        "j314s", "j316s", "j414s", "j416s", "j514s", "j516s", "j614s", "j616s", "j773g",
    ];
    if board.len() == 4 {
        if let Some(tag) = ALIASES.iter().find(|a| a.starts_with(board)) {
            board = tag;
        }
    }
    let Some(entry) = APPLE_BOARDS.iter().find(|b| b.tag == board) else {
        return false;
    };
    p.is_apple_silicon = true;
    p.soc = entry.soc;
    p.board_id = entry.tag.into();
    p.marketing_name = entry.name.into();
    p.dtb_name = format!("{}-{}.dtb", p.soc.as_str(), p.board_id);
    p.is_laptop = entry.laptop;
    p.has_notch = entry.notch_height > 0;
    p.notch_height_px = entry.notch_height;
    p.notch_width_px = if p.has_notch { 400 } else { 0 };
    p.has_fan = entry.fan;
    p.needs_speaker_safety = entry.laptop;
    apply_tier_subsystems(p);
    true
}

pub fn classify_apple_silicon_board(board_or_target: &str) -> AppleSiliconProfile {
    let mut p = AppleSiliconProfile::default();
    let lower = board_or_target
        .trim_matches(|c: char| c == '\0' || c.is_ascii_whitespace())
        .to_ascii_lowercase();
    if lower.is_empty() {
        return p;
    }
    if let Some(entry) = APPLE_BOARDS
        .iter()
        .find(|e| !e.model.is_empty() && e.model == lower)
    {
        populate_known_board(entry.tag, &mut p);
        return p;
    }
    if let Some((vendor, _)) = lower.split_once(',') {
        if vendor != "apple" {
            return p;
        }
    }
    let norm = normalize_board_token(&lower);
    populate_known_board(&norm, &mut p);
    p
}

pub fn classify_apple_silicon_compatible(compatible_blob: &str) -> AppleSiliconProfile {
    let mut p = AppleSiliconProfile::default();
    if compatible_blob.is_empty() {
        return p;
    }
    let mut tokens = Vec::new();
    for chunk in compatible_blob.split(|c: char| c == '\0' || c == ';' || c.is_ascii_whitespace()) {
        let lower = chunk.trim().to_ascii_lowercase();
        if lower.is_empty() {
            continue;
        }
        let comma_count = lower.bytes().filter(|&b| b == b',').count();
        if comma_count <= 1 {
            if let Some((lhs, rhs)) = lower.split_once(',') {
                if lhs != "apple"
                    && !APPLE_BOARDS.iter().any(|e| !e.model.is_empty() && e.model == lower)
                    && AppleSiliconSoC::from_token(rhs) != AppleSiliconSoC::Unknown
                    && lhs.starts_with('j')
                {
                    tokens.push(lhs.to_owned());
                    tokens.push(rhs.to_owned());
                    continue;
                }
            }
            tokens.push(lower);
        } else {
            let parts: Vec<&str> = lower.split(',').collect();
            let mut k = 0;
            while k < parts.len() {
                if parts[k] == "apple" && k + 1 < parts.len() {
                    tokens.push(format!("apple,{}", parts[k + 1]));
                    k += 2;
                } else {
                    if !parts[k].is_empty() {
                        tokens.push(parts[k].to_owned());
                    }
                    k += 1;
                }
            }
        }
    }

    let mut detected_soc = AppleSiliconSoC::Unknown;
    let mut found_board = false;
    for tok in &tokens {
        if !found_board {
            let cand = classify_apple_silicon_board(tok);
            if cand.is_apple_silicon {
                p = cand;
                found_board = true;
            }
        }
        let soc_str = if let Some(rest) = tok.strip_prefix("apple,") {
            rest
        } else if tok.contains(',') {
            continue;
        } else {
            tok.as_str()
        };
        let soc = AppleSiliconSoC::from_token(soc_str);
        if soc != AppleSiliconSoC::Unknown && detected_soc == AppleSiliconSoC::Unknown {
            detected_soc = soc;
        }
    }

    if found_board {
        if detected_soc != AppleSiliconSoC::Unknown && detected_soc != p.soc {
            for tok in &tokens {
                let base = normalize_board_token(tok);
                if base.len() != 4 || !p.board_id.starts_with(&base) {
                    continue;
                }
                for suffix in ['s', 'c', 'm'] {
                    let refined = classify_apple_silicon_board(&format!("{base}{suffix}"));
                    if refined.soc == detected_soc {
                        return refined;
                    }
                }
            }
            return AppleSiliconProfile::default();
        }
        return p;
    }

    if detected_soc != AppleSiliconSoC::Unknown {
        p.is_apple_silicon = true;
        p.soc = detected_soc;
        p.marketing_name = format!("Apple Silicon ({})", detected_soc.as_str());
        apply_tier_subsystems(&mut p);
        if p.support_tier == AppleSiliconSupportTier::Supported {
            p.support_tier = AppleSiliconSupportTier::Experimental;
        }
    }
    p
}

pub fn detect_apple_silicon_host() -> AppleSiliconProfile {
    match fs::read(DEVICE_TREE_COMPATIBLE) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            classify_apple_silicon_compatible(&text)
        }
        Err(_) => AppleSiliconProfile::default(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MacBookFamily {
    #[default]
    None,
    MacBook,
    MacBookAir,
    MacBookPro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum MacBookGeneration {
    #[default]
    Unsupported,
    LegacyUnibody,
    Retina2012_2015,
    MacBook12Spi,
    NonTouchBar2016_2017,
    TouchBarT12016_2017,
    T22018_2020,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TouchBarKind {
    #[default]
    None,
    T1IBridge,
    T2Bce,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MacBookProfile {
    pub supported_intel_macbook: bool,
    pub family: MacBookFamily,
    pub generation: MacBookGeneration,
    pub major: i32,
    pub minor: i32,
    pub has_touch_bar: bool,
    pub touch_bar_kind: TouchBarKind,
    pub retina_display: bool,
    pub recommended_scale: f64,
    pub input_driver: String,
    pub audio_driver: String,
    pub wifi_tier: String,
    pub bluetooth_driver: String,
    pub initramfs_modules: String,
    pub kernel_params: String,
    pub needs_acpi_wakeup_fix: bool,
    pub needs_mbpfan: bool,
    pub needs_tiny_dfr: bool,
}

impl Default for MacBookProfile {
    fn default() -> Self {
        Self {
            supported_intel_macbook: false,
            family: MacBookFamily::None,
            generation: MacBookGeneration::Unsupported,
            major: 0,
            minor: 0,
            has_touch_bar: false,
            touch_bar_kind: TouchBarKind::None,
            retina_display: false,
            recommended_scale: 1.0,
            input_driver: String::new(),
            audio_driver: String::new(),
            wifi_tier: String::new(),
            bluetooth_driver: String::new(),
            initramfs_modules: String::new(),
            kernel_params: String::new(),
            needs_acpi_wakeup_fix: false,
            needs_mbpfan: false,
            needs_tiny_dfr: false,
        }
    }
}

fn parse_apple_model_id(raw: &str) -> Option<(MacBookFamily, i32, i32)> {
    let s = raw.trim();
    let (fam, rest) = if let Some(r) = s.strip_prefix("MacBookPro") {
        (MacBookFamily::MacBookPro, r)
    } else if let Some(r) = s.strip_prefix("MacBookAir") {
        (MacBookFamily::MacBookAir, r)
    } else if let Some(r) = s.strip_prefix("MacBook") {
        (MacBookFamily::MacBook, r)
    } else {
        return None;
    };
    let (maj_s, min_s) = rest.split_once(',')?;
    if maj_s.is_empty()
        || min_s.is_empty()
        || !maj_s.bytes().all(|b| b.is_ascii_digit())
        || !min_s.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let maj = maj_s.parse::<i32>().ok()?;
    let min = min_s.parse::<i32>().ok()?;
    (maj > 0 && min >= 0).then_some((fam, maj, min))
}

pub fn classify_intel_macbook(product_name: &str) -> MacBookProfile {
    let mut p = MacBookProfile::default();
    let Some((fam, maj, min)) = parse_apple_model_id(product_name) else {
        return p;
    };

    if (fam == MacBookFamily::MacBookPro && maj >= 17)
        || (fam == MacBookFamily::MacBookAir && maj >= 10)
        || (fam == MacBookFamily::MacBook && maj >= 11)
    {
        return p;
    }
    if (fam == MacBookFamily::MacBookPro && (maj == 15 || maj == 16) && !(1..=4).contains(&min))
        || (fam == MacBookFamily::MacBookAir
            && ((maj == 8 && !(1..=2).contains(&min)) || (maj == 9 && min != 1)))
    {
        return p;
    }

    p.supported_intel_macbook = true;
    p.family = fam;
    p.major = maj;
    p.minor = min;
    p.needs_mbpfan = true;

    if (fam == MacBookFamily::MacBookPro && (maj == 15 || maj == 16))
        || (fam == MacBookFamily::MacBookAir && (maj == 8 || maj == 9))
    {
        p.generation = MacBookGeneration::T22018_2020;
        p.retina_display = true;
        p.recommended_scale = 2.0;
        p.input_driver = "t2bce_vhci".into();
        p.audio_driver = "t2bce_audio".into();
        p.wifi_tier = "brcmfmac-t2".into();
        if (maj == 9 && min == 1) || (maj == 15 && min == 4) || (maj == 16 && min == 3) {
            p.bluetooth_driver = "hci_bcm4377".into();
        }
        p.initramfs_modules = "t2bce_dma t2bce_core t2bce_vhci hid-apple hid-magicmouse".into();
        p.kernel_params = "intel_iommu=on iommu=pt pm_async=off brcmfmac.feature_disable=0x82000".into();
        p.needs_acpi_wakeup_fix = true;
        p.needs_mbpfan = false;
        if fam == MacBookFamily::MacBookPro {
            p.has_touch_bar = true;
            p.touch_bar_kind = TouchBarKind::T2Bce;
            p.needs_tiny_dfr = true;
            p.initramfs_modules.push_str(" hid-appletb-bl hid-appletb-kbd");
        }
        return p;
    }

    match fam {
        MacBookFamily::MacBookPro if maj == 13 || maj == 14 => {
            p.retina_display = true;
            p.recommended_scale = 2.0;
            p.audio_driver = "snd_hda_cs8409".into();
            p.wifi_tier = "brcmfmac".into();
            p.needs_acpi_wakeup_fix = true;
            if min == 1 {
                p.generation = MacBookGeneration::NonTouchBar2016_2017;
                p.input_driver = "applespi".into();
                p.initramfs_modules = "applespi spi_pxa2xx_platform intel_lpss_pci".into();
            } else {
                p.generation = MacBookGeneration::TouchBarT12016_2017;
                p.has_touch_bar = true;
                p.touch_bar_kind = TouchBarKind::T1IBridge;
                p.input_driver = "bcm5974".into();
                p.initramfs_modules = "hid_apple bcm5974 apple-ibridge apple-ib-tb".into();
                p.needs_tiny_dfr = true;
            }
        }
        MacBookFamily::MacBookPro if (10..=12).contains(&maj) => {
            p.generation = MacBookGeneration::Retina2012_2015;
            p.retina_display = true;
            p.recommended_scale = 2.0;
            p.input_driver = "bcm5974".into();
            p.audio_driver = "snd_hda_intel".into();
            p.wifi_tier = if maj == 12 { "brcmfmac" } else { "broadcom-wl" }.into();
            p.initramfs_modules = "hid_apple bcm5974".into();
            p.needs_acpi_wakeup_fix = true;
        }
        MacBookFamily::MacBookPro => {
            p.generation = MacBookGeneration::LegacyUnibody;
            p.input_driver = "bcm5974".into();
            p.audio_driver = "snd_hda_intel".into();
            p.wifi_tier = if maj >= 8 { "broadcom-wl" } else { "b43" }.into();
            p.initramfs_modules = "hid_apple bcm5974".into();
            p.needs_acpi_wakeup_fix = maj >= 8;
        }
        MacBookFamily::MacBookAir if (6..=7).contains(&maj) => {
            p.generation = MacBookGeneration::Retina2012_2015;
            p.input_driver = "bcm5974".into();
            p.audio_driver = "snd_hda_intel".into();
            p.wifi_tier = "broadcom-wl".into();
            p.initramfs_modules = "hid_apple bcm5974".into();
            p.needs_acpi_wakeup_fix = true;
        }
        MacBookFamily::MacBookAir => {
            p.generation = MacBookGeneration::LegacyUnibody;
            p.input_driver = "bcm5974".into();
            p.audio_driver = "snd_hda_intel".into();
            p.wifi_tier = if maj >= 4 { "broadcom-wl" } else { "b43" }.into();
            p.initramfs_modules = "hid_apple bcm5974".into();
        }
        MacBookFamily::MacBook if (8..=10).contains(&maj) => {
            p.generation = MacBookGeneration::MacBook12Spi;
            p.retina_display = true;
            p.recommended_scale = 2.0;
            p.input_driver = "applespi".into();
            p.audio_driver = "snd_hda_intel".into();
            p.wifi_tier = "brcmfmac".into();
            p.initramfs_modules = "applespi spi_pxa2xx_platform intel_lpss_pci".into();
            p.needs_acpi_wakeup_fix = true;
        }
        MacBookFamily::MacBook => {
            p.generation = MacBookGeneration::LegacyUnibody;
            p.input_driver = "bcm5974".into();
            p.audio_driver = "snd_hda_intel".into();
            p.wifi_tier = "b43".into();
            p.initramfs_modules = "hid_apple bcm5974".into();
        }
        MacBookFamily::None => {}
    }
    p
}

pub fn detect_intel_macbook_host() -> MacBookProfile {
    match fs::read_to_string(Path::new(DMI_PRODUCT_NAME)) {
        Ok(name) => classify_intel_macbook(&name),
        Err(_) => MacBookProfile::default(),
    }
}
