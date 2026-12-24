#![forbid(unsafe_code)]

use finn_recovery::{
    detect_firmware_mode, detect_oses, find_best_free_region, find_best_shrinkable_partition,
    install_esp_bytes, is_ab_partition, is_low_storage_tier, minimum_install_bytes,
    parse_lsblk_json, parse_parted_free_regions, plan_disk_create_partition,
    plan_disk_delete_partition, plan_disk_op, plan_disk_wipe_gpt, plan_disk_wipe_mbr, plan_install,
    sha512_file_hex, sha512_hex, verify_offline_image, BootloaderStrategy, DiskInfo, DiskOpKind,
    EspAction, FirmwareMode, FreeRegion, HostEnvironment, InstallMode, InstallRequest,
    OfflineImageInfo, OfflineImageKind, OsKind, PartitionInfo, PartitionTableKind,
    ESP_SPACIOUS_MIN_BYTES, GB_DECIMAL, GIB, LOW_STORAGE_THRESHOLD_BYTES, MIB,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TMP_ID: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(tag: &str) -> Self {
        let id = NEXT_TMP_ID.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "finn-recovery-parity-{}-{}-{}",
            tag,
            std::process::id(),
            id
        ));
        fs::create_dir(&path).expect("create isolated test temp directory");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn uefi_env() -> HostEnvironment {
    HostEnvironment {
        firmware: FirmwareMode::Uefi,
        image: OfflineImageInfo::default(),
    }
}

fn bios_env() -> HostEnvironment {
    HostEnvironment {
        firmware: FirmwareMode::LegacyBios,
        image: OfflineImageInfo::default(),
    }
}

fn desktop_gpt_disk() -> DiskInfo {
    let mut esp = PartitionInfo {
        name: "nvme0n1p1".into(),
        path: "/dev/nvme0n1p1".into(),
        parent_disk: "/dev/nvme0n1".into(),
        part_number: 1,
        start_bytes: MIB,
        size_bytes: 512 * MIB,
        fs_avail_bytes: 400 * MIB,
        fstype: "vfat".into(),
        parttype: "c12a7328-f81f-11d2-ba4b-00a0c93ec93b".into(),
        is_esp: true,
        shrink_reason: "EFI System Partition cannot be shrunk".into(),
        ..Default::default()
    };
    esp.os_kind = OsKind::None;

    let win = PartitionInfo {
        name: "nvme0n1p2".into(),
        path: "/dev/nvme0n1p2".into(),
        parent_disk: "/dev/nvme0n1".into(),
        part_number: 2,
        start_bytes: 513 * MIB,
        size_bytes: 200 * GIB,
        fs_avail_bytes: 120 * GIB,
        fstype: "ntfs".into(),
        label: "Windows".into(),
        can_shrink: true,
        min_size_bytes: 84 * GIB,
        os_kind: OsKind::Windows,
        os_name: "Windows".into(),
        ..Default::default()
    };

    let finn = PartitionInfo {
        name: "nvme0n1p3".into(),
        path: "/dev/nvme0n1p3".into(),
        parent_disk: "/dev/nvme0n1".into(),
        part_number: 3,
        start_bytes: 201 * GIB,
        size_bytes: 60 * GIB,
        fs_avail_bytes: 40 * GIB,
        fstype: "ext4".into(),
        label: "FINNOS".into(),
        partlabel: "FINNOS".into(),
        can_shrink: true,
        min_size_bytes: 24 * GIB,
        os_kind: OsKind::FinnOS,
        os_name: "FinnOS".into(),
        ..Default::default()
    };

    DiskInfo {
        name: "nvme0n1".into(),
        path: "/dev/nvme0n1".into(),
        model: "Test NVMe".into(),
        transport: "nvme".into(),
        rotational: false,
        rotational_known: true,
        size_bytes: 500 * GIB,
        table_kind: PartitionTableKind::Gpt,
        esp_partition_path: "/dev/nvme0n1p1".into(),
        esp_size_bytes: 512 * MIB,
        esp_free_bytes: 400 * MIB,
        esp_formatted: true,
        primary_part_count: 3,
        partitions: vec![esp, win, finn],
        free_regions: vec![FreeRegion {
            start_bytes: 262 * GIB,
            end_bytes: 499 * GIB,
            size_bytes: 237 * GIB,
            inside_extended: false,
        }],
        ..Default::default()
    }
}

fn live_usb_disk() -> DiskInfo {
    DiskInfo {
        name: "sdb".into(),
        path: "/dev/sdb".into(),
        model: "Live USB".into(),
        transport: "usb".into(),
        rotational: false,
        rotational_known: true,
        size_bytes: 16 * GB_DECIMAL,
        table_kind: PartitionTableKind::Mbr,
        removable: true,
        is_live_medium: true,
        primary_part_count: 1,
        partitions: vec![PartitionInfo {
            name: "sdb1".into(),
            path: "/dev/sdb1".into(),
            parent_disk: "/dev/sdb".into(),
            part_number: 1,
            size_bytes: 15 * GIB,
            fstype: "ext4".into(),
            can_shrink: false,
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn assert_no_oobe_flags(args: &[String]) {
    for arg in args {
        let lower = arg.to_ascii_lowercase();
        for forbidden in ["user", "password", "hostname", "timezone", "wifi", "locale"] {
            assert!(
                !lower.contains(forbidden),
                "install plan leaked OOBE setting {forbidden} in arg {arg}"
            );
        }
    }
}

#[test]
fn firmware_detection_and_enum_identifiers() {
    let dir = TempDir::new("efi");
    assert_eq!(detect_firmware_mode(dir.path()), FirmwareMode::Uefi);
    assert_eq!(
        detect_firmware_mode(&dir.path().join("missing-efi-dir")),
        FirmwareMode::LegacyBios
    );

    assert_eq!(OsKind::None.id(), "none");
    assert_eq!(OsKind::FinnOS.id(), "finnos");
    assert_eq!(OsKind::Windows.id(), "windows");
    assert_eq!(OsKind::MacOS.id(), "macos");
    assert_eq!(OsKind::Linux.id(), "linux");
    assert_eq!(OsKind::FinnOS.label(), "FinnOS");
    assert_eq!(OsKind::MacOS.label(), "macOS");

    assert_eq!(FirmwareMode::Uefi.id(), "uefi");
    assert_eq!(FirmwareMode::LegacyBios.id(), "bios");
    assert_eq!(FirmwareMode::Uefi.label(), "UEFI");
    assert_eq!(FirmwareMode::LegacyBios.label(), "Legacy BIOS");

    assert_eq!(PartitionTableKind::None.id(), "none");
    assert_eq!(PartitionTableKind::Gpt.id(), "gpt");
    assert_eq!(PartitionTableKind::Mbr.id(), "mbr");
    assert_eq!(PartitionTableKind::Gpt.label(), "GPT");
    assert_eq!(PartitionTableKind::Mbr.label(), "MBR");

    assert_eq!(EspAction::None.id(), "none");
    assert_eq!(EspAction::UseExistingAtBoot.id(), "use_existing_boot");
    assert_eq!(
        EspAction::UseExistingAtBootEfi.id(),
        "use_existing_boot_efi"
    );
    assert_eq!(EspAction::FormatExistingEsp.id(), "format_existing_esp");
    assert_eq!(
        EspAction::CreateNewEspFromFreeSpace.id(),
        "create_new_esp_free_space"
    );
    assert_eq!(EspAction::SplitTargetForEsp.id(), "split_target_for_esp");
    assert_eq!(
        EspAction::CreateNewTableWithEsp.id(),
        "create_new_table_with_esp"
    );

    assert_eq!(BootloaderStrategy::SystemdBoot.id(), "systemd-boot");
    assert_eq!(BootloaderStrategy::GrubUefi.id(), "grub-uefi");
    assert_eq!(BootloaderStrategy::GrubBios.id(), "grub-bios");
    assert_eq!(
        BootloaderStrategy::HybridUefiAndBios.id(),
        "hybrid-uefi-bios"
    );
}

#[test]
fn low_storage_tier_classification_and_capacity_floors() {
    let emmc_8gb = DiskInfo {
        name: "mmcblk0".into(),
        path: "/dev/mmcblk0".into(),
        transport: "MMC".into(),
        size_bytes: 8 * GB_DECIMAL,
        ..Default::default()
    };
    assert!(is_low_storage_tier(&emmc_8gb));
    assert_eq!(minimum_install_bytes(&emmc_8gb), 8 * GB_DECIMAL);
    assert_eq!(install_esp_bytes(&emmc_8gb), 256 * MIB);

    let sd_32gb = DiskInfo {
        name: "mmcblk1".into(),
        path: "/dev/mmcblk1".into(),
        transport: "sd".into(),
        size_bytes: 32 * GB_DECIMAL,
        ..Default::default()
    };
    assert!(is_low_storage_tier(&sd_32gb));

    let emmc_64gib = DiskInfo {
        size_bytes: LOW_STORAGE_THRESHOLD_BYTES,
        ..emmc_8gb.clone()
    };
    assert!(!is_low_storage_tier(&emmc_64gib));
    assert_eq!(minimum_install_bytes(&emmc_64gib), 12 * GIB);
    assert_eq!(install_esp_bytes(&emmc_64gib), 512 * MIB);

    // USB flash under 64 GiB qualifies only when rota is known false.
    let usb_flash = DiskInfo {
        name: "sdb".into(),
        path: "/dev/sdb".into(),
        transport: "usb".into(),
        rotational: false,
        rotational_known: true,
        size_bytes: 16 * GB_DECIMAL,
        ..Default::default()
    };
    assert!(is_low_storage_tier(&usb_flash));

    let usb_hdd = DiskInfo {
        rotational: true,
        rotational_known: true,
        ..usb_flash.clone()
    };
    assert!(!is_low_storage_tier(&usb_hdd));

    let usb_unknown_rota = DiskInfo {
        rotational: false,
        rotational_known: false,
        ..usb_flash.clone()
    };
    assert!(!is_low_storage_tier(&usb_unknown_rota));

    let small_nvme = DiskInfo {
        name: "nvme0n1".into(),
        path: "/dev/nvme0n1".into(),
        transport: "nvme".into(),
        rotational: false,
        rotational_known: true,
        size_bytes: 10 * GIB,
        ..Default::default()
    };
    assert!(!is_low_storage_tier(&small_nvme));

    let zero_size_mmc = DiskInfo {
        size_bytes: 0,
        ..emmc_8gb.clone()
    };
    assert!(!is_low_storage_tier(&zero_size_mmc));

    // Exact 8 GB eMMC fits single-system CleanErase with a 256 MiB ESP,
    // while 7 GB eMMC, 10 GiB NVMe, zero-capacity media, and A/B on 8 GB fail.
    let ok_req = InstallRequest {
        mode: InstallMode::CleanErase,
        target_disk: "/dev/mmcblk0".into(),
        confirmed: true,
        ..Default::default()
    };
    let ok_plan = plan_install(&ok_req, std::slice::from_ref(&emmc_8gb), &uefi_env());
    assert!(ok_plan.valid, "unexpected error: {}", ok_plan.error);
    assert!(ok_plan
        .finn_install_args
        .windows(2)
        .any(|w| w == ["--esp-mb", "256"]));
    assert_no_oobe_flags(&ok_plan.finn_install_args);

    let tiny_emmc = DiskInfo {
        size_bytes: 7 * GB_DECIMAL,
        ..emmc_8gb.clone()
    };
    assert!(!plan_install(&ok_req, &[tiny_emmc], &uefi_env()).valid);
    assert!(!plan_install(&ok_req, &[zero_size_mmc], &uefi_env()).valid);

    let ab_req = InstallRequest {
        mode: InstallMode::CleanEraseAB,
        ..ok_req.clone()
    };
    assert!(!plan_install(&ab_req, &[emmc_8gb], &uefi_env()).valid);

    let nvme_req = InstallRequest {
        target_disk: "/dev/nvme0n1".into(),
        ..ok_req
    };
    assert!(!plan_install(&nvme_req, &[small_nvme], &uefi_env()).valid);
}

#[test]
fn lsblk_parsing_filters_virtual_devices_and_validates_esp_identity() {
    let json = r#"{
      "blockdevices": [
        { "name": "loop0", "type": "loop", "size": 1000000 },
        { "name": "loop1", "type": "disk", "size": 1000000 },
        { "name": "zram0", "type": "disk", "size": 4294967296 },
        { "name": "sr0", "type": "rom", "size": 2000000000 },
        {
          "name": "sda",
          "size": "120000000000",
          "type": "disk",
          "pttype": "dos",
          "ro": "0",
          "rm": "no",
          "tran": "sata",
          "rota": "1",
          "children": [
            {
              "name": "sda1",
              "size": 104857600,
              "fstype": "vfat",
              "parttype": "0x0c",
              "label": "EFI"
            },
            {
              "name": "sda2",
              "size": 53687091200,
              "fstype": "ext4",
              "parttype": "0x83",
              "label": "FINNOS_RECOVERY"
            },
            {
              "name": "sda3",
              "size": 50000000000,
              "parttype": "0x0f"
            },
            {
              "name": "sda5",
              "size": 30000000000,
              "fstype": "ext4",
              "fsavail": 20000000000,
              "label": "Fedora"
            }
          ]
        },
        {
          "name": "nvme0n1",
          "path": "/dev/nvme0n1",
          "size": 512000000000,
          "type": "disk",
          "pttype": "gpt",
          "ro": false,
          "rm": false,
          "tran": "nvme",
          "rota": 0,
          "children": [
            {
              "name": "nvme0n1p1",
              "size": 2097152,
              "parttype": "21686148-6449-6E6F-744E-656564454649"
            },
            {
              "name": "nvme0n1p2",
              "size": 536870912,
              "fstype": "vfat",
              "parttype": "C12A7328-F81F-11D2-BA4B-00A0C93EC93B",
              "fsavail": 400000000
            },
            {
              "name": "nvme0n1p3",
              "size": 85899345920,
              "fstype": "apfs",
              "partlabel": "Apple APFS"
            },
            {
              "name": "nvme0n1p4",
              "size": 107374182400,
              "fstype": "ext4",
              "partlabel": "FINNOS",
              "fsavail": 53687091200
            },
            {
              "name": "nvme0n1p5",
              "size": 42949672960,
              "fstype": "ntfs",
              "label": "Windows",
              "fsavail": 2147483648
            }
          ]
        },
        {
          "name": "sdc",
          "size": 16000000000,
          "type": "disk",
          "pttype": "mbr",
          "ro": 1,
          "rm": "true",
          "tran": "usb"
        }
      ]
    }"#;

    let disks = parse_lsblk_json(json, "sdc").expect("parse valid lsblk JSON");
    assert_eq!(disks.len(), 3);

    // FAT32 data partition labeled EFI on MBR 0x0c must stay non-ESP.
    let sda = &disks[0];
    assert_eq!(sda.path, "/dev/sda");
    assert_eq!(sda.table_kind, PartitionTableKind::Mbr);
    assert!(sda.rotational_known && sda.rotational);
    assert!(sda.esp_partition_path.is_empty());
    assert!(!sda.partitions[0].is_esp);
    assert!(sda.partitions[1].is_recovery_part);
    assert!(sda.has_extended_part);
    assert_eq!(sda.extended_part_number, 3);
    assert_eq!(sda.primary_part_count, 3);
    assert!(sda.partitions[3].is_logical);
    assert_eq!(sda.partitions[3].part_number, 5);
    assert_eq!(sda.partitions[3].os_kind, OsKind::Linux);

    let nvme = &disks[1];
    assert_eq!(nvme.table_kind, PartitionTableKind::Gpt);
    assert!(nvme.has_bios_boot);
    assert!(nvme.partitions[0].is_bios_boot);
    assert_eq!(nvme.esp_partition_path, "/dev/nvme0n1p2");
    assert!(nvme.esp_formatted);
    assert!(nvme.partitions[1].is_esp);
    assert!(!nvme.partitions[1].can_shrink);
    assert!(nvme.partitions[1].shrink_reason.contains("EFI"));
    assert_eq!(nvme.partitions[2].os_kind, OsKind::MacOS);
    assert!(!nvme.partitions[2].can_shrink);
    assert!(nvme.partitions[2].shrink_reason.contains("APFS"));
    assert_eq!(nvme.partitions[3].os_kind, OsKind::FinnOS);
    assert!(nvme.partitions[3].can_shrink);
    // Almost-full NTFS volume (only 2 GiB free) cannot safely give up 12 GiB.
    assert_eq!(nvme.partitions[4].os_kind, OsKind::Windows);
    assert!(!nvme.partitions[4].can_shrink);
    assert!(nvme.partitions[4].shrink_reason.contains("Insufficient"));

    let best_shrink = find_best_shrinkable_partition(nvme).expect("find shrinkable partition");
    assert_eq!(best_shrink.path, "/dev/nvme0n1p4");

    // Live medium matches bare disk name and preserves read-only + unknown rota.
    let sdc = &disks[2];
    assert!(sdc.is_live_medium);
    assert!(sdc.read_only);
    assert!(sdc.removable);
    assert!(!sdc.rotational_known);

    let oses = detect_oses(&disks);
    assert!(oses
        .iter()
        .any(|o| o.kind == OsKind::FinnOS && o.partition_path == "/dev/nvme0n1p4"));
    assert!(oses
        .iter()
        .any(|o| o.kind == OsKind::MacOS && o.partition_path == "/dev/nvme0n1p3"));
    assert!(oses.iter().any(|o| {
        o.kind == OsKind::Windows
            && o.partition_path == "/dev/nvme0n1p5"
            && o.efi_loader_path == r"\EFI\Microsoft\Boot\bootmgfw.efi"
            && o.esp_path == "/dev/nvme0n1p2"
    }));
    assert!(!oses.iter().any(|o| o.partition_path == "/dev/nvme0n1p2"));

    assert!(parse_lsblk_json("{invalid", "").is_err());
    assert!(parse_lsblk_json(r#"{"other":[]}"#, "").is_err());
}

#[test]
fn lsblk_shrink_floor_falls_back_conservatively_when_fsavail_is_unknown() {
    let json = r#"{
      "blockdevices": [{
        "name": "sda",
        "size": 107374182400,
        "type": "disk",
        "pttype": "gpt",
        "children": [
          { "name": "sda1", "size": 32212254720, "fstype": "ext4" },
          { "name": "sda2", "size": 21474836480, "fstype": "ext4" }
        ]
      }]
    }"#;
    let disks = parse_lsblk_json(json, "").unwrap();
    let p1 = &disks[0].partitions[0];
    assert!(p1.can_shrink);
    assert_eq!(p1.min_size_bytes, p1.size_bytes / 2);

    let p2 = &disks[0].partitions[1];
    assert!(!p2.can_shrink);
}

#[test]
fn parted_free_region_parsing_and_best_region_selection() {
    let output = "BYT;
/dev/sda:500107862016B:scsi:512:512:gpt:Test Disk:;
1:1048576B:537919487B:536870912B:fat32:EFI:boot, esp;
1:537919488B:11275337727B:10737418240B:free;
2:11275337728B:118649520127B:107374182400B:ntfs:Windows:;
1:118649520128B:333397884927B:214748364800B:free;
1:500B:400B:100B:free;
1:1000B:2000B:0B:free;
1:bad:2000B:1000B:free;
";
    let regions = parse_parted_free_regions(output);
    assert_eq!(regions.len(), 2);
    assert_eq!(regions[0].size_bytes, 10 * GIB);
    assert_eq!(regions[0].end_bytes, 11275337728);
    assert_eq!(
        regions[0].end_bytes - regions[0].start_bytes,
        regions[0].size_bytes
    );
    assert_eq!(regions[1].size_bytes, 200 * GIB);
    assert_eq!(regions[1].end_bytes, 333397884928);
    assert_eq!(
        regions[1].end_bytes - regions[1].start_bytes,
        regions[1].size_bytes
    );

    let mut disk = desktop_gpt_disk();
    disk.free_regions = regions;
    let best = find_best_free_region(&disk, 12 * GIB).expect("select largest qualifying gap");
    assert_eq!(best.size_bytes, 200 * GIB);
    assert!(find_best_free_region(&disk, 250 * GIB).is_none());
}

#[test]
fn parted_free_regions_round_trip_with_bios_boot_gap_checks() {
    // Rejects gaps under 4 MiB, mismatched size, missing B suffix, extra cols, and last == u64::MAX.
    let max = u64::MAX;
    let start_4m = 262 * GIB;
    let size_4m = 4 * MIB;
    let last_4m = start_4m + size_4m - 1;
    let sub_4m_size = 4 * MIB - 1;
    let sub_4m_last = start_4m + sub_4m_size - 1;
    let parted = format!(
        "BYT;\n\
         /dev/nvme0n1:536870912000B:nvme:512:512:gpt:Test:;\n\
         1:{start_4m}B:{sub_4m_last}B:{sub_4m_size}B:free;\n\
         1:{start_4m}B:{last_4m}B:{}B:free;\n\
         1:{start_4m}:{last_4m}:{size_4m}:free;\n\
         1:{start_4m}B:{last_4m}B:{size_4m}B:free:extra;\n\
         1:0B:{max}B:{max}B:free;\n\
         1:{start_4m}B:{last_4m}B:{size_4m}B:free;\n",
        size_4m - 1
    );

    let regions = parse_parted_free_regions(&parted);
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].start_bytes, start_4m);
    assert_eq!(regions[0].end_bytes, start_4m + size_4m);
    assert_eq!(regions[0].size_bytes, size_4m);

    // Parsed exclusive end_bytes round-trips cleanly into GPT Legacy BIOS gap verification.
    let mut disk = desktop_gpt_disk();
    disk.has_bios_boot = false;
    disk.free_regions = regions;
    for mode in [
        InstallMode::RepairBootloader,
        InstallMode::ReinstallPreserveData,
    ] {
        let req = InstallRequest {
            mode,
            target_disk: disk.path.clone(),
            target_partition: "/dev/nvme0n1p3".into(),
            ..Default::default()
        };
        let plan = plan_install(&req, std::slice::from_ref(&disk), &bios_env());
        assert!(
            plan.valid && plan.need_bios_boot,
            "expected valid BIOS plan for {mode:?}: {}",
            plan.error
        );
    }

    // Sub-4 MiB parted output yields no parsed regions and blocks missing BIOS Boot plans.
    let only_small = format!("BYT;\n1:{start_4m}B:{sub_4m_last}B:{sub_4m_size}B:free;\n");
    disk.free_regions = parse_parted_free_regions(&only_small);
    assert!(disk.free_regions.is_empty());
    let repair_req = InstallRequest {
        mode: InstallMode::RepairBootloader,
        target_disk: disk.path.clone(),
        target_partition: "/dev/nvme0n1p3".into(),
        ..Default::default()
    };
    assert!(!plan_install(&repair_req, std::slice::from_ref(&disk), &bios_env()).valid);
}

#[test]
fn sha512_vectors_and_offline_image_verification_paths() {
    // Official FIPS 180-4 SHA-512 test vectors.
    assert_eq!(
        sha512_hex(b""),
        concat!(
            "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce",
            "47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e"
        )
    );
    assert_eq!(
        sha512_hex(b"abc"),
        concat!(
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a",
            "2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        )
    );

    let tmp = TempDir::new("image-verify");

    let mut missing = OfflineImageInfo::default();
    assert!(!verify_offline_image(&mut missing));
    assert!(missing.integrity_checked && !missing.integrity_ok);

    let mut absent_path = OfflineImageInfo {
        found: true,
        kind: OfflineImageKind::SquashfsFile,
        source_path: tmp
            .path()
            .join("does-not-exist.sfs")
            .to_string_lossy()
            .into(),
        ..Default::default()
    };
    assert!(!verify_offline_image(&mut absent_path));

    let live_dir = tmp.path().join("airootfs");
    fs::create_dir_all(&live_dir).unwrap();
    let mut live_info = OfflineImageInfo {
        found: true,
        kind: OfflineImageKind::LiveSquashfsRoot,
        source_path: live_dir.to_string_lossy().into(),
        ..Default::default()
    };
    assert!(verify_offline_image(&mut live_info));
    assert!(live_info.integrity_ok);

    let not_a_dir = tmp.path().join("plain-file");
    fs::write(&not_a_dir, b"x").unwrap();
    live_info.source_path = not_a_dir.to_string_lossy().into();
    assert!(!verify_offline_image(&mut live_info));

    // Directory masquerading as a squashfs file must fail.
    let mut dir_as_file = OfflineImageInfo {
        found: true,
        kind: OfflineImageKind::SquashfsFile,
        source_path: live_dir.to_string_lossy().into(),
        ..Default::default()
    };
    assert!(!verify_offline_image(&mut dir_as_file));

    // Empty file must fail.
    let empty_img = tmp.path().join("empty.sfs");
    fs::write(&empty_img, b"").unwrap();
    let mut empty_info = OfflineImageInfo {
        found: true,
        kind: OfflineImageKind::RecoveryPartitionSquashfs,
        source_path: empty_img.to_string_lossy().into(),
        ..Default::default()
    };
    assert!(!verify_offline_image(&mut empty_info));
    assert!(empty_info.integrity_detail.contains("empty"));

    // Valid payload without sidecar passes size verification.
    let img = tmp.path().join("finnos.tar.zst");
    let payload = b"offline-rootfs-archive-payload-for-parity-tests";
    fs::write(&img, payload).unwrap();
    assert_eq!(sha512_file_hex(&img).unwrap(), sha512_hex(payload));

    let mut info = OfflineImageInfo {
        found: true,
        kind: OfflineImageKind::RootfsTarball,
        source_path: img.to_string_lossy().into(),
        ..Default::default()
    };
    assert!(verify_offline_image(&mut info));
    assert_eq!(info.size_bytes, payload.len() as u64);

    // Missing sidecar fails explicitly.
    info.checksum_path = tmp.path().join("missing.sha512").to_string_lossy().into();
    assert!(!verify_offline_image(&mut info));

    // Malformed sidecar fails explicitly.
    let sha_path = tmp.path().join("finnos.tar.zst.sha512");
    fs::write(
        &sha_path,
        "not-a-128-char-hex-digest  finnos.tar.zst
",
    )
    .unwrap();
    info.checksum_path = sha_path.to_string_lossy().into();
    assert!(!verify_offline_image(&mut info));

    // Uppercase hex sidecar succeeds.
    let upper_digest = sha512_hex(payload).to_ascii_uppercase();
    fs::write(
        &sha_path,
        format!(
            "{upper_digest}  finnos.tar.zst
"
        ),
    )
    .unwrap();
    assert!(verify_offline_image(&mut info));
    assert!(info.integrity_ok);

    // Tampering blocks installation planning.
    fs::write(&img, b"tampered-offline-rootfs-archive-payload-for-test").unwrap();
    assert!(!verify_offline_image(&mut info));
    let bad_env = HostEnvironment {
        firmware: FirmwareMode::Uefi,
        image: info,
    };
    let req = InstallRequest {
        mode: InstallMode::CleanErase,
        target_disk: "/dev/nvme0n1".into(),
        confirmed: true,
        ..Default::default()
    };
    let plan = plan_install(&req, &[desktop_gpt_disk()], &bad_env);
    assert!(!plan.valid);
    assert!(plan.error.contains("integrity"));
}

#[test]
fn global_safety_guards_reject_online_missing_live_and_readonly_targets() {
    let disk = desktop_gpt_disk();
    let live = live_usb_disk();
    let mut ro = desktop_gpt_disk();
    ro.name = "nvme1n1".into();
    ro.path = "/dev/nvme1n1".into();
    ro.read_only = true;
    for p in &mut ro.partitions {
        p.parent_disk = ro.path.clone();
        p.path = p.path.replace("nvme0n1", "nvme1n1");
        p.name = p.name.replace("nvme0n1", "nvme1n1");
    }
    ro.esp_partition_path = "/dev/nvme1n1p1".into();

    let disks = vec![disk, live, ro];

    // offline_only = false is always rejected.
    let online_req = InstallRequest {
        mode: InstallMode::CleanErase,
        target_disk: "/dev/nvme0n1".into(),
        offline_only: false,
        confirmed: true,
        ..Default::default()
    };
    assert!(!plan_install(&online_req, &disks, &uefi_env()).valid);

    // Missing disk is rejected.
    let missing_req = InstallRequest {
        mode: InstallMode::CleanErase,
        target_disk: "/dev/sdz".into(),
        confirmed: true,
        ..Default::default()
    };
    assert!(!plan_install(&missing_req, &disks, &uefi_env()).valid);

    // Every mode refuses live medium and read-only disks, including partition-only requests.
    let all_modes = [
        InstallMode::CleanErase,
        InstallMode::CleanEraseAB,
        InstallMode::DualBootFreeSpace,
        InstallMode::DualBootResize,
        InstallMode::TargetPartition,
        InstallMode::ReinstallPreserveData,
        InstallMode::RepairBootloader,
    ];
    for mode in all_modes {
        let live_req = InstallRequest {
            mode,
            target_disk: "/dev/sdb".into(),
            target_partition: "/dev/sdb1".into(),
            resize_partition: "/dev/sdb1".into(),
            resize_new_size_mb: 1000,
            confirmed: true,
            ..Default::default()
        };
        let live_plan = plan_install(&live_req, &disks, &uefi_env());
        assert!(!live_plan.valid, "live medium must be refused for {mode:?}");

        let ro_req = InstallRequest {
            mode,
            target_disk: "/dev/nvme1n1".into(),
            target_partition: "/dev/nvme1n1p3".into(),
            resize_partition: "/dev/nvme1n1p2".into(),
            resize_new_size_mb: 120_000,
            confirmed: true,
            ..Default::default()
        };
        let ro_plan = plan_install(&ro_req, &disks, &uefi_env());
        assert!(
            !ro_plan.valid,
            "read-only disk must be refused for {mode:?}"
        );
    }

    // Indirect partition resolution onto the live medium is also refused.
    let indirect_live = InstallRequest {
        mode: InstallMode::TargetPartition,
        target_partition: "/dev/sdb1".into(),
        confirmed: true,
        ..Default::default()
    };
    assert!(!plan_install(&indirect_live, &disks, &uefi_env()).valid);
}

#[test]
fn clean_erase_and_ab_planning_across_firmware_and_tables() {
    let disk = desktop_gpt_disk();

    // Unconfirmed CleanErase and CleanEraseAB are refused.
    for mode in [InstallMode::CleanErase, InstallMode::CleanEraseAB] {
        let req = InstallRequest {
            mode,
            target_disk: disk.path.clone(),
            confirmed: false,
            ..Default::default()
        };
        assert!(!plan_install(&req, std::slice::from_ref(&disk), &uefi_env()).valid);
    }

    // CleanErase GPT + UEFI produces HybridUefiAndBios with 512 MiB ESP.
    let gpt_uefi = plan_install(
        &InstallRequest {
            mode: InstallMode::CleanErase,
            preferred_table: PartitionTableKind::Gpt,
            target_disk: disk.path.clone(),
            create_recovery_partition: true,
            confirmed: true,
            ..Default::default()
        },
        std::slice::from_ref(&disk),
        &uefi_env(),
    );
    assert!(gpt_uefi.valid, "unexpected error: {}", gpt_uefi.error);
    assert_eq!(gpt_uefi.target_table, PartitionTableKind::Gpt);
    assert_eq!(gpt_uefi.esp_action, EspAction::CreateNewTableWithEsp);
    assert_eq!(gpt_uefi.bootloader, BootloaderStrategy::HybridUefiAndBios);
    assert!(!gpt_uefi.need_bios_boot);
    assert!(gpt_uefi.create_recovery_partition);
    assert!(!gpt_uefi.warnings.is_empty());
    assert!(gpt_uefi
        .finn_install_args
        .contains(&"--create-recovery".to_owned()));
    assert_no_oobe_flags(&gpt_uefi.finn_install_args);

    // CleanErase MBR + UEFI chooses GrubUefi.
    let mbr_uefi = plan_install(
        &InstallRequest {
            mode: InstallMode::CleanErase,
            preferred_table: PartitionTableKind::Mbr,
            target_disk: disk.path.clone(),
            confirmed: true,
            ..Default::default()
        },
        std::slice::from_ref(&disk),
        &uefi_env(),
    );
    assert!(mbr_uefi.valid);
    assert_eq!(mbr_uefi.target_table, PartitionTableKind::Mbr);
    assert_eq!(mbr_uefi.bootloader, BootloaderStrategy::GrubUefi);
    assert!(!mbr_uefi.need_bios_boot);

    // CleanErase GPT + Legacy BIOS sets need_bios_boot and GrubBios.
    let gpt_bios = plan_install(
        &InstallRequest {
            mode: InstallMode::CleanErase,
            preferred_table: PartitionTableKind::Gpt,
            target_disk: disk.path.clone(),
            confirmed: true,
            ..Default::default()
        },
        std::slice::from_ref(&disk),
        &bios_env(),
    );
    assert!(gpt_bios.valid);
    assert_eq!(gpt_bios.bootloader, BootloaderStrategy::GrubBios);
    assert!(gpt_bios.need_bios_boot);

    // CleanEraseAB forces GPT even when MBR is requested, uses 1024 MiB ESP and --ab.
    let ab_plan = plan_install(
        &InstallRequest {
            mode: InstallMode::CleanEraseAB,
            preferred_table: PartitionTableKind::Mbr,
            target_disk: disk.path.clone(),
            confirmed: true,
            ..Default::default()
        },
        &[disk],
        &uefi_env(),
    );
    assert!(ab_plan.valid);
    assert_eq!(ab_plan.target_table, PartitionTableKind::Gpt);
    assert!(ab_plan.finn_install_args.contains(&"--ab".to_owned()));
    assert!(ab_plan
        .finn_install_args
        .windows(2)
        .any(|w| w == ["--esp-mb", "1024"]));
    assert!(ab_plan
        .steps
        .iter()
        .any(|s| s.contains("FINNOS_A") && s.contains("FINNOS_B")));
    assert_no_oobe_flags(&ab_plan.finn_install_args);
}

#[test]
fn dual_boot_free_space_esp_and_bios_boot_remediation_matrix() {
    let base_req = InstallRequest {
        mode: InstallMode::DualBootFreeSpace,
        target_disk: "/dev/nvme0n1".into(),
        ..Default::default()
    };

    // 1. Spacious formatted GPT ESP (>= 300 MiB) -> UseExistingAtBoot + SystemdBoot.
    let mut disk = desktop_gpt_disk();
    disk.esp_size_bytes = ESP_SPACIOUS_MIN_BYTES;
    let p_spacious = plan_install(&base_req, &[disk.clone()], &uefi_env());
    assert!(p_spacious.valid);
    assert_eq!(p_spacious.esp_action, EspAction::UseExistingAtBoot);
    assert_eq!(p_spacious.bootloader, BootloaderStrategy::SystemdBoot);
    assert!(p_spacious.auto_fixes.is_empty());

    // 2. Small formatted ESP (< 300 MiB) -> UseExistingAtBootEfi + GrubUefi.
    disk.esp_size_bytes = 100 * MIB;
    let p_small = plan_install(&base_req, &[disk.clone()], &uefi_env());
    assert!(p_small.valid);
    assert_eq!(p_small.esp_action, EspAction::UseExistingAtBootEfi);
    assert_eq!(p_small.bootloader, BootloaderStrategy::GrubUefi);
    assert!(!p_small.auto_fixes.is_empty());

    // 3. Spacious ESP on MBR still uses /boot/efi + GrubUefi.
    let mut mbr_disk = desktop_gpt_disk();
    mbr_disk.table_kind = PartitionTableKind::Mbr;
    mbr_disk.primary_part_count = 2;
    mbr_disk.esp_size_bytes = 512 * MIB;
    let p_mbr_uefi = plan_install(&base_req, &[mbr_disk], &uefi_env());
    assert!(p_mbr_uefi.valid);
    assert_eq!(p_mbr_uefi.esp_action, EspAction::UseExistingAtBootEfi);
    assert_eq!(p_mbr_uefi.bootloader, BootloaderStrategy::GrubUefi);

    // 4. Blank unformatted existing ESP -> FormatExistingEsp + GrubUefi.
    let mut unformatted = desktop_gpt_disk();
    unformatted.partitions[0].fstype.clear();
    unformatted.esp_formatted = false;
    let p_unfmt = plan_install(&base_req, &[unformatted], &uefi_env());
    assert!(p_unfmt.valid);
    assert_eq!(p_unfmt.esp_action, EspAction::FormatExistingEsp);
    assert_eq!(p_unfmt.bootloader, BootloaderStrategy::GrubUefi);

    // 5. Missing ESP on UEFI -> CreateNewEspFromFreeSpace.
    let mut no_esp = desktop_gpt_disk();
    no_esp.esp_partition_path.clear();
    let p_carve = plan_install(&base_req, &[no_esp.clone()], &uefi_env());
    assert!(p_carve.valid);
    assert_eq!(p_carve.esp_action, EspAction::CreateNewEspFromFreeSpace);
    assert_eq!(p_carve.bootloader, BootloaderStrategy::GrubUefi);

    // 6. Legacy BIOS on GPT without BIOS Boot -> need_bios_boot = true.
    let p_bios_need = plan_install(&base_req, &[no_esp.clone()], &bios_env());
    assert!(p_bios_need.valid);
    assert_eq!(p_bios_need.bootloader, BootloaderStrategy::GrubBios);
    assert!(p_bios_need.need_bios_boot);
    assert!(!p_bios_need.auto_fixes.is_empty());

    // 7. Legacy BIOS on GPT with existing BIOS Boot -> need_bios_boot = false.
    no_esp.has_bios_boot = true;
    let p_bios_have = plan_install(&base_req, &[no_esp.clone()], &bios_env());
    assert!(p_bios_have.valid);
    assert!(!p_bios_have.need_bios_boot);

    // 8. Insufficient free space rejected.
    no_esp.free_regions = vec![FreeRegion {
        start_bytes: 262 * GIB,
        end_bytes: 270 * GIB,
        size_bytes: 8 * GIB,
        inside_extended: false,
    }];
    assert!(!plan_install(&base_req, &[no_esp], &uefi_env()).valid);
}

#[test]
fn dual_boot_resize_validation_and_failure_paths() {
    let disk = desktop_gpt_disk();

    // Missing partition rejected.
    let missing = plan_install(
        &InstallRequest {
            mode: InstallMode::DualBootResize,
            target_disk: disk.path.clone(),
            resize_partition: "/dev/nvme0n1p9".into(),
            resize_new_size_mb: 100_000,
            ..Default::default()
        },
        std::slice::from_ref(&disk),
        &uefi_env(),
    );
    assert!(!missing.valid);

    // Unshrinkable partition (ESP) preserves shrink_reason.
    let esp_shrink = plan_install(
        &InstallRequest {
            mode: InstallMode::DualBootResize,
            target_disk: disk.path.clone(),
            resize_partition: "/dev/nvme0n1p1".into(),
            resize_new_size_mb: 256,
            ..Default::default()
        },
        std::slice::from_ref(&disk),
        &uefi_env(),
    );
    assert!(!esp_shrink.valid);
    assert!(esp_shrink.error.contains("EFI"));

    // Zero target, below min_size_bytes, >= size_bytes, and freed < min_bytes all fail.
    for bad_mb in [0, 50_000, 200 * 1024, 195 * 1024] {
        let req = InstallRequest {
            mode: InstallMode::DualBootResize,
            resize_partition: "/dev/nvme0n1p2".into(),
            resize_new_size_mb: bad_mb,
            ..Default::default()
        };
        assert!(
            !plan_install(&req, std::slice::from_ref(&disk), &uefi_env()).valid,
            "resize_new_size_mb={bad_mb} must be rejected"
        );
    }

    // Valid resize resolves parent disk from resize_partition even when target_disk is empty.
    let ok = plan_install(
        &InstallRequest {
            mode: InstallMode::DualBootResize,
            resize_partition: "/dev/nvme0n1p2".into(),
            resize_new_size_mb: 120 * 1024,
            ..Default::default()
        },
        &[disk],
        &uefi_env(),
    );
    assert!(ok.valid, "unexpected error: {}", ok.error);
    assert_eq!(ok.esp_action, EspAction::UseExistingAtBoot);
    assert_eq!(ok.bootloader, BootloaderStrategy::SystemdBoot);
    assert!(ok
        .finn_install_args
        .contains(&"--dual-boot-resize".to_owned()));
    assert!(ok
        .finn_install_args
        .windows(2)
        .any(|w| w == ["--resize-part", "/dev/nvme0n1p2"]));
    assert_no_oobe_flags(&ok.finn_install_args);
}

#[test]
fn target_partition_reinstall_and_bootloader_repair_paths() {
    let mut disk = desktop_gpt_disk();

    // TargetPartition rejects ESP and undersized partition.
    let esp_target = plan_install(
        &InstallRequest {
            mode: InstallMode::TargetPartition,
            target_partition: "/dev/nvme0n1p1".into(),
            ..Default::default()
        },
        &[disk.clone()],
        &uefi_env(),
    );
    assert!(!esp_target.valid);
    assert!(esp_target.error.contains("EFI"));

    let mut small_disk = disk.clone();
    small_disk.partitions[2].size_bytes = 6 * GIB;
    let small_target = plan_install(
        &InstallRequest {
            mode: InstallMode::TargetPartition,
            target_partition: "/dev/nvme0n1p3".into(),
            ..Default::default()
        },
        &[small_disk],
        &uefi_env(),
    );
    assert!(!small_target.valid);

    // TargetPartition on UEFI without an ESP plans SplitTargetForEsp.
    let mut no_esp = disk.clone();
    no_esp.esp_partition_path.clear();
    let split = plan_install(
        &InstallRequest {
            mode: InstallMode::TargetPartition,
            target_partition: "/dev/nvme0n1p3".into(),
            ..Default::default()
        },
        &[no_esp.clone()],
        &uefi_env(),
    );
    assert!(split.valid);
    assert_eq!(split.esp_action, EspAction::SplitTargetForEsp);
    assert_eq!(split.bootloader, BootloaderStrategy::GrubUefi);
    assert!(!split
        .finn_install_args
        .contains(&"--preserve-home".to_owned()));

    // ReinstallPreserveData includes --preserve-home and mentions /home.
    let reinstall = plan_install(
        &InstallRequest {
            mode: InstallMode::ReinstallPreserveData,
            target_partition: "/dev/nvme0n1p3".into(),
            ..Default::default()
        },
        &[disk.clone()],
        &uefi_env(),
    );
    assert!(reinstall.valid);
    assert!(reinstall
        .finn_install_args
        .contains(&"--preserve-home".to_owned()));
    assert!(reinstall.steps.iter().any(|s| s.contains("/home")));
    assert_no_oobe_flags(&reinstall.finn_install_args);

    // RepairBootloader fails on UEFI when no ESP exists, succeeds with ESP or on Legacy BIOS.
    let repair_no_esp = plan_install(
        &InstallRequest {
            mode: InstallMode::RepairBootloader,
            target_disk: no_esp.path.clone(),
            target_partition: "/dev/nvme0n1p3".into(),
            ..Default::default()
        },
        &[no_esp.clone()],
        &uefi_env(),
    );
    assert!(!repair_no_esp.valid);
    assert!(repair_no_esp.error.contains("EFI"));

    let repair_bios = plan_install(
        &InstallRequest {
            mode: InstallMode::RepairBootloader,
            target_disk: no_esp.path.clone(),
            target_partition: "/dev/nvme0n1p3".into(),
            ..Default::default()
        },
        &[no_esp],
        &bios_env(),
    );
    assert!(repair_bios.valid);
    assert_eq!(repair_bios.bootloader, BootloaderStrategy::GrubBios);

    disk.esp_size_bytes = 100 * MIB;
    let repair_small_esp = plan_install(
        &InstallRequest {
            mode: InstallMode::RepairBootloader,
            target_disk: disk.path.clone(),
            target_partition: "/dev/nvme0n1p3".into(),
            ..Default::default()
        },
        &[disk],
        &uefi_env(),
    );
    assert!(repair_small_esp.valid);
    assert_eq!(repair_small_esp.esp_action, EspAction::UseExistingAtBootEfi);
    assert_eq!(repair_small_esp.bootloader, BootloaderStrategy::GrubUefi);
}

#[test]
fn disk_utility_plans_validate_paths_limits_and_command_arguments() {
    let mut part = desktop_gpt_disk().partitions.remove(2);

    // Non-/dev/ and empty partition paths are always rejected.
    let mut bad_part = part.clone();
    bad_part.path = String::new();
    assert!(!plan_disk_op(DiskOpKind::FirstAidCheck, &bad_part, 0, "").valid);
    bad_part.path = "/tmp/fake-dev".into();
    assert!(!plan_disk_op(DiskOpKind::FormatExt4, &bad_part, 0, "TEST").valid);

    let check = plan_disk_op(DiskOpKind::FirstAidCheck, &part, 0, "");
    assert!(check.valid && check.program == "fsck" && check.args == ["-n", "/dev/nvme0n1p3"]);

    let repair = plan_disk_op(DiskOpKind::FirstAidRepair, &part, 0, "");
    assert!(repair.valid && repair.program == "fsck" && repair.args == ["-y", "/dev/nvme0n1p3"]);

    let ext4 = plan_disk_op(DiskOpKind::FormatExt4, &part, 0, "DATA");
    assert!(
        ext4.valid
            && ext4.program == "mkfs.ext4"
            && ext4.args == ["-F", "-L", "DATA", "/dev/nvme0n1p3"]
    );

    let fat32 = plan_disk_op(DiskOpKind::FormatFat32, &part, 0, "EFI");
    assert!(
        fat32.valid
            && fat32.program == "mkfs.vfat"
            && fat32.args == ["-F", "32", "-n", "EFI", "/dev/nvme0n1p3"]
    );

    let btrfs = plan_disk_op(DiskOpKind::FormatBtrfs, &part, 0, "");
    assert!(btrfs.valid && btrfs.program == "mkfs.btrfs" && btrfs.args == ["-f", "/dev/nvme0n1p3"]);

    let mnt = plan_disk_op(DiskOpKind::Mount, &part, 0, "");
    assert!(
        mnt.valid && mnt.program == "udisksctl" && mnt.args == ["mount", "-b", "/dev/nvme0n1p3"]
    );

    let umnt = plan_disk_op(DiskOpKind::Unmount, &part, 0, "");
    assert!(
        umnt.valid
            && umnt.program == "udisksctl"
            && umnt.args == ["unmount", "-b", "/dev/nvme0n1p3"]
    );

    // Resize refuses zero, below min_size_bytes, and unshrinkable partitions.
    assert!(!plan_disk_op(DiskOpKind::Resize, &part, 0, "").valid);
    assert!(!plan_disk_op(DiskOpKind::Resize, &part, 20 * 1024, "").valid);
    let exact_min = plan_disk_op(DiskOpKind::Resize, &part, 24 * 1024, "");
    assert!(exact_min.valid && exact_min.program == "parted");
    part.can_shrink = false;
    assert!(!plan_disk_op(DiskOpKind::Resize, &part, 30 * 1024, "").valid);

    // Whole-disk operations refuse invalid paths, live media, and read-only disks.
    let disk = desktop_gpt_disk();
    let live = live_usb_disk();
    let mut ro = disk.clone();
    ro.read_only = true;
    let mut bad_disk = disk.clone();
    bad_disk.path = "sda".into();

    for rejected in [&live, &ro, &bad_disk] {
        assert!(!plan_disk_wipe_gpt(rejected).valid);
        assert!(!plan_disk_wipe_mbr(rejected).valid);
        assert!(!plan_disk_delete_partition(rejected, &part).valid);
        assert!(!plan_disk_create_partition(rejected, 20, false, "ext4").valid);
    }

    let wipe_gpt = plan_disk_wipe_gpt(&disk);
    assert!(wipe_gpt.valid && wipe_gpt.args == ["-s", "/dev/nvme0n1", "mklabel", "gpt"]);
    let wipe_mbr = plan_disk_wipe_mbr(&disk);
    assert!(wipe_mbr.valid && wipe_mbr.args == ["-s", "/dev/nvme0n1", "mklabel", "msdos"]);

    let mut invalid_num = part.clone();
    invalid_num.part_number = 0;
    assert!(!plan_disk_delete_partition(&disk, &invalid_num).valid);
    invalid_num.part_number = -1;
    assert!(!plan_disk_delete_partition(&disk, &invalid_num).valid);
    let del = plan_disk_delete_partition(&disk, &part);
    assert!(del.valid && del.args == ["-s", "/dev/nvme0n1", "rm", "3"]);

    // Create partition validates size, fstype aliases, and all-remaining syntax.
    assert!(!plan_disk_create_partition(&disk, 0, false, "ext4").valid);
    assert!(!plan_disk_create_partition(&disk, 10, false, "ntfs").valid);
    assert!(!plan_disk_create_partition(&disk, 10, false, "").valid);

    let vfat_all = plan_disk_create_partition(&disk, 0, true, "vfat");
    assert!(
        vfat_all.valid
            && vfat_all.args.ends_with(&[
                "fat32".into(),
                format!("{}B", 262 * GIB),
                format!("{}B", 499 * GIB - 1)
            ])
    );

    let swap_sized = plan_disk_create_partition(&disk, 8, false, "swap");
    assert!(
        swap_sized.valid
            && swap_sized.args.ends_with(&[
                "linux-swap".into(),
                format!("{}B", 262 * GIB),
                format!("{}B", 270 * GIB - 1)
            ])
    );
}

#[test]
fn recursive_live_mounted_and_readonly_detection_blocks_unsafe_plans() {
    let json = r#"{
      "blockdevices": [
        {
          "name": "sda",
          "size": 107374182400,
          "type": "disk",
          "pttype": "gpt",
          "children": [{
            "name": "sda1",
            "size": 100000000000,
            "fstype": "crypto_LUKS",
            "children": [{
              "name": "cryptroot",
              "type": "crypt",
              "children": [{
                "name": "vg-root",
                "type": "lvm",
                "mountpoints": ["/mnt/sub", "/"]
              }]
            }]
          }]
        },
        {
          "name": "sdb",
          "size": 32000000000,
          "type": "disk",
          "pttype": "dos",
          "children": [{
            "name": "sdb1",
            "size": 30000000000,
            "fstype": "vfat",
            "mountpoint": "/run/archiso/bootmnt"
          }]
        },
        {
          "name": "sdc",
          "size": 107374182400,
          "type": "disk",
          "pttype": "gpt",
          "children": [{
            "name": "sdc1",
            "size": 100000000000,
            "fstype": "ext4",
            "fsavail": 60000000000,
            "children": [{
              "name": "cryptdata",
              "type": "crypt",
              "ro": true,
              "mountpoints": ["/mnt/data"]
            }]
          }]
        },
        {
          "name": "sdd",
          "size": 64000000000,
          "type": "disk",
          "mountpoint": "/media/raw"
        },
        {
          "name": "sde",
          "size": 64000000000,
          "type": "disk",
          "pttype": "gpt",
          "children": [{
            "name": "sde1",
            "size": 60000000000,
            "fstype": "ext4",
            "mountpoint": "/boot/efi"
          }]
        }
      ]
    }"#;

    let disks = parse_lsblk_json(json, "").unwrap();
    assert_eq!(disks.len(), 5);
    assert!(disks[0].is_live_medium);
    assert!(disks[1].is_live_medium);
    assert!(!disks[2].is_live_medium);
    assert_eq!(disks[2].partitions[0].mountpoint, "/mnt/data");
    assert!(disks[2].partitions[0].read_only);
    assert_eq!(disks[3].mountpoint, "/media/raw");
    assert!(disks[4].is_live_medium);

    // Passing a child partition as live_backing_disk also protects its parent disk.
    let by_child = parse_lsblk_json(json, "/dev/sdc1").unwrap();
    assert!(by_child[2].is_live_medium);

    // Busy/read-only nested child blocks whole-disk erase, partition installs, and disk ops.
    let busy_disk = &disks[2];
    let busy_part = &busy_disk.partitions[0];
    assert!(find_best_shrinkable_partition(busy_disk).is_none());

    let erase_busy = InstallRequest {
        mode: InstallMode::CleanErase,
        target_disk: busy_disk.path.clone(),
        confirmed: true,
        ..Default::default()
    };
    assert!(!plan_install(&erase_busy, &disks, &uefi_env()).valid);
    assert!(!plan_disk_wipe_gpt(busy_disk).valid);
    assert!(!plan_disk_wipe_mbr(busy_disk).valid);
    assert!(!plan_disk_delete_partition(busy_disk, busy_part).valid);
    assert!(!plan_disk_create_partition(busy_disk, 10, false, "ext4").valid);
    assert!(!plan_disk_op(DiskOpKind::FormatExt4, busy_part, 0, "").valid);
    assert!(!plan_disk_op(DiskOpKind::FirstAidCheck, busy_part, 0, "").valid);
    assert!(!plan_disk_op(DiskOpKind::Resize, busy_part, 40 * 1024, "").valid);
    assert!(plan_disk_op(DiskOpKind::Unmount, busy_part, 0, "").valid);

    // Unmounted read-only partition permits read-only FirstAidCheck and refuses writes.
    let mut ro_unmounted = busy_part.clone();
    ro_unmounted.mountpoint.clear();
    assert!(plan_disk_op(DiskOpKind::FirstAidCheck, &ro_unmounted, 0, "").valid);
    assert!(!plan_disk_op(DiskOpKind::FirstAidRepair, &ro_unmounted, 0, "").valid);
    assert!(!plan_disk_op(DiskOpKind::FormatExt4, &ro_unmounted, 0, "").valid);

    // Unpartitioned mounted disk is refused for erase and table ops.
    let raw_mounted = &disks[3];
    let erase_raw = InstallRequest {
        mode: InstallMode::CleanErase,
        target_disk: raw_mounted.path.clone(),
        confirmed: true,
        ..Default::default()
    };
    assert!(!plan_install(&erase_raw, &disks, &uefi_env()).valid);
    assert!(!plan_disk_wipe_gpt(raw_mounted).valid);
}

#[test]
fn ab_volumes_are_protected_across_parsing_planning_and_disk_ops() {
    let json = r#"{
      "blockdevices": [{
        "name": "nvme0n1",
        "size": 512000000000,
        "type": "disk",
        "pttype": "gpt",
        "children": [
          {
            "name": "nvme0n1p1",
            "size": 1073741824,
            "fstype": "vfat",
            "parttype": "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"
          },
          {
            "name": "nvme0n1p2",
            "size": 64424509440,
            "fstype": "ext4",
            "fsavail": 42949672960,
            "partlabel": "FINNOS_A"
          },
          {
            "name": "nvme0n1p3",
            "size": 64424509440,
            "fstype": "ext4",
            "fsavail": 42949672960,
            "label": "finnos_b"
          },
          {
            "name": "nvme0n1p4",
            "size": 214748364800,
            "fstype": "ext4",
            "fsavail": 161061273600,
            "partlabel": "FINNOS_DATA"
          }
        ]
      }]
    }"#;
    let disks = parse_lsblk_json(json, "").unwrap();
    let disk = &disks[0];

    for idx in 1..=3 {
        let p = &disk.partitions[idx];
        assert!(p.is_ab_partition && is_ab_partition(p));
        assert!(!p.can_shrink);
        assert!(p.shrink_reason.contains("A/B"));
        assert!(!plan_disk_op(DiskOpKind::Resize, p, 30 * 1024, "").valid);

        for mode in [
            InstallMode::TargetPartition,
            InstallMode::ReinstallPreserveData,
            InstallMode::RepairBootloader,
        ] {
            let req = InstallRequest {
                mode,
                target_disk: disk.path.clone(),
                target_partition: p.path.clone(),
                confirmed: true,
                ..Default::default()
            };
            assert!(
                !plan_install(&req, &disks, &uefi_env()).valid,
                "{mode:?} must refuse A/B volume {}",
                p.path
            );
        }
        let resize_req = InstallRequest {
            mode: InstallMode::DualBootResize,
            target_disk: disk.path.clone(),
            resize_partition: p.path.clone(),
            resize_new_size_mb: 30 * 1024,
            ..Default::default()
        };
        assert!(!plan_install(&resize_req, &disks, &uefi_env()).valid);
    }
    assert!(find_best_shrinkable_partition(disk).is_none());

    // Manual PartitionInfo with A/B label is rejected even if can_shrink was set true.
    let mut manual = desktop_gpt_disk();
    manual.partitions[2].label = "FINNOS_A".into();
    manual.partitions[2].can_shrink = true;
    assert!(!plan_disk_op(DiskOpKind::Resize, &manual.partitions[2], 30 * 1024, "").valid);
}

#[test]
fn nonblank_readonly_mounted_and_untrusted_esp_targets_are_rejected() {
    // Non-blank non-FAT filesystem on an ESP must never be formatted automatically.
    for fs in ["ext4", "ntfs", "apfs", "exfat", "crypto_LUKS"] {
        let mut disk = desktop_gpt_disk();
        disk.partitions[0].fstype = fs.into();
        disk.esp_formatted = false;
        let req = InstallRequest {
            mode: InstallMode::RepairBootloader,
            target_disk: disk.path.clone(),
            target_partition: "/dev/nvme0n1p3".into(),
            ..Default::default()
        };
        let plan = plan_install(&req, std::slice::from_ref(&disk), &uefi_env());
        assert!(!plan.valid, "non-blank ESP ({fs}) must be rejected");
        assert!(plan.error.contains("non-blank"));
    }

    // Mounted or read-only ESP is rejected.
    let mut mounted_esp = desktop_gpt_disk();
    mounted_esp.partitions[0].mountpoint = "/media/efi".into();
    let repair_req = InstallRequest {
        mode: InstallMode::RepairBootloader,
        target_disk: mounted_esp.path.clone(),
        target_partition: "/dev/nvme0n1p3".into(),
        ..Default::default()
    };
    assert!(!plan_install(&repair_req, std::slice::from_ref(&mounted_esp), &uefi_env()).valid);

    mounted_esp.partitions[0].mountpoint.clear();
    mounted_esp.partitions[0].read_only = true;
    assert!(!plan_install(&repair_req, std::slice::from_ref(&mounted_esp), &uefi_env()).valid);

    // Explicit req.esp_partition rejects missing, non-ESP, removable, and non-local blank ESP.
    let base = desktop_gpt_disk();
    for bad_esp in ["/dev/missing", "/dev/nvme0n1p2", "/dev/nvme0n1p3"] {
        let req = InstallRequest {
            mode: InstallMode::RepairBootloader,
            target_disk: base.path.clone(),
            target_partition: "/dev/nvme0n1p3".into(),
            esp_partition: bad_esp.into(),
            ..Default::default()
        };
        assert!(!plan_install(&req, std::slice::from_ref(&base), &uefi_env()).valid);
    }

    let mut other = DiskInfo {
        name: "sda".into(),
        path: "/dev/sda".into(),
        transport: "sata".into(),
        size_bytes: 256 * GIB,
        table_kind: PartitionTableKind::Gpt,
        esp_partition_path: "/dev/sda1".into(),
        esp_size_bytes: 512 * MIB,
        esp_formatted: true,
        partitions: vec![PartitionInfo {
            name: "sda1".into(),
            path: "/dev/sda1".into(),
            parent_disk: "/dev/sda".into(),
            part_number: 1,
            size_bytes: 512 * MIB,
            fstype: "vfat".into(),
            parttype: "c12a7328-f81f-11d2-ba4b-00a0c93ec93b".into(),
            is_esp: true,
            ..Default::default()
        }],
        ..Default::default()
    };
    let mut target = desktop_gpt_disk();
    target.esp_partition_path.clear();
    target.partitions.remove(0);

    let cross_req = InstallRequest {
        mode: InstallMode::RepairBootloader,
        target_disk: target.path.clone(),
        target_partition: "/dev/nvme0n1p3".into(),
        esp_partition: "/dev/sda1".into(),
        ..Default::default()
    };
    // Formatted internal disk ESP is allowed.
    let shared = plan_install(&cross_req, &[target.clone(), other.clone()], &uefi_env());
    assert!(shared.valid && shared.esp_action == EspAction::UseExistingAtBoot);

    // Blank ESP on another disk must never be formatted.
    other.partitions[0].fstype.clear();
    assert!(!plan_install(&cross_req, &[target.clone(), other.clone()], &uefi_env()).valid);

    // Removable or USB disk ESP is rejected for cross-disk sharing.
    other.partitions[0].fstype = "vfat".into();
    other.removable = true;
    assert!(!plan_install(&cross_req, &[target, other], &uefi_env()).valid);
}

#[test]
fn repair_and_reinstall_enforce_root_filesystem_and_bios_boot_guards() {
    let disk = desktop_gpt_disk();

    // RepairBootloader without a selected root partition is refused.
    let missing_root = InstallRequest {
        mode: InstallMode::RepairBootloader,
        target_disk: disk.path.clone(),
        ..Default::default()
    };
    assert!(!plan_install(&missing_root, std::slice::from_ref(&disk), &uefi_env()).valid);

    // Both RepairBootloader and ReinstallPreserveData refuse NTFS, ESP, and no-table disks.
    for mode in [
        InstallMode::RepairBootloader,
        InstallMode::ReinstallPreserveData,
    ] {
        let ntfs_req = InstallRequest {
            mode,
            target_disk: disk.path.clone(),
            target_partition: "/dev/nvme0n1p2".into(),
            ..Default::default()
        };
        assert!(!plan_install(&ntfs_req, std::slice::from_ref(&disk), &uefi_env()).valid);

        let esp_req = InstallRequest {
            mode,
            target_disk: disk.path.clone(),
            target_partition: "/dev/nvme0n1p1".into(),
            ..Default::default()
        };
        assert!(!plan_install(&esp_req, std::slice::from_ref(&disk), &uefi_env()).valid);

        let mut no_table = disk.clone();
        no_table.table_kind = PartitionTableKind::None;
        let no_table_req = InstallRequest {
            mode,
            target_disk: no_table.path.clone(),
            target_partition: "/dev/nvme0n1p3".into(),
            ..Default::default()
        };
        assert!(!plan_install(&no_table_req, std::slice::from_ref(&no_table), &uefi_env()).valid);

        // Legacy BIOS on GPT without BIOS Boot requires a verified aligned 2 MiB free gap.
        let mut tight_gap = disk.clone();
        tight_gap.free_regions = vec![FreeRegion {
            start_bytes: 262 * GIB + MIB + 512,
            end_bytes: 262 * GIB + 3 * MIB,
            size_bytes: 2 * MIB - 512,
            inside_extended: false,
        }];
        let bios_req = InstallRequest {
            mode,
            target_disk: tight_gap.path.clone(),
            target_partition: "/dev/nvme0n1p3".into(),
            ..Default::default()
        };
        assert!(!plan_install(&bios_req, std::slice::from_ref(&tight_gap), &bios_env()).valid);

        tight_gap.free_regions = vec![FreeRegion {
            start_bytes: 262 * GIB + MIB + 512,
            end_bytes: 262 * GIB + 4 * MIB,
            size_bytes: 3 * MIB - 512,
            inside_extended: false,
        }];
        let ok_bios = plan_install(&bios_req, std::slice::from_ref(&tight_gap), &bios_env());
        assert!(ok_bios.valid && ok_bios.need_bios_boot);

        // Existing formatted BIOS Boot partition is rejected.
        let mut bad_bb = disk.clone();
        bad_bb.has_bios_boot = true;
        bad_bb.free_regions.clear();
        bad_bb.partitions.push(PartitionInfo {
            name: "nvme0n1p4".into(),
            path: "/dev/nvme0n1p4".into(),
            parent_disk: bad_bb.path.clone(),
            part_number: 4,
            size_bytes: 2 * MIB,
            fstype: "ext4".into(),
            parttype: "21686148-6449-6e6f-744e-656564454649".into(),
            is_bios_boot: true,
            ..Default::default()
        });
        assert!(!plan_install(&bios_req, std::slice::from_ref(&bad_bb), &bios_env()).valid);

        bad_bb.partitions.last_mut().unwrap().fstype.clear();
        let good_bb = plan_install(&bios_req, std::slice::from_ref(&bad_bb), &bios_env());
        assert!(good_bb.valid && !good_bb.need_bios_boot);
    }
}

#[test]
fn integer_overflow_and_extra_disk_op_guards_fail_cleanly() {
    let disk = desktop_gpt_disk();
    let huge_mib = u64::MAX / MIB + 1;

    let free_overflow = InstallRequest {
        mode: InstallMode::DualBootFreeSpace,
        target_disk: disk.path.clone(),
        free_size_mb: huge_mib,
        ..Default::default()
    };
    assert!(!plan_install(&free_overflow, std::slice::from_ref(&disk), &uefi_env()).valid);

    let free_sum_overflow = InstallRequest {
        mode: InstallMode::DualBootFreeSpace,
        target_disk: disk.path.clone(),
        free_start_mb: u64::MAX - 10,
        free_size_mb: 20,
        ..Default::default()
    };
    assert!(!plan_install(&free_sum_overflow, std::slice::from_ref(&disk), &uefi_env()).valid);

    let resize_overflow = InstallRequest {
        mode: InstallMode::DualBootResize,
        resize_partition: "/dev/nvme0n1p2".into(),
        resize_new_size_mb: huge_mib,
        ..Default::default()
    };
    assert!(!plan_install(&resize_overflow, std::slice::from_ref(&disk), &uefi_env()).valid);

    let part = &disk.partitions[2];
    assert!(!plan_disk_op(DiskOpKind::Resize, part, huge_mib, "").valid);
    assert!(!plan_disk_op(DiskOpKind::Resize, part, 60 * 1024, "").valid);
    assert!(!plan_disk_create_partition(&disk, u64::MAX, false, "ext4").valid);
    assert!(!plan_disk_create_partition(&disk, 600, false, "ext4").valid);

    // Btrfs auto-repair, extended containers, and cross-disk delete are rejected.
    let mut btrfs_part = part.clone();
    btrfs_part.fstype = "btrfs".into();
    assert!(!plan_disk_op(DiskOpKind::FirstAidRepair, &btrfs_part, 0, "").valid);
    assert!(plan_disk_op(DiskOpKind::FirstAidCheck, &btrfs_part, 0, "").valid);

    let mut ext_part = part.clone();
    ext_part.is_extended = true;
    assert!(!plan_disk_op(DiskOpKind::FirstAidCheck, &ext_part, 0, "").valid);
    assert!(!plan_disk_delete_partition(&disk, &ext_part).valid);

    let mut foreign = part.clone();
    foreign.parent_disk = "/dev/sda".into();
    assert!(!plan_disk_delete_partition(&disk, &foreign).valid);
}

#[test]
fn explicit_space_must_belong_to_an_aligned_unoccupied_gap() {
    let mut disk = desktop_gpt_disk();
    let mut req = InstallRequest {
        mode: InstallMode::DualBootFreeSpace,
        target_disk: disk.path.clone(),
        ..Default::default()
    };
    for (first, length, valid) in [
        (0, 20, false),
        (262, 0, false),
        (262, 20, true),
        (261, 20, false),
        (490, 20, false),
        (479, 20, true),
    ] {
        req.free_start_mb = first * 1024;
        req.free_size_mb = length * 1024;
        assert_eq!(
            plan_install(&req, std::slice::from_ref(&disk), &uefi_env()).valid,
            valid
        );
    }
    assert!(!plan_disk_create_partition(&disk, 238, false, "ext4").valid);
    let mut stale = disk.partitions[2].clone();
    stale.part_number = 1;
    assert!(!plan_disk_delete_partition(&disk, &stale).valid);
    disk.free_regions[0].start_bytes = 210 * GIB;
    disk.free_regions[0].size_bytes = 289 * GIB;
    assert!(!plan_disk_create_partition(&disk, 1, false, "ext4").valid);
    assert!(!plan_install(&req, &[disk], &uefi_env()).valid);
}
