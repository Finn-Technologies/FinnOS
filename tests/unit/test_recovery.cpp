// Exhaustive ASan/UBSan unit tests for FinnOS Recovery Mode engine:
//   - GPT & MBR lsblk parsing, unallocated free-space detection (parted)
//   - Cross-OS detection (Windows UEFI/BIOS, macOS APFS, Linux, FinnOS)
//   - Pure C++20 SHA-512 cryptographic integrity verification & tamper refusal
//   - Offline image discovery (live root, ISO .sfs, recovery partition, .tar.zst)
//   - Auto-remediation of missing EFI partitions, tiny 100 MiB Windows ESPs,
//     unformatted ESPs, missing GPT BIOS Boot partitions, and MBR 4-primary limits
//   - Clean Erase (GPT, MBR, A/B, Recovery partition), Dual-Boot Free Space,
//     Dual-Boot Resize, Target Partition, Reinstall Preserve Data, Boot Repair
//   - GPT vs MBR safe Disk Utility operations & Live Media protection.

#include "recovery/recovery_engine.hpp"

#include <algorithm>
#include <cassert>
#include <cstdio>
#include <filesystem>
#include <fstream>
#include <string>

namespace fs = std::filesystem;

namespace {

using namespace finn::recovery;

bool has_arg(const std::vector<std::string>& args, std::string_view needle) {
    return std::find(args.begin(), args.end(), needle) != args.end();
}

constexpr const char* kFixtureLsblk = R"json({
  "blockdevices": [
    {
      "name": "sda",
      "path": "/dev/sda",
      "size": 16000000000,
      "type": "disk",
      "pttype": "dos",
      "model": "FinnOS USB",
      "tran": "usb",
      "rm": true,
      "ro": false,
      "children": [
        {
          "name": "sda1",
          "path": "/dev/sda1",
          "size": 2000000000,
          "type": "part",
          "fstype": "iso9660",
          "label": "FINNOS",
          "mountpoint": "/run/archiso/bootmnt"
        }
      ]
    },
    {
      "name": "nvme0n1",
      "path": "/dev/nvme0n1",
      "size": 512000000000,
      "type": "disk",
      "pttype": "gpt",
      "model": "NVMe SSD 512GB",
      "ptuuid": "25d30aa1-6185-4bf2-9b76-fb7a91fae810",
      "tran": "nvme",
      "rm": false,
      "ro": false,
      "children": [
        {
          "name": "nvme0n1p1",
          "path": "/dev/nvme0n1p1",
          "size": 536870912,
          "type": "part",
          "fstype": "vfat",
          "label": "SYSTEM",
          "parttype": "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"
        },
        {
          "name": "nvme0n1p2",
          "path": "/dev/nvme0n1p2",
          "size": 256000000000,
          "type": "part",
          "fstype": "ntfs",
          "label": "Windows"
        },
        {
          "name": "nvme0n1p3",
          "path": "/dev/nvme0n1p3",
          "size": 128000000000,
          "type": "part",
          "fstype": "apfs",
          "parttype": "7c3457ef-0000-11aa-aa11-00306543ecac"
        },
        {
          "name": "nvme0n1p4",
          "path": "/dev/nvme0n1p4",
          "size": 100000000000,
          "type": "part",
          "fstype": "ext4",
          "label": "finnos",
          "partlabel": "FINNOS"
        }
      ]
    }
  ]
})json";

void test_lsblk_parsing_and_os_detection() {
    const auto disks = parse_lsblk_json(kFixtureLsblk);
    assert(disks.size() == 2);
    assert(disks[0].is_live_medium);
    assert(disks[0].table_kind == PartitionTableKind::MBR);
    assert(!disks[1].is_live_medium);
    assert(disks[1].table_kind == PartitionTableKind::GPT);
    assert(disks[1].table_uuid == "25d30aa1-6185-4bf2-9b76-fb7a91fae810");
    assert(disks[1].esp_partition_path == "/dev/nvme0n1p1");
    assert(disks[1].esp_formatted);
    assert(disks[1].partitions.size() == 4);
    assert(disks[1].partitions[0].is_esp);
    assert(disks[1].partitions[1].can_shrink);  // NTFS 256GB
    assert(!disks[1].partitions[2].can_shrink); // APFS cannot shrink offline
    assert(disks[1].partitions[3].can_shrink);  // ext4 100GB
    auto immutable = std::string(kFixtureLsblk);
    const std::string ordinary = "\"partlabel\": \"FINNOS\"";
    immutable.replace(immutable.find(ordinary), ordinary.size(), "\"partlabel\": \"FINNOS_A\"");
    const auto ab = parse_lsblk_json(immutable);
    assert(!ab[1].partitions[3].can_shrink);
    assert(ab[1].partitions[3].is_ab_partition);
    assert(ab[1].partitions[3].os_kind == OsKind::FinnOS);

    const auto oses = detect_oses(disks);
    assert(oses.size() == 3);
    bool has_win = false, has_mac = false, has_finn = false;
    for (const auto& o : oses) {
        if (o.kind == OsKind::Windows) has_win = true;
        if (o.kind == OsKind::MacOS) has_mac = true;
        if (o.kind == OsKind::FinnOS) has_finn = true;
    }
    assert(has_win && has_mac && has_finn);
}

void test_live_media_without_a_boot_mount() {
    const auto json = R"json({"blockdevices":[
        {"type":"disk","name":"sda","fstype":"iso9660","label":"FINNOS"},
        {"type":"disk","name":"sdb","children":[
            {"type":"part","name":"sdb1","fstype":"iso9660","label":"FINNOS"}]},
        {"type":"disk","name":"sdc","fstype":"ext4","label":"FINNOS"},
        {"type":"disk","name":"sdd","fstype":"iso9660","label":"OTHER"},
        {"type":"disk","name":"sde","children":[{"type":"part","name":"sde1","children":[
            {"type":"crypt","children":[{"type":"lvm","mountpoints":["/mnt/sub","/"]}]}]}]},
        {"type":"disk","name":"sdf","mountpoint":"/boot/efi"}
    ]})json";
    const auto disks = parse_lsblk_json(json, {}, "FINNOS");
    assert(disks.size() == 6);
    assert(disks[0].is_live_medium && disks[1].is_live_medium);
    assert(!disks[2].is_live_medium && !disks[3].is_live_medium);
    assert(disks[4].is_live_medium && disks[5].is_live_medium);
    assert(!parse_lsblk_json(json)[0].is_live_medium);
    assert(parse_lsblk_json(json, "/dev/sdb1")[1].is_live_medium);
}

void test_probe_os_directory() {
    const fs::path tmp = fs::temp_directory_path() / "finn-recovery-probe-test";
    std::error_code ec;
    fs::remove_all(tmp, ec);
    fs::create_directories(tmp / "EFI" / "Microsoft" / "Boot");
    fs::create_directories(tmp / "etc");
    std::ofstream(tmp / "EFI" / "Microsoft" / "Boot" / "bootmgfw.efi") << "MZ";
    std::ofstream(tmp / "etc" / "os-release") << "ID=ubuntu\nPRETTY_NAME=\"Ubuntu 24.04 LTS\"\n";

    PartitionInfo p;
    p.path = "/dev/nvme0n1p1";
    p.parent_disk = "/dev/nvme0n1";
    p.fstype = "vfat";
    const auto found = probe_os_directory(tmp.string(), p);
    assert(found.size() == 2);
    assert(found[0].kind == OsKind::Windows);
    assert(found[1].kind == OsKind::Linux);
    assert(found[1].name == "Ubuntu 24.04 LTS");
    fs::remove_all(tmp, ec);
}

void test_sha512_and_offline_image_integrity() {
    // FIPS 180-4 official SHA-512 test vectors
    assert(sha512_hex("") ==
           "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce"
           "47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e");
    assert(sha512_hex("abc") ==
           "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a"
           "2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f");

    const fs::path tmp = fs::temp_directory_path() / "finn-recovery-img-test";
    std::error_code ec;
    fs::remove_all(tmp, ec);
    fs::create_directories(tmp);

    // 1. Recovery partition SquashFS with valid SHA-512 sidecar
    const std::string payload = "hsqs-fake-finnos-recovery-squashfs-payload-0123456789";
    {
        std::ofstream f(tmp / "finnos.sfs", std::ios::binary);
        f << payload;
    }
    {
        std::ofstream s(tmp / "finnos.sha512");
        s << sha512_hex(payload) << "  finnos.sfs\n";
    }
    auto img = discover_offline_image({tmp.string()}, "x86_64");
    assert(img.found);
    assert(img.kind == OfflineImageKind::RecoveryPartitionSquashfs);
    assert(verify_offline_image(img));
    assert(img.integrity_ok);

    // 2. Tamper 1 byte -> SHA-512 verification MUST FAIL and block plan_install!
    {
        std::ofstream f(tmp / "finnos.sfs", std::ios::binary);
        f << "hsqs-TAMPERED-finnos-recovery-squashfs-payload-0123456789";
    }
    assert(!verify_offline_image(img));
    assert(!img.integrity_ok);

    const auto disks = parse_lsblk_json(kFixtureLsblk);
    HostEnvironment bad_env;
    bad_env.firmware = FirmwareMode::UEFI;
    bad_env.image = img;
    InstallRequest req;
    req.mode = InstallMode::CleanErase;
    req.target_disk = "/dev/nvme0n1";
    req.confirmed = true;
    const auto bad_plan = plan_install(req, disks, bad_env);
    assert(!bad_plan.valid);
    assert(bad_plan.error.find("integrity") != std::string::npos);

    fs::remove_all(tmp, ec);
}

void test_owner_signed_install_profile() {
    const auto disks = parse_lsblk_json(kFixtureLsblk);
    HostEnvironment env;
    env.owner_signed_live = true;
    env.image.found = true;
    env.image.kind = OfflineImageKind::LiveSquashfsRoot;
    env.image.source_path = "/run/archiso/airootfs";
    InstallRequest req;
    req.target_disk = "/dev/nvme0n1";
    assert(!plan_install(req, disks, env).valid);
    req.confirmed = true;
    const auto plan = plan_install(req, disks, env);
    assert(plan.valid);
    assert(plan.bootloader == BootloaderStrategy::ShimUki);
    assert(bootloader_strategy_id(plan.bootloader) == "shim-uki");
    assert(plan.target_table == PartitionTableKind::GPT);
    assert(plan.summary.find("1024 MiB") != std::string::npos);
    assert(!plan.need_bios_boot && !plan.create_recovery_partition);
    assert(has_arg(plan.finn_install_args, "--offline-only"));
    assert(has_arg(plan.finn_install_args, "uefi"));
    assert(!has_arg(plan.finn_install_args, "--ab-slots"));
    for (const auto& step : plan.steps) {
        assert(step.find("GRUB") == std::string::npos);
        assert(step.find("systemd-boot") == std::string::npos);
    }
    for (const auto mode : {InstallMode::CleanEraseAB, InstallMode::DualBootFreeSpace,
                            InstallMode::DualBootResize, InstallMode::TargetPartition,
                            InstallMode::ReinstallPreserveData, InstallMode::RepairBootloader}) {
        auto other = req;
        other.mode = mode;
        const auto rejected = plan_install(other, disks, env);
        assert(!rejected.valid && rejected.finn_install_args.empty());
    }
    req.create_recovery_partition = true;
    assert(!plan_install(req, disks, env).valid);
    req.create_recovery_partition = false;
    req.preferred_table = PartitionTableKind::MBR;
    assert(!plan_install(req, disks, env).valid);
    req.preferred_table = PartitionTableKind::GPT;
    env.firmware = FirmwareMode::LegacyBios;
    assert(!plan_install(req, disks, env).valid);
    env.firmware = FirmwareMode::UEFI;
    req.target_disk = "/dev/sda";
    assert(!plan_install(req, disks, env).valid);
}

void test_planner_messages_preserve_targets_and_arguments() {
    const PlanText lookup{[](const char* context, const char* source) {
        assert(std::string_view(context) == "RecoveryPlan");
        if (std::string_view(source) == "%1 is already mounted at %2.")
            return std::string("%2 (%1)");
        return std::string("translated ") + source;
    }};
    const auto disks = parse_lsblk_json(kFixtureLsblk);
    InstallRequest req;
    req.mode = InstallMode::CleanEraseAB;
    req.target_disk = "/dev/nvme0n1";
    req.create_recovery_partition = true;
    req.confirmed = true;
    const auto original = plan_install(req, disks);
    const auto localized = plan_install(req, disks, {}, lookup);
    assert(original.valid && localized.valid);
    assert(localized.warnings.at(0).starts_with("translated ") &&
           localized.warnings.at(0).find(req.target_disk) != std::string::npos);
    assert(localized.steps.at(0).starts_with("translated "));
    assert(localized.finn_install_args == original.finn_install_args);
    assert(localized.reviewed_disks == original.reviewed_disks);
    assert(localized == plan_install(req, disks, {}, lookup));
    req.target_disk = "/dev/sda";
    const PlanText missing{[](const char*, const char*) { return std::string{}; }};
    const auto refused = plan_install(req, disks, {}, missing);
    assert(!refused.valid && refused.finn_install_args.empty() && !refused.error.empty());
    assert(refused == plan_install(req, disks));

    PartitionInfo part;
    part.path = "/dev/test%2";
    part.name = "test%2";
    part.mountpoint = "/mnt/%1";
    const auto busy = plan_disk_op(DiskOpKind::Mount, part, 0, {}, lookup);
    assert(!busy.valid && busy.error == "/mnt/%1 (/dev/test%2)");
    part.mountpoint.clear();
    const auto plain = plan_disk_op(DiskOpKind::Mount, part);
    const auto operation = plan_disk_op(DiskOpKind::Mount, part, 0, {}, lookup);
    assert(plain.valid && operation.valid && operation.summary.starts_with("translated "));
    assert(operation.program == plain.program && operation.args == plain.args);
}

void test_clean_erase_gpt_mbr_ab_and_offline_only() {
    const auto disks = parse_lsblk_json(kFixtureLsblk);

    // 1. Live medium erase MUST be blocked.
    InstallRequest live_req;
    live_req.mode = InstallMode::CleanErase;
    live_req.target_disk = "/dev/sda";
    live_req.confirmed = true;
    assert(!plan_install(live_req, disks).valid);

    // 2. Clean Erase A/B GPT + Recovery partition: offline-only, NO user config flags.
    InstallRequest ab_req;
    ab_req.mode = InstallMode::CleanEraseAB;
    ab_req.target_disk = "/dev/nvme0n1";
    ab_req.create_recovery_partition = true;
    ab_req.offline_only = true;
    ab_req.confirmed = true;
    const auto ab_plan = plan_install(ab_req, disks);
    assert(ab_plan.valid);
    assert(ab_plan.target_table == PartitionTableKind::GPT);
    assert(ab_plan.bootloader == BootloaderStrategy::HybridUefiAndBios);
    assert(ab_plan.create_recovery_partition);
    assert(ab_plan.steps.front().find("unpacked update") != std::string::npos);
    assert(has_arg(ab_plan.finn_install_args, "--ab-slots"));
    assert(has_arg(ab_plan.finn_install_args, "--offline-only"));
    assert(has_arg(ab_plan.finn_install_args, "--create-recovery-part"));
    assert(!has_arg(ab_plan.finn_install_args, "--hostname"));
    assert(!has_arg(ab_plan.finn_install_args, "--timezone"));

    // 3. Clean Erase MBR on Legacy BIOS
    HostEnvironment bios_env;
    bios_env.firmware = FirmwareMode::LegacyBios;
    InstallRequest mbr_req;
    mbr_req.mode = InstallMode::CleanErase;
    mbr_req.preferred_table = PartitionTableKind::MBR;
    mbr_req.target_disk = "/dev/nvme0n1";
    mbr_req.confirmed = true;
    const auto mbr_plan = plan_install(mbr_req, disks, bios_env);
    assert(mbr_plan.valid);
    assert(mbr_plan.target_table == PartitionTableKind::MBR);
    assert(mbr_plan.bootloader == BootloaderStrategy::GrubBios);
    assert(mbr_plan.esp_action == EspAction::None);
    assert(has_arg(mbr_plan.finn_install_args, "mbr"));
    assert(has_arg(mbr_plan.finn_install_args, "bios"));

    auto unknown_size = disks;
    unknown_size[1].size_bytes = 0;
    for (const auto& request : {mbr_req, ab_req}) {
        const auto plan = plan_install(request, unknown_size);
        assert(!plan.valid && plan.finn_install_args.empty());
        assert(plan.error.find("capacity") != std::string::npos);
    }
}

void test_windows11_100m_esp_and_missing_efi_auto_remediation() {
    // Realistic Windows 11 GPT disk: 100 MiB ESP + 230 GiB C: + 650 MiB WinRE after C:.
    constexpr const char* kWin11Json = R"json({
      "blockdevices": [
        {
          "name": "nvme0n1",
          "path": "/dev/nvme0n1",
          "size": 256000000000,
          "type": "disk",
          "pttype": "gpt",
          "model": "Win11 NVMe",
          "tran": "nvme",
          "rm": false,
          "ro": false,
          "children": [
            {
              "name": "nvme0n1p1",
              "path": "/dev/nvme0n1p1",
              "size": 104857600,
              "type": "part",
              "fstype": "vfat",
              "label": "SYSTEM",
              "parttype": "c12a7328-f81f-11d2-ba4b-00a0c93ec93b"
            },
            {
              "name": "nvme0n1p2",
              "path": "/dev/nvme0n1p2",
              "size": 240000000000,
              "type": "part",
              "fstype": "ntfs",
              "label": "Windows"
            },
            {
              "name": "nvme0n1p3",
              "path": "/dev/nvme0n1p3",
              "size": 681574400,
              "type": "part",
              "fstype": "ntfs",
              "label": "Recovery",
              "partlabel": "Basic data partition"
            }
          ]
        }
      ]
    })json";

    const auto win11_disks = parse_lsblk_json(kWin11Json);
    assert(win11_disks.size() == 1);
    assert(win11_disks[0].esp_partition_path == "/dev/nvme0n1p1");
    assert(win11_disks[0].esp_size_bytes == 104857600ULL);

    HostEnvironment uefi_env;
    uefi_env.firmware = FirmwareMode::UEFI;

    // 100 MiB Windows ESP MUST be mounted at /boot/efi with GRUB UEFI (never /boot)!
    InstallRequest db_win11;
    db_win11.mode = InstallMode::DualBootResize;
    db_win11.resize_partition = "/dev/nvme0n1p2";
    db_win11.resize_new_size_mb = 160000;
    db_win11.confirmed = true;
    const auto win11_plan = plan_install(db_win11, win11_disks, uefi_env);
    assert(win11_plan.valid);
    assert(win11_plan.esp_action == EspAction::UseExistingAtBootEfi);
    assert(win11_plan.bootloader == BootloaderStrategy::GrubUefi);
    assert(has_arg(win11_plan.finn_install_args, "share-boot-efi"));
    assert(!win11_plan.auto_fixes.empty());
    auto tight = win11_disks;
    auto& volume = tight[0].partitions[1];
    constexpr std::uint64_t mib = 1024 * 1024;
    volume.size_bytes = (160000 + 12288 + 4) * mib;
    assert(plan_install(db_win11, tight, uefi_env).valid);
    volume.start_bytes = mib + 512;
    assert(!plan_install(db_win11, tight, uefi_env).valid);
    volume.size_bytes += mib;
    assert(plan_install(db_win11, tight, uefi_env).valid);
    db_win11.resize_new_size_mb += (1ULL << 44);
    assert(!plan_install(db_win11, tight, uefi_env).valid);

    // GPT disk with NO ESP at all under UEFI:
    constexpr const char* kNoEspGptJson = R"json({
      "blockdevices": [
        {
          "name": "sda",
          "path": "/dev/sda",
          "size": 256000000000,
          "type": "disk",
          "pttype": "gpt",
          "model": "No-ESP GPT SSD",
          "tran": "sata",
          "rm": false,
          "ro": false,
          "children": [
            {
              "name": "sda1",
              "path": "/dev/sda1",
              "size": 250000000000,
              "type": "part",
              "fstype": "ext4",
              "label": "Data"
            }
          ]
        }
      ]
    })json";
    const auto no_esp_disks = parse_lsblk_json(kNoEspGptJson);
    assert(no_esp_disks[0].esp_partition_path.empty());

    // A) DualBootResize on UEFI with NO ESP -> auto-creates 512M ESP from freed space!
    InstallRequest db_no_esp;
    db_no_esp.mode = InstallMode::DualBootResize;
    db_no_esp.resize_partition = "/dev/sda1";
    db_no_esp.resize_new_size_mb = 180000;
    db_no_esp.confirmed = true;
    const auto p_create_esp = plan_install(db_no_esp, no_esp_disks, uefi_env);
    assert(p_create_esp.valid);
    assert(p_create_esp.esp_action == EspAction::CreateNewEspFromFreeSpace);
    assert(has_arg(p_create_esp.finn_install_args, "create-esp"));
    assert(!p_create_esp.auto_fixes.empty());

    // B) TargetPartition on UEFI with NO ESP -> auto-splits target partition into ESP + root!
    InstallRequest tp_no_esp;
    tp_no_esp.mode = InstallMode::TargetPartition;
    tp_no_esp.target_partition = "/dev/sda1";
    tp_no_esp.confirmed = true;
    const auto p_split_esp = plan_install(tp_no_esp, no_esp_disks, uefi_env);
    assert(p_split_esp.valid);
    assert(p_split_esp.esp_action == EspAction::SplitTargetForEsp);
    assert(has_arg(p_split_esp.finn_install_args, "split-esp"));
    assert(!p_split_esp.auto_fixes.empty());

    // C) TargetPartition on Legacy BIOS GPT with NO BIOS Boot partition -> auto-carves ef02!
    HostEnvironment bios_env;
    bios_env.firmware = FirmwareMode::LegacyBios;
    const auto p_bios_gpt = plan_install(tp_no_esp, no_esp_disks, bios_env);
    assert(p_bios_gpt.valid);
    assert(p_bios_gpt.bootloader == BootloaderStrategy::GrubBios);
    assert(p_bios_gpt.need_bios_boot);
    assert(has_arg(p_bios_gpt.finn_install_args, "--need-bios-boot"));
}

void test_dualboot_free_space_and_parted_free_parser() {
    const std::string parted_out =
        "BYT;\n"
        "/dev/nvme0n1:512110190592B:nvme:512:512:gpt:Mac SSD:;\n"
        "1:20480B:314593279B:314572800B:fat32:EFI System Partition:boot, esp;\n"
        "2:314593280B:349999999999B:349685406720B:apfs:macOS:;\n"
        "1:350000000000B:512099999999B:162100000000B:free;\n";
    const auto regs = parse_parted_free_regions(parted_out);
    assert(regs.size() == 1);
    assert(regs[0].size_bytes == 162100000000ULL);
    assert(regs[0].end_bytes == 512100000000ULL);
    assert(parse_parted_free_regions(
        "1:1048576B:10485759B:9437183B:free;\n"
        "1:0B:18446744073709551615B:99999999999B:free;\n"
        "1:0B:10485759MiB:10485760B:free;\n").empty());

    // Simulate macOS APFS disk with 150 GiB unallocated free space + 300 MiB ESP.
    auto disks = parse_lsblk_json(kFixtureLsblk);
    disks[1].size_bytes = 512110190592ULL;
    disks[1].free_regions = regs;
    HostEnvironment uefi_env;
    uefi_env.firmware = FirmwareMode::UEFI;

    InstallRequest free_req;
    free_req.mode = InstallMode::DualBootFreeSpace;
    free_req.target_disk = "/dev/nvme0n1";
    free_req.confirmed = true;
    const auto free_plan = plan_install(free_req, disks, uefi_env);
    assert(free_plan.valid);
    assert(has_arg(free_plan.finn_install_args, "dualboot-free"));
    assert(has_arg(free_plan.finn_install_args, "--free-start-mb"));
    assert(has_arg(free_plan.finn_install_args, "/dev/nvme0n1p1"));

    constexpr std::uint64_t mib = 1024 * 1024;
    disks[1].free_regions = {{50 * mib + 512, 20050 * mib + 512, 20000 * mib, false}};
    const auto aligned = plan_install(free_req, disks, uefi_env);
    assert(aligned.valid && has_arg(aligned.finn_install_args, "51"));
    assert(has_arg(aligned.finn_install_args, "20050"));
    assert(!has_arg(aligned.finn_install_args, "20051"));
    free_req.free_start_mb = 51;
    assert(!plan_install(free_req, disks, uefi_env).valid);
    free_req.free_size_mb = 19999;
    assert(plan_install(free_req, disks, uefi_env).valid);
    free_req.free_start_mb = 50;
    assert(!plan_install(free_req, disks, uefi_env).valid);
    free_req.free_start_mb = 52;
    assert(!plan_install(free_req, disks, uefi_env).valid);
    free_req.free_size_mb = UINT64_MAX;
    assert(!plan_install(free_req, disks, uefi_env).valid);
}

void test_mbr_esp_four_primary_limit_and_disk_ops() {
    constexpr const char* kMbrJson = R"json({
      "blockdevices": [
        {
          "name": "sdb",
          "path": "/dev/sdb",
          "size": 32000000000,
          "type": "disk",
          "pttype": "dos",
          "model": "Live Stick",
          "tran": "usb",
          "rm": true,
          "ro": false,
          "children": [
            {
              "name": "sdb1",
              "path": "/dev/sdb1",
              "size": 4000000000,
              "type": "part",
              "fstype": "vfat",
              "parttype": "0xef"
            }
          ]
        },
        {
          "name": "sda",
          "path": "/dev/sda",
          "size": 250000000000,
          "type": "disk",
          "pttype": "dos",
          "model": "SATA MBR SSD",
          "tran": "sata",
          "rm": false,
          "ro": false,
          "children": [
            {
              "name": "sda1",
              "path": "/dev/sda1",
              "size": 536870912,
              "type": "part",
              "fstype": "vfat",
              "parttype": "0xef"
            },
            {
              "name": "sda2",
              "path": "/dev/sda2",
              "size": 200000000000,
              "type": "part",
              "fstype": "btrfs",
              "label": "LinuxRoot"
            }
          ]
        },
        {
          "name": "sdc",
          "path": "/dev/sdc",
          "size": 250000000000,
          "type": "disk",
          "pttype": "dos",
          "model": "Full 4-Primary MBR",
          "tran": "sata",
          "rm": false,
          "ro": false,
          "children": [
            {"name": "sdc1", "path": "/dev/sdc1", "size": 104857600, "type": "part", "fstype": "ntfs", "parttype": "0x7"},
            {"name": "sdc2", "path": "/dev/sdc2", "size": 150000000000, "type": "part", "fstype": "ntfs", "parttype": "0x7"},
            {"name": "sdc3", "path": "/dev/sdc3", "size": 50000000000, "type": "part", "fstype": "ext4", "parttype": "0x83"},
            {"name": "sdc4", "path": "/dev/sdc4", "size": 524288000, "type": "part", "fstype": "ntfs", "parttype": "0x27"}
          ]
        }
      ]
    })json";

    const auto disks = parse_lsblk_json(kMbrJson, "/dev/sdb");
    assert(disks.size() == 3);
    assert(disks[0].is_live_medium);
    assert(disks[1].table_kind == PartitionTableKind::MBR);
    assert(disks[1].partitions[0].is_esp);
    assert(disks[1].esp_partition_path == "/dev/sda1");

    // Disk Utility MUST refuse Live USB.
    assert(!plan_disk_wipe_gpt(disks[0]).valid);
    assert(!plan_disk_wipe_mbr(disks[0]).valid);
    assert(!plan_disk_create_partition(disks[0], 32, false, "ext4").valid);
    assert(!plan_disk_delete_partition(disks[0], disks[0].partitions[0]).valid);

    // Disk Utility on MBR disk MUST use parted (NEVER sgdisk, which converts MBR to GPT!).
    constexpr std::uint64_t mib = 1024 * 1024;
    auto mbr = disks[1];
    auto& volume = mbr.partitions[1];
    assert(!plan_disk_delete_partition(mbr, volume).valid);
    volume.start_bytes = 513 * mib;
    volume.partuuid = "8af36aed-02";
    const auto mbr_del = plan_disk_delete_partition(mbr, volume);
    assert(mbr_del.valid && mbr_del.program == "bash");
    assert(mbr_del.args[1].find("parted -s") != std::string::npos);
    assert(mbr_del.args[9] == "2" && mbr_del.args.back() == volume.partuuid);
    assert(!plan_disk_delete_partition(disks[2], volume).valid);
    auto stale = volume;
    stale.start_bytes += 512;
    assert(!plan_disk_delete_partition(mbr, stale).valid);
    stale = volume;
    stale.partuuid.clear();
    assert(!plan_disk_delete_partition(mbr, stale).valid);
    stale = volume;
    stale.part_number = 1;
    assert(!plan_disk_delete_partition(mbr, stale).valid);
    stale = volume;
    stale.is_extended = true;
    assert(!plan_disk_delete_partition(mbr, stale).valid);
    volume.mountpoint = "[SWAP]";
    assert(!plan_disk_delete_partition(mbr, volume).valid);
    assert(!plan_disk_wipe_mbr(mbr).valid);
    assert(!plan_disk_wipe_gpt(mbr).valid);
    assert(!plan_offline_disk_op(DiskOpKind::FormatExt4, mbr, volume).valid);
    assert(!plan_disk_op(DiskOpKind::FirstAidCheck, volume).valid);
    volume.mountpoint.clear();
    const auto check = plan_offline_disk_op(DiskOpKind::FirstAidCheck, mbr, volume);
    assert(check.valid && has_arg(check.args, "--readonly") && !has_arg(check.args, "--repair"));
    assert(!plan_offline_disk_op(DiskOpKind::FirstAidRepair, mbr, volume).valid);
    const auto fmt = plan_offline_disk_op(DiskOpKind::FormatExt4, mbr, volume);
    assert(fmt.valid && fmt.program == "bash" && has_arg(fmt.args, "mkfs.ext4"));
    assert(!plan_offline_disk_op(DiskOpKind::FormatExt4, disks[2], volume).valid);
    auto resize = volume;
    resize.can_shrink = true;
    assert(!plan_disk_op(DiskOpKind::Resize, resize, 65536).valid);
    resize.mountpoint = "/mnt/test-volume";
    const auto btrfs = plan_disk_op(DiskOpKind::Resize, resize, 65536);
    assert(btrfs.valid && btrfs.args.back() == resize.mountpoint);
    resize.mountpoint.clear();
    resize.fstype = "ntfs";
    const auto ntfs = plan_disk_op(DiskOpKind::Resize, resize, 65536);
    assert(ntfs.valid && has_arg(ntfs.args, std::to_string(65536 * mib)));
    assert(!has_arg(ntfs.args, "--force"));
    assert(!plan_disk_op(DiskOpKind::Resize, resize, (UINT64_MAX / mib) + 65537).valid);
    resize.read_only = true;
    assert(!plan_disk_op(DiskOpKind::FormatExt4, resize).valid);
    assert(!plan_disk_op(DiskOpKind::Resize, resize, 65536).valid);
    assert(!plan_disk_create_partition(mbr, 32, false, "ext4").valid);
    mbr.free_regions = {{197000 * mib, 237000 * mib, 40000 * mib, false}};
    const auto mbr_create = plan_disk_create_partition(mbr, 32, false, "ext4");
    assert(mbr_create.valid && mbr_create.program == "bash");
    assert(mbr_create.args[1].find("parted -s") != std::string::npos);
    assert(mbr_create.args[1].find("sgdisk") == std::string::npos);
    assert(!plan_disk_create_partition(mbr, 41, false, "ext4").valid);
    assert(!plan_disk_create_partition(mbr, UINT64_MAX, false, "ext4").valid);
    mbr.free_regions[0].inside_extended = true;
    assert(!plan_disk_create_partition(mbr, 1, false, "ext4").valid);

    // Full 4-primary MBR disk with NO extended container MUST refuse DualBootResize BEFORE shrinking!
    HostEnvironment bios_env;
    bios_env.firmware = FirmwareMode::LegacyBios;
    InstallRequest full_mbr_req;
    full_mbr_req.mode = InstallMode::DualBootResize;
    full_mbr_req.resize_partition = "/dev/sdc2";
    full_mbr_req.resize_new_size_mb = 100000;
    full_mbr_req.confirmed = true;
    const auto full_mbr_plan = plan_install(full_mbr_req, disks, bios_env);
    assert(!full_mbr_plan.valid);
    assert(full_mbr_plan.error.find("4 primary") != std::string::npos);

    // Only an explicit whole-drive operation may replace the table.
    const auto gpt_disks = parse_lsblk_json(kFixtureLsblk);
    const auto gpt_wipe = plan_disk_wipe_gpt(gpt_disks[1]);
    assert(gpt_wipe.valid && gpt_wipe.args[1].find("mklabel") != std::string::npos);
    assert(gpt_wipe.args.back() == "gpt");
    const auto mbr_wipe = plan_disk_wipe_mbr(gpt_disks[1]);
    assert(mbr_wipe.valid && mbr_wipe.args[8] == "msdos" && mbr_wipe.args.back() == "dos");
    auto gpt = gpt_disks[1];
    gpt.disk_sequence = "204";
    gpt.partitions[3].start_bytes = 400000000000ULL;
    const auto gpt_del = plan_disk_delete_partition(gpt, gpt.partitions[3]);
    assert(gpt_del.valid && gpt_del.program == "bash" && gpt_del.args[9] == "4");
    assert(gpt_del.args[6] == gpt.table_uuid && gpt_del.args[7] == "204");
    assert(gpt_del.args[1].find("mklabel") == std::string::npos);
    gpt.free_regions = {{mib + 512, 514 * mib, 513 * mib - 512, false}};
    const auto gpt_create = plan_disk_create_partition(gpt, 0, false, "efi");
    assert(gpt_create.valid && gpt_create.args[8] == std::to_string(2 * mib));
    assert(gpt_create.args[9] == std::to_string(512 * mib) && gpt_create.args.back() == "efi");
    assert(gpt_create.args[1].find("sgdisk") == std::string::npos);
    assert(gpt_create.args[1].find("head -n1") == std::string::npos);
    const auto data = plan_disk_create_partition(gpt, 0, true, "fat32");
    assert(data.valid && data.args.back() == "fat32");
    assert(data.new_partition_bytes == 512 * mib);
    assert(format_bytes(data.new_partition_bytes) == "512 MiB");
    assert(format_bytes(1024 * mib) == "1.0 GiB");
    assert(format_bytes(1024 * 1024 * mib) == "1.00 TiB");
    gpt.partitions[0].start_bytes = 3 * mib;
    assert(!plan_disk_create_partition(gpt, 0, true, "fat32").valid);
    gpt.partitions[0].start_bytes = 0;
    gpt.partitions[0].mountpoint = "/media/user";
    assert(!plan_disk_create_partition(gpt, 0, false, "efi").valid);
    gpt.partitions[0].mountpoint.clear();
    gpt.table_kind = PartitionTableKind::None;
    assert(!plan_disk_create_partition(gpt, 0, false, "efi").valid);
}

void test_windows_bios_mbr_3_primary_dualboot_and_bls() {
    constexpr const char* kWinBiosMbr = R"json({
      "blockdevices": [
        {
          "name": "sda",
          "path": "/dev/sda",
          "size": 256000000000,
          "type": "disk",
          "pttype": "dos",
          "model": "Windows BIOS MBR SSD",
          "tran": "sata",
          "rm": false,
          "ro": false,
          "children": [
            {"name": "sda1", "path": "/dev/sda1", "size": 104857600, "type": "part", "fstype": "ntfs", "label": "System Reserved", "parttype": "0x7"},
            {"name": "sda2", "path": "/dev/sda2", "size": 240000000000, "type": "part", "fstype": "ntfs", "label": "Windows", "parttype": "0x7"},
            {"name": "sda3", "path": "/dev/sda3", "size": 524288000, "type": "part", "fstype": "ntfs", "label": "Recovery", "parttype": "0x27"}
          ]
        }
      ]
    })json";

    const auto disks = parse_lsblk_json(kWinBiosMbr);
    assert(disks.size() == 1);
    assert(disks[0].primary_part_count == 3);
    assert(disks[0].esp_partition_path.empty());

    // Must pick 240 GB Windows C:, NEVER System Reserved or Recovery.
    const PartitionInfo* best = find_best_shrinkable_partition(disks[0]);
    assert(best != nullptr && best->path == "/dev/sda2");

    HostEnvironment bios_env;
    bios_env.firmware = FirmwareMode::LegacyBios;
    InstallRequest db;
    db.mode = InstallMode::DualBootResize;
    db.resize_partition = best->path;
    db.resize_new_size_mb = 160000;
    db.confirmed = true;
    const auto plan = plan_install(db, disks, bios_env);
    assert(plan.valid);
    assert(plan.bootloader == BootloaderStrategy::GrubBios);
    assert(!has_arg(plan.finn_install_args, "--esp-part"));
    HostEnvironment uefi_env;
    uefi_env.firmware = FirmwareMode::UEFI;
    assert(!plan_install(db, disks, uefi_env).valid); // Two new partitions need more than one primary slot.

    // BLS & loader.conf generation
    const std::string lc = generate_loader_conf("finnos.conf", 3);
    assert(lc.find("default finnos.conf") != std::string::npos);
    assert(lc.find("auto-entries yes") != std::string::npos);
    const std::string bls = generate_bls_entry(
        "FinnOS", "1.0", "/vmlinuz-linux", {"/intel-ucode.img", "/initramfs-linux.img"},
        "root=UUID=abc rw quiet splash");
    assert(bls.find("initrd  /intel-ucode.img") != std::string::npos);
    assert(bls.find("initrd  /initramfs-linux.img") != std::string::npos);
}

DiskInfo disk_from_json(const char* json) {
    const auto disks = parse_lsblk_json(json);
    assert(disks.size() == 1);
    return disks[0];
}

void test_low_storage_tier() {
    // An "8 GB" eMMC is 8e9 bytes. It is under the 12 GiB desktop floor and
    // must still plan a single-system install with the compact flag.
    const auto emmc = disk_from_json(R"json({
      "blockdevices": [{
        "name": "mmcblk0", "path": "/dev/mmcblk0", "size": 8000000000,
        "type": "disk", "tran": "mmc", "rota": false, "model": "eMMC"
      }]
    })json");
    assert(is_low_storage_tier(emmc));
    assert(minimum_install_bytes(emmc) == 8000000000ULL);
    assert(install_esp_bytes(emmc) == 256ULL * 1024ULL * 1024ULL);

    InstallRequest ok;
    ok.mode = InstallMode::CleanErase;
    ok.target_disk = "/dev/mmcblk0";
    ok.confirmed = true;
    const auto plan = plan_install(ok, {emmc});
    assert(plan.valid);
    assert(has_arg(plan.finn_install_args, "--compact"));
    bool saw_256 = false;
    for (const auto& step : plan.steps) {
        if (step.find("256 MiB") != std::string::npos) saw_256 = true;
    }
    assert(saw_256);

    InstallRequest too_small = ok;
    const auto tiny = disk_from_json(R"json({
      "blockdevices": [{
        "name": "mmcblk0", "path": "/dev/mmcblk0", "size": 7000000000,
        "type": "disk", "tran": "mmc", "rota": 0
      }]
    })json");
    const auto refused = plan_install(too_small, {tiny});
    assert(!refused.valid);
    assert(refused.error.find("8 GB") != std::string::npos);

    InstallRequest ab = ok;
    ab.mode = InstallMode::CleanEraseAB;
    const auto ab_plan = plan_install(ab, {emmc});
    assert(!ab_plan.valid);
    assert(ab_plan.error.find("14 GiB") != std::string::npos);

    // A 10 GiB NVMe is not lower tier and stays on the 12 GiB floor.
    const auto nvme = disk_from_json(R"json({
      "blockdevices": [{
        "name": "nvme0n1", "path": "/dev/nvme0n1", "size": 10737418240,
        "type": "disk", "tran": "nvme", "rota": false
      }]
    })json");
    assert(!is_low_storage_tier(nvme));
    InstallRequest nvme_req = ok;
    nvme_req.target_disk = "/dev/nvme0n1";
    const auto nvme_plan = plan_install(nvme_req, {nvme});
    assert(!nvme_plan.valid);
    assert(nvme_plan.error.find("12 GiB") != std::string::npos);

    // USB flash under 64 GiB is lower tier. A USB hard disk is not.
    // A USB disk with no rota field is not assumed to be flash.
    const auto stick = disk_from_json(R"json({
      "blockdevices": [{
        "name": "sdb", "path": "/dev/sdb", "size": 16000000000,
        "type": "disk", "tran": "usb", "rota": 0
      }]
    })json");
    assert(is_low_storage_tier(stick));
    const auto usb_hdd = disk_from_json(R"json({
      "blockdevices": [{
        "name": "sdc", "path": "/dev/sdc", "size": 1000000000000,
        "type": "disk", "tran": "usb", "rota": 1
      }]
    })json");
    assert(!is_low_storage_tier(usb_hdd));
    const auto usb_unknown = disk_from_json(R"json({
      "blockdevices": [{
        "name": "sdd", "path": "/dev/sdd", "size": 16000000000,
        "type": "disk", "tran": "usb"
      }]
    })json");
    assert(!usb_unknown.rotational_known);
    assert(!is_low_storage_tier(usb_unknown));

    // A large USB SSD keeps the desktop layout.
    const auto usb_ssd = disk_from_json(R"json({
      "blockdevices": [{
        "name": "sde", "path": "/dev/sde", "size": 128000000000,
        "type": "disk", "tran": "usb", "rota": false
      }]
    })json");
    assert(!is_low_storage_tier(usb_ssd));

    const auto live = parse_lsblk_json(kFixtureLsblk);
    assert(!is_low_storage_tier(live[0]));
}

void test_esp_selection_requires_a_safe_partition() {
    const auto data = parse_lsblk_json(R"json({"blockdevices":[
      {"type":"disk","name":"sda","pttype":"dos","children":[
        {"type":"part","name":"sda1","size":104857600,"parttype":"0xc","fstype":"vfat","label":"EFI"}
      ]}]})json");
    assert(!data[0].partitions[0].is_esp && data[0].esp_partition_path.empty());

    HostEnvironment env;
    env.firmware = FirmwareMode::UEFI;
    InstallRequest req;
    req.confirmed = true;
    req.target_partition = "/dev/nvme0n1p4";
    req.mode = InstallMode::RepairBootloader;
    auto disks = parse_lsblk_json(kFixtureLsblk);
    auto& disk = disks.at(1);
    auto& esp = disk.partitions.front();
    for (const auto* path : {"/dev/missing", "/dev/nvme0n1p2", "/dev/nvme0n1p4"}) {
        req.esp_partition = path;
        assert(!plan_install(req, disks, env).valid);
    }
    req.esp_partition.clear();
    for (const auto* fs : {"ntfs", "apfs", "ext4", "crypto_LUKS", "exfat"}) {
        esp.fstype = fs;
        assert(!plan_install(req, disks, env).valid);
    }
    esp.fstype.clear();
    const auto format = plan_install(req, disks, env);
    assert(format.valid && format.esp_action == EspAction::FormatExistingEsp);
    esp.fstype = "vfat";
    esp.read_only = true;
    assert(!plan_install(req, disks, env).valid);
    esp.read_only = false;
    esp.mountpoint = "/media/efi";
    assert(!plan_install(req, disks, env).valid);
    esp.mountpoint.clear();

    // Another internal disk can supply a FAT ESP. Never format it or select live media.
    auto& other = disks.at(0);
    other.is_live_medium = false;
    other.read_only = false;
    other.removable = false;
    other.transport = "sata";
    other.partitions = {esp};
    other.partitions[0].name = "sdb1";
    other.partitions[0].path = other.esp_partition_path = "/dev/sdb1";
    other.partitions[0].parent_disk = other.path;
    disk.esp_partition_path.clear();
    disk.partitions.erase(disk.partitions.begin());
    disk.disk_sequence = "17";
    other.disk_sequence = "23";
    for (auto mode : {InstallMode::RepairBootloader, InstallMode::ReinstallPreserveData}) {
        req.mode = mode;
        req.esp_partition.clear();
        const auto reviewed = plan_install(req, disks, env);
        assert(reviewed.valid && reviewed.esp_action == EspAction::UseExistingAtBoot);
        assert(reviewed.reviewed_disks.size() == 2);
        assert(has_arg(reviewed.finn_install_args, "--disk-seq"));
        assert(has_arg(reviewed.finn_install_args, "--esp-disk-seq"));
        assert(has_arg(reviewed.finn_install_args, "17"));
        assert(has_arg(reviewed.finn_install_args, "23"));
        auto changed = disks;
        changed[0].partitions[0].uuid = "1234-ABCD";
        assert(plan_install(req, changed, env) != reviewed);
        changed = disks;
        changed[1].disk_sequence = "27";
        assert(plan_install(req, changed, env) != reviewed);
        changed = disks;
        changed[1].table_uuid = "new table";
        assert(plan_install(req, changed, env) != reviewed);
        assert(plan_install(req, disks, env) == reviewed);
        other.is_live_medium = true;
        assert(!plan_install(req, disks, env).valid);
        req.esp_partition = other.esp_partition_path;
        assert(!plan_install(req, disks, env).valid);
        other.is_live_medium = false;
        other.removable = true;
        assert(!plan_install(req, disks, env).valid);
        other.removable = false;
        other.read_only = true;
        assert(!plan_install(req, disks, env).valid);
        other.read_only = false;
        other.partitions[0].fstype.clear();
        assert(!plan_install(req, disks, env).valid);
        other.partitions[0].fstype = "vfat";
        assert(plan_install(req, disks, env).valid);
    }
}

void test_reinstall_and_bootloader_repair() {
    const auto disks = parse_lsblk_json(kFixtureLsblk);
    HostEnvironment uefi_env;
    uefi_env.firmware = FirmwareMode::UEFI;

    InstallRequest rein;
    rein.mode = InstallMode::ReinstallPreserveData;
    rein.target_partition = "/dev/nvme0n1p4";
    rein.confirmed = true;
    const auto rp = plan_install(rein, disks, uefi_env);
    assert(rp.valid);
    assert(has_arg(rp.finn_install_args, "reinstall"));
    assert(has_arg(rp.finn_install_args, "--offline-only"));

    // NTFS cannot be used for FinnOS ReinstallPreserveData.
    InstallRequest bad_rein = rein;
    bad_rein.target_partition = "/dev/nvme0n1p2";
    assert(!plan_install(bad_rein, disks, uefi_env).valid);

    InstallRequest br;
    br.mode = InstallMode::RepairBootloader;
    br.target_partition = "/dev/nvme0n1p4";
    br.confirmed = true;
    const auto bp = plan_install(br, disks, uefi_env);
    assert(bp.valid);
    assert(has_arg(bp.finn_install_args, "repair-boot"));
    assert(bp.esp_action == EspAction::UseExistingAtBoot);
    for (const auto* label : {"FINNOS_A", "finnos_b", "FINNOS_DATA"}) {
        auto ab = disks;
        ab[1].partitions[3].partlabel = label;
        assert(!plan_install(br, ab, uefi_env).valid);
        assert(!plan_install(rein, ab, uefi_env).valid);
        auto target = rein;
        target.mode = InstallMode::TargetPartition;
        assert(!plan_install(target, ab, uefi_env).valid);
    }
    br.target_partition = "/dev/nvme0n1p2";
    assert(!plan_install(br, disks, uefi_env).valid);
    br.target_partition = "/dev/nvme0n1p1";
    assert(!plan_install(br, disks, uefi_env).valid);

    HostEnvironment bios_env;
    bios_env.firmware = FirmwareMode::LegacyBios;
    constexpr std::uint64_t mib = 1024 * 1024;
    for (auto mode : {InstallMode::ReinstallPreserveData, InstallMode::RepairBootloader}) {
        auto targets = disks;
        auto& disk = targets[1];
        InstallRequest req = rein;
        req.mode = mode;
        disk.free_regions = {{mib + 512, 3 * mib, 2 * mib - 512, false}};
        assert(!plan_install(req, targets, bios_env).valid);
        disk.free_regions = {{mib + 512, 4 * mib, 3 * mib - 512, false}};
        const auto create = plan_install(req, targets, bios_env);
        assert(create.valid && create.need_bios_boot && create.esp_action == EspAction::None);
        assert(has_arg(create.finn_install_args, "--need-bios-boot"));
        assert(!has_arg(create.finn_install_args, "--esp-part"));
        assert(create.steps.front().find("BIOS Boot") != std::string::npos);

        disk.free_regions.clear();
        disk.has_bios_boot = true;
        auto& boot = disk.partitions[0];
        boot.parttype = "21686148-6449-6e6f-744e-656564454649";
        assert(!plan_install(req, targets, bios_env).valid);
        boot.fstype.clear();
        boot.size_bytes = mib;
        const auto reuse = plan_install(req, targets, bios_env);
        assert(reuse.valid && !reuse.need_bios_boot);
        assert(!has_arg(reuse.finn_install_args, "--need-bios-boot"));
    }
}

}  // namespace

int main() {
    test_lsblk_parsing_and_os_detection();
    test_live_media_without_a_boot_mount();
    test_probe_os_directory();
    test_sha512_and_offline_image_integrity();
    test_planner_messages_preserve_targets_and_arguments();
    test_clean_erase_gpt_mbr_ab_and_offline_only();
    test_owner_signed_install_profile();
    test_windows11_100m_esp_and_missing_efi_auto_remediation();
    test_dualboot_free_space_and_parted_free_parser();
    test_mbr_esp_four_primary_limit_and_disk_ops();
    test_windows_bios_mbr_3_primary_dualboot_and_bls();
    test_low_storage_tier();
    test_esp_selection_requires_a_safe_partition();
    test_reinstall_and_bootloader_repair();
    std::puts("test_recovery: ok");
    return 0;
}
