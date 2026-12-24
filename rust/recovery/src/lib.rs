//! Pure-Rust recovery, disk/partition prober, SHA-512 image verifier,
//! dual-boot planner, and Disk Utility command planner.
//!
//! Zero Qt, zero `unsafe`, and zero fabricated hardware capabilities.
//! Personal configuration (user account, language, Wi-Fi, hostname) is
//! strictly excluded from installation plans and deferred to first-boot OOBE.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha512};
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

pub const MIB: u64 = 1024 * 1024;
pub const GIB: u64 = 1024 * MIB;
pub const GB_DECIMAL: u64 = 1_000_000_000;
pub const ESP_SPACIOUS_MIN_BYTES: u64 = 300 * MIB;
pub const LOW_STORAGE_THRESHOLD_BYTES: u64 = 64 * GIB;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OsKind {
    #[default]
    None,
    FinnOS,
    Windows,
    MacOS,
    Linux,
}

impl OsKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::FinnOS => "finnos",
            Self::Windows => "windows",
            Self::MacOS => "macos",
            Self::Linux => "linux",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::FinnOS => "FinnOS",
            Self::Windows => "Windows",
            Self::MacOS => "macOS",
            Self::Linux => "Linux",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FirmwareMode {
    #[default]
    Uefi,
    LegacyBios,
}

impl FirmwareMode {
    pub fn id(self) -> &'static str {
        match self {
            Self::Uefi => "uefi",
            Self::LegacyBios => "bios",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Uefi => "UEFI",
            Self::LegacyBios => "Legacy BIOS",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PartitionTableKind {
    #[default]
    None,
    Gpt,
    Mbr,
}

impl PartitionTableKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Gpt => "gpt",
            Self::Mbr => "mbr",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Gpt => "GPT",
            Self::Mbr => "MBR",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum EspAction {
    #[default]
    None,
    UseExistingAtBoot,
    UseExistingAtBootEfi,
    FormatExistingEsp,
    CreateNewEspFromFreeSpace,
    SplitTargetForEsp,
    CreateNewTableWithEsp,
}

impl EspAction {
    pub fn id(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::UseExistingAtBoot => "use_existing_boot",
            Self::UseExistingAtBootEfi => "use_existing_boot_efi",
            Self::FormatExistingEsp => "format_existing_esp",
            Self::CreateNewEspFromFreeSpace => "create_new_esp_free_space",
            Self::SplitTargetForEsp => "split_target_for_esp",
            Self::CreateNewTableWithEsp => "create_new_table_with_esp",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BootloaderStrategy {
    #[default]
    SystemdBoot,
    GrubUefi,
    GrubBios,
    HybridUefiAndBios,
}

impl BootloaderStrategy {
    pub fn id(self) -> &'static str {
        match self {
            Self::SystemdBoot => "systemd-boot",
            Self::GrubUefi => "grub-uefi",
            Self::GrubBios => "grub-bios",
            Self::HybridUefiAndBios => "hybrid-uefi-bios",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OfflineImageKind {
    #[default]
    None,
    LiveSquashfsRoot,
    SquashfsFile,
    RecoveryPartitionSquashfs,
    RootfsTarball,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OfflineImageInfo {
    pub found: bool,
    pub kind: OfflineImageKind,
    pub source_path: String,
    pub kernel_path: String,
    pub checksum_path: String,
    pub label: String,
    pub size_bytes: u64,
    pub integrity_checked: bool,
    pub integrity_ok: bool,
    pub integrity_detail: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreeRegion {
    pub start_bytes: u64,
    pub end_bytes: u64,
    pub size_bytes: u64,
    pub inside_extended: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PartitionInfo {
    pub name: String,
    pub path: String,
    pub parent_disk: String,
    pub part_number: i32,
    pub start_bytes: u64,
    pub size_bytes: u64,
    pub fs_avail_bytes: u64,
    pub fstype: String,
    pub label: String,
    pub partlabel: String,
    pub uuid: String,
    pub partuuid: String,
    pub parttype: String,
    pub mountpoint: String,
    #[serde(default)]
    pub read_only: bool,
    pub is_esp: bool,
    pub is_bios_boot: bool,
    pub is_extended: bool,
    pub is_logical: bool,
    pub is_recovery_part: bool,
    #[serde(default)]
    pub is_ab_partition: bool,
    pub can_shrink: bool,
    pub shrink_reason: String,
    pub min_size_bytes: u64,
    pub os_kind: OsKind,
    pub os_name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiskInfo {
    pub name: String,
    pub path: String,
    pub model: String,
    pub transport: String,
    pub rotational: bool,
    pub rotational_known: bool,
    pub size_bytes: u64,
    pub table_kind: PartitionTableKind,
    pub removable: bool,
    pub read_only: bool,
    pub is_live_medium: bool,
    #[serde(default)]
    pub mountpoint: String,
    pub esp_partition_path: String,
    pub esp_size_bytes: u64,
    pub esp_free_bytes: u64,
    pub esp_formatted: bool,
    pub has_bios_boot: bool,
    pub primary_part_count: i32,
    pub has_extended_part: bool,
    pub extended_part_number: i32,
    pub partitions: Vec<PartitionInfo>,
    pub free_regions: Vec<FreeRegion>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedOs {
    pub kind: OsKind,
    pub name: String,
    pub detail: String,
    pub disk_path: String,
    pub partition_path: String,
    pub esp_path: String,
    pub efi_loader_path: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HostEnvironment {
    pub firmware: FirmwareMode,
    pub image: OfflineImageInfo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum InstallMode {
    #[default]
    CleanErase,
    CleanEraseAB,
    DualBootFreeSpace,
    DualBootResize,
    TargetPartition,
    ReinstallPreserveData,
    RepairBootloader,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallRequest {
    pub mode: InstallMode,
    pub preferred_table: PartitionTableKind,
    pub target_disk: String,
    pub target_partition: String,
    pub esp_partition: String,
    pub resize_partition: String,
    pub resize_new_size_mb: u64,
    pub free_start_mb: u64,
    pub free_size_mb: u64,
    pub create_recovery_partition: bool,
    pub offline_only: bool,
    pub confirmed: bool,
}

impl Default for InstallRequest {
    fn default() -> Self {
        Self {
            mode: InstallMode::CleanErase,
            preferred_table: PartitionTableKind::Gpt,
            target_disk: String::new(),
            target_partition: String::new(),
            esp_partition: String::new(),
            resize_partition: String::new(),
            resize_new_size_mb: 0,
            free_start_mb: 0,
            free_size_mb: 0,
            create_recovery_partition: false,
            offline_only: true,
            confirmed: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InstallPlan {
    pub valid: bool,
    pub error: String,
    pub mode: InstallMode,
    pub firmware: FirmwareMode,
    pub target_table: PartitionTableKind,
    pub esp_action: EspAction,
    pub bootloader: BootloaderStrategy,
    pub need_bios_boot: bool,
    pub create_recovery_partition: bool,
    pub summary: String,
    pub auto_fixes: Vec<String>,
    pub warnings: Vec<String>,
    pub steps: Vec<String>,
    pub finn_install_args: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiskOpKind {
    FirstAidCheck,
    FirstAidRepair,
    FormatExt4,
    FormatFat32,
    FormatBtrfs,
    Mount,
    Unmount,
    Resize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiskOpPlan {
    pub valid: bool,
    pub error: String,
    pub program: String,
    pub args: Vec<String>,
    pub summary: String,
}

pub fn detect_firmware_mode(sys_efi_path: &Path) -> FirmwareMode {
    if sys_efi_path.exists() {
        FirmwareMode::Uefi
    } else {
        FirmwareMode::LegacyBios
    }
}

/// eMMC, SD, and non-rotational USB under 64 GiB. USB hard disks stay standard.
pub fn is_low_storage_tier(disk: &DiskInfo) -> bool {
    if disk.size_bytes == 0 || disk.size_bytes >= LOW_STORAGE_THRESHOLD_BYTES {
        return false;
    }
    let tran = disk.transport.to_ascii_lowercase();
    if tran == "mmc" || tran == "sd" {
        return true;
    }
    if tran == "usb" {
        return disk.rotational_known && !disk.rotational;
    }
    false
}

/// 8 GB (decimal) on a lower-tier drive, 12 GiB otherwise.
pub fn minimum_install_bytes(disk: &DiskInfo) -> u64 {
    if is_low_storage_tier(disk) {
        8 * GB_DECIMAL
    } else {
        12 * GIB
    }
}

/// 256 MiB EFI on a lower-tier drive, 512 MiB otherwise.
pub fn install_esp_bytes(disk: &DiskInfo) -> u64 {
    if is_low_storage_tier(disk) {
        256 * MIB
    } else {
        512 * MIB
    }
}

fn to_hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

pub fn sha512_hex(data: &[u8]) -> String {
    let mut hasher = Sha512::new();
    hasher.update(data);
    to_hex_lower(&hasher.finalize())
}

pub fn sha512_file_hex(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha512::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(to_hex_lower(&hasher.finalize()))
}

fn parse_expected_sha512(text: &str) -> Option<String> {
    let first_tok = text.split_whitespace().next()?;
    if first_tok.len() == 128 && first_tok.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(first_tok.to_ascii_lowercase())
    } else {
        None
    }
}

/// Verify an offline OS image honestly: missing source, unreadable sidecar,
/// malformed checksum, or digest mismatch all fail explicitly.
pub fn verify_offline_image(image: &mut OfflineImageInfo) -> bool {
    image.integrity_checked = true;
    image.integrity_ok = false;

    if !image.found || image.source_path.is_empty() {
        image.integrity_detail = "No offline image discovered".into();
        return false;
    }

    let src = Path::new(&image.source_path);
    if !src.exists() {
        image.integrity_detail = format!("Missing image path: {}", image.source_path);
        return false;
    }

    if image.kind == OfflineImageKind::LiveSquashfsRoot {
        image.integrity_ok = src.is_dir();
        image.integrity_detail = if image.integrity_ok {
            "Live root directory present".into()
        } else {
            "Live root path is not a directory".into()
        };
        return image.integrity_ok;
    }

    if !src.is_file() {
        image.integrity_detail = format!("Image is not a regular file: {}", image.source_path);
        return false;
    }

    match std::fs::metadata(src) {
        Ok(m) => {
            image.size_bytes = m.len();
            if m.len() == 0 {
                image.integrity_detail = "Image file is empty".into();
                return false;
            }
        }
        Err(e) => {
            image.integrity_detail = format!("Cannot stat image: {e}");
            return false;
        }
    }

    if image.checksum_path.is_empty() {
        image.integrity_detail = "No SHA-512 sidecar file present (size verified only)".into();
        image.integrity_ok = true;
        return true;
    }

    let sidecar_text = match std::fs::read_to_string(&image.checksum_path) {
        Ok(t) => t,
        Err(e) => {
            image.integrity_detail = format!("Cannot read SHA-512 sidecar: {e}");
            return false;
        }
    };
    let Some(expected) = parse_expected_sha512(&sidecar_text) else {
        image.integrity_detail = "Malformed SHA-512 sidecar (expected 128 hex chars)".into();
        return false;
    };

    let actual = match sha512_file_hex(src) {
        Ok(h) => h,
        Err(e) => {
            image.integrity_detail = format!("Failed hashing image: {e}");
            return false;
        }
    };

    if actual == expected {
        image.integrity_ok = true;
        image.integrity_detail = format!("SHA-512 verified ({}…)", &actual[..16]);
        true
    } else {
        image.integrity_detail = format!(
            "SHA-512 mismatch: expected {}…, got {}…",
            &expected[..16],
            &actual[..16]
        );
        false
    }
}

fn json_str(v: &Value, key: &str) -> String {
    v.get(key)
        .and_then(|x| x.as_str())
        .unwrap_or_default()
        .to_owned()
}

fn json_u64(v: &Value, key: &str) -> u64 {
    match v.get(key) {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse::<u64>().unwrap_or(0),
        _ => 0,
    }
}

fn json_bool(v: &Value, key: &str) -> Option<bool> {
    match v.get(key) {
        Some(Value::Bool(b)) => Some(*b),
        Some(Value::Number(n)) => n.as_u64().map(|x| x != 0),
        Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" => Some(true),
            "0" | "false" | "no" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn parse_table_kind(pttype: &str) -> PartitionTableKind {
    match pttype.trim().to_ascii_lowercase().as_str() {
        "gpt" => PartitionTableKind::Gpt,
        "dos" | "mbr" => PartitionTableKind::Mbr,
        _ => PartitionTableKind::None,
    }
}

fn parse_part_number(name: &str) -> i32 {
    let digits_rev: String = name.chars().rev().take_while(|c| c.is_ascii_digit()).collect();
    if digits_rev.is_empty() {
        return 0;
    }
    let digits: String = digits_rev.chars().rev().collect();
    digits.parse::<i32>().unwrap_or(0)
}

fn is_esp_parttype(parttype: &str) -> bool {
    matches!(
        parttype.to_ascii_lowercase().as_str(),
        "c12a7328-f81f-11d2-ba4b-00a0c93ec93b" | "0xef" | "ef"
    )
}

fn is_bios_boot_parttype(parttype: &str) -> bool {
    parttype.eq_ignore_ascii_case("21686148-6449-6e6f-744e-656564454649")
}

fn is_fat_esp_fs(fstype: &str) -> bool {
    matches!(
        fstype.trim().to_ascii_lowercase().as_str(),
        "vfat" | "fat32" | "fat16"
    )
}

fn is_linux_root_fs(fstype: &str) -> bool {
    matches!(fstype.trim().to_ascii_lowercase().as_str(), "ext4" | "btrfs")
}

fn is_ab_volume_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "finnos_a" | "finnos_b" | "finnos_data"
    )
}

pub fn is_ab_partition(part: &PartitionInfo) -> bool {
    part.is_ab_partition
        || is_ab_volume_name(&part.label)
        || is_ab_volume_name(&part.partlabel)
}

fn is_system_mount(m: &str) -> bool {
    matches!(
        m,
        "/" | "/boot" | "/boot/efi" | "/run/finn/recovery" | "/run/archiso"
    ) || m.starts_with("/run/archiso/")
}

fn direct_mountpoint(v: &Value) -> String {
    let mp = json_str(v, "mountpoint");
    if !mp.is_empty() {
        return mp;
    }
    if let Some(arr) = v.get("mountpoints").and_then(|x| x.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                if !s.is_empty() {
                    return s.to_owned();
                }
            }
        }
    }
    String::new()
}

fn recursive_mountpoint(v: &Value) -> String {
    let mp = direct_mountpoint(v);
    if !mp.is_empty() {
        return mp;
    }
    if let Some(children) = v.get("children").and_then(|x| x.as_array()) {
        for child in children {
            let nested = recursive_mountpoint(child);
            if !nested.is_empty() {
                return nested;
            }
        }
    }
    String::new()
}

fn recursive_read_only(v: &Value) -> bool {
    if json_bool(v, "ro").unwrap_or(false) {
        return true;
    }
    if let Some(children) = v.get("children").and_then(|x| x.as_array()) {
        for child in children {
            if recursive_read_only(child) {
                return true;
            }
        }
    }
    false
}

fn node_backs_running_system(v: &Value, live_backing_disk: &str) -> bool {
    if !live_backing_disk.is_empty() {
        let name = json_str(v, "name");
        let path = json_str(v, "path");
        if (!name.is_empty() && (name == live_backing_disk || format!("/dev/{name}") == live_backing_disk))
            || (!path.is_empty() && path == live_backing_disk)
        {
            return true;
        }
    }
    if is_system_mount(&json_str(v, "mountpoint")) {
        return true;
    }
    if let Some(arr) = v.get("mountpoints").and_then(|x| x.as_array()) {
        if arr
            .iter()
            .filter_map(|x| x.as_str())
            .any(is_system_mount)
        {
            return true;
        }
    }
    if let Some(children) = v.get("children").and_then(|x| x.as_array()) {
        if children
            .iter()
            .any(|c| node_backs_running_system(c, live_backing_disk))
        {
            return true;
        }
    }
    false
}

fn classify_partition_os(p: &PartitionInfo) -> (OsKind, String) {
    let lbl = p.label.to_ascii_lowercase();
    let plbl = p.partlabel.to_ascii_lowercase();
    let fs = p.fstype.to_ascii_lowercase();
    if lbl.contains("finnos") || plbl.contains("finnos") {
        return (OsKind::FinnOS, "FinnOS".into());
    }
    if fs == "apfs" || fs == "hfsplus" || plbl.contains("apple apfs") {
        return (OsKind::MacOS, "macOS".into());
    }
    if fs == "ntfs" || lbl.contains("windows") || plbl.contains("basic data") {
        return (OsKind::Windows, "Windows".into());
    }
    if matches!(fs.as_str(), "ext4" | "btrfs" | "xfs" | "f2fs") {
        return (OsKind::Linux, "Linux".into());
    }
    (OsKind::None, String::new())
}

fn parse_partition(v: &Value, parent_path: &str) -> PartitionInfo {
    let name = json_str(v, "name");
    let path = {
        let p = json_str(v, "path");
        if p.is_empty() && !name.is_empty() {
            format!("/dev/{name}")
        } else {
            p
        }
    };
    let parttype = json_str(v, "parttype").to_ascii_lowercase();
    let fstype = json_str(v, "fstype").to_ascii_lowercase();
    let label = json_str(v, "label");
    let partlabel = json_str(v, "partlabel");
    let is_esp = is_esp_parttype(&parttype);
    let is_bios_boot = is_bios_boot_parttype(&parttype);
    let is_extended = matches!(parttype.as_str(), "0x05" | "0x0f" | "0x5" | "0xf");
    let is_recovery_part = label.eq_ignore_ascii_case("FINNOS_RECOVERY")
        || partlabel.eq_ignore_ascii_case("FINNOS_RECOVERY");
    let is_ab_part = is_ab_volume_name(&label) || is_ab_volume_name(&partlabel);
    let size_bytes = json_u64(v, "size");
    let fs_avail_bytes = json_u64(v, "fsavail");
    let part_number = parse_part_number(&name);
    let mountpoint = recursive_mountpoint(v);
    let read_only = recursive_read_only(v);

    let mut p = PartitionInfo {
        name,
        path,
        parent_disk: parent_path.to_owned(),
        part_number,
        // lsblk START stays in 512-byte sectors even with --bytes.
        start_bytes: json_u64(v, "start").saturating_mul(512),
        size_bytes,
        fs_avail_bytes,
        fstype: fstype.clone(),
        label,
        partlabel,
        uuid: json_str(v, "uuid"),
        partuuid: json_str(v, "partuuid"),
        parttype,
        mountpoint,
        read_only,
        is_esp,
        is_bios_boot,
        is_extended,
        is_logical: part_number >= 5,
        is_recovery_part,
        is_ab_partition: is_ab_part,
        can_shrink: false,
        shrink_reason: String::new(),
        min_size_bytes: 0,
        os_kind: OsKind::None,
        os_name: String::new(),
    };

    let (kind, os_name) = classify_partition_os(&p);
    p.os_kind = kind;
    p.os_name = os_name;

    if is_esp {
        p.shrink_reason = "EFI System Partition cannot be shrunk".into();
    } else if is_recovery_part {
        p.shrink_reason = "FinnOS Recovery partition holds the offline OS image".into();
    } else if is_ab_part {
        p.shrink_reason = "A/B system slots and data volumes must keep their layout".into();
    } else if fstype == "apfs" {
        p.shrink_reason = "APFS resize is not supported offline".into();
    } else if matches!(fstype.as_str(), "ntfs" | "ext4" | "btrfs") && size_bytes >= 24 * GIB {
        let used = size_bytes.saturating_sub(fs_avail_bytes);
        let floor = if fs_avail_bytes > 0 {
            used.saturating_add(4 * GIB)
        } else {
            size_bytes / 2
        };
        if size_bytes.saturating_sub(floor) >= 12 * GIB {
            p.can_shrink = true;
            p.min_size_bytes = floor;
        } else {
            p.shrink_reason = "Insufficient free space inside partition to shrink safely".into();
        }
    }
    p
}

pub fn parse_lsblk_json(json: &str, live_backing_disk: &str) -> Result<Vec<DiskInfo>, String> {
    let root: Value = serde_json::from_str(json).map_err(|e| format!("invalid lsblk JSON: {e}"))?;
    let devs = root
        .get("blockdevices")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "lsblk JSON missing blockdevices array".to_owned())?;

    let mut out = Vec::new();
    for d in devs {
        let dtype = json_str(d, "type");
        if !dtype.is_empty() && dtype != "disk" {
            continue;
        }
        let name = json_str(d, "name");
        if name.is_empty() || name.starts_with("loop") || name.starts_with("zram") {
            continue;
        }
        let path = {
            let p = json_str(d, "path");
            if p.is_empty() {
                format!("/dev/{name}")
            } else {
                p
            }
        };
        let rota = json_bool(d, "rota");
        let mut disk = DiskInfo {
            name: name.clone(),
            path: path.clone(),
            model: json_str(d, "model"),
            transport: json_str(d, "tran"),
            rotational: rota.unwrap_or(false),
            rotational_known: rota.is_some(),
            size_bytes: json_u64(d, "size"),
            table_kind: parse_table_kind(&json_str(d, "pttype")),
            removable: json_bool(d, "rm").unwrap_or(false),
            read_only: json_bool(d, "ro").unwrap_or(false),
            is_live_medium: node_backs_running_system(d, live_backing_disk),
            mountpoint: direct_mountpoint(d),
            ..Default::default()
        };

        if let Some(children) = d.get("children").and_then(|v| v.as_array()) {
            for c in children {
                let p = parse_partition(c, &path);
                if p.is_esp && disk.esp_partition_path.is_empty() {
                    disk.esp_partition_path = p.path.clone();
                    disk.esp_size_bytes = p.size_bytes;
                    disk.esp_free_bytes = p.fs_avail_bytes;
                    disk.esp_formatted = is_fat_esp_fs(&p.fstype);
                }
                if p.is_bios_boot {
                    disk.has_bios_boot = true;
                }
                if p.is_extended {
                    disk.has_extended_part = true;
                    disk.extended_part_number = p.part_number;
                }
                if !p.is_logical {
                    disk.primary_part_count += 1;
                }
                disk.partitions.push(p);
            }
        }
        out.push(disk);
    }
    Ok(out)
}

fn parse_bytes_field(s: &str) -> Option<u64> {
    s.trim().strip_suffix('B')?.parse::<u64>().ok()
}

/// Parse `parted -ms <disk> unit B print free` output into unallocated regions.
pub fn parse_parted_free_regions(output: &str) -> Vec<FreeRegion> {
    let mut regions = Vec::new();
    for line in output.lines() {
        let line = line.trim().trim_end_matches(';');
        let cols: Vec<&str> = line.split(':').collect();
        if cols.len() == 5 && cols[4].eq_ignore_ascii_case("free") {
            let Some(start) = parse_bytes_field(cols[1]) else {
                continue;
            };
            let Some(last) = parse_bytes_field(cols[2]) else {
                continue;
            };
            let Some(size) = parse_bytes_field(cols[3]) else {
                continue;
            };
            let Some(end) = last.checked_add(1) else {
                continue;
            };
            if last >= start && end - start == size && size >= 4 * MIB {
                regions.push(FreeRegion {
                    start_bytes: start,
                    end_bytes: end,
                    size_bytes: size,
                    inside_extended: false,
                });
            }
        }
    }
    regions
}

pub fn find_best_free_region(disk: &DiskInfo, min_bytes: u64) -> Option<&FreeRegion> {
    disk.free_regions
        .iter()
        .filter(|r| r.size_bytes >= min_bytes)
        .max_by_key(|r| r.size_bytes)
}

pub fn find_best_shrinkable_partition(disk: &DiskInfo) -> Option<&PartitionInfo> {
    disk.partitions
        .iter()
        .filter(|p| {
            p.can_shrink
                && !p.is_esp
                && !p.is_recovery_part
                && !p.is_bios_boot
                && !p.is_extended
                && !is_ab_partition(p)
                && !p.read_only
                && p.mountpoint.is_empty()
                && p.size_bytes >= 24 * GIB
        })
        .max_by_key(|p| p.size_bytes.saturating_sub(p.min_size_bytes))
}

pub fn detect_oses(disks: &[DiskInfo]) -> Vec<DetectedOs> {
    let mut out = Vec::new();
    for disk in disks {
        for p in &disk.partitions {
            if p.os_kind != OsKind::None && !p.is_esp {
                out.push(DetectedOs {
                    kind: p.os_kind,
                    name: if p.os_name.is_empty() {
                        p.os_kind.label().to_owned()
                    } else {
                        p.os_name.clone()
                    },
                    detail: format!("{} ({})", p.fstype, p.path),
                    disk_path: disk.path.clone(),
                    partition_path: p.path.clone(),
                    esp_path: disk.esp_partition_path.clone(),
                    efi_loader_path: if p.os_kind == OsKind::Windows {
                        r"\EFI\Microsoft\Boot\bootmgfw.efi".into()
                    } else {
                        String::new()
                    },
                });
            }
        }
    }
    out
}

fn find_disk<'a>(disks: &'a [DiskInfo], path: &str) -> Option<&'a DiskInfo> {
    disks.iter().find(|d| d.path == path || d.name == path)
}

fn find_partition_owner<'a>(
    disks: &'a [DiskInfo],
    part_path: &str,
) -> Option<(&'a DiskInfo, &'a PartitionInfo)> {
    for d in disks {
        if let Some(p) = d.partitions.iter().find(|p| p.path == part_path) {
            return Some((d, p));
        }
    }
    None
}

fn disk_busy_reason(disk: &DiskInfo) -> Option<String> {
    if !disk.mountpoint.is_empty() {
        return Some(format!(
            "Unmount {} before modifying {}",
            disk.mountpoint, disk.path
        ));
    }
    for p in &disk.partitions {
        if !p.mountpoint.is_empty() {
            return Some(format!(
                "Unmount {} ({}) before modifying {}",
                p.path, p.mountpoint, disk.path
            ));
        }
        if p.read_only {
            return Some(format!(
                "Partition {} on {} is read-only",
                p.path, disk.path
            ));
        }
    }
    None
}

// Use half-open, whole-MiB extents for both the review and the operation.
fn aligned_gaps(disk: &DiskInfo) -> impl Iterator<Item = (u64, u64)> + '_ {
    disk.free_regions.iter().filter_map(|gap| {
        if gap.inside_extended || gap.end_bytes > disk.size_bytes
            || gap.end_bytes > i64::MAX as u64
            || gap.end_bytes.checked_sub(gap.start_bytes)? != gap.size_bytes
        {
            return None;
        }
        let first = gap.start_bytes.div_ceil(MIB).max(1);
        let limit = gap.end_bytes / MIB;
        if first >= limit || disk.partitions.iter().any(|part| {
            part.start_bytes == 0 || part.size_bytes == 0 ||
            (part.start_bytes < limit * MIB &&
             part.start_bytes.saturating_add(part.size_bytes) > first * MIB)
        }) {
            return None;
        }
        Some((first, limit))
    })
}

fn has_aligned_free_gap_mib(disk: &DiskInfo, required_mib: u64) -> bool {
    aligned_gaps(disk).any(|(first, limit)| limit - first >= required_mib)
}

fn validate_existing_bios_boot(disk: &DiskInfo) -> Result<(), String> {
    let mut count = 0usize;
    for p in &disk.partitions {
        if !p.is_bios_boot && !is_bios_boot_parttype(&p.parttype) {
            continue;
        }
        count += 1;
        if count > 1
            || !p.fstype.is_empty()
            || p.size_bytes < MIB
            || p.read_only
            || !p.mountpoint.is_empty()
        {
            return Err(
                "Invalid BIOS Boot partition (requires one blank writable partition >= 1 MiB)"
                    .into(),
            );
        }
    }
    Ok(())
}

fn reject(mode: InstallMode, fw: FirmwareMode, msg: impl Into<String>) -> InstallPlan {
    InstallPlan {
        valid: false,
        error: msg.into(),
        mode,
        firmware: fw,
        ..Default::default()
    }
}

fn pick_uefi_esp_plan(
    req: &InstallRequest,
    disk: &DiskInfo,
    disks: &[DiskInfo],
    plan: &mut InstallPlan,
    allow_carve: bool,
) -> Result<(), String> {
    let explicit_esp = !req.esp_partition.is_empty();
    let esp_path = if explicit_esp {
        req.esp_partition.as_str()
    } else {
        disk.esp_partition_path.as_str()
    };

    if !esp_path.is_empty() {
        if let Some((owner, esp)) = find_partition_owner(disks, esp_path) {
            let local = owner.path == disk.path;
            if owner.is_live_medium || owner.read_only {
                return Err(format!(
                    "Cannot use EFI partition {} on live or read-only disk {}",
                    esp.path, owner.path
                ));
            }
            if !local && (owner.removable || owner.transport.eq_ignore_ascii_case("usb")) {
                return Err(format!(
                    "Cannot share EFI partition {} from removable disk {}",
                    esp.path, owner.path
                ));
            }
            if !esp.is_esp
                || esp.is_recovery_part
                || esp.is_bios_boot
                || esp.is_extended
                || is_ab_partition(esp)
            {
                return Err(format!(
                    "Partition {} is not a valid EFI System Partition",
                    esp.path
                ));
            }
            if esp.read_only || !esp.mountpoint.is_empty() {
                return Err(format!(
                    "EFI partition {} must be unmounted and writable",
                    esp.path
                ));
            }
            if is_fat_esp_fs(&esp.fstype) {
                let effective_size = if !explicit_esp && disk.esp_size_bytes > 0 {
                    if esp.size_bytes > 0 {
                        disk.esp_size_bytes.min(esp.size_bytes)
                    } else {
                        disk.esp_size_bytes
                    }
                } else {
                    esp.size_bytes
                };
                if effective_size >= ESP_SPACIOUS_MIN_BYTES
                    && disk.table_kind == PartitionTableKind::Gpt
                {
                    plan.esp_action = EspAction::UseExistingAtBoot;
                    plan.bootloader = BootloaderStrategy::SystemdBoot;
                } else {
                    plan.esp_action = EspAction::UseExistingAtBootEfi;
                    plan.bootloader = BootloaderStrategy::GrubUefi;
                    plan.auto_fixes.push(format!(
                        "Small existing ESP ({} MiB) mounted at /boot/efi using GRUB UEFI to preserve dual-boot",
                        effective_size / MIB
                    ));
                }
                return Ok(());
            }
            if esp.fstype.is_empty() {
                if !local {
                    return Err(format!(
                        "Refusing to format unformatted EFI partition {} on another disk {}",
                        esp.path, owner.path
                    ));
                }
                plan.esp_action = EspAction::FormatExistingEsp;
                plan.bootloader = BootloaderStrategy::GrubUefi;
                plan.auto_fixes.push(format!(
                    "Format unformatted EFI partition {}",
                    esp.path
                ));
                return Ok(());
            }
            return Err(format!(
                "Refusing to format non-blank EFI partition {} containing '{}'",
                esp.path, esp.fstype
            ));
        }
        if explicit_esp {
            return Err(format!("Selected EFI partition {} not found", esp_path));
        }
        if !disk.esp_formatted {
            plan.esp_action = EspAction::FormatExistingEsp;
            plan.bootloader = BootloaderStrategy::GrubUefi;
            plan.auto_fixes.push(format!(
                "Format unformatted EFI partition {}",
                esp_path
            ));
        } else if disk.esp_size_bytes >= ESP_SPACIOUS_MIN_BYTES
            && disk.table_kind == PartitionTableKind::Gpt
        {
            plan.esp_action = EspAction::UseExistingAtBoot;
            plan.bootloader = BootloaderStrategy::SystemdBoot;
        } else {
            plan.esp_action = EspAction::UseExistingAtBootEfi;
            plan.bootloader = BootloaderStrategy::GrubUefi;
            plan.auto_fixes.push(format!(
                "Small existing ESP ({} MiB) mounted at /boot/efi using GRUB UEFI to preserve dual-boot",
                disk.esp_size_bytes / MIB
            ));
        }
        Ok(())
    } else if allow_carve {
        plan.esp_action = EspAction::CreateNewEspFromFreeSpace;
        plan.bootloader = BootloaderStrategy::GrubUefi;
        plan.auto_fixes.push(format!(
            "Create a fresh {} MiB FAT32 ESP from free space",
            install_esp_bytes(disk) / MIB
        ));
        Ok(())
    } else {
        plan.esp_action = EspAction::SplitTargetForEsp;
        plan.bootloader = BootloaderStrategy::GrubUefi;
        plan.auto_fixes.push(format!(
            "Split target partition to allocate a {} MiB FAT32 ESP",
            install_esp_bytes(disk) / MIB
        ));
        Ok(())
    }
}

/// Produce a validated, auto-remediating installation or dual-boot plan.
/// Never emits user account, hostname, or timezone flags (strictly OOBE).
pub fn plan_install(req: &InstallRequest, disks: &[DiskInfo], env: &HostEnvironment) -> InstallPlan {
    let fw = env.firmware;
    if !req.offline_only {
        return reject(req.mode, fw, "Network-fetched installs are disabled; offline_only must be true");
    }

    let disk = if !req.target_disk.is_empty() {
        find_disk(disks, &req.target_disk)
    } else if !req.target_partition.is_empty() {
        disks
            .iter()
            .find(|d| d.partitions.iter().any(|p| p.path == req.target_partition))
    } else if !req.resize_partition.is_empty() {
        disks
            .iter()
            .find(|d| d.partitions.iter().any(|p| p.path == req.resize_partition))
    } else {
        None
    };

    let Some(disk) = disk else {
        return reject(req.mode, fw, "Target disk not found");
    };
    if disk.is_live_medium {
        return reject(req.mode, fw, "Refusing to modify the active live or recovery medium");
    }
    if disk.read_only {
        return reject(req.mode, fw, "Target disk is read-only");
    }

    if env.image.found && env.image.integrity_checked && !env.image.integrity_ok {
        return reject(
            req.mode,
            fw,
            format!("Offline image failed integrity check: {}", env.image.integrity_detail),
        );
    }

    let min_bytes = minimum_install_bytes(disk);
    let mut plan = InstallPlan {
        valid: true,
        mode: req.mode,
        firmware: fw,
        target_table: if disk.table_kind == PartitionTableKind::None {
            req.preferred_table
        } else {
            disk.table_kind
        },
        create_recovery_partition: req.create_recovery_partition,
        ..Default::default()
    };

    match req.mode {
        InstallMode::CleanErase | InstallMode::CleanEraseAB => {
            if !req.confirmed {
                return reject(req.mode, fw, "Whole-disk erase requires explicit confirmation");
            }
            if let Some(reason) = disk_busy_reason(disk) {
                return reject(req.mode, fw, reason);
            }
            let min_clean = if req.mode == InstallMode::CleanEraseAB {
                min_bytes.max(20 * GIB)
            } else {
                min_bytes
            };
            if disk.size_bytes < min_clean {
                return reject(
                    req.mode,
                    fw,
                    format!(
                        "Disk {} is too small ({} MiB < {} MiB required)",
                        disk.path,
                        disk.size_bytes / MIB,
                        min_clean / MIB
                    ),
                );
            }
            let table = if req.mode == InstallMode::CleanEraseAB {
                PartitionTableKind::Gpt
            } else if req.preferred_table == PartitionTableKind::Mbr {
                PartitionTableKind::Mbr
            } else {
                PartitionTableKind::Gpt
            };
            plan.target_table = table;
            plan.esp_action = EspAction::CreateNewTableWithEsp;
            let esp_mb = if req.mode == InstallMode::CleanEraseAB {
                1024
            } else {
                install_esp_bytes(disk) / MIB
            };
            plan.bootloader = match (fw, table) {
                (FirmwareMode::Uefi, PartitionTableKind::Gpt) => BootloaderStrategy::HybridUefiAndBios,
                (FirmwareMode::Uefi, _) => BootloaderStrategy::GrubUefi,
                (FirmwareMode::LegacyBios, _) => BootloaderStrategy::GrubBios,
            };
            if table == PartitionTableKind::Gpt && fw == FirmwareMode::LegacyBios {
                plan.need_bios_boot = true;
            }
            plan.warnings
                .push(format!("All existing data on {} will be erased", disk.path));
            plan.steps.push(format!("Write fresh {} table on {}", table.label(), disk.path));
            plan.steps.push(format!("Create {} MiB FAT32 ESP", esp_mb));
            plan.steps.push(if req.mode == InstallMode::CleanEraseAB {
                "Create A/B root slots FINNOS_A and FINNOS_B".into()
            } else {
                "Create root filesystem partition".into()
            });
            plan.finn_install_args = vec![
                "--disk".into(),
                disk.path.clone(),
                "--table".into(),
                table.id().into(),
                "--esp-mb".into(),
                esp_mb.to_string(),
                "--offline".into(),
            ];
            if req.mode == InstallMode::CleanEraseAB {
                plan.finn_install_args.push("--ab".into());
            }
            plan.summary = format!("Clean install FinnOS onto {} ({})", disk.path, table.label());
        }
        InstallMode::DualBootFreeSpace => {
            if disk.table_kind == PartitionTableKind::Mbr
                && disk.primary_part_count >= 4
                && !disk.has_extended_part
            {
                return reject(
                    req.mode,
                    fw,
                    "MBR disk already has 4 primary partitions and no extended partition",
                );
            }
            let (start, size) = (req.free_start_mb, req.free_size_mb);
            let available = match (start, size) {
                (0, 0) => aligned_gaps(disk).map(|(first, limit)| limit - first).max(),
                (0, _) | (_, 0) => None,
                _ => aligned_gaps(disk).find_map(|(first, limit)| {
                    (start >= first && start < limit && size <= limit - start).then_some(size)
                }),
            };
            let Some(avail_bytes) = available.and_then(|mib| mib.checked_mul(MIB)) else {
                return reject(req.mode, fw, "No matching aligned free region on the selected disk");
            };
            if avail_bytes < min_bytes {
                return reject(
                    req.mode,
                    fw,
                    format!(
                        "Free space ({} MiB) is smaller than required {} MiB",
                        avail_bytes / MIB,
                        min_bytes / MIB
                    ),
                );
            }
            if fw == FirmwareMode::Uefi {
                if let Err(err) = pick_uefi_esp_plan(req, disk, disks, &mut plan, true) {
                    return reject(req.mode, fw, err);
                }
            } else {
                plan.bootloader = BootloaderStrategy::GrubBios;
                if disk.table_kind == PartitionTableKind::Gpt && !disk.has_bios_boot {
                    plan.need_bios_boot = true;
                    plan.auto_fixes.push("Create 1 MiB BIOS Boot partition on GPT".into());
                }
            }
            plan.steps.push("Preserve all existing OS partitions".into());
            plan.steps.push(format!(
                "Create FinnOS root partition in {} MiB free space",
                avail_bytes / MIB
            ));
            plan.finn_install_args = vec![
                "--dual-boot-free".into(),
                "--disk".into(),
                disk.path.clone(),
                "--offline".into(),
            ];
            plan.summary = format!("Dual-boot FinnOS in free space on {}", disk.path);
        }
        InstallMode::DualBootResize => {
            let part = disk.partitions.iter().find(|p| p.path == req.resize_partition);
            let Some(part) = part else {
                return reject(req.mode, fw, "Resize target partition not found on disk");
            };
            if part.read_only || !part.mountpoint.is_empty() {
                return reject(
                    req.mode,
                    fw,
                    "Resize target partition must be unmounted and writable",
                );
            }
            if is_ab_partition(part) {
                return reject(
                    req.mode,
                    fw,
                    "A/B system slots and data volumes cannot be shrunk",
                );
            }
            if part.is_esp || part.is_bios_boot || part.is_extended || part.is_recovery_part {
                return reject(
                    req.mode,
                    fw,
                    if part.shrink_reason.is_empty() {
                        "Selected system or recovery partition cannot be shrunk".into()
                    } else {
                        part.shrink_reason.clone()
                    },
                );
            }
            if !part.can_shrink {
                return reject(
                    req.mode,
                    fw,
                    if part.shrink_reason.is_empty() {
                        "Selected partition cannot be shrunk safely".into()
                    } else {
                        part.shrink_reason.clone()
                    },
                );
            }
            let Some(new_bytes) = req.resize_new_size_mb.checked_mul(MIB) else {
                return reject(req.mode, fw, "Resize target size overflows byte range");
            };
            if new_bytes == 0 || new_bytes < part.min_size_bytes || new_bytes >= part.size_bytes {
                return reject(
                    req.mode,
                    fw,
                    format!(
                        "Invalid resize target {} MiB (allowed {}..{} MiB)",
                        req.resize_new_size_mb,
                        part.min_size_bytes / MIB,
                        part.size_bytes / MIB
                    ),
                );
            }
            let freed = part.size_bytes - new_bytes;
            if freed < min_bytes {
                return reject(
                    req.mode,
                    fw,
                    format!(
                        "Freed space ({} MiB) is smaller than required {} MiB",
                        freed / MIB,
                        min_bytes / MIB
                    ),
                );
            }
            if fw == FirmwareMode::Uefi {
                if let Err(err) = pick_uefi_esp_plan(req, disk, disks, &mut plan, true) {
                    return reject(req.mode, fw, err);
                }
            } else {
                plan.bootloader = BootloaderStrategy::GrubBios;
            }
            plan.warnings.push(format!(
                "Shrinking {} from {} MiB to {} MiB while preserving existing OS",
                part.path,
                part.size_bytes / MIB,
                new_bytes / MIB
            ));
            plan.steps.push(format!("Shrink {} cleanly", part.path));
            plan.steps.push(format!("Install FinnOS in {} MiB freed space", freed / MIB));
            plan.finn_install_args = vec![
                "--dual-boot-resize".into(),
                "--resize-part".into(),
                part.path.clone(),
                "--resize-mb".into(),
                req.resize_new_size_mb.to_string(),
                "--offline".into(),
            ];
            plan.summary = format!("Dual-boot FinnOS by shrinking {}", part.path);
        }
        InstallMode::TargetPartition | InstallMode::ReinstallPreserveData => {
            let part = disk.partitions.iter().find(|p| p.path == req.target_partition);
            let Some(part) = part else {
                return reject(req.mode, fw, "Target partition not found on disk");
            };
            if req.mode == InstallMode::ReinstallPreserveData
                && disk.table_kind == PartitionTableKind::None
            {
                return reject(
                    req.mode,
                    fw,
                    "Reinstall requires an existing GPT or MBR partition table",
                );
            }
            if part.is_esp {
                return reject(req.mode, fw, "Cannot install root filesystem onto the EFI partition");
            }
            if is_ab_partition(part) {
                return reject(
                    req.mode,
                    fw,
                    "A/B system slots and data volumes cannot be targeted by single-system operations",
                );
            }
            if part.is_bios_boot || part.is_extended || part.is_recovery_part {
                return reject(
                    req.mode,
                    fw,
                    "Cannot install root filesystem onto a BIOS Boot, extended, or recovery partition",
                );
            }
            if part.read_only || !part.mountpoint.is_empty() {
                return reject(
                    req.mode,
                    fw,
                    "Target partition must be unmounted and writable",
                );
            }
            if req.mode == InstallMode::ReinstallPreserveData && !is_linux_root_fs(&part.fstype) {
                return reject(
                    req.mode,
                    fw,
                    "Reinstall requires an existing ext4 or btrfs FinnOS root partition",
                );
            }
            if part.size_bytes < min_bytes {
                return reject(
                    req.mode,
                    fw,
                    format!(
                        "Target partition {} is too small ({} MiB < {} MiB)",
                        part.path,
                        part.size_bytes / MIB,
                        min_bytes / MIB
                    ),
                );
            }
            if fw == FirmwareMode::Uefi {
                let allow_carve = req.mode == InstallMode::ReinstallPreserveData;
                if req.mode == InstallMode::ReinstallPreserveData
                    && req.esp_partition.is_empty()
                    && disk.esp_partition_path.is_empty()
                    && !has_aligned_free_gap_mib(disk, install_esp_bytes(disk) / MIB)
                {
                    return reject(
                        req.mode,
                        fw,
                        "UEFI reinstall requires an EFI System Partition or enough aligned free space",
                    );
                }
                if let Err(err) = pick_uefi_esp_plan(req, disk, disks, &mut plan, allow_carve) {
                    return reject(req.mode, fw, err);
                }
            } else {
                plan.bootloader = BootloaderStrategy::GrubBios;
                if req.mode == InstallMode::ReinstallPreserveData
                    && disk.table_kind == PartitionTableKind::Gpt
                {
                    if disk.has_bios_boot {
                        if let Err(err) = validate_existing_bios_boot(disk) {
                            return reject(req.mode, fw, err);
                        }
                    } else if has_aligned_free_gap_mib(disk, 2) {
                        plan.need_bios_boot = true;
                        plan.auto_fixes
                            .push("Create 2 MiB BIOS Boot partition on GPT".into());
                    } else {
                        return reject(
                            req.mode,
                            fw,
                            "GPT Legacy BIOS reinstall requires a BIOS Boot partition or 2 MiB aligned free space",
                        );
                    }
                }
            }
            plan.steps.push(if req.mode == InstallMode::ReinstallPreserveData {
                format!("Reinstall FinnOS on {} preserving /home", part.path)
            } else {
                format!("Install FinnOS onto {}", part.path)
            });
            plan.finn_install_args = vec![
                "--root-part".into(),
                part.path.clone(),
                "--offline".into(),
            ];
            if req.mode == InstallMode::ReinstallPreserveData {
                plan.finn_install_args.push("--preserve-home".into());
            }
            plan.summary = format!("Install FinnOS on {}", part.path);
        }
        InstallMode::RepairBootloader => {
            if disk.table_kind == PartitionTableKind::None {
                return reject(
                    req.mode,
                    fw,
                    "Bootloader repair requires an existing GPT or MBR partition table",
                );
            }
            let Some(part) = disk
                .partitions
                .iter()
                .find(|p| p.path == req.target_partition)
            else {
                return reject(
                    req.mode,
                    fw,
                    "Bootloader repair requires a selected FinnOS root partition",
                );
            };
            if part.is_esp
                || part.is_bios_boot
                || part.is_extended
                || part.is_recovery_part
                || is_ab_partition(part)
            {
                return reject(
                    req.mode,
                    fw,
                    "Select a standard FinnOS root partition for bootloader repair",
                );
            }
            if part.read_only || !part.mountpoint.is_empty() {
                return reject(
                    req.mode,
                    fw,
                    "Selected FinnOS root partition must be unmounted and writable",
                );
            }
            if !is_linux_root_fs(&part.fstype) {
                return reject(
                    req.mode,
                    fw,
                    "Bootloader repair requires an existing ext4 or btrfs FinnOS root partition",
                );
            }
            if fw == FirmwareMode::Uefi {
                if req.esp_partition.is_empty() && disk.esp_partition_path.is_empty() {
                    return reject(req.mode, fw, "No EFI System Partition found to repair");
                }
                if let Err(err) = pick_uefi_esp_plan(req, disk, disks, &mut plan, false) {
                    return reject(req.mode, fw, err);
                }
            } else {
                plan.bootloader = BootloaderStrategy::GrubBios;
                if disk.table_kind == PartitionTableKind::Gpt {
                    if disk.has_bios_boot {
                        if let Err(err) = validate_existing_bios_boot(disk) {
                            return reject(req.mode, fw, err);
                        }
                    } else if has_aligned_free_gap_mib(disk, 2) {
                        plan.need_bios_boot = true;
                        plan.auto_fixes
                            .push("Create 2 MiB BIOS Boot partition on GPT".into());
                    } else {
                        return reject(
                            req.mode,
                            fw,
                            "GPT Legacy BIOS repair requires a BIOS Boot partition or 2 MiB aligned free space",
                        );
                    }
                }
            }
            plan.steps.push(format!("Reinstall bootloader on {}", disk.path));
            plan.finn_install_args = vec![
                "--repair-boot".into(),
                "--disk".into(),
                disk.path.clone(),
            ];
            plan.summary = format!("Repair bootloader on {}", disk.path);
        }
    }

    if req.create_recovery_partition {
        plan.steps.push("Create FINNOS_RECOVERY partition with verified offline image".into());
        plan.finn_install_args.push("--create-recovery".into());
    }

    plan
}

fn bad_op(msg: impl Into<String>) -> DiskOpPlan {
    DiskOpPlan {
        valid: false,
        error: msg.into(),
        ..Default::default()
    }
}

pub fn plan_disk_op(
    op: DiskOpKind,
    part: &PartitionInfo,
    new_size_mb: u64,
    new_label: &str,
) -> DiskOpPlan {
    if part.path.is_empty() || !part.path.starts_with("/dev/") {
        return bad_op("Invalid partition device path");
    }
    if part.is_extended {
        return bad_op("Cannot run filesystem operation on an extended partition container");
    }
    if part.read_only && !matches!(op, DiskOpKind::FirstAidCheck | DiskOpKind::Unmount) {
        return bad_op("Partition is read-only");
    }
    if !part.mountpoint.is_empty() && op != DiskOpKind::Unmount {
        return bad_op(format!("Unmount {} before this operation", part.path));
    }
    let (program, args, summary) = match op {
        DiskOpKind::FirstAidCheck => (
            "fsck",
            vec!["-n".into(), part.path.clone()],
            format!("Check filesystem on {}", part.path),
        ),
        DiskOpKind::FirstAidRepair => {
            if part.fstype.eq_ignore_ascii_case("btrfs") {
                return bad_op("Automatic repair is disabled for btrfs; run a read-only check");
            }
            (
                "fsck",
                vec!["-y".into(), part.path.clone()],
                format!("Repair filesystem on {}", part.path),
            )
        }
        DiskOpKind::FormatExt4 => {
            let mut a = vec!["-F".into()];
            if !new_label.is_empty() {
                a.push("-L".into());
                a.push(new_label.to_owned());
            }
            a.push(part.path.clone());
            ("mkfs.ext4", a, format!("Format {} as ext4", part.path))
        }
        DiskOpKind::FormatFat32 => {
            let mut a = vec!["-F".into(), "32".into()];
            if !new_label.is_empty() {
                a.push("-n".into());
                a.push(new_label.to_owned());
            }
            a.push(part.path.clone());
            ("mkfs.vfat", a, format!("Format {} as FAT32", part.path))
        }
        DiskOpKind::FormatBtrfs => {
            let mut a = vec!["-f".into()];
            if !new_label.is_empty() {
                a.push("-L".into());
                a.push(new_label.to_owned());
            }
            a.push(part.path.clone());
            ("mkfs.btrfs", a, format!("Format {} as btrfs", part.path))
        }
        DiskOpKind::Mount => (
            "udisksctl",
            vec!["mount".into(), "-b".into(), part.path.clone()],
            format!("Mount {}", part.path),
        ),
        DiskOpKind::Unmount => (
            "udisksctl",
            vec!["unmount".into(), "-b".into(), part.path.clone()],
            format!("Unmount {}", part.path),
        ),
        DiskOpKind::Resize => {
            if is_ab_partition(part) {
                return bad_op("A/B system slots and data volumes cannot be resized");
            }
            if !part.can_shrink {
                return bad_op("Partition cannot be resized safely");
            }
            let Some(new_bytes) = new_size_mb.checked_mul(MIB) else {
                return bad_op("Requested resize size overflows byte range");
            };
            if new_bytes == 0
                || new_bytes < part.min_size_bytes
                || (part.size_bytes > 0 && new_bytes >= part.size_bytes)
            {
                return bad_op("Requested size is below safe minimum");
            }
            (
                "parted",
                vec![
                    "-s".into(),
                    part.parent_disk.clone(),
                    "resizepart".into(),
                    part.part_number.to_string(),
                    format!("{new_size_mb}MiB"),
                ],
                format!("Resize {} to {new_size_mb} MiB", part.path),
            )
        }
    };
    DiskOpPlan {
        valid: true,
        error: String::new(),
        program: program.into(),
        args,
        summary,
    }
}

fn check_disk_writable(disk: &DiskInfo) -> Option<DiskOpPlan> {
    if disk.path.is_empty() || !disk.path.starts_with("/dev/") {
        return Some(bad_op("Invalid disk device path"));
    }
    if disk.is_live_medium {
        return Some(bad_op("Refusing to modify the active live/recovery disk"));
    }
    if disk.read_only {
        return Some(bad_op("Disk is read-only"));
    }
    if let Some(reason) = disk_busy_reason(disk) {
        return Some(bad_op(reason));
    }
    None
}

pub fn plan_disk_wipe_gpt(disk: &DiskInfo) -> DiskOpPlan {
    if let Some(err) = check_disk_writable(disk) {
        return err;
    }
    DiskOpPlan {
        valid: true,
        error: String::new(),
        program: "parted".into(),
        args: vec!["-s".into(), disk.path.clone(), "mklabel".into(), "gpt".into()],
        summary: format!("Initialize {} with GPT partition table", disk.path),
    }
}

pub fn plan_disk_wipe_mbr(disk: &DiskInfo) -> DiskOpPlan {
    if let Some(err) = check_disk_writable(disk) {
        return err;
    }
    DiskOpPlan {
        valid: true,
        error: String::new(),
        program: "parted".into(),
        args: vec!["-s".into(), disk.path.clone(), "mklabel".into(), "msdos".into()],
        summary: format!("Initialize {} with MBR partition table", disk.path),
    }
}

pub fn plan_disk_delete_partition(disk: &DiskInfo, part: &PartitionInfo) -> DiskOpPlan {
    if let Some(err) = check_disk_writable(disk) {
        return err;
    }
    if part.part_number <= 0 {
        return bad_op("Invalid partition number");
    }
    if part.is_extended || part.read_only || !part.mountpoint.is_empty() {
        return bad_op("Partition must be unmounted, writable, and not an extended container");
    }
    if part.parent_disk != disk.path || !disk.partitions.iter().any(|p| {
        p.part_number == part.part_number && p.path == part.path && p.partuuid == part.partuuid
            && p.start_bytes == part.start_bytes && p.size_bytes == part.size_bytes
    }) {
        return bad_op("Partition does not belong to the selected disk");
    }
    DiskOpPlan {
        valid: true,
        error: String::new(),
        program: "parted".into(),
        args: vec![
            "-s".into(),
            disk.path.clone(),
            "rm".into(),
            part.part_number.to_string(),
        ],
        summary: format!("Delete partition {}", part.path),
    }
}

pub fn plan_disk_create_partition(
    disk: &DiskInfo,
    size_gib: u64,
    use_all_remaining: bool,
    fstype: &str,
) -> DiskOpPlan {
    if let Some(err) = check_disk_writable(disk) {
        return err;
    }
    if disk.table_kind == PartitionTableKind::Mbr
        && disk.primary_part_count >= 4
        && !disk.has_extended_part
    {
        return bad_op("MBR disk already has 4 primary partitions");
    }
    if !use_all_remaining && size_gib == 0 {
        return bad_op("Partition size must be positive");
    }
    if !use_all_remaining {
        let Some(size_bytes) = size_gib.checked_mul(GIB) else {
            return bad_op("Partition size overflows byte range");
        };
        if disk.size_bytes > 0 && size_bytes > disk.size_bytes {
            return bad_op("Requested partition size exceeds disk capacity");
        }
    }
    let fs = match fstype.to_ascii_lowercase().as_str() {
        "ext4" => "ext4",
        "fat32" | "vfat" => "fat32",
        "btrfs" => "btrfs",
        "linux-swap" | "swap" => "linux-swap",
        _ => return bad_op(format!("Unsupported filesystem type: {fstype}")),
    };
    let Some((first, limit)) = aligned_gaps(disk).max_by_key(|(start, end)| end - start) else {
        return bad_op("No verified unallocated region on the selected disk");
    };
    let length = if use_all_remaining { limit - first } else { size_gib * 1024 };
    if length > limit - first || (fs == "fat32" && length < 64) || (fs == "btrfs" && length < 128) {
        return bad_op("Requested filesystem does not fit an aligned free region");
    }
    let start = first * MIB;
    // parted accepts an inclusive final byte.
    let last = (first + length) * MIB - 1;
    DiskOpPlan {
        valid: true,
        error: String::new(),
        program: "parted".into(),
        args: vec![
            "-s".into(),
            disk.path.clone(),
            "mkpart".into(),
            "primary".into(),
            fs.into(),
            format!("{start}B"),
            format!("{last}B"),
        ],
        summary: format!("Create {fs} partition on {}", disk.path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_lsblk() -> &'static str {
        r#"{
          "blockdevices": [
            {
              "name": "nvme0n1", "path": "/dev/nvme0n1", "size": 512110190592,
              "type": "disk", "pttype": "gpt", "ro": false, "rm": false,
              "tran": "nvme", "rota": false, "model": "Test NVMe",
              "children": [
                {
                  "name": "nvme0n1p1", "path": "/dev/nvme0n1p1", "size": 104857600,
                  "fstype": "vfat", "parttype": "c12a7328-f81f-11d2-ba4b-00a0c93ec93b",
                  "fsavail": 70000000, "start": 1048576
                },
                {
                  "name": "nvme0n1p2", "path": "/dev/nvme0n1p2", "size": 500000000000,
                  "fstype": "ntfs", "label": "Windows", "fsavail": 250000000000,
                  "start": 105906176
                }
              ]
            },
            {
              "name": "sdb", "path": "/dev/sdb", "size": 16000000000,
              "type": "disk", "pttype": "dos", "ro": false, "rm": true,
              "tran": "usb", "rota": false
            }
          ]
        }"#
    }

    #[test]
    fn parses_lsblk_and_detects_windows_dual_boot() {
        let disks = parse_lsblk_json(sample_lsblk(), "/dev/sdb").unwrap();
        assert_eq!(disks.len(), 2);
        assert!(disks[1].is_live_medium);
        assert!(is_low_storage_tier(&disks[1]));
        assert_eq!(minimum_install_bytes(&disks[1]), 8 * GB_DECIMAL);
        assert_eq!(install_esp_bytes(&disks[1]), 256 * MIB);

        let oses = detect_oses(&disks);
        assert_eq!(oses.len(), 1);
        assert_eq!(oses[0].kind, OsKind::Windows);
        assert_eq!(oses[0].esp_path, "/dev/nvme0n1p1");
    }

    #[test]
    fn dual_boot_resize_preserves_small_windows_esp() {
        let disks = parse_lsblk_json(sample_lsblk(), "/dev/sdb").unwrap();
        let req = InstallRequest {
            mode: InstallMode::DualBootResize,
            target_disk: "/dev/nvme0n1".into(),
            resize_partition: "/dev/nvme0n1p2".into(),
            resize_new_size_mb: 300_000,
            ..Default::default()
        };
        let env = HostEnvironment {
            firmware: FirmwareMode::Uefi,
            image: OfflineImageInfo::default(),
        };
        let plan = plan_install(&req, &disks, &env);
        assert!(plan.valid, "unexpected error: {}", plan.error);
        assert_eq!(plan.esp_action, EspAction::UseExistingAtBootEfi);
        assert_eq!(plan.bootloader, BootloaderStrategy::GrubUefi);
        assert!(!plan.auto_fixes.is_empty());
        // Never emit OOBE personal configuration flags.
        assert!(!plan.finn_install_args.iter().any(|a| a.contains("user") || a.contains("password")));
    }

    #[test]
    fn refuses_live_medium_and_unconfirmed_erase() {
        let disks = parse_lsblk_json(sample_lsblk(), "/dev/sdb").unwrap();
        let env = HostEnvironment::default();

        let live_req = InstallRequest {
            mode: InstallMode::CleanErase,
            target_disk: "/dev/sdb".into(),
            confirmed: true,
            ..Default::default()
        };
        assert!(!plan_install(&live_req, &disks, &env).valid);
        assert!(!plan_disk_wipe_gpt(&disks[1]).valid);

        let unconfirmed = InstallRequest {
            mode: InstallMode::CleanErase,
            target_disk: "/dev/nvme0n1".into(),
            confirmed: false,
            ..Default::default()
        };
        assert!(!plan_install(&unconfirmed, &disks, &env).valid);
    }

    #[test]
    fn sha512_verification_catches_tampering() {
        let dir = std::env::temp_dir().join(format!("finn-rec-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let img = dir.join("airootfs.sfs");
        let sha = dir.join("airootfs.sfs.sha512");
        let payload = b"clean-room-finnos-test-image";
        std::fs::write(&img, payload).unwrap();
        let digest = sha512_hex(payload);
        assert_eq!(digest.len(), 128);
        std::fs::write(&sha, format!("{digest}  airootfs.sfs\n")).unwrap();

        let mut info = OfflineImageInfo {
            found: true,
            kind: OfflineImageKind::SquashfsFile,
            source_path: img.to_string_lossy().into(),
            checksum_path: sha.to_string_lossy().into(),
            ..Default::default()
        };
        assert!(verify_offline_image(&mut info));
        assert!(info.integrity_ok);

        std::fs::write(&img, b"tampered-finnos-test-image!!").unwrap();
        assert!(!verify_offline_image(&mut info));
        assert!(!info.integrity_ok);
        assert!(info.integrity_detail.contains("mismatch"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_parted_free_regions() {
        let parted = "\
BYT;
/dev/nvme0n1:512110190592B:nvme:512:512:gpt:Test:;
1:1048576B:105906175B:104857600B:fat32::boot, esp;
1:105906176B:512110189823B:512004283648B:free;
";
        let free = parse_parted_free_regions(parted);
        assert_eq!(free.len(), 1);
        assert_eq!(free[0].start_bytes, 105906176);
        assert_eq!(free[0].size_bytes, 512004283648);
    }

    #[test]
    fn mbr_four_primary_limit_enforced() {
        let mut disk = DiskInfo {
            name: "sda".into(),
            path: "/dev/sda".into(),
            size_bytes: 100 * GIB,
            table_kind: PartitionTableKind::Mbr,
            primary_part_count: 4,
            has_extended_part: false,
            free_regions: vec![FreeRegion {
                start_bytes: 10 * GIB,
                end_bytes: 50 * GIB,
                size_bytes: 40 * GIB,
                inside_extended: false,
            }],
            ..Default::default()
        };
        let req = InstallRequest {
            mode: InstallMode::DualBootFreeSpace,
            target_disk: "/dev/sda".into(),
            ..Default::default()
        };
        assert!(!plan_install(&req, &[disk.clone()], &HostEnvironment::default()).valid);
        assert!(!plan_disk_create_partition(&disk, 20, false, "ext4").valid);
        disk.has_extended_part = true;
        assert!(plan_install(&req, &[disk], &HostEnvironment::default()).valid);
    }
}
