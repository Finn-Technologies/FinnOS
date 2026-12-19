//! Clean-room binary & package header inspectors for FinnOS compatibility runtimes:
//! - ELF64 (Linux)
//! - Mach-O 64 & Universal/Fat (macOS)
//! - Windows PE (`MZ` / `PE\0\0`)
//! - OpenHarmony `.hap` / `.hsp` / `.app` ZIP manifests
//! - Android `.apk` ZIP manifests
//!
//! Strictly bounds-checked and `#![forbid(unsafe_code)]`.
#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::io::Read;

fn read_u16_le(b: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(off..off + 2)?.try_into().ok()?))
}

fn read_u32_le(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

fn read_u32_be(b: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(off..off + 4)?.try_into().ok()?))
}

fn read_u64_le(b: &[u8], off: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(off..off + 8)?.try_into().ok()?))
}

// ---------------------------------------------------------------- ELF64 ---

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Elf64Info {
    pub class_64: bool,
    pub little_endian: bool,
    pub machine: u16,
    pub arch: String,
    pub elf_type: u16,
    pub entry_point: u64,
}

pub fn elf_arch_name(machine: u16) -> &'static str {
    match machine {
        3 => "x86",
        40 => "arm",
        62 => "x86_64",
        183 => "aarch64",
        243 => "riscv64",
        _ => "other",
    }
}

pub fn inspect_elf64(data: &[u8]) -> Result<Elf64Info, String> {
    if data.len() < 64 || &data[0..4] != b"\x7fELF" {
        return Err("not an ELF64 binary (bad magic or truncated header)".into());
    }
    let class = data[4];
    if class != 2 {
        return Err(format!("expected ELF64 (class 2), got class {class}"));
    }
    let little = match data[5] {
        1 => true,
        2 => false,
        v => return Err(format!("unsupported ELF endianness: {v}")),
    };
    let u16_at = |off: usize| {
        if little {
            read_u16_le(data, off)
        } else {
            Some(u16::from_be_bytes(data.get(off..off + 2)?.try_into().ok()?))
        }
    };
    let u64_at = |off: usize| {
        if little {
            read_u64_le(data, off)
        } else {
            Some(u64::from_be_bytes(data.get(off..off + 8)?.try_into().ok()?))
        }
    };
    let elf_type = u16_at(16).ok_or("truncated e_type")?;
    let machine = u16_at(18).ok_or("truncated e_machine")?;
    let entry_point = u64_at(24).ok_or("truncated e_entry")?;
    Ok(Elf64Info {
        class_64: true,
        little_endian: little,
        machine,
        arch: elf_arch_name(machine).to_owned(),
        elf_type,
        entry_point,
    })
}

// ------------------------------------------------------------- Mach-O 64 ---

pub const MH_MAGIC_64: u32 = 0xfeed_facf;
pub const MH_CIGAM_64: u32 = 0xcffa_edfe;
pub const FAT_MAGIC: u32 = 0xcafe_babe;
pub const CPU_TYPE_X86_64: u32 = 0x0100_0007;
pub const CPU_TYPE_ARM64: u32 = 0x0100_000c;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MachO64Info {
    pub cpu_type: u32,
    pub arch: String,
    pub file_type: u32,
    pub ncmds: u32,
    pub sizeofcmds: u32,
    pub flags: u32,
    pub is_universal: bool,
}

fn macho_arch_name(cpu_type: u32) -> &'static str {
    match cpu_type {
        CPU_TYPE_X86_64 => "x86_64",
        CPU_TYPE_ARM64 => "arm64",
        7 => "x86",
        12 => "arm",
        _ => "other",
    }
}

pub fn inspect_macho64(data: &[u8]) -> Result<MachO64Info, String> {
    if data.len() < 8 {
        return Err("truncated Mach-O header".into());
    }
    let magic_le = read_u32_le(data, 0).ok_or("truncated magic")?;
    let magic_be = read_u32_be(data, 0).ok_or("truncated magic")?;

    if magic_be == FAT_MAGIC {
        let nfat = read_u32_be(data, 4).ok_or("truncated fat header")?;
        if nfat == 0 || nfat > 16 {
            return Err("invalid universal Mach-O slice count".into());
        }
        let first_cpu = read_u32_be(data, 8).ok_or("truncated fat arch")?;
        return Ok(MachO64Info {
            cpu_type: first_cpu,
            arch: macho_arch_name(first_cpu).to_owned(),
            file_type: 0,
            ncmds: 0,
            sizeofcmds: 0,
            flags: 0,
            is_universal: true,
        });
    }

    if magic_le != MH_MAGIC_64 && magic_le != MH_CIGAM_64 {
        return Err("not a 64-bit Mach-O binary".into());
    }
    if data.len() < 32 {
        return Err("truncated Mach-O 64 header".into());
    }
    let rd = |off: usize| {
        if magic_le == MH_MAGIC_64 {
            read_u32_le(data, off)
        } else {
            read_u32_be(data, off)
        }
    };
    let cpu_type = rd(4).ok_or("truncated cputype")?;
    let file_type = rd(12).ok_or("truncated filetype")?;
    let ncmds = rd(16).ok_or("truncated ncmds")?;
    let sizeofcmds = rd(20).ok_or("truncated sizeofcmds")?;
    let flags = rd(24).ok_or("truncated flags")?;
    if (32usize).saturating_add(sizeofcmds as usize) > data.len() {
        return Err("Mach-O load commands extend past end of file".into());
    }
    Ok(MachO64Info {
        cpu_type,
        arch: macho_arch_name(cpu_type).to_owned(),
        file_type,
        ncmds,
        sizeofcmds,
        flags,
        is_universal: false,
    })
}

// ------------------------------------------------------------ Windows PE ---

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeInfo {
    pub machine: u16,
    pub arch: String,
    pub num_sections: u16,
    pub is_pe32_plus: bool,
    pub subsystem: u16,
    pub section_names: Vec<String>,
}

pub fn inspect_pe(data: &[u8]) -> Result<PeInfo, String> {
    if !data.starts_with(b"MZ") || data.len() < 64 {
        return Err("not a PE executable (missing MZ header)".into());
    }
    let pe_off = read_u32_le(data, 60).ok_or("truncated e_lfanew")? as usize;
    if data.get(pe_off..pe_off + 4) != Some(b"PE\0\0") {
        return Err("missing PE\\0\\0 signature".into());
    }
    let machine = read_u16_le(data, pe_off + 4).ok_or("truncated COFF machine")?;
    let num_sections = read_u16_le(data, pe_off + 6).ok_or("truncated NumberOfSections")?;
    let opt_size = read_u16_le(data, pe_off + 20).ok_or("truncated SizeOfOptionalHeader")? as usize;
    let opt_off = pe_off + 24;
    if data.len() < opt_off + opt_size {
        return Err("truncated PE optional header".into());
    }
    let opt_magic = if opt_size >= 2 {
        read_u16_le(data, opt_off).unwrap_or(0)
    } else {
        0
    };
    let is_pe32_plus = opt_magic == 0x020b;
    let subsystem = if opt_size >= 70 {
        read_u16_le(data, opt_off + 68).unwrap_or(0)
    } else {
        0
    };
    let arch = match machine {
        0x8664 => "x86_64",
        0x014c => "x86",
        0xaa64 => "aarch64",
        _ => "other",
    }
    .to_owned();

    let sec_table_off = opt_off + opt_size;
    let mut section_names = Vec::new();
    for i in 0..num_sections as usize {
        let Some(entry) = data.get(sec_table_off + i * 40..sec_table_off + (i + 1) * 40) else {
            return Err("truncated PE section table".into());
        };
        let end = entry[..8].iter().position(|&b| b == 0).unwrap_or(8);
        section_names.push(String::from_utf8_lossy(&entry[..end]).into_owned());
    }

    Ok(PeInfo {
        machine,
        arch,
        num_sections,
        is_pe32_plus,
        subsystem,
        section_names,
    })
}

// ------------------------------------------------ ZIP / HAP / APK helpers ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipEntry {
    pub name: String,
    pub method: u16,
    pub comp_size: u32,
    pub uncomp_size: u32,
    pub local_header_off: u32,
}

/// Strictly bounds-checked ZIP central-directory parser matching `src/compat/zip_entries.hpp`.
pub fn parse_zip_entries(data: &[u8]) -> Result<Vec<ZipEntry>, String> {
    if data.len() < 22 {
        return Err("ZIP too short".into());
    }
    let lead = read_u32_le(data, 0).ok_or("truncated ZIP")?;
    if lead != 0x0403_4b50 && lead != 0x0605_4b50 {
        return Err("not a ZIP archive (bad lead magic)".into());
    }

    let search_start = data.len().saturating_sub(65_557);
    let mut eocd = None;
    let mut pos = data.len() - 22;
    loop {
        if read_u32_le(data, pos) == Some(0x0605_4b50) {
            let comment_len = read_u16_le(data, pos + 20).unwrap_or(0) as usize;
            if pos + 22 + comment_len == data.len() {
                eocd = Some(pos);
                break;
            }
        }
        if pos == search_start {
            break;
        }
        pos -= 1;
    }
    let eocd_pos = eocd.ok_or("missing ZIP EOCD record")?;
    let count = read_u16_le(data, eocd_pos + 10).ok_or("truncated EOCD")? as usize;
    let cd_size = read_u32_le(data, eocd_pos + 12).ok_or("truncated EOCD")? as usize;
    let cd_off = read_u32_le(data, eocd_pos + 16).ok_or("truncated EOCD")? as usize;
    let cd_end = cd_off
        .checked_add(cd_size)
        .filter(|&end| end <= data.len() && cd_size <= 16 * 1024 * 1024)
        .ok_or("ZIP central directory out of bounds")?;

    let mut entries = Vec::with_capacity(count.min(4096));
    let mut cur = cd_off;
    for _ in 0..count {
        if cur + 46 > cd_end {
            return Err("truncated ZIP central directory entry".into());
        }
        if read_u32_le(data, cur) != Some(0x0201_4b50) {
            return Err("corrupt ZIP central directory signature".into());
        }
        let method = read_u16_le(data, cur + 10).ok_or("truncated method")?;
        let comp_size = read_u32_le(data, cur + 20).ok_or("truncated comp_size")?;
        let uncomp_size = read_u32_le(data, cur + 24).ok_or("truncated uncomp_size")?;
        let name_len = read_u16_le(data, cur + 28).ok_or("truncated name_len")? as usize;
        let extra_len = read_u16_le(data, cur + 30).ok_or("truncated extra_len")? as usize;
        let comment_len = read_u16_le(data, cur + 32).ok_or("truncated comment_len")? as usize;
        let local_header_off = read_u32_le(data, cur + 42).ok_or("truncated local_off")?;

        let name_end = cur + 46 + name_len;
        let next = name_end + extra_len + comment_len;
        if next > cd_end {
            return Err("ZIP entry extends past central directory".into());
        }
        let name = String::from_utf8_lossy(&data[cur + 46..name_end]).into_owned();
        entries.push(ZipEntry {
            name,
            method,
            comp_size,
            uncomp_size,
            local_header_off,
        });
        cur = next;
    }
    Ok(entries)
}

pub fn extract_zip_entry(data: &[u8], entry: &ZipEntry) -> Result<Vec<u8>, String> {
    let lh = entry.local_header_off as usize;
    if lh + 30 > data.len() || read_u32_le(data, lh) != Some(0x0403_4b50) {
        return Err("invalid ZIP local file header".into());
    }
    let name_len = read_u16_le(data, lh + 26).ok_or("truncated local name_len")? as usize;
    let extra_len = read_u16_le(data, lh + 28).ok_or("truncated local extra_len")? as usize;
    let payload_start = lh
        .checked_add(30 + name_len + extra_len)
        .ok_or("ZIP offset overflow")?;
    let payload_end = payload_start
        .checked_add(entry.comp_size as usize)
        .filter(|&end| end <= data.len())
        .ok_or("ZIP entry payload out of bounds")?;
    let raw = &data[payload_start..payload_end];
    match entry.method {
        0 => Ok(raw.to_vec()),
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, 16 * 1024 * 1024)
            .map_err(|e| format!("deflate decompression failed: {e:?}")),
        m => Err(format!("unsupported ZIP compression method: {m}")),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OhosPackageInfo {
    pub has_module_json: bool,
    pub has_config_json: bool,
    pub has_pack_info: bool,
    pub has_abc_bytecode: bool,
    pub bundle_name: Option<String>,
    pub module_name: Option<String>,
    pub entry_count: usize,
}

/// Inspect an OpenHarmony `.hap`, `.hsp`, or `.app` archive.
pub fn inspect_ohos_package(data: &[u8]) -> Result<OhosPackageInfo, String> {
    let entries = parse_zip_entries(data)?;
    let has_module_json = entries.iter().any(|e| e.name == "module.json");
    let has_config_json = entries.iter().any(|e| e.name == "config.json");
    let has_pack_info = entries.iter().any(|e| e.name == "pack.info");
    let has_abc_bytecode = entries.iter().any(|e| e.name.ends_with(".abc"));
    if !has_module_json && !has_config_json && !has_pack_info {
        return Err("ZIP is not a valid OpenHarmony package (missing module.json/config.json/pack.info)".into());
    }

    let mut bundle_name = None;
    let mut module_name = None;
    if let Some(m) = entries.iter().find(|e| e.name == "module.json") {
        if let Ok(bytes) = extract_zip_entry(data, m) {
            let text = String::from_utf8_lossy(&bytes);
            bundle_name = extract_json_string_field(&text, "bundleName");
            module_name = extract_json_string_field(&text, "name");
        }
    }

    Ok(OhosPackageInfo {
        has_module_json,
        has_config_json,
        has_pack_info,
        has_abc_bytecode,
        bundle_name,
        module_name,
        entry_count: entries.len(),
    })
}

fn extract_json_string_field(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let pos = json.find(&needle)?;
    let rest = &json[pos + needle.len()..];
    let colon = rest.find(':')?;
    let val = rest[colon + 1..].trim_start();
    let val = val.strip_prefix('"')?;
    let end = val.find('"')?;
    Some(val[..end].to_owned())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApkInfo {
    pub has_manifest: bool,
    pub manifest_is_axml: bool,
    pub has_resources_arsc: bool,
    pub dex_files: Vec<String>,
    pub native_abis: Vec<String>,
    pub entry_count: usize,
}

/// Inspect an Android `.apk` archive (checks `AndroidManifest.xml` AXML magic, DEX files, ABIs).
pub fn inspect_apk(data: &[u8]) -> Result<ApkInfo, String> {
    let entries = parse_zip_entries(data)?;
    let Some(manifest) = entries.iter().find(|e| e.name == "AndroidManifest.xml") else {
        return Err("ZIP is not an Android APK (missing AndroidManifest.xml)".into());
    };
    let manifest_is_axml = extract_zip_entry(data, manifest)
        .ok()
        .and_then(|b| read_u32_le(&b, 0))
        .is_some_and(|magic| magic == 0x0008_0003); // RES_XML_TYPE

    let mut dex_files = Vec::new();
    let mut native_abis = Vec::new();
    for e in &entries {
        if e.name.ends_with(".dex") && !e.name.contains('/') {
            dex_files.push(e.name.clone());
        }
        if let Some(rest) = e.name.strip_prefix("lib/") {
            if let Some((abi, _)) = rest.split_once('/') {
                if !native_abis.iter().any(|a| a == abi) {
                    native_abis.push(abi.to_owned());
                }
            }
        }
    }
    dex_files.sort();
    native_abis.sort();

    Ok(ApkInfo {
        has_manifest: true,
        manifest_is_axml,
        has_resources_arsc: entries.iter().any(|e| e.name == "resources.arsc"),
        dex_files,
        native_abis,
        entry_count: entries.len(),
    })
}

pub fn inspect_file_header(path: &std::path::Path) -> Result<String, String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("open failed: {e}"))?;
    let mut buf = Vec::new();
    f.by_ref()
        .take(64 * 1024 * 1024)
        .read_to_end(&mut buf)
        .map_err(|e| format!("read failed: {e}"))?;
    if buf.starts_with(b"\x7fELF") {
        return Ok(format!("elf64: {:?}", inspect_elf64(&buf)?));
    }
    if buf.starts_with(b"MZ") {
        return Ok(format!("pe: {:?}", inspect_pe(&buf)?));
    }
    if let Ok(m) = inspect_macho64(&buf) {
        return Ok(format!("macho64: {m:?}"));
    }
    if let Ok(apk) = inspect_apk(&buf) {
        return Ok(format!("apk: {apk:?}"));
    }
    if let Ok(hap) = inspect_ohos_package(&buf) {
        return Ok(format!("ohos: {hap:?}"));
    }
    Err("unrecognized executable or package format".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal valid stored (uncompressed) ZIP buffer for testing.
    fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for &(name, content) in files {
            let local_off = out.len() as u32;
            out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes()); // stored
            out.extend_from_slice(&0u32.to_le_bytes()); // time/date
            out.extend_from_slice(&0u32.to_le_bytes()); // crc
            out.extend_from_slice(&(content.len() as u32).to_le_bytes());
            out.extend_from_slice(&(content.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(content);

            cd.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes()); // stored
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&(content.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(content.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes()); // extra
            cd.extend_from_slice(&0u16.to_le_bytes()); // comment
            cd.extend_from_slice(&0u16.to_le_bytes()); // disk
            cd.extend_from_slice(&0u16.to_le_bytes()); // iattr
            cd.extend_from_slice(&0u32.to_le_bytes()); // eattr
            cd.extend_from_slice(&local_off.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_off = out.len() as u32;
        let cd_size = cd.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    #[test]
    fn inspects_elf64_header() {
        let mut elf = vec![0u8; 64];
        elf[0..4].copy_from_slice(b"\x7fELF");
        elf[4] = 2; // 64-bit
        elf[5] = 1; // LE
        elf[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
        elf[18..20].copy_from_slice(&183u16.to_le_bytes()); // EM_AARCH64
        elf[24..32].copy_from_slice(&0x401000u64.to_le_bytes());
        let info = inspect_elf64(&elf).unwrap();
        assert_eq!(info.arch, "aarch64");
        assert_eq!(info.entry_point, 0x401000);
        assert!(inspect_elf64(&elf[..16]).is_err());
    }

    #[test]
    fn inspects_macho64_and_universal() {
        let mut m = vec![0u8; 64];
        m[0..4].copy_from_slice(&MH_MAGIC_64.to_le_bytes());
        m[4..8].copy_from_slice(&CPU_TYPE_ARM64.to_le_bytes());
        m[12..16].copy_from_slice(&2u32.to_le_bytes()); // MH_EXECUTE
        m[16..20].copy_from_slice(&1u32.to_le_bytes());
        m[20..24].copy_from_slice(&16u32.to_le_bytes());
        let info = inspect_macho64(&m).unwrap();
        assert_eq!(info.arch, "arm64");
        assert!(!info.is_universal);

        let mut fat = vec![0u8; 28];
        fat[0..4].copy_from_slice(&FAT_MAGIC.to_be_bytes());
        fat[4..8].copy_from_slice(&1u32.to_be_bytes());
        fat[8..12].copy_from_slice(&CPU_TYPE_X86_64.to_be_bytes());
        let finfo = inspect_macho64(&fat).unwrap();
        assert!(finfo.is_universal);
        assert_eq!(finfo.arch, "x86_64");
    }

    #[test]
    fn inspects_pe_header() {
        let mut pe = vec![0u8; 256];
        pe[0..2].copy_from_slice(b"MZ");
        pe[60..64].copy_from_slice(&64u32.to_le_bytes());
        pe[64..68].copy_from_slice(b"PE\0\0");
        pe[68..70].copy_from_slice(&0x8664u16.to_le_bytes()); // x86_64
        pe[70..72].copy_from_slice(&1u16.to_le_bytes()); // 1 section
        pe[84..86].copy_from_slice(&112u16.to_le_bytes()); // opt hdr size
        pe[88..90].copy_from_slice(&0x020bu16.to_le_bytes()); // PE32+
        pe[156..158].copy_from_slice(&2u16.to_le_bytes()); // GUI subsystem
        pe[200..205].copy_from_slice(b".text");
        let info = inspect_pe(&pe).unwrap();
        assert_eq!(info.arch, "x86_64");
        assert!(info.is_pe32_plus);
        assert_eq!(info.subsystem, 2);
        assert_eq!(info.section_names, vec![".text"]);
    }

    #[test]
    fn inspects_ohos_hap_and_android_apk() {
        let hap = make_zip(&[
            (
                "module.json",
                br#"{"app":{"bundleName":"com.example.finn"},"module":{"name":"entry"}}"#,
            ),
            ("ets/modules.abc", b"PANDA"),
        ]);
        let hinfo = inspect_ohos_package(&hap).unwrap();
        assert!(hinfo.has_module_json);
        assert!(hinfo.has_abc_bytecode);
        assert_eq!(hinfo.bundle_name.as_deref(), Some("com.example.finn"));
        assert_eq!(hinfo.module_name.as_deref(), Some("entry"));

        let mut axml = vec![0u8; 16];
        axml[0..4].copy_from_slice(&0x0008_0003u32.to_le_bytes());
        let apk = make_zip(&[
            ("AndroidManifest.xml", &axml),
            ("classes.dex", b"dex\n039\0"),
            ("resources.arsc", b"arsc"),
            ("lib/arm64-v8a/libapp.so", b"\x7fELF"),
        ]);
        let ainfo = inspect_apk(&apk).unwrap();
        assert!(ainfo.has_manifest);
        assert!(ainfo.manifest_is_axml);
        assert!(ainfo.has_resources_arsc);
        assert_eq!(ainfo.dex_files, vec!["classes.dex"]);
        assert_eq!(ainfo.native_abis, vec!["arm64-v8a"]);
    }
}
