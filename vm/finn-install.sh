#!/bin/bash
# FinnOS universal offline-first installer & recovery backend.
#
#   finn-install --disk /dev/nvme0n1 --mode clean --table gpt --offline-only --yes
#   finn-install --disk /dev/nvme0n1 --mode dualboot-resize --resize-part /dev/nvme0n1p3 --resize-mb 150000 --yes
#   finn-install --disk /dev/nvme0n1 --mode dualboot-free --free-start-mb 130000 --free-end-mb 250000 --yes
#   finn-install --disk /dev/nvme0n1 --mode partition --root-part /dev/nvme0n1p4 --esp-action split-esp --yes
#   finn-install --disk /dev/nvme0n1 --mode reinstall --root-part /dev/nvme0n1p4 --yes
#   finn-install --disk /dev/nvme0n1 --mode repair-boot --root-part /dev/nvme0n1p4 --yes
#
# Installs directly from the local offline OS image carried inside the live
# installation media (/run/archiso/airootfs or airootfs.sfs) or a dedicated
# FINNOS_RECOVERY partition — zero internet access required.
#
# Automatically handles GPT and MBR disks, UEFI and Legacy BIOS firmware,
# dual-booting alongside Windows / macOS / Linux, tiny 100 MiB Windows ESPs
# (mounted at /boot/efi with GRUB UEFI so mkinitcpio never hits ENOSPC),
# missing EFI or GPT BIOS Boot partitions (generated automatically), trailing
# Windows Recovery partitions (bounded to exact [NEW_END, ORIG_END]), and MBR
# extended/logical partitions.
set -euo pipefail

HOST="${FINN_HOST_URL:-}"
ISO_MNT="${FINN_ISO_MNT:-/finnos-iso}"
MNT="${FINN_TARGET_MNT:-/mnt}"
LIVE_AIROOTFS="${FINN_LIVE_AIROOTFS:-/run/archiso/airootfs}"
LIVE_BOOTMNT="${FINN_LIVE_BOOTMNT:-/run/archiso/bootmnt}"
RECOVERY_MNT="${FINN_RECOVERY_MNT:-/run/finn/recovery}"
SYS_EFI="${FINN_SYS_EFI:-/sys/firmware/efi}"
LOG="${FINN_INSTALL_LOG:-/tmp/finn-install.log}"

SRC=""
DISK=""
DISK_ARG=""
DISK_SEQ=""
ESP_DISK_SEQ=""
HOSTNAME_ARG=""
TIMEZONE_ARG=""
KEYBOARD_ARG=""
PROFILE=""
ADMIN_FILE=""
PROFILE_PACKAGES=""
PROFILE_DIR=""
INSTALL_MODE="clean"
TABLE_KIND="gpt"
FIRMWARE_ARG=""
ESP_ACTION="auto"
ROOT_PART_ARG=""
ESP_PART_ARG=""
RESIZE_PART_ARG=""
RESIZE_MB_ARG=""
FREE_START_MB=""
FREE_END_MB=""
IMAGE_ARG="${FINN_IMAGE_PATH:-}"
NEED_BIOS_BOOT=0
CREATE_RECOVERY_PART=0
OFFLINE_ONLY=0
AB_SLOTS=0
COMPACT=0
ESP_MIB=512
ASSUME_YES=0

# The live kernel must explicitly request the port before we mirror logs
# or enable it in the installed boot entry.
SERIAL=0
SERIAL_PORT=""
if grep -Eq '(^|[[:space:]])console=ttyAMA0(,|[[:space:]]|$)' /proc/cmdline 2>/dev/null && [ -w /dev/ttyAMA0 ]; then
    SERIAL_PORT=/dev/ttyAMA0
elif grep -Eq '(^|[[:space:]])console=ttyS0(,|[[:space:]]|$)' /proc/cmdline 2>/dev/null && [ -w /dev/ttyS0 ]; then
    SERIAL_PORT=/dev/ttyS0
fi
[ -z "$SERIAL_PORT" ] || SERIAL=1
LOG_DIR=""
LOG_TEE=""
: >"$LOG"
if LOG_DIR="$(mktemp -d "${TMPDIR:-/tmp}/finn-install.XXXXXX")" &&
   mkfifo -m 600 "$LOG_DIR/log" &&
   exec 3<>"$LOG_DIR/log"; then
    # A serial login already writes to this port. Keep FINN_SERIAL for the installed boot entry.
    if [ "$SERIAL" = 1 ] && ! [ "$SERIAL_PORT" -ef /proc/self/fd/1 ]; then
        tee "$LOG" "$SERIAL_PORT" <"$LOG_DIR/log" 3>&- &
    else
        tee "$LOG" <"$LOG_DIR/log" 3>&- &
    fi
    LOG_TEE=$!
    exec >&3 2>&1
else
    exec 3>&1
    exec >>"$LOG" 2>&1
    echo "warning: the installer log cannot be mirrored to this console" >&3
fi

report_completion() {
    echo "$1"
    # Recovery requires the final marker even when the log FIFO was unavailable.
    if [ -z "$LOG_TEE" ]; then echo "$1" >&3; fi
}

# Best-effort CI log posting only when an explicit host capture URL is active
# and --offline-only was NOT requested.
post() {
    [ "$OFFLINE_ONLY" = 0 ] || return 0
    [ -n "$HOST" ] || return 0
    curl -s --connect-timeout 2 --max-time 5 \
         -X POST --data-binary @"$LOG" "$HOST/log" -o /dev/null 2>/dev/null || true
}

post_line() {
    [ "$OFFLINE_ONLY" = 0 ] || return 0
    [ -n "$HOST" ] || return 0
    curl -s --connect-timeout 2 --max-time 5 \
         --data-binary "$1" "$HOST/log" -o /dev/null 2>/dev/null || true
}

STEP="arguments"
die() { echo "error: $*" >&2; exit 1; }

CLEANUP_MOUNTS=()
TARGET_MOUNTS=()
TARGET_MOUNT_IDS=()
PROBE_MOUNTED=0
PRESERVE_DIR=""
MOUNTED_ISO=0

remember_target_mount() {
    local id
    id="$(findmnt -no ID -M "$1")" || die "cannot confirm mount at $1"
    [[ "$id" =~ ^[1-9][0-9]*$ ]] || die "cannot identify mount at $1"
    TARGET_MOUNTS+=("$1")
    TARGET_MOUNT_IDS+=("$id")
}

# Another process can replace a mount or add one under the installation
# directory. Release only mounts we made, in reverse order.
release_target_mounts() {
    local i path id
    for (( i=${#TARGET_MOUNTS[@]}-1; i>=0; --i )); do
        path="${TARGET_MOUNTS[$i]}"
        id="$(findmnt -no ID -M "$path" 2>/dev/null)" || id=""
        if [ "$id" != "${TARGET_MOUNT_IDS[$i]}" ]; then
            echo "warning: mount at $path changed. Inspect it before retrying." >&2
            return 1
        fi
        umount "$path" || return 1
        unset 'TARGET_MOUNTS[i]' 'TARGET_MOUNT_IDS[i]'
    done
}

cleanup_temp_mounts() {
    local idx
    if [ "$PROBE_MOUNTED" = 1 ]; then
        umount "$MNT" || echo "warning: could not unmount read-only probe at $MNT"
        PROBE_MOUNTED=0
    fi
    for (( idx=${#CLEANUP_MOUNTS[@]}-1; idx>=0; idx-- )); do
        umount "${CLEANUP_MOUNTS[$idx]}" 2>/dev/null || true
        rmdir "${CLEANUP_MOUNTS[$idx]}" 2>/dev/null || true
    done
    CLEANUP_MOUNTS=()
    if [ "$MOUNTED_ISO" = 1 ]; then
        umount "$ISO_MNT" 2>/dev/null || echo "warning: could not unmount $ISO_MNT"
        MOUNTED_ISO=0
    fi
}

stop_log() {
    exec 1>&- 2>&- 3>&-
    if [ -n "$LOG_TEE" ]; then
        wait "$LOG_TEE" 2>/dev/null || true
        LOG_TEE=""
    fi
    if [ -n "$LOG_DIR" ]; then
        rm -rf "$LOG_DIR"
        LOG_DIR=""
    fi
}

failed() {
    local rc=$?
    if [ -n "$PROFILE_DIR" ]; then
        rm -rf "$PROFILE_DIR"
    fi
    if [ -n "$PRESERVE_DIR" ]; then
        rm -rf "$PRESERVE_DIR"
    fi
    release_target_mounts || echo "warning: check remaining mounts at $MNT" >&2
    cleanup_temp_mounts
    if [ "$rc" -ne 0 ]; then
        echo "FINN_INSTALL_FAILED: step \"$STEP\" exited $rc"
    fi
    stop_log
    if [ "$rc" -ne 0 ]; then
        post
    fi
}
trap failed EXIT

step() {
    STEP="$1"
    printf '\n===== %s =====\n' "$1"
    post
}

usage() {
    cat <<EOF
usage: finn-install --disk <device> [options]

  --disk <device>            target whole disk, e.g. /dev/nvme0n1 or /dev/sda
  --disk-seq <number>        expected Linux disk sequence at review
  --esp-disk-seq <number>    expected sequence of the disk holding --esp-part
  --mode <mode>              clean (default), dualboot-free, dualboot-resize,
                             partition, reinstall, repair-boot
  --table <gpt|mbr>          partition table for clean erase (default: gpt)
  --firmware <uefi|bios>     firmware mode override (default: auto-detect)
  --esp-action <action>      auto, share-boot, share-boot-efi, format-esp,
                             create-esp, split-esp, new-table, none
  --root-part <dev>          target/existing FinnOS root partition
  --esp-part <dev>           existing EFI System Partition to share/repair
  --resize-part <dev>        existing Windows/Linux partition to shrink
  --resize-mb <mib>          new size in MiB for --resize-part
  --free-start-mb <mib>      unallocated gap start in MiB (dualboot-free)
  --free-end-mb <mib>        unallocated gap end in MiB (dualboot-free)
  --image <path>             local offline OS image (dir, .sfs, or .tar.zst)
  --offline-only             strictly forbid any internet/network fetch
  --need-bios-boot           auto-create 2 MiB BIOS Boot (ef02) on GPT disk
  --create-recovery-part     create FINNOS_RECOVERY partition with offline image
  --hostname <name>          optional CLI override (default: finnos; set in OOBE)
  --timezone <tz>            optional CLI override (default: UTC; set in OOBE)
  --keyboard <layout[:variant]>  XKB selection for first setup on a fresh installation
  --profile <file>           offline managed setup (clean mode, explicit --disk and --yes)
  --admin-password-file <file>  private per-machine password for the managed finn account
  --profile-packages <dir>   optional offline directory of signed packages and dependencies
  --ab-slots                 partition for OTA A/B slots (FINNOS_A/B/DATA)
  --compact                  lower-tier layout: 8 GB minimum, 256 MiB EFI, one system copy
  --yes                      unattended install, requires --disk
  -h, --help                 show this help

There is no default disk, and finn-install never guesses one.
EOF
}

# A second target or a missing value can change which disk a caller intended
# to erase. Accept both option spellings, but only one value for each field.
initial_args=$#
value_options=" "
while [ $# -gt 0 ]; do
    option="${1%%=*}"
    case "$option" in
        --disk|--mode|--table|--firmware|--esp-action|--root-part|--esp-part|--resize-part|\
        --resize-mb|--free-start-mb|--free-end-mb|--image|--disk-seq|--esp-disk-seq|--hostname|--timezone)
            case "$value_options" in *" $option "*) die "duplicate $option" ;; esac
            value_options+="$option "
            if [ "$1" = "$option" ]; then
                shift
                value="${1:-}"
            else
                value="${1#*=}"
            fi
            case "$value" in ""|--*) die "$option needs a value" ;; esac
            case "$option" in
                --disk)          DISK_ARG="$value" ;;
                --disk-seq)      DISK_SEQ="$value" ;;
                --esp-disk-seq)  ESP_DISK_SEQ="$value" ;;
                --mode)          INSTALL_MODE="$value" ;;
                --table)         TABLE_KIND="$value" ;;
                --firmware)      FIRMWARE_ARG="$value" ;;
                --esp-action)    ESP_ACTION="$value" ;;
                --root-part)     ROOT_PART_ARG="$value" ;;
                --esp-part)      ESP_PART_ARG="$value" ;;
                --resize-part)   RESIZE_PART_ARG="$value" ;;
                --resize-mb)     RESIZE_MB_ARG="$value" ;;
                --free-start-mb) FREE_START_MB="$value" ;;
                --free-end-mb)   FREE_END_MB="$value" ;;
                --image)         IMAGE_ARG="$value" ;;
                --hostname)      HOSTNAME_ARG="$value" ;;
                --timezone)      TIMEZONE_ARG="$value" ;;
            esac
            shift
            continue ;;
    esac
    case "$1" in
        --offline-only)     OFFLINE_ONLY=1; shift ;;
        --profile)          [ -n "${2:-}" ] && [ -z "$PROFILE" ] || die "expected one --profile file"; PROFILE="$2"; shift 2 ;;
        --admin-password-file)
            [ -n "${2:-}" ] && [ -z "$ADMIN_FILE" ] || die "expected one --admin-password-file"
            ADMIN_FILE="$2"; shift 2 ;;
        --profile-packages)
            [ -n "${2:-}" ] && [ -z "$PROFILE_PACKAGES" ] || die "expected one --profile-packages directory"
            PROFILE_PACKAGES="$2"; shift 2 ;;
        --need-bios-boot)   NEED_BIOS_BOOT=1; shift ;;
        --create-recovery-part) CREATE_RECOVERY_PART=1; shift ;;
        --keyboard)
            [ $# -ge 2 ] && [[ "$2" =~ ^[a-z0-9][a-z0-9_-]{0,15}(:[A-Za-z0-9_-]{1,24})?$ ]] ||
                die "invalid --keyboard (expected layout or layout:variant)"
            KEYBOARD_ARG="$2"
            shift 2 ;;
        --ab-slots)         AB_SLOTS=1; shift ;;
        --compact)          COMPACT=1; shift ;;
        --yes|-y)           ASSUME_YES=1; shift ;;
        -h|--help)          usage; exit 0 ;;
        *)                  usage >&2; die "unknown argument: $1" ;;
    esac
done

# A profile never chooses a disk or grants consent, including via boot parameters.
if [ -n "$PROFILE$ADMIN_FILE$PROFILE_PACKAGES" ]; then
    OFFLINE_ONLY=1
    [ -n "$PROFILE" ] && [ -n "$ADMIN_FILE" ] ||
        die "--profile and --admin-password-file are required together"
    [ "$INSTALL_MODE" = clean ] && [ -n "$DISK_ARG" ] && [ "$ASSUME_YES" = 1 ] ||
        die "managed setup requires clean mode, an explicit --disk and --yes"
    [ -z "${FINN_PASSWORD:-}" ] || die "managed setup uses only --admin-password-file"
    [ -z "$KEYBOARD_ARG" ] || die "set the keyboard in the managed profile"
    PROVISION="$(dirname "$0")/finn-provision.py"
    [ -f "$PROVISION" ] || die "managed setup helper is missing from this medium"
fi

# Keep the boot image protected even if early userspace copied it into RAM.
LIVE_ISO_LABEL=""
boot_args=()
if [ -r /proc/cmdline ]; then
    read -r -a boot_args < /proc/cmdline || :
fi
# Bash 3 treats an empty array as unset under nounset.
for word in "${boot_args[@]-}"; do
    case "$word" in archisolabel=*) LIVE_ISO_LABEL="${word#archisolabel=}" ;; esac
    # Boot-time consent belongs to the automatic invocation. An explicit
    # command from Recovery or the live shell makes its own disk choice.
    [ "$initial_args" = 0 ] || continue
    case "$word" in
        finn.disk=*)
            [ -z "$DISK_ARG" ] && [ -n "${word#finn.disk=}" ] ||
                die "expected exactly one nonempty finn.disk target"
            DISK_ARG="${word#finn.disk=}" ;;
        finn.hostname=*) [ -n "$HOSTNAME_ARG" ] || HOSTNAME_ARG="${word#finn.hostname=}" ;;
        finn.timezone=*) [ -n "$TIMEZONE_ARG" ] || TIMEZONE_ARG="${word#finn.timezone=}" ;;
        finn.ab)         AB_SLOTS=1 ;;
        finn.yes)        ASSUME_YES=1 ;;
    esac
done
[ "$ASSUME_YES" != 1 ] || [ -n "$DISK_ARG" ] ||
    die "unattended installation requires an explicit disk target"

HOSTNAME_ARG="${HOSTNAME_ARG:-${FINN_HOSTNAME:-finnos}}"
[[ "$HOSTNAME_ARG" =~ ^[A-Za-z0-9]([A-Za-z0-9-]{0,61}[A-Za-z0-9])?$ ]] ||
    die "invalid --hostname (expected a single host label)"
TIMEZONE_ARG="${TIMEZONE_ARG:-${FINN_TIMEZONE:-}}"
check_timezone() {
    local zone="$1/usr/share/zoneinfo/$TIMEZONE_ARG"
    # tzdata also contains indexes and tables that cannot serve as localtime.
    [[ "$TIMEZONE_ARG" =~ ^[a-zA-Z0-9_+-]+(/[a-zA-Z0-9_+-]+)*$ ]] &&
        [ -f "$zone" ] && [ "$(head -c 4 "$zone")" = TZif ] ||
        die "invalid --timezone (expected an installed time zone such as Europe/Istanbul)"
}

# Determine firmware mode honestly (UEFI vs Legacy BIOS).
if [ -z "$FIRMWARE_ARG" ]; then
    if [ -d "$SYS_EFI" ]; then
        FIRMWARE_ARG="uefi"
    else
        FIRMWARE_ARG="bios"
    fi
fi
[ "$FIRMWARE_ARG" = "uefi" ] || [ "$FIRMWARE_ARG" = "bios" ] || die "invalid --firmware: $FIRMWARE_ARG"

for seq in "$DISK_SEQ" "$ESP_DISK_SEQ"; do
    [[ -z "$seq" || "$seq" =~ ^[1-9][0-9]*$ ]] || die "invalid disk sequence"
done
[ -z "$ESP_DISK_SEQ" ] || [ -n "$ESP_PART_ARG" ] || die "--esp-disk-seq requires --esp-part"
case "$INSTALL_MODE" in
    clean|dualboot-free|dualboot-resize|partition|reinstall|repair-boot) ;;
    *) die "invalid --mode: $INSTALL_MODE" ;;
esac
case "$TABLE_KIND" in gpt|mbr) ;; *) die "invalid --table: $TABLE_KIND" ;; esac
if [ "$AB_SLOTS" = 1 ]; then
    [ "$INSTALL_MODE" = clean ] && [ "$TABLE_KIND" = gpt ] ||
        die "--ab-slots requires --mode clean and --table gpt"
fi
[ "$INSTALL_MODE" = clean ] || [ "$CREATE_RECOVERY_PART" = 0 ] ||
    die "--create-recovery-part requires --mode clean"
case "$ESP_ACTION" in
    auto) ;;
    none)
        [ -z "$ESP_PART_ARG" ] || die "--esp-action none conflicts with --esp-part"
        [ "$FIRMWARE_ARG" != uefi ] || [ "$INSTALL_MODE" = clean ] ||
            die "UEFI installation requires an EFI System Partition" ;;
    share-boot|share-boot-efi|format-esp)
        [ -n "$ESP_PART_ARG" ] || die "--esp-action $ESP_ACTION requires --esp-part" ;;
    create-esp|split-esp)
        [ -z "$ESP_PART_ARG" ] || die "--esp-action $ESP_ACTION conflicts with --esp-part"
        [ "$ESP_ACTION" != split-esp ] || [ "$INSTALL_MODE" = partition ] ||
            die "--esp-action split-esp requires --mode partition" ;;
    new-table) [ "$INSTALL_MODE" = clean ] || die "--esp-action new-table requires --mode clean" ;;
    *) die "invalid --esp-action: $ESP_ACTION" ;;
esac
if [ "$INSTALL_MODE" = clean ]; then
    [ -z "$ESP_PART_ARG" ] || die "--esp-part cannot be reused during a clean install"
    case "$ESP_ACTION" in auto|none|new-table) ;; *) die "invalid --esp-action for clean install" ;; esac
fi
if [ "$FIRMWARE_ARG" = bios ]; then
    [ -z "$ESP_PART_ARG" ] || die "--esp-part requires UEFI"
    case "$ESP_ACTION" in auto|none|new-table) ;; *) die "--esp-action $ESP_ACTION requires UEFI" ;; esac
elif [ "$NEED_BIOS_BOOT" = 1 ]; then
    die "--need-bios-boot requires BIOS mode"
fi
case "$INSTALL_MODE" in
    partition|reinstall|repair-boot) [ -n "$ROOT_PART_ARG" ] || die "--root-part is required for $INSTALL_MODE" ;;
    *) [ -z "$ROOT_PART_ARG" ] || die "--root-part conflicts with --mode $INSTALL_MODE" ;;
esac

# Bash arithmetic accepts expressions and octal literals. Disk coordinates
# must be decimal MiB values representable as signed 64-bit byte offsets.
valid_mib() {
    [[ "$1" =~ ^[1-9][0-9]{0,12}$ ]] && [ "$1" -le 8796093022207 ]
}
if [ "$INSTALL_MODE" = dualboot-resize ]; then
    [ -n "$RESIZE_PART_ARG" ] || die "--resize-part is required for dualboot-resize"
    valid_mib "$RESIZE_MB_ARG" || die "--resize-mb requires a positive decimal size in MiB"
elif [ -n "$RESIZE_PART_ARG$RESIZE_MB_ARG" ]; then
    die "--resize-part and --resize-mb require --mode dualboot-resize"
fi
if [ -n "$FREE_START_MB$FREE_END_MB" ]; then
    [ "$INSTALL_MODE" = dualboot-free ] || die "--free-start-mb and --free-end-mb require --mode dualboot-free"
    valid_mib "$FREE_START_MB" && valid_mib "$FREE_END_MB" ||
        die "--free-start-mb and --free-end-mb require two positive decimal values in MiB"
    [ "$FREE_START_MB" -lt "$FREE_END_MB" ] || die "--free-end-mb must exceed --free-start-mb"
fi

SECURE_ROOT_UUID=""
if grep -Eq '(^| )finn\.secure=live( |$)' /proc/cmdline || [ -e /run/finn-secure/manifest ]; then
    # Only the signed initramfs stages these files. Do not fall back to
    # ordinary boot entries when any part of the signed media is missing.
    source "$(dirname "$0")/finn-secure-boot.sh"
    secure_preflight /run/finn-secure
fi

list_install_disks() {
    local list node kind ro size model tree formats found=0
    list="$(lsblk -dnpo PATH,TYPE,RO,SIZE,MODEL)" || die "cannot list disks"
    while read -r node kind ro size model; do
        [ "$kind" = disk ] && [ "$ro" = 0 ] || continue
        case "$node" in /dev/zram*|/dev/ram[0-9]*|/dev/fd[0-9]*) continue ;; esac
        tree="$(lsblk -rno TYPE,RO,MOUNTPOINTS "$node")" || continue
        awk 'NF != 2 || ($1 != "disk" && $1 != "part") || $2 != "0" {exit 1}' <<< "$tree" || continue
        # Copy-to-RAM boots may have unmounted the installer USB already.
        formats="$(lsblk -rno FSTYPE "$node")" || continue
        grep -qix iso9660 <<< "$formats" && continue
        printf '  %s  %s  %s\n' "$node" "$size" "$model"
        found=1
    done <<< "$list"
    [ "$found" = 1 ] || echo "No unmounted writable disks detected."
}

if [ -z "$DISK_ARG" ]; then
    echo "Unmounted writable disks:"
    list_install_disks
    echo
    while :; do
        printf 'Disk to install onto (e.g. /dev/sda), or Ctrl-C to abort:\n'
        if ! read -r DISK_ARG; then
            trap - EXIT
            echo
            echo "no disk named; nothing was written" >&2
            stop_log
            exit 2
        fi
        [ -n "$DISK_ARG" ] || continue
        if [ ! -b "$DISK_ARG" ] && [ "${FINN_ALLOW_FILE_DISK:-0}" != 1 ]; then
            echo "not a block device: $DISK_ARG" >&2
            continue
        fi
        break
    done
fi

is_dev_node() {
    [ -b "$1" ] || { [ "${FINN_ALLOW_FILE_DISK:-0}" = 1 ] && [ -e "$1" ]; }
}

# Verify SHA-512 sidecar if present next to an offline image file.
verify_sha512_sidecar() {
    local target="$1"
    local sidecar="$2"
    [ -f "$sidecar" ] || return 0
    [ -f "$target" ] || die "checksum sidecar $sidecar exists, but image $target is missing"
    local expected actual
    expected="$(awk '{print tolower($1); exit}' "$sidecar")"
    [ "${#expected}" -eq 128 ] || die "malformed SHA-512 checksum file: $sidecar"
    if command -v sha512sum >/dev/null 2>&1; then
        actual="$(sha512sum "$target" | awk '{print tolower($1)}')"
    elif command -v shasum >/dev/null 2>&1; then
        actual="$(shasum -a 512 "$target" | awk '{print tolower($1)}')"
    else
        die "neither sha512sum nor shasum is available to verify $target"
    fi
    if [ "$actual" != "$expected" ]; then
        die "SHA-512 integrity check FAILED for $target (expected $expected, got $actual)"
    fi
    echo "image integrity verified (SHA-512): $(basename "$target")"
}

# ── Step 0: Locate & verify the local offline OS image ───────────────────────
step "[0/8] VERIFY OFFLINE OS IMAGE"
OFFLINE_ROOT=""
OFFLINE_IMAGE_FILE=""
OFFLINE_IMAGE_KIND=""
OFFLINE_KERNEL=""
OFFLINE_SFS_PATH=""
OFFLINE_SFS_SHA=""
ARCH_NOW="$(uname -m)"

find_kernel_near() {
    local base="$1"
    local kcand
    for kcand in \
        "$base/finn/boot/$ARCH_NOW/vmlinuz-linux" \
        "$base/finn/boot/$ARCH_NOW/vmlinuz-linux-aarch64" \
        "$base/finn/boot/$ARCH_NOW/Image" \
        "$base/vmlinuz-linux" \
        "$base/boot/vmlinuz-linux" \
        "$base/boot/Image" \
        "$LIVE_BOOTMNT/finn/boot/$ARCH_NOW/vmlinuz-linux" \
        "$LIVE_BOOTMNT/finn/boot/$ARCH_NOW/vmlinuz-linux-aarch64" \
        "$LIVE_BOOTMNT/finn/boot/$ARCH_NOW/Image" \
        "$LIVE_AIROOTFS"/usr/lib/modules/*/vmlinuz \
        /usr/lib/modules/*/vmlinuz; do
        if [ -f "$kcand" ]; then
            OFFLINE_KERNEL="$kcand"
            return 0
        fi
    done
    return 1
}

# 1. Explicit --image override
if [ -n "$IMAGE_ARG" ]; then
    if [ -d "$IMAGE_ARG/usr/bin" ] && [ -d "$IMAGE_ARG/var/lib/pacman/local" ]; then
        OFFLINE_ROOT="$IMAGE_ARG"
        OFFLINE_IMAGE_KIND="dir"
        find_kernel_near "$(dirname "$IMAGE_ARG")" || true
    elif [ -f "$IMAGE_ARG" ]; then
        OFFLINE_IMAGE_FILE="$IMAGE_ARG"
        case "$IMAGE_ARG" in
            *.sfs)
                OFFLINE_IMAGE_KIND="sfs"
                OFFLINE_SFS_PATH="$IMAGE_ARG"
                [ -f "${IMAGE_ARG%.sfs}.sha512" ] && OFFLINE_SFS_SHA="${IMAGE_ARG%.sfs}.sha512"
                [ -f "${IMAGE_ARG}.sha512" ] && OFFLINE_SFS_SHA="${IMAGE_ARG}.sha512"
                [ -n "$OFFLINE_SFS_SHA" ] && verify_sha512_sidecar "$OFFLINE_IMAGE_FILE" "$OFFLINE_SFS_SHA"
                ;;
            *.tar.zst|*.tar.gz|*.tar)
                OFFLINE_IMAGE_KIND="tar"
                [ -f "${IMAGE_ARG}.sha512" ] && verify_sha512_sidecar "$OFFLINE_IMAGE_FILE" "${IMAGE_ARG}.sha512"
                ;;
            *)
                die "unsupported offline image format: $IMAGE_ARG"
                ;;
        esac
        find_kernel_near "$(dirname "$IMAGE_ARG")" || true
    else
        die "specified --image does not exist or is invalid: $IMAGE_ARG"
    fi
fi

# 2. Active live squashfs root (/run/archiso/airootfs)
if [ -z "$OFFLINE_IMAGE_KIND" ] && [ -d "$LIVE_AIROOTFS/usr/bin" ] && [ -d "$LIVE_AIROOTFS/var/lib/pacman/local" ]; then
    OFFLINE_ROOT="$LIVE_AIROOTFS"
    OFFLINE_IMAGE_KIND="dir"
    if [ -f "$LIVE_BOOTMNT/finn/$ARCH_NOW/airootfs.sfs" ]; then
        OFFLINE_SFS_PATH="$LIVE_BOOTMNT/finn/$ARCH_NOW/airootfs.sfs"
        if [ -f "$LIVE_BOOTMNT/finn/$ARCH_NOW/airootfs.sha512" ]; then
            OFFLINE_SFS_SHA="$LIVE_BOOTMNT/finn/$ARCH_NOW/airootfs.sha512"
            verify_sha512_sidecar "$OFFLINE_SFS_PATH" "$OFFLINE_SFS_SHA"
        fi
    fi
    find_kernel_near "$LIVE_BOOTMNT" || true
fi

# 3. Raw squashfs on live bootmnt (/run/archiso/bootmnt/finn/<arch>/airootfs.sfs)
if [ -z "$OFFLINE_IMAGE_KIND" ] && [ -f "$LIVE_BOOTMNT/finn/$ARCH_NOW/airootfs.sfs" ]; then
    OFFLINE_IMAGE_FILE="$LIVE_BOOTMNT/finn/$ARCH_NOW/airootfs.sfs"
    OFFLINE_IMAGE_KIND="sfs"
    OFFLINE_SFS_PATH="$OFFLINE_IMAGE_FILE"
    if [ -f "$LIVE_BOOTMNT/finn/$ARCH_NOW/airootfs.sha512" ]; then
        OFFLINE_SFS_SHA="$LIVE_BOOTMNT/finn/$ARCH_NOW/airootfs.sha512"
        verify_sha512_sidecar "$OFFLINE_IMAGE_FILE" "$OFFLINE_SFS_SHA"
    fi
    find_kernel_near "$LIVE_BOOTMNT" || true
fi

# 4. Local Recovery Partition (mounted at /run/finn/recovery, /recovery, or discovered by LABEL=FINNOS_RECOVERY)
if [ -z "$OFFLINE_IMAGE_KIND" ]; then
    REC_SEARCH=("$RECOVERY_MNT" "/recovery" "/var/lib/finn/recovery")
    for rec_dir in "${REC_SEARCH[@]}"; do
        for cand in "$rec_dir/finnos.sfs" "$rec_dir/recovery.sfs" "$rec_dir/airootfs.sfs" "$rec_dir/finnos-rootfs.tar.zst"; do
            if [ -f "$cand" ]; then
                OFFLINE_IMAGE_FILE="$cand"
                case "$cand" in
                    *.sfs)
                        OFFLINE_IMAGE_KIND="sfs"
                        OFFLINE_SFS_PATH="$cand"
                        [ -f "${cand%.sfs}.sha512" ] && OFFLINE_SFS_SHA="${cand%.sfs}.sha512"
                        [ -n "$OFFLINE_SFS_SHA" ] && verify_sha512_sidecar "$cand" "$OFFLINE_SFS_SHA"
                        ;;
                    *.tar.zst)
                        OFFLINE_IMAGE_KIND="tar"
                        [ -f "${cand}.sha512" ] && verify_sha512_sidecar "$cand" "${cand}.sha512"
                        ;;
                esac
                find_kernel_near "$rec_dir" || true
                break 2
            fi
        done
    done
fi

if [ -z "$OFFLINE_IMAGE_KIND" ] && command -v blkid >/dev/null 2>&1; then
    for rdev in $(blkid -o device -t LABEL=FINNOS_RECOVERY 2>/dev/null || true); do
        TMP_REC="$(mktemp -d "${TMPDIR:-/tmp}/finn-rec-part.XXXXXX")"
        if mount -o ro "$rdev" "$TMP_REC" 2>/dev/null; then
            CLEANUP_MOUNTS+=("$TMP_REC")
            for cand in "$TMP_REC/finnos.sfs" "$TMP_REC/airootfs.sfs" "$TMP_REC/finnos-rootfs.tar.zst"; do
                if [ -f "$cand" ]; then
                    OFFLINE_IMAGE_FILE="$cand"
                    case "$cand" in
                        *.sfs)
                            OFFLINE_IMAGE_KIND="sfs"
                            OFFLINE_SFS_PATH="$cand"
                            [ -f "${cand%.sfs}.sha512" ] && OFFLINE_SFS_SHA="${cand%.sfs}.sha512"
                            [ -n "$OFFLINE_SFS_SHA" ] && verify_sha512_sidecar "$cand" "$OFFLINE_SFS_SHA"
                            ;;
                        *.tar.zst)
                            OFFLINE_IMAGE_KIND="tar"
                            [ -f "${cand}.sha512" ] && verify_sha512_sidecar "$cand" "${cand}.sha512"
                            ;;
                    esac
                    find_kernel_near "$TMP_REC" || true
                    break 2
                fi
            done
        else
            rmdir "$TMP_REC" 2>/dev/null || true
        fi
    done
fi

if [ "$OFFLINE_IMAGE_KIND" = sfs ] && [ "$INSTALL_MODE" != repair-boot ] &&
        ! command -v unsquashfs >/dev/null; then
    TMP_SFS="$(mktemp -d "${TMPDIR:-/tmp}/finn-sfs.XXXXXX")"
    if ! mount -t squashfs -o ro,loop,nodev,nosuid,noexec "$OFFLINE_IMAGE_FILE" "$TMP_SFS"; then
        rmdir "$TMP_SFS"
        die "Cannot read the offline SquashFS image without unsquashfs."
    fi
    CLEANUP_MOUNTS+=("$TMP_SFS")
    OFFLINE_ROOT="$TMP_SFS"
    OFFLINE_IMAGE_KIND=dir
fi

# Recovery can select a different image from the one it booted. Inspect the
# selected payload before making any partition changes for incompatible modes.
t2_payload() {
    local preset=usr/share/finn/t2/linux-t2.preset
    case "$OFFLINE_IMAGE_KIND" in
        dir) [ -f "$OFFLINE_ROOT/$preset" ] ;;
        sfs) command -v unsquashfs >/dev/null 2>&1 &&
                 unsquashfs -cat "$OFFLINE_IMAGE_FILE" "$preset" >/dev/null 2>&1 ;;
        tar) tar -tf "$OFFLINE_IMAGE_FILE" | sed 's|^\./||' | grep -Fx "$preset" >/dev/null ;;
        *) return 1 ;;
    esac
}
# A generic recovery stick can boot on a T2 Mac with external input. Detect
# the machine using the live system's classifier, never the selected archive.
t2_machine() {
    local helper
    for helper in "$(dirname "$(readlink -f "$0")")/../tools/finn-macbook-setup" \
            /opt/finnos/tools/finn-macbook-setup /usr/local/bin/finn-macbook-setup; do
        if [ -f "$helper" ]; then
            bash "$helper" t2-boot --is-t2
            return
        fi
    done
    if grep -q '^Apple' /sys/class/dmi/id/sys_vendor 2>/dev/null; then
        die "Cannot identify this Mac without finn-macbook-setup. Use current installation media."
    fi
    return 1
}
T2_PROFILE=0
if [ -f /usr/share/finn/t2/linux-t2.preset ] || t2_machine; then
    T2_PROFILE=1
    if [ "$INSTALL_MODE" != repair-boot ] && ! t2_payload; then
        die "The Intel T2 installer requires the offline T2 image."
    fi
elif t2_payload; then
    T2_PROFILE=1
fi
if [ "$T2_PROFILE" = 1 ]; then
    [ "$AB_SLOTS" = 0 ] || die "Intel T2 installation requires a single system slot. Generic A/B updates omit T2 drivers."
    [ "$FIRMWARE_ARG" = uefi ] || die "Boot the Intel T2 installer in UEFI mode."
    [ "$ESP_ACTION" != format-esp ] || die "Refusing to format an existing EFI partition on an Intel T2 Mac."
fi
IMAGE_MIB=0
if [ -n "$OFFLINE_IMAGE_KIND" ] && [ "$INSTALL_MODE" != repair-boot ]; then
    # Run the verifier from the booted installer, never from a selected image.
    verifier="$(dirname "$(readlink -f "$0")")/finn-verify-image.py"
    IMAGE_MIB="$(python3 -I "$verifier" "$ARCH_NOW" "$OFFLINE_IMAGE_KIND" "${OFFLINE_ROOT:-$OFFLINE_IMAGE_FILE}")" ||
        die "Offline image verification failed. No partitions were changed."
    [[ "$IMAGE_MIB" =~ ^[1-9][0-9]{0,12}$ ]] || die "Cannot determine the size of the offline image."
    echo "Space required for the system image: $IMAGE_MIB MiB"
    echo "offline OS image ready ($OFFLINE_IMAGE_KIND): ${OFFLINE_ROOT:-$OFFLINE_IMAGE_FILE} (kernel: ${OFFLINE_KERNEL:-in-root})"
elif [ "$OFFLINE_ONLY" = 1 ] && [ "$INSTALL_MODE" != "repair-boot" ]; then
    die "no local offline FinnOS image found (checked $LIVE_AIROOTFS, $LIVE_BOOTMNT, $RECOVERY_MNT, and LABEL=FINNOS_RECOVERY); refusing internet download under --offline-only"
fi

if [ -n "$TIMEZONE_ARG" ] && [ "$INSTALL_MODE" != repair-boot ]; then
    check_timezone "$OFFLINE_ROOT"
fi

# Locate source tree for finn-chroot.sh, assets, and scripts.
if [ -n "${FINN_SRC_DIR:-}" ] && [ -f "${FINN_SRC_DIR}/vm/finn-chroot.sh" ]; then
    SRC="$FINN_SRC_DIR"
    echo "payload found: $SRC"
elif [ -f /opt/finnos/vm/finn-chroot.sh ]; then
    SRC=/opt/finnos
    echo "payload found in the live root: $SRC"
elif [ -n "$OFFLINE_ROOT" ] && [ -f "$OFFLINE_ROOT/opt/finnos/vm/finn-chroot.sh" ]; then
    SRC="$OFFLINE_ROOT/opt/finnos"
    echo "payload found in offline image: $SRC"
else
    mkdir -p "$ISO_MNT"
    if ! mountpoint -q "$ISO_MNT"; then
        for dev in $(blkid -o device -t LABEL=FINNOS 2>/dev/null || true); do
            if mount -o ro "$dev" "$ISO_MNT"; then
                MOUNTED_ISO=1
                break
            fi
        done
    fi
    if mountpoint -q "$ISO_MNT" 2>/dev/null && [ -f "$ISO_MNT/vm/finn-chroot.sh" ]; then
        SRC="$ISO_MNT"
        echo "install disc found on $ISO_MNT"
    else
        if [ "$OFFLINE_ONLY" = 1 ] && [ -z "$OFFLINE_IMAGE_KIND" ] && [ "$INSTALL_MODE" != "repair-boot" ]; then
            die "offline source tree (/opt/finnos) is missing"
        fi
    fi
fi
post

if [ -n "$PROFILE" ]; then
    # Keep a checked snapshot outside the installed filesystem. The source
    # volume may be removed or changed while the disk image is copied.
    PROFILE_DIR="$(mktemp -d "${TMPDIR:-/run}/finn-profile.XXXXXXXX")"
    python3 -I "$PROVISION" prepare "$PROFILE" "$ADMIN_FILE" "$PROFILE_DIR/input" \
        --image "$OFFLINE_ROOT" --source "$SRC" --packages "$PROFILE_PACKAGES" ||
        die "managed setup preflight failed"
fi

# ── Step 1: Host prerequisite check (strictly offline when image is present) ─
step "[1/8] PREREQS"
if [ -z "$OFFLINE_IMAGE_KIND" ] && [ "$INSTALL_MODE" != "repair-boot" ]; then
    [ "$OFFLINE_ONLY" = 0 ] || die "cannot run online fallback when --offline-only is enabled"
    mkdir -p /etc/pacman.d
    if [ -n "$SRC" ] && [ -f "$SRC/repo/finnos-mirrorlist" ]; then
        install -m 644 "$SRC/repo/finnos-mirrorlist" /etc/pacman.d/finnos-mirrorlist
    else
        cat > /etc/pacman.d/finnos-mirrorlist <<'EOF'
# FinnOS pacman repository mirrorlist (/etc/pacman.d/finnos-mirrorlist)
Server = https://repo.finnos.org/$repo/os/$arch
EOF
    fi
    if [ -n "${FINN_REPO_URL:-}" ]; then
        {
            printf '# Operator override via FINN_REPO_URL\nServer = %s\n' "$FINN_REPO_URL"
            cat /etc/pacman.d/finnos-mirrorlist
        } > /etc/pacman.d/finnos-mirrorlist.new
        mv /etc/pacman.d/finnos-mirrorlist.new /etc/pacman.d/finnos-mirrorlist
    fi
    if [ -f /etc/pacman.d/mirrorlist ]; then
        if ! grep -q '^# FinnOS upstream fallback mirrorlist' /etc/pacman.d/mirrorlist; then
            {
                echo '# FinnOS upstream fallback mirrorlist (for [core]/[extra]/[multilib] only)'
                [ -n "${FINN_ARCH_FALLBACK_MIRROR:-}" ] && printf 'Server = %s\n' "$FINN_ARCH_FALLBACK_MIRROR"
                cat /etc/pacman.d/mirrorlist
            } > /etc/pacman.d/mirrorlist.new
            mv /etc/pacman.d/mirrorlist.new /etc/pacman.d/mirrorlist
        fi
    elif [ -n "${FINN_ARCH_FALLBACK_MIRROR:-}" ]; then
        {
            echo '# FinnOS upstream fallback mirrorlist (for [core]/[extra]/[multilib] only)'
            printf 'Server = %s\n' "$FINN_ARCH_FALLBACK_MIRROR"
        } > /etc/pacman.d/mirrorlist
    fi
    grep -qE '^[[:space:]]*Server[[:space:]]*=' /etc/pacman.d/mirrorlist 2>/dev/null ||
        die "no fallback mirror configured in /etc/pacman.d/mirrorlist"
    if [ "$ARCH_NOW" = 'x86_64' ]; then
        if ! grep -Fqx '[multilib]' /etc/pacman.conf; then
            if [ -n "$SRC" ] && [ -f "$SRC/base/pacman.multilib.conf" ]; then
                cat "$SRC/base/pacman.multilib.conf" >> /etc/pacman.conf
            else
                cat >> /etc/pacman.conf <<'EOF'

[multilib]
Include = /etc/pacman.d/mirrorlist
EOF
            fi
        fi
        grep -Fqx '[multilib]' /etc/pacman.conf ||
            die "[multilib] is not in /etc/pacman.conf; the x86_64 package list needs it for Wine"
    fi
    if [ ! -s /etc/pacman.d/gnupg/pubring.gpg ]; then
        echo "the live keyring is empty; initializing it"
        pacman-key --init 2>&1 | tail -5 || die "pacman-key --init failed"
        pacman-key --populate 2>&1 | tail -5 || die "pacman-key --populate failed"
    fi
    [ -s /etc/pacman.d/gnupg/pubring.gpg ] || die "live keyring is not initialized"
    if ! command -v pacstrap >/dev/null 2>&1 || ! command -v mkfs.vfat >/dev/null 2>&1 || ! command -v parted >/dev/null 2>&1; then
        pacman -Sy --noconfirm arch-install-scripts dosfstools parted 2>&1 | tail -5 ||
            die "installer tools failed to install"
    fi
    command -v pacstrap >/dev/null || die "pacstrap is not on this live system"
else
    echo "offline mode active: zero network calls; using local image and pre-installed disk tools"
fi
if [ "$INSTALL_MODE" != "repair-boot" ] && [ "$INSTALL_MODE" != "reinstall" ]; then
    command -v mkfs.ext4 >/dev/null || die "mkfs.ext4 is not on this live system"
    if [ "$FIRMWARE_ARG" = "uefi" ] || [ "$TABLE_KIND" = "gpt" ]; then
        command -v mkfs.vfat >/dev/null || die "mkfs.vfat is not on this live system"
    fi
fi
post

# ── Step 2: Validate target disk & protect live/recovery media ───────────────
step "[2/8] PREPARE STORAGE"
is_dev_node "$DISK_ARG" || die "$DISK_ARG is not a block device"
DISK="$(readlink -f "$DISK_ARG" 2>/dev/null || printf '%s' "$DISK_ARG")"
is_dev_node "$DISK" || die "$DISK_ARG does not resolve to a block device"
DISK_TYPE="$(lsblk -dno TYPE "$DISK" 2>/dev/null | head -n1 || true)"
case "$DISK_TYPE" in
    disk|loop|mpath|raid*) ;;
    *) die "$DISK is not a whole disk (type: ${DISK_TYPE:-unknown})" ;;
esac

if [ "$T2_PROFILE" = 1 ]; then
    # A locked APFS container may have no recognized filesystem. The GPT
    # type still identifies the macOS volume needed for firmware and Recovery.
    case "$INSTALL_MODE" in
        clean) t2_target="$DISK" ;;
        partition|reinstall|repair-boot) t2_target="$ROOT_PART_ARG" ;;
        dualboot-resize) t2_target="$RESIZE_PART_ARG" ;;
        dualboot-free) t2_target="" ;;
        *) die "unknown Intel T2 installation mode" ;;
    esac
    if [ -n "$t2_target" ]; then
        t2_types="$(lsblk -rno FSTYPE,PARTTYPE "$t2_target")" || die "cannot check for APFS on $t2_target"
        if grep -Eiq '(^|[[:space:]])(apfs|7c3457ef-0000-11aa-aa11-00306543ecac)([[:space:]]|$)' <<< "$t2_types"; then
            die "Keep the macOS APFS container. Choose unallocated space, a prepared partition or a separate disk."
        fi
    fi
    if [ -n "$ESP_PART_ARG" ]; then
        [ "$(blkid -s TYPE -o value "$ESP_PART_ARG")" = vfat ] ||
            die "An existing T2 EFI partition must already be FAT. Check --esp-part."
        case "$INSTALL_MODE" in
            dualboot-*|partition)
                echo "T2 dual boot: keeping the EFI partition at /boot/efi and the kernel on the FinnOS root"
                ESP_ACTION=share-boot-efi ;;
        esac
    fi
    if [ "$INSTALL_MODE" = repair-boot ] && { [ -z "$SRC" ] || [ ! -f "$SRC/vm/finn-chroot.sh" ]; }; then
        die "T2 boot repair requires the full installer to restore the keyboard drivers and boot options."
    fi
fi

# eMMC/SD, and USB flash under 64 GiB. A USB hard disk reports rota=1.
# Missing rota is not treated as flash.
disk_is_low_storage_tier() {
    local name tran rota bytes
    name="$(basename "$DISK")"
    case "$name" in
        mmcblk*) return 0 ;;
    esac
    tran="$(lsblk -dno TRAN "$DISK" 2>/dev/null | head -n1 | tr '[:upper:]' '[:lower:]' || true)"
    case "$tran" in
        mmc) return 0 ;;
    esac
    [ "$tran" = "usb" ] || return 1
    rota="$(lsblk -dno ROTA "$DISK" 2>/dev/null | head -n1 | tr -d '[:space:]' || true)"
    [ "$rota" = "0" ] || return 1
    bytes="$(lsblk -bno SIZE -d "$DISK" 2>/dev/null | head -n1 || true)"
    if [ -n "$bytes" ] && [ "$bytes" -gt 0 ] && [ "$bytes" -lt 68719476736 ]; then
        return 0
    fi
    return 1
}

if [ "$COMPACT" = 0 ] && disk_is_low_storage_tier; then
    COMPACT=1
    echo "lower storage tier: eMMC, SD, or USB flash"
fi
if [ "$INSTALL_MODE" = clean ]; then
    DISK_BYTES="$(lsblk -bno SIZE -d "$DISK" 2>/dev/null | head -n1 || true)"
    [ -n "$DISK_BYTES" ] || DISK_BYTES="$(blockdev --getsize64 "$DISK" 2>/dev/null || echo 0)"
    [[ "$DISK_BYTES" =~ ^[1-9][0-9]{0,18}$ ]] && [ "$DISK_BYTES" -gt 0 ] ||
        die "Cannot determine disk capacity for $DISK. Refusing to erase."
    DISK_MIB=$((DISK_BYTES / 1024 / 1024))
    if [ "$AB_SLOTS" = 1 ]; then
        [ "$DISK_BYTES" -ge $((14 * 1024 * 1024 * 1024)) ] ||
            die "A/B OTA slots require at least 14 GiB of storage (got ${DISK_MIB} MiB)."
    elif [ "$COMPACT" = 1 ]; then
        [ "$DISK_BYTES" -ge 8000000000 ] ||
            die "This eMMC, SD, or USB flash drive is smaller than the 8 GB minimum (got ${DISK_MIB} MiB)."
    else
        [ "$DISK_BYTES" -ge $((12 * 1024 * 1024 * 1024)) ] ||
            die "Target disk is smaller than the 12 GiB minimum for FinnOS (got ${DISK_MIB} MiB)."
    fi
fi

# A/B keeps its 1024 MiB EFI partition. Compact only shrinks the single-system ESP.
if [ -n "$SECURE_ROOT_UUID" ]; then
    ESP_MIB=1024
elif [ "$COMPACT" = 1 ] && [ "$AB_SLOTS" = 0 ]; then
    ESP_MIB=256
fi

MIN_ROOT_MIB=12288
if [ "$COMPACT" = 1 ]; then MIN_ROOT_MIB=7630; fi
if [ "$IMAGE_MIB" -gt "$MIN_ROOT_MIB" ]; then MIN_ROOT_MIB=$IMAGE_MIB; fi

# Finish sizing before consent and wipefs. A compressed recovery copy,
# installed system and uncompressed update have different space needs.
plan_clean_layout() {
    local sfs_bytes reserved min_slot min_data needed
    REC_MIB=0
    if [ "$CREATE_RECOVERY_PART" = 1 ] && [ -n "$OFFLINE_SFS_PATH" ] && [ "$DISK_MIB" -ge 24576 ]; then
        sfs_bytes="$(stat -c%s "$OFFLINE_SFS_PATH" 2>/dev/null || stat -f%z "$OFFLINE_SFS_PATH")" ||
            die "Cannot measure the Recovery image."
        [[ "$sfs_bytes" =~ ^[1-9][0-9]{0,18}$ ]] || die "Invalid Recovery image size."
        REC_MIB=$((sfs_bytes / 1048576 + 512))
        if [ "$REC_MIB" -lt 2048 ]; then REC_MIB=2048; fi
    fi
    if [ "$AB_SLOTS" = 1 ]; then
        # The active slot holds the compressed download. The data partition
        # needs a full raw image, updater headroom and ext4 metadata.
        min_slot=$((IMAGE_MIB + IMAGE_MIB / 5))
        if [ "$min_slot" -lt 4096 ]; then min_slot=4096; fi
        min_data=$((IMAGE_MIB + IMAGE_MIB / 8 + 128))
        AVAIL_MIB=$((DISK_MIB - 1041 - REC_MIB))
        needed=$((min_slot * 2 + min_data))
        [ "$AVAIL_MIB" -ge "$needed" ] ||
            die "This A/B image and update staging need at least $((needed + 1041 + REC_MIB)) MiB on disk (got $DISK_MIB MiB). Choose a larger disk or a single system."
        SLOT_MIB=$((AVAIL_MIB * 35 / 100))
        if [ $((AVAIL_MIB - SLOT_MIB * 2)) -lt "$min_data" ]; then
            SLOT_MIB=$(((AVAIL_MIB - min_data) / 2))
        fi
        DATA_MIB=$((AVAIL_MIB - SLOT_MIB * 2))
        echo "A/B layout: $SLOT_MIB MiB per slot, at least $DATA_MIB MiB for data."
    else
        reserved=8
        if [ "$TABLE_KIND" = gpt ]; then
            reserved=$((reserved + ESP_MIB + 1))
        elif [ "$FIRMWARE_ARG" = uefi ]; then
            reserved=$((reserved + ESP_MIB))
        fi
        ROOT_MIB=$((DISK_MIB - REC_MIB - reserved))
        [ "$ROOT_MIB" -ge "$IMAGE_MIB" ] ||
            die "The offline image needs $IMAGE_MIB MiB on the system partition (available $ROOT_MIB MiB)."
    fi
}
if [ "$INSTALL_MODE" = clean ]; then plan_clean_layout; fi

# nvme0n1 -> nvme0n1p1, mmcblk0 -> mmcblk0p1, loop0 -> loop0p1, sda -> sda1, vda -> vda1.
case "$DISK" in
    *[0-9]) PART="${DISK}p" ;;
    *)      PART="$DISK" ;;
esac

# The device mounted at / can be a Btrfs subvolume inside several
# device-mapper layers. Check every ancestor, including all RAID legs.
protect_install_sources() {
    local disk="$1" mnt src ancestors dev filesystems fs label
    if [ -n "$LIVE_ISO_LABEL" ]; then
        filesystems="$(lsblk -nrpo FSTYPE,LABEL "$disk")" || die "cannot check live media on $disk"
        while read -r fs label; do
            if [ "$fs" = iso9660 ] && [ "$label" = "$LIVE_ISO_LABEL" ]; then
                die "$disk contains the boot image; refusing to modify the active live/recovery medium"
            fi
        done <<< "$filesystems"
    fi
    for mnt in / /boot /boot/efi "$LIVE_BOOTMNT" "$LIVE_AIROOTFS" "$RECOVERY_MNT" \
               "$OFFLINE_IMAGE_FILE" "$OFFLINE_ROOT" "$OFFLINE_KERNEL" "$OFFLINE_SFS_PATH" \
               "$SRC" "$PROFILE_PACKAGES"; do
        [ -n "$mnt" ] && [ -e "$mnt" ] || continue
        src="$(findmnt -no SOURCE -T "$mnt")" || die "cannot identify the source of $mnt"
        src="${src%%\[*}"
        case "$src" in
            /dev/*) ;;
            /*) [ "${FINN_ALLOW_FILE_DISK:-0}" = 1 ] || continue ;;
            *) continue ;;
        esac
        ancestors="$(lsblk -srno PATH "$src")" || die "cannot determine which disk backs $mnt"
        [ -n "$ancestors" ] || die "cannot determine which disk backs $mnt"
        while IFS= read -r dev; do
            if [ "$dev" = "$disk" ] || [ "$dev" -ef "$disk" ]; then
                die "$disk backs $mnt ($src); refusing to modify the active live/recovery medium"
            fi
        done <<< "$ancestors"
    done
}

# --yes confirms the selected layout. It cannot authorize evicting unrelated
# mounts under /mnt, disabling swap or writing through an active mapping.
check_target_idle() {
    local mounts target swaps swap tree node type ro mounted found_disk=0 found_target=0
    local disk="$1" selected="$2"
    MNT="$(readlink -f "$MNT")" || die "cannot resolve the installation mount point"
    [ -n "$MNT" ] && [ "$MNT" != / ] || die "invalid installation mount point"
    mounts="$(findmnt -lno TARGET)" || die "cannot inspect existing mounts"
    while IFS= read -r target; do
        case "$target" in
            "$MNT"|"$MNT"/*) die "$target is already mounted. Unmount it before installation." ;;
        esac
    done <<< "$mounts"
    swaps="$(swapon --raw --show=NAME --noheadings)" || die "cannot check active swap"
    tree="$(lsblk -rno PATH,TYPE,RO,MOUNTPOINTS "$disk")" || die "cannot inspect $disk"
    while read -r node type ro mounted; do
        [ -n "$node" ] || continue
        if [ "$node" -ef "$disk" ]; then
            found_disk=1
        elif [ "$type" != part ]; then
            die "$node is an active mapping on $disk. Close it before installation."
        elif [ -n "$selected" ] && [ "$node" -ef "$selected" ]; then
            found_target=1
        fi
        [ "$ro" = 0 ] || die "$node is read-only or its write status is unknown"
        while IFS= read -r swap; do
            [ -z "$swap" ] || [ ! "$swap" -ef "$node" ] || die "$node is active swap. Disable it first."
        done <<< "$swaps"
        [ -z "$mounted" ] || die "$node is mounted at $mounted. Unmount it first."
    done <<< "$tree"
    [ "$found_disk" = 1 ] || die "cannot inspect the disk layout for $disk"
    if [ -n "$selected" ]; then
        is_dev_node "$selected" && [ "$found_target" = 1 ] ||
            die "$selected is not a partition on $disk"
    fi
}

# bootctl writes shared names such as loader.conf and the removable loader.
# On a populated ESP, use a separate GRUB directory unless that boot tree
# belongs to the selected FinnOS installation.
inspect_shared_esp() {
    local available entry uuid="" owns_boot=0 fallback systemd
    EXISTING_EFI_FALLBACK=0
    mkdir -p "$MNT"
    mount -t vfat -o ro,nosuid,nodev,noexec,umask=0077 "$ESP_PART_ARG" "$MNT" ||
        die "Cannot inspect the shared EFI partition read-only."
    PROBE_MOUNTED=1
    [ "$(findmnt -no SOURCE -T "$MNT")" -ef "$ESP_PART_ARG" ] || die "Unexpected EFI probe mount."
    available="$(df -Pk "$MNT" | awk 'NR == 2 {print $4}')" || die "Cannot check EFI free space."
    [[ "$available" =~ ^[0-9]+$ ]] && [ "$available" -ge 8192 ] ||
        die "The shared EFI partition needs at least 8 MiB free for the bootloader."

    if [ "$INSTALL_MODE" = repair-boot ] || [ "$INSTALL_MODE" = reinstall ]; then
        uuid="$(blkid -p -s UUID -o value "$ROOT_PART_ARG")" || die "Cannot identify the selected root."
    fi
    if [ -d "$MNT/finnos/a" ] || [ -d "$MNT/finnos/b" ] ||
       compgen -G "$MNT/loader/entries/finnos-[ab]*.conf" >/dev/null; then
        die "This EFI partition contains A/B system slots. Single-system recovery cannot rebuild both slots."
    fi
    for entry in "$MNT/loader/entries/finnos.conf" "$MNT/loader/entries/finnos-recovery.conf"; do
        [ -e "$entry" ] || continue
        [ -n "$uuid" ] && [ -f "$entry" ] &&
            awk -v id="root=UUID=$uuid" '$1=="options" {
                for (i=2;i<=NF;i++) if ($i==id) found=1
            } END {exit !found}' "$entry" ||
            die "The EFI partition already contains boot entries for another or unidentified FinnOS installation."
        owns_boot=1
    done
    case "$ARCH_NOW" in
        x86_64) fallback=BOOTX64.EFI; systemd=systemd-bootx64.efi ;;
        aarch64|arm64) fallback=BOOTAA64.EFI; systemd=systemd-bootaa64.efi ;;
        *) die "Unknown EFI architecture." ;;
    esac
    if [ -e "$MNT/EFI/BOOT/$fallback" ]; then
        EXISTING_EFI_FALLBACK=1
        if [ "$owns_boot" = 1 ] && ! cmp -s "$MNT/EFI/BOOT/$fallback" "$MNT/EFI/systemd/$systemd"; then
            die "The EFI fallback differs from the FinnOS loader. Inspect it before repairing this boot partition."
        fi
    fi
    if [ "$owns_boot" = 0 ] && { [ "$available" -lt 262144 ] || [ -e "$MNT/EFI" ] ||
       [ -e "$MNT/loader" ] || [ -e "$MNT/vmlinuz-linux" ] || [ -e "$MNT/initramfs-linux.img" ] ||
       [ -e "$MNT/Image" ] || [ -e "$MNT/grub" ]; }; then
        if [ -z "$uuid" ] && [ -e "$MNT/EFI/FinnOS" ]; then
            die "A FinnOS bootloader already exists on this EFI partition. Choose a different ESP."
        fi
        ESP_ACTION=share-boot-efi
        echo "Using /boot/efi to keep existing boot files and the FinnOS kernel separate."
    fi
    umount "$MNT" || die "Cannot release the EFI probe mount."
    PROBE_MOUNTED=0
}

EXISTING_EFI_FALLBACK=0

# An ESP may be shared with another internal drive. Never infer that a small
# FAT partition or an unknown filesystem is safe to overwrite.
check_disk_sequence() {
    local path="$1" expected="$2" current
    [ -n "$expected" ] || return 0
    current="$(blockdev --getdiskseq "$path")" || die "cannot verify disk sequence for $path"
    [ "$current" = "$expected" ] || die "$path changed since review. Select the target again."
}

check_existing_esp() {
    [ -n "$ESP_PART_ARG" ] || return 0
    local parent type info size signatures
    ESP_PART_ARG="$(readlink -f "$ESP_PART_ARG")" || die "cannot resolve --esp-part"
    is_dev_node "$ESP_PART_ARG" || die "--esp-part must be a block device"
    if [ "$ESP_PART_ARG" -ef "$ROOT_PART_ARG" ] || [ "$ESP_PART_ARG" -ef "$RESIZE_PART_ARG" ]; then
        die "The EFI partition must be distinct from the root and resize partitions."
    fi
    info="$(lsblk -nrdpo PKNAME,PARTTYPE "$ESP_PART_ARG")" || die "cannot inspect EFI partition"
    read -r parent type <<< "$info"
    case "$(printf '%s' "$type" | tr '[:upper:]' '[:lower:]')" in
        c12a7328-f81f-11d2-ba4b-00a0c93ec93b|0xef|ef) ;;
        *) die "$ESP_PART_ARG is not an EFI System Partition" ;;
    esac
    is_dev_node "$parent" || die "cannot identify the disk containing $ESP_PART_ARG"
    check_disk_sequence "$parent" "$ESP_DISK_SEQ"
    if [ ! "$parent" -ef "$DISK" ]; then
        [ "$ESP_ACTION" != format-esp ] || die "Refusing to format an EFI partition on another disk."
        info="$(lsblk -dnro TYPE,RM,TRAN "$parent")" || die "cannot inspect EFI disk"
        case "$info" in
            "disk 0 usb") die "Refusing to use a USB drive as another disk's EFI partition." ;;
            "disk 0 "*) ;;
            *) die "A shared EFI partition must be on an internal disk." ;;
        esac
        protect_install_sources "$parent"
    fi
    check_target_idle "$parent" "$ESP_PART_ARG"
    size="$(lsblk -dnbo SIZE "$ESP_PART_ARG")" || die "cannot read the EFI partition size"
    [[ "$size" =~ ^[1-9][0-9]*$ ]] || die "unknown EFI partition size"
    if [ "$ESP_ACTION" = format-esp ]; then
        signatures="$(wipefs --no-act --noheadings --output TYPE "$ESP_PART_ARG")" ||
            die "cannot inspect existing EFI signatures"
        [ -z "$signatures" ] && cmp -s -n "$size" "$ESP_PART_ARG" /dev/zero ||
            die "Refusing to format a nonblank or unreadable EFI partition."
    else
        [ "$(blkid -p -s TYPE -o value "$ESP_PART_ARG")" = vfat ] ||
            die "A shared EFI partition must contain a readable FAT filesystem."
        if [ "$ESP_ACTION" = share-boot ] && [ "$size" -lt 314572800 ]; then
            die "Use --esp-action share-boot-efi for an EFI partition smaller than 300 MiB."
        fi
        inspect_shared_esp
    fi
}

check_data_partition() {
    local selected="$1" metadata type
    [ -n "$selected" ] || return 0
    metadata="$(lsblk -dnro PARTTYPE,PARTLABEL,LABEL "$selected" | tr '[:upper:]' '[:lower:]')" ||
        die "cannot identify the target partition type"
    type="${metadata%% *}"
    case "$type" in
        "") die "cannot identify the target partition type" ;;
        c12a7328-f81f-11d2-ba4b-00a0c93ec93b|0xef|ef|21686148-6449-6e6f-744e-656564454649|\
        0x5|0x05|5|0xf|0x0f|f|0x85|85)
            die "Cannot use a boot partition or extended container as a root or resize target." ;;
    esac
    case " $metadata " in
        *" finnos_recovery "*) die "Cannot use the recovery partition as a root or resize target." ;;
        *" finnos_a "*|*" finnos_b "*|*" finnos_data "*)
            die "Cannot use an A/B system slot or its data volume as a single-system root or resize target." ;;
    esac
}

check_storage() {
    # Verification of the offline image can take several minutes after review.
    check_disk_sequence "$DISK" "$DISK_SEQ"
    protect_install_sources "$DISK"
    check_target_idle "$DISK" "${ROOT_PART_ARG:-$RESIZE_PART_ARG}"
    check_data_partition "${ROOT_PART_ARG:-$RESIZE_PART_ARG}"
    check_existing_esp
    if [ "$INSTALL_MODE" = partition ]; then
        local bytes
        bytes="$(lsblk -dnbo SIZE "$ROOT_PART_ARG")" || die "Cannot determine the size of $ROOT_PART_ARG."
        [[ "$bytes" =~ ^[1-9][0-9]{0,18}$ ]] && [ "$bytes" -ge $((MIN_ROOT_MIB * 1048576)) ] ||
            die "The selected system partition must be at least $MIN_ROOT_MIB MiB."
    fi
}

check_storage

if [ "$ASSUME_YES" != 1 ]; then
    echo
    echo "Mode: $INSTALL_MODE  Target: $DISK  Firmware: $FIRMWARE_ARG"
    lsblk -o NAME,SIZE,TYPE,FSTYPE,MOUNTPOINT "$DISK" || true
    if [ -n "$ESP_PART_ARG" ]; then
        echo "EFI partition: $ESP_PART_ARG  Action: $ESP_ACTION"
    fi
    printf 'Type the device path (%s) to confirm, anything else aborts: ' "$DISK"
    confirm=""
    read -r confirm || true
    if [ "$confirm" != "$DISK" ] && [ "$confirm" != "$DISK_ARG" ]; then
        die "not confirmed; nothing was written"
    fi
    # A disk can be mounted while the confirmation prompt is open.
    check_storage
fi

check_bios_boot() {
    local rows kind number type size fs found=0
    rows="$(lsblk -brno TYPE,PARTN,PARTTYPE,SIZE,FSTYPE "$DISK" | tr '[:upper:]' '[:lower:]')" ||
        die "Cannot inspect GPT BIOS Boot partitions."
    while read -r kind number type size fs; do
        [ "$kind" = part ] || continue
        [[ "$number" =~ ^[1-9][0-9]*$ ]] && [[ "$size" =~ ^[0-9]+$ ]] ||
            die "Incomplete GPT partition metadata."
        [ "$type" = 21686148-6449-6e6f-744e-656564454649 ] || continue
        [ "$found" = 0 ] && [ -z "$fs" ] && [ "$size" -ge 1048576 ] ||
            die "Expected one BIOS Boot partition of at least 1 MiB with no filesystem."
        found=1
    done <<< "$rows"
    if [ "$found" = 1 ]; then
        NEED_BIOS_BOOT=0
    elif [ "$NEED_BIOS_BOOT" != 1 ]; then
        die "No GPT BIOS Boot partition. Review the layout and use --need-bios-boot to create one."
    fi
}

if [ "$INSTALL_MODE" != clean ]; then
    PT_TYPE="$(blkid -p -s PTTYPE -o value "$DISK")" || die "cannot determine partition table on $DISK"
    case "$PT_TYPE" in
        gpt|dos) ;;
        *) die "Unsupported partition table on $DISK. Choose a GPT or MBR disk." ;;
    esac
    if [ "$PT_TYPE" = gpt ] && [ "$FIRMWARE_ARG" = bios ]; then check_bios_boot; fi
fi

# Helpers for safe, overlap-free GPT & MBR partition creation.
refresh_disk_nodes() {
    sync
    partprobe "$DISK" 2>/dev/null || true
    udevadm settle --timeout=30 2>/dev/null || true
}

snapshot_parts() {
    lsblk -lno PATH,TYPE "$DISK" | awk '$2=="part"{print $1}' | LC_ALL=C sort -u
}

unique_new_part() {
    local before="$1" after="$2" added removed
    # An unchanged list can mean that the kernel has not reread the new
    # partition table. The last visible partition may contain the user's OS.
    added="$(LC_ALL=C comm -13 <(printf '%s\n' "$before") <(printf '%s\n' "$after"))" || return 1
    removed="$(LC_ALL=C comm -23 <(printf '%s\n' "$before") <(printf '%s\n' "$after"))" || return 1
    [ -z "$removed" ] && [ -n "$added" ] && [[ "$added" != *$'\n'* ]] && is_dev_node "$added" ||
        return 1
    printf '%s\n' "$added"
}

mbr_layout() {
    local entries kind num type
    local P_START P_END P_FIRST_BYTE P_SIZE
    MBR_COUNT=0
    MBR_EXT=0
    MBR_INSIDE=0
    entries="$(lsblk -rno TYPE,PARTN,PARTTYPE "$DISK")" || die "Cannot inspect MBR partitions."
    while read -r kind num type; do
        [ "$kind" = part ] || continue
        [[ "$num" =~ ^[1-9][0-9]*$ ]] && [ -n "$type" ] || die "Incomplete MBR partition metadata."
        [ "$num" -le 4 ] || continue
        MBR_COUNT=$((MBR_COUNT + 1))
        case "$type" in
            0x5|0x05|5|0xf|0x0f|f|0x85|85)
                MBR_EXT=1
                partition_bounds "$num"
                if [ "$1" -ge "$P_START" ] && [ "$2" -le "$P_END" ]; then MBR_INSIDE=1; fi ;;
        esac
    done <<< "$entries"
}

check_mbr_room() {
    [ "$PT_TYPE" = dos ] || return 0
    local needed=1 released="${3:-0}"
    mbr_layout "$1" "$2"
    if [ "$FIRMWARE_ARG" = uefi ] && [ -z "$ESP_PART_ARG" ]; then needed=2; fi
    if [ "$MBR_INSIDE" = 1 ]; then
        [ "$needed" = 1 ] || die "A new EFI partition requires a primary MBR slot."
    else
        [ $((4 - MBR_COUNT + released)) -ge "$needed" ] ||
            die "There are not enough primary MBR slots for the requested layout."
    fi
    if [ "$MBR_INSIDE" = 1 ] || { [ "$MBR_EXT" = 0 ] && [ $((MBR_COUNT - released + needed)) -eq 4 ]; }; then
        [ $(($2 - $1)) -gt "$REQUIRED_MIB" ] || die "No room for the logical partition header."
    fi
}

# Create a partition strictly inside [start_mb, end_mb) on GPT or MBR.
# On MBR, automatically uses an extended + logical container when 3 primary
# partitions already exist so we never fail on the 4-primary limit.
# Usage: create_part_in_range <pt_type> <name> <fs_hint> <start_mb> <end_mb> <role:esp|bios_boot|linux>
CREATED_PART=""
create_part_in_range() {
    local pt_type="$1" name="$2" fs_hint="$3" s_mb="$4" e_mb="$5" role="$6"
    local before after newp pnum
    valid_mib "$s_mb" && valid_mib "$e_mb" && [ "$e_mb" -gt "$s_mb" ] ||
        die "Invalid partition boundaries on $DISK."
    before="$(snapshot_parts)" || die "cannot list partitions on $DISK"

    if [ "$pt_type" = "dos" ] || [ "$pt_type" = "mbr" ] || [ "$pt_type" = "msdos" ]; then
        local part_kind
        mbr_layout "$s_mb" "$e_mb"
        if [ "$MBR_INSIDE" = 1 ]; then
            [ "$role" != esp ] || die "Cannot create a logical EFI partition."
            s_mb=$((s_mb + 1))
            part_kind="logical"
        elif [ "$MBR_COUNT" -ge 4 ]; then
            die "MBR disk $DISK has no primary slot for the selected region."
        elif [ "$MBR_COUNT" -eq 3 ] && [ "$MBR_EXT" = 0 ] && [ "$role" != "esp" ]; then
            # Create extended partition filling the gap, then logical inside it (+1 MiB EBR gap).
            parted -s "$DISK" unit MiB mkpart extended "${s_mb}MiB" "${e_mb}MiB" ||
                die "parted mkpart extended failed on $DISK"
            refresh_disk_nodes
            after="$(snapshot_parts)" || die "cannot list partitions on $DISK"
            unique_new_part "$before" "$after" >/dev/null ||
                die "could not identify the new partition for the MBR extended container on $DISK"
            before="$after"
            s_mb=$((s_mb + 1))
            part_kind="logical"
        else
            part_kind="primary"
        fi
        parted -s "$DISK" unit MiB mkpart "$part_kind" "$fs_hint" "${s_mb}MiB" "${e_mb}MiB" ||
            die "parted mkpart ($part_kind $fs_hint ${s_mb}-${e_mb}MiB) failed on $DISK"
    else
        parted -s "$DISK" unit MiB mkpart "$name" "$fs_hint" "${s_mb}MiB" "${e_mb}MiB" ||
            die "parted mkpart ($name $fs_hint ${s_mb}-${e_mb}MiB) failed on $DISK"
    fi

    refresh_disk_nodes
    after="$(snapshot_parts)" || die "cannot list partitions on $DISK"
    newp="$(unique_new_part "$before" "$after")" ||
        die "could not identify exactly one new partition on $DISK. Refusing to format."
    pnum="$(lsblk -no PARTN "$newp")" || die "could not identify the partition number for $newp"
    [[ "$pnum" =~ ^[1-9][0-9]*$ ]] || die "invalid partition number for $newp"

    if [ "$role" = "esp" ]; then
        parted -s "$DISK" set "$pnum" esp on || die "cannot mark $newp as the EFI system partition"
        refresh_disk_nodes
    elif [ "$role" = "bios_boot" ]; then
        parted -s "$DISK" set "$pnum" bios_grub on || die "cannot mark $newp as BIOS Boot"
        refresh_disk_nodes
    fi
    CREATED_PART="$newp"
}

# parted prints rounded decimal MiB and *inclusive* byte ends. Keep only
# whole MiB inside the region. Reject truncated or contradictory probes.
aligned_region() {
    local first="${1%B}" last="${2%B}" size="${3%B}" n
    [[ "$1" = *B && "$2" = *B && "$3" = *B ]] || return 1
    for n in "$first" "$last" "$size"; do
        [[ "$n" =~ ^(0|[1-9][0-9]{0,18})$ ]] && [ "$n" -ge 0 ] || return 1
    done
    [ "$last" -ge "$first" ] && [ "$size" -gt 0 ] && [ $((last - first)) -eq $((size - 1)) ] ||
        return 1
    REGION_START=$((first / 1048576 + (first % 1048576 != 0)))
    REGION_END=$((last / 1048576 + (last % 1048576 == 1048575)))
}

partition_bounds() {
    local wanted="$1" layout num first last size rest count=0
    [[ "$wanted" =~ ^[1-9][0-9]*$ ]] || die "Invalid partition number."
    layout="$(parted -ms "$DISK" unit B print)" || die "Cannot read the partition table on $DISK."
    while IFS=: read -r num first last size rest; do
        [ "$num" = "$wanted" ] || continue
        aligned_region "$first" "$last" "$size" || die "Invalid partition boundaries on $DISK."
        count=$((count + 1))
        P_START="$REGION_START"
        P_END="$REGION_END"
        P_FIRST_BYTE="${first%B}"
        P_SIZE="${size%B}"
    done <<< "$layout"
    [ "$count" = 1 ] && valid_mib "$P_START" && valid_mib "$P_END" && [ "$P_END" -gt "$P_START" ] ||
        die "Cannot verify the boundaries of partition $wanted on $DISK."
}

# The filesystem tool and the partition editor must be looking at the
# same extent, even when the kernel has not reread a changed table.
inspect_partition() {
    local target="$1" sectors bytes
    PART_NUM="$(lsblk -dnro PARTN "$target")" || die "Cannot identify $target."
    partition_bounds "$PART_NUM"
    sectors="$(lsblk -dnro START "$target")" || die "Cannot determine the start of $target."
    bytes="$(lsblk -dnbo SIZE "$target")" || die "Cannot determine the size of $target."
    [[ "$sectors" =~ ^[0-9]+$ ]] && [ "$sectors" = "$((P_FIRST_BYTE / 512))" ] &&
        [ $((P_FIRST_BYTE % 512)) -eq 0 ] && [ "$bytes" = "$P_SIZE" ] ||
        die "Device and partition table disagree for $target. Refresh the disk layout before retrying."
}

find_free_gap_mb() {
    local min_mb="$1" requested_start="${2:-}" requested_end="${3:-}"
    local layout num first last size kind rest best=0 available
    GAP_START_MB=""
    GAP_END_MB=""
    layout="$(parted -ms "$DISK" unit B print free)" || die "Cannot inspect unallocated space on $DISK."
    while IFS=: read -r num first last size kind rest; do
        [ "$kind" = 'free;' ] && [ -z "$rest" ] && [[ "$num" =~ ^[0-9]+$ ]] || continue
        aligned_region "$first" "$last" "$size" || die "Invalid free-space boundaries on $DISK."
        if [ "$REGION_START" -eq 0 ]; then REGION_START=1; fi
        if [ -n "$requested_start" ]; then
            [ "$requested_start" -ge "$REGION_START" ] && [ "$requested_end" -le "$REGION_END" ] || continue
            REGION_START="$requested_start"
            REGION_END="$requested_end"
        fi
        available=$((REGION_END - REGION_START))
        if [ "$available" -ge "$min_mb" ] && [ "$available" -gt "$best" ]; then
            best="$available"
            GAP_START_MB="$REGION_START"
            GAP_END_MB="$REGION_END"
        fi
    done <<< "$layout"
}

required_gap_mb() {
    REQUIRED_MIB=$MIN_ROOT_MIB
    if [ "$FIRMWARE_ARG" = uefi ] && [ -z "$ESP_PART_ARG" ]; then
        REQUIRED_MIB=$((REQUIRED_MIB + ESP_MIB))
    fi
    if [ "$NEED_BIOS_BOOT" = 1 ] && [ "$PT_TYPE" = gpt ]; then
        REQUIRED_MIB=$((REQUIRED_MIB + 2))
    fi
}

# Resolve ESP mount point (/mnt/boot vs /mnt/boot/efi) so 100 MiB Windows ESPs NEVER overflow.
ESP=""
ESP_MOUNT_REL="/boot"
ROOT=""
ROOT_FS=ext4
BIOSBOOT=""
SLOT_B=""
DATA_PART=""
RECOVERY_PART=""

resolve_esp_mount_policy() {
    local esp_dev="$1"
    local pt_type="$2"
    [ -n "$esp_dev" ] || { ESP_MOUNT_REL=""; return 0; }
    if [ "$ESP_ACTION" = "share-boot-efi" ]; then
        ESP_MOUNT_REL="/boot/efi"
        return 0
    fi
    if [ "$ESP_ACTION" = "share-boot" ] || [ "$ESP_ACTION" = "new-table" ] || [ "$ESP_ACTION" = "create-esp" ] || [ "$ESP_ACTION" = "split-esp" ]; then
        if [ "$pt_type" = "dos" ] || [ "$pt_type" = "mbr" ]; then
            ESP_MOUNT_REL="/boot/efi"
        else
            ESP_MOUNT_REL="/boot"
        fi
        return 0
    fi
    # Auto-detect size of existing ESP: if < 300 MiB or MBR disk, mount at /boot/efi (GRUB UEFI).
    local sz_bytes=0
    sz_bytes="$(lsblk -bno SIZE "$esp_dev" 2>/dev/null | head -n1 || echo 0)"
    if [ "$pt_type" = "dos" ] || [ "$pt_type" = "mbr" ] || [ "${sz_bytes:-0}" -lt 314572800 ]; then
        ESP_MOUNT_REL="/boot/efi"
    else
        ESP_MOUNT_REL="/boot"
    fi
}

format_blank_esp() {
    # A filesystem resize may have taken a long time since the initial probe.
    check_existing_esp
    [ "$ESP" -ef "$ESP_PART_ARG" ] || die "the selected EFI partition changed"
    mkfs.vfat -F32 -n FINNOS_EFI "$ESP" || die "mkfs.vfat failed on $ESP"
}

mount_esp() {
    local dest="${MNT}${ESP_MOUNT_REL}"
    mkdir -p "$dest"
    # genfstab persists this mask, keeping the boot loader random seed private.
    mount -t vfat -o umask=0077 "$ESP" "$dest" || die "could not mount $ESP at $dest"
    remember_target_mount "$dest"
    [ "$(findmnt -no SOURCE -T "$dest")" -ef "$ESP" ] || die "$ESP is not mounted at $dest"
}

# A replacement ESP has no kernel for mkinitcpio. The installed modules
# own the kernel on x86. On ARM the package owns /boot/Image instead, so
# require the installed package digest before using any live-media copy.
repair_kernel_source() {
    local kernel dir release digest candidate
    local -a kernels=() manifests=()
    for kernel in "$MNT"/usr/lib/modules/*/vmlinuz; do
        dir="${kernel%/*}"
        [ -f "$kernel" ] && [ -s "$kernel" ] && [ -s "$dir/modules.dep" ] || continue
        [ "$(readlink -f "$kernel")" = "$kernel" ] || continue
        if [ -f "$dir/pkgbase" ] && ! grep -Fxq linux "$dir/pkgbase"; then continue; fi
        kernels+=("$kernel")
    done
    if [ "${#kernels[@]}" = 1 ]; then
        printf '%s\n' "${kernels[0]}"
        return
    fi
    [ "${#kernels[@]}" = 0 ] || return 1
    case "$ARCH_NOW" in aarch64|arm64) ;; *) return 1 ;; esac
    for candidate in "$MNT"/var/lib/pacman/local/linux-aarch64-[0-9]*/mtree; do
        [ -f "$candidate" ] && [ "$(readlink -f "$candidate")" = "$candidate" ] || continue
        manifests+=("$candidate")
    done
    [ "${#manifests[@]}" = 1 ] || return 1
    digest="$(gzip -dc "${manifests[0]}" | awk '$1=="./boot/Image" {
        for (i=2;i<=NF;i++) if ($i ~ /^sha256digest=/) print substr($i,14)
    }')" || return 1
    [[ "$digest" =~ ^[0-9a-f]{64}$ ]] || return 1
    release="$(uname -r)"
    for candidate in "$MNT/boot/Image" "$LIVE_AIROOTFS/boot/Image" "$LIVE_AIROOTFS/boot/vmlinuz-linux"; do
        [ -f "$candidate" ] && [ -s "$candidate" ] && [ ! -L "$candidate" ] || continue
        if [ "$candidate" = "$MNT/boot/Image" ]; then
            [ "$PROBE_MOUNTED" != 1 ] || [ "$ESP_MOUNT_REL" != /boot ] || continue
        else
            [ "$OFFLINE_ROOT" -ef "$LIVE_AIROOTFS" ] && [ -s "$LIVE_AIROOTFS/usr/lib/modules/$release/modules.dep" ] &&
                [ -s "$MNT/usr/lib/modules/$release/modules.dep" ] || continue
        fi
        if [ "$(sha256sum < "$candidate" | awk '{print $1}')" = "$digest" ]; then
            printf '%s\n' "$candidate"
            return
        fi
    done
    return 1
}

require_repair_kernel() {
    REPAIR_KERNEL="$(repair_kernel_source)" ||
        die "No matching kernel for this FinnOS installation. Use matching recovery media or reinstall while keeping data."
}

# Only the selected root and its ESP are mounted in Recovery. Regenerating
# the whole table here loses home, swap, and managed network shares.
installed_fstab() {
    local input="$MNT/etc/fstab"
    [ ! -L "$input" ] || return 1
    [ -e "$input" ] || input=/dev/null
    [ "$input" = /dev/null ] || [ -f "$input" ] || return 1
    awk -v root="UUID=$ROOTUUID" -v fs="$ROOT_FS" -v esp="UUID=$1" \
        -v dest="$ESP_MOUNT_REL" -v firmware="$FIRMWARE_ARG" '
        /^[[:space:]]*#/ {print; next}
        $2 == "/" {
            if (++roots > 1 || ($3 != fs && $3 != "auto") || NF < 4) exit 1
            if ($1 != root) $1 = root
        }
        $2 ~ /^\/boot(\/efi)?\/?$/ {
            if (++boots > 1 || firmware != "uefi" || $3 != "vfat" || NF < 4) exit 1
            n = split($4, options, ",")
            opts = ""
            for (i = 1; i <= n; i++)
                if (options[i] !~ /^(fmask|dmask|umask)=/) opts = opts options[i] ","
            $1 = esp
            $2 = dest
            $4 = opts "umask=0077"
        }
        {print}
        END {
            if (!roots) print root, "/", fs, "rw,relatime,lazytime 0 1"
            if (!boots && firmware == "uefi") print esp, dest, "vfat umask=0077 0 2"
        }
    ' "$input"
}

update_installed_fstab() (
    local target="$MNT/etc/fstab" tmp uuid=""
    if [ "$FIRMWARE_ARG" = uefi ]; then
        uuid="$(blkid -p -s UUID -o value "$ESP")"
        [[ "$uuid" =~ ^[0-9A-Fa-f]{4}-[0-9A-Fa-f]{4}$ ]] || die "Invalid EFI filesystem UUID."
    fi
    tmp="$(mktemp "$MNT/etc/.fstab.XXXXXX")"
    trap 'rm -f "$tmp"' EXIT
    if [ -f "$target" ] && [ ! -L "$target" ]; then cp -p "$target" "$tmp"; fi
    installed_fstab "$uuid" > "$tmp" || die "Could not update the installed filesystem table."
    mv -f "$tmp" "$target"
)

# Read-only mounts can still replay a journal. Inspect the installed system
# without replaying it, before changing the partition table or any boot files.
probe_installed_root() {
    local opts source release resolved entry
    ROOT_FS="$(blkid -p -s TYPE -o value "$ROOT_PART_ARG")" || die "cannot probe the installed root"
    case "$ROOT_FS" in
        ext4) opts=noload ;;
        btrfs) opts=rescue=nologreplay ;;
        *) die "Repair and reinstall require an ext4 or Btrfs FinnOS root." ;;
    esac
    ROOTUUID="$(blkid -p -s UUID -o value "$ROOT_PART_ARG")" || die "root partition has no UUID"
    [[ "$ROOTUUID" =~ ^[0-9a-fA-F]{8}(-[0-9a-fA-F]{4}){3}-[0-9a-fA-F]{12}$ ]] ||
        die "invalid root UUID"
    mkdir -p "$MNT"
    mount -t "$ROOT_FS" -o "ro,$opts,nosuid,nodev,noexec" "$ROOT_PART_ARG" "$MNT" ||
        die "could not inspect $ROOT_PART_ARG read-only"
    PROBE_MOUNTED=1
    source="$(findmnt -no SOURCE -T "$MNT")" || die "cannot verify the mounted root"
    [ "${source%%\[*}" -ef "$ROOT_PART_ARG" ] || die "unexpected root mount"
    for entry in etc usr var var/lib root home boot boot/efi boot/vmlinuz-linux; do
        [ ! -L "$MNT/$entry" ] || die "Refusing to follow a symlink at /$entry on the selected root."
    done
    release="$MNT/etc/os-release"
    if [ ! -e "$release" ] && [ ! -L "$release" ]; then release="$MNT/usr/lib/os-release"; fi
    resolved="$(readlink -f "$release" 2>/dev/null || true)"
    case "$resolved" in
        "$MNT/etc/os-release"|"$MNT/usr/lib/os-release") ;;
        *) die "Cannot verify FinnOS identity on $ROOT_PART_ARG." ;;
    esac
    [ -f "$resolved" ] && grep -Fqx -e 'ID=finnos' -e 'ID="finnos"' -e "ID='finnos'" "$resolved" ||
        die "The selected root does not identify itself as FinnOS."
    installed_fstab "" >/dev/null ||
        die "Check /etc/fstab. Recovery supports one system root and one optional UEFI vfat boot mount."
    if [ "$T2_PROFILE" = 1 ] && [ ! -f "$MNT/usr/share/finn/t2/linux-t2.preset" ]; then
        die "This root lacks the Intel T2 boot profile. Check --root-part."
    fi
    if [ -f "$MNT/usr/share/finn/t2/linux-t2.preset" ]; then
        if [ "$INSTALL_MODE" = reinstall ] && [ "$T2_PROFILE" != 1 ]; then
            die "An Intel T2 installation requires the T2 image for reinstall."
        fi
        if [ -z "$SRC" ] || [ ! -f "$SRC/vm/finn-chroot.sh" ]; then
            die "The generic boot repair fallback cannot restore an Intel T2 boot entry."
        fi
    elif [ "$INSTALL_MODE" = repair-boot ] &&
         { [ -z "$ESP" ] || [ "$ESP_ACTION" = format-esp ]; }; then
        # Check we can populate the boot files before creating partitions.
        if [ "$ESP_MOUNT_REL" = /boot ] || [ ! -s "$MNT/boot/vmlinuz-linux" ]; then
            require_repair_kernel
        fi
    fi
    umount "$MNT" || die "could not unmount the root probe"
    PROBE_MOUNTED=0
}

mount_root() {
    local source
    mkdir -p "$MNT"
    # Device discovery may still report the filesystem that occupied this
    # partition before mkfs. Use the format we created or just probed.
    mount -t "$ROOT_FS" "$1" "$MNT" || die "could not mount $1 at $MNT"
    remember_target_mount "$MNT"
    source="$(findmnt -no SOURCE -T "$MNT")" || die "cannot verify the root mount"
    [ "${source%%\[*}" -ef "$1" ] || die "unexpected root mount"
    if [ "$INSTALL_MODE" = repair-boot ] || [ "$INSTALL_MODE" = reinstall ]; then
        [ "$(blkid -p -s UUID -o value "$1")" = "$ROOTUUID" ] || die "the selected root changed after inspection"
    fi
}

prepare_installed_boot() {
    if [ "$FIRMWARE_ARG" = uefi ]; then
        if [ -z "$ESP" ]; then
            find_free_gap_mb "$ESP_MIB"
            [ -n "$GAP_START_MB" ] || die "UEFI requires an EFI System Partition or free space to create one."
        else
            resolve_esp_mount_policy "$ESP" "$PT_TYPE"
        fi
    else
        ESP_MOUNT_REL=""
    fi
    probe_installed_root
    if [ "$FIRMWARE_ARG" = bios ]; then
        if [ "$PT_TYPE" = gpt ] && [ "$NEED_BIOS_BOOT" = 1 ]; then
            find_free_gap_mb 2
            [ -n "$GAP_START_MB" ] || die "No 2 MiB gap for a BIOS Boot partition. The FinnOS root must stay intact."
            create_part_in_range gpt BIOS_BOOT ext2 "$GAP_START_MB" "$((GAP_START_MB + 2))" bios_boot
        fi
        return 0
    fi
    if [ -z "$ESP" ]; then
        echo "Creating a $ESP_MIB MiB EFI System Partition in unallocated space"
        create_part_in_range "$PT_TYPE" FINNOS_EFI fat32 "$GAP_START_MB" "$((GAP_START_MB + ESP_MIB))" esp
        ESP="$CREATED_PART"
        mkfs.vfat -F32 -n FINNOS_EFI "$ESP" || die "mkfs.vfat failed on $ESP"
    elif [ "$ESP_ACTION" = format-esp ]; then
        format_blank_esp
    fi
}

verify_efi_loader() {
    [ "$FIRMWARE_ARG" = uefi ] || return 0
    local dir="${MNT}${ESP_MOUNT_REL}/EFI" fallback suffix
    [ -n "$ESP" ] && [ -n "$ESP_MOUNT_REL" ] || die "the EFI system partition is missing"
    case "$(uname -m)" in
        x86_64) suffix=x64; fallback=BOOTX64.EFI ;;
        aarch64|arm64) suffix=aa64; fallback=BOOTAA64.EFI ;;
        *) die "unknown EFI architecture" ;;
    esac
    { [ "$EXISTING_EFI_FALLBACK" = 0 ] && [ -s "$dir/BOOT/$fallback" ]; } ||
        { [ "$ESP_MOUNT_REL" = /boot ] && [ -s "$dir/systemd/systemd-boot$suffix.efi" ]; } ||
        [ -s "$dir/FinnOS/grub$suffix.efi" ] || die "no EFI loader for this architecture on $ESP"
}

# ── Mode: Bootloader Repair ──────────────────────────────────────────────────
if [ "$INSTALL_MODE" = "repair-boot" ]; then
    ESP="$ESP_PART_ARG"
    prepare_installed_boot
    resolve_esp_mount_policy "$ESP" "$PT_TYPE"
    step "[2/4] MOUNT FOR BOOTLOADER REPAIR"
    mount_root "$ROOT_PART_ARG"
    mkdir -p "$MNT/boot"
    if [ -n "$ESP" ]; then
        is_dev_node "$ESP" || die "ESP partition $ESP is not a block device"
        mount_esp
    fi

    step "[3/4] REPAIR BOOTLOADER"
    if [ ! -f "$MNT/usr/share/finn/t2/linux-t2.preset" ] && [ ! -s "$MNT/boot/vmlinuz-linux" ]; then
        require_repair_kernel
        echo "Restoring the installed kernel before rebuilding the boot entry"
        install -m644 "$REPAIR_KERNEL" "$MNT/boot/vmlinuz-linux"
    fi
    export ROOTUUID
    export FINN_DISK="$DISK"
    export FINN_FIRMWARE="$FIRMWARE_ARG"
    export FINN_INSTALL_MODE="$INSTALL_MODE"
    export FINN_ESP_MOUNT="$ESP_MOUNT_REL"
    export FINN_REPAIR_ONLY=1
    export FINN_OFFLINE=1
    if [ -n "$SRC" ] && [ -f "$SRC/vm/finn-chroot.sh" ]; then
        mkdir -p "$MNT/root"
        cp "$SRC/vm/finn-chroot.sh" "$MNT/root/finn-chroot.sh"
        chmod +x "$MNT/root/finn-chroot.sh"
        arch-chroot "$MNT" /root/finn-chroot.sh || die "bootloader repair failed"
    else
        arch-chroot "$MNT" /bin/bash -s <<'REPAIR'
set -euo pipefail
mkinitcpio -P 2>&1 | tail -5
if [ "$FINN_FIRMWARE" = bios ]; then
    [ "$(uname -m)" = x86_64 ]
    grub-install --target=i386-pc --recheck "$FINN_DISK" 2>&1 | tail -5
elif [ "$FINN_ESP_MOUNT" = /boot ] && command -v bootctl >/dev/null 2>&1 &&
     { bootctl --esp-path=/boot install 2>&1 | tail -5 ||
       bootctl --esp-path=/boot --no-variables install 2>&1 | tail -5; }; then
    mkdir -p /boot/loader/entries
    printf 'default finnos.conf\ntimeout 3\nconsole-mode max\neditor no\nauto-entries yes\nauto-firmware yes\n' > /boot/loader/loader.conf
    printf 'title FinnOS\nlinux /vmlinuz-linux\ninitrd /initramfs-linux.img\noptions root=UUID=%s rw quiet splash vt.global_cursor_default=0 plymouth.ignore-serial-consoles loglevel=3\n' "$ROOTUUID" > /boot/loader/entries/finnos.conf
    exit 0
else
    [ -n "$FINN_ESP_MOUNT" ]
    EFI_TARGET=x86_64-efi
    fallback=BOOTX64.EFI
    if [ "$(uname -m)" = aarch64 ]; then EFI_TARGET=arm64-efi; fallback=BOOTAA64.EFI; fi
    args=(--target="$EFI_TARGET" --efi-directory="$FINN_ESP_MOUNT" --bootloader-id=FinnOS)
    if ! grub-install "${args[@]}" 2>&1 | tail -5; then
        [ ! -e "$FINN_ESP_MOUNT/EFI/BOOT/$fallback" ]
        grub-install "${args[@]}" --removable 2>&1 | tail -5
    fi
fi
mkdir -p /boot/grub
grub-mkconfig -o /boot/grub/grub.cfg 2>&1 | tail -5
grep -Fq "root=UUID=$ROOTUUID" /boot/grub/grub.cfg
REPAIR
    fi
    verify_efi_loader
    update_installed_fstab
    release_target_mounts || die "could not release all repair mounts"
    step "[4/4] REPAIR COMPLETE"
    report_completion FINN_BOOT_REPAIR_COMPLETE
    exit 0
fi

# ── Partitioning & Formatting by Mode ────────────────────────────────────────
if [ "$INSTALL_MODE" = "dualboot-free" ]; then
    required_gap_mb
    find_free_gap_mb "$REQUIRED_MIB" "$FREE_START_MB" "$FREE_END_MB"
    [ -n "$GAP_START_MB" ] ||
        die "No matching unallocated region of at least $REQUIRED_MIB MiB on $DISK. Refresh the disk layout."
    FREE_START_MB="$GAP_START_MB"
    FREE_END_MB="$GAP_END_MB"
    check_mbr_room "$FREE_START_MB" "$FREE_END_MB"
    CURSOR_MB="$FREE_START_MB"
    ESP="$ESP_PART_ARG"

    step "[2/8] PARTITION UNALLOCATED SPACE (PRESERVING EXISTING OSES)"
    if [ "$FIRMWARE_ARG" = "uefi" ] && { [ "$ESP_ACTION" = "create-esp" ] || [ -z "$ESP" ]; }; then
        echo "auto-remediation: creating ${ESP_MIB} MiB FAT32 EFI System Partition at ${CURSOR_MB}..$((CURSOR_MB + ESP_MIB)) MiB"
        create_part_in_range "$PT_TYPE" "FINNOS_EFI" "fat32" "$CURSOR_MB" "$((CURSOR_MB + ESP_MIB))" "esp"
        ESP="$CREATED_PART"
        mkfs.vfat -F32 -n FINNOS_EFI "$ESP" || die "mkfs.vfat failed on $ESP"
        CURSOR_MB=$((CURSOR_MB + ESP_MIB))
    elif [ "$ESP_ACTION" = "format-esp" ] && [ -n "$ESP" ]; then
        format_blank_esp
    fi

    if [ "$NEED_BIOS_BOOT" = 1 ] && [ "$PT_TYPE" = "gpt" ]; then
        echo "auto-remediation: creating 2 MiB BIOS Boot (ef02) partition at ${CURSOR_MB}..$((CURSOR_MB + 2)) MiB"
        create_part_in_range "$PT_TYPE" "BIOS_BOOT" "ext2" "$CURSOR_MB" "$((CURSOR_MB + 2))" "bios_boot"
        BIOSBOOT="$CREATED_PART"
        CURSOR_MB=$((CURSOR_MB + 2))
    fi

    create_part_in_range "$PT_TYPE" "FinnOS" "ext4" "$CURSOR_MB" "$FREE_END_MB" "linux"
    ROOT="$CREATED_PART"

    step "[3/8] FORMAT FINNOS ROOT (PRESERVING EXISTING OSES)"
    mkfs.ext4 -F -L finnos "$ROOT" || die "mkfs.ext4 failed on $ROOT"
    resolve_esp_mount_policy "$ESP" "$PT_TYPE"

    step "[4/8] MOUNT"
    mount_root "$ROOT"
    mkdir -p "$MNT/boot"
    if [ -n "$ESP" ]; then
        mount_esp
    fi
    findmnt -o TARGET,SOURCE,FSTYPE "$MNT"
    [ -n "$ESP" ] && findmnt -o TARGET,SOURCE,FSTYPE "${MNT}${ESP_MOUNT_REL}"

elif [ "$INSTALL_MODE" = "dualboot-resize" ]; then
    is_dev_node "$RESIZE_PART_ARG" || die "--resize-part is required for dualboot-resize"
    [ -n "$RESIZE_MB_ARG" ] || die "--resize-mb is required for dualboot-resize"
    inspect_partition "$RESIZE_PART_ARG"
    ORIG_END_MB="$P_END"
    ORIG_START_BYTE="$P_FIRST_BYTE"
    # Keep four MiB beyond the requested filesystem size even on an unaligned partition.
    NEW_END_MB=$((P_START + RESIZE_MB_ARG + 4))
    required_gap_mb
    [ $((ORIG_END_MB - NEW_END_MB)) -ge "$REQUIRED_MIB" ] ||
        die "The requested resize leaves too little space for FinnOS and the required boot partitions."
    check_mbr_room "$NEW_END_MB" "$ORIG_END_MB"

    step "[2/8] CHECK AND SHRINK FILESYSTEM"
    FS_KIND="$(blkid -p -s TYPE -o value "$RESIZE_PART_ARG")" || die "Cannot determine the filesystem to resize."
    case "$FS_KIND" in
        ntfs) [ "$RESIZE_MB_ARG" -ge 20480 ] || die "Keep at least 20 GiB for NTFS." ;;
        ext4|ext3|ext2|btrfs) [ "$RESIZE_MB_ARG" -ge 8192 ] || die "Keep at least 8 GiB for $FS_KIND." ;;
    esac
    case "$FS_KIND" in
        ntfs)
            command -v ntfsresize >/dev/null || die "ntfsresize is required to shrink NTFS"
            # NTFS uses decimal M. Preserve a pending disk check and test
            # the exact byte size without writing before accepting a shrink.
            ntfs_bytes=$((RESIZE_MB_ARG * 1048576))
            ntfsresize --info "$RESIZE_PART_ARG" ||
                die "NTFS is not ready. Check the volume in Windows and disable Fast Startup first."
            ntfsresize --no-action --size "$ntfs_bytes" "$RESIZE_PART_ARG" ||
                die "NTFS cannot shrink to the requested size. No partition changes made."
            ntfsresize --size "$ntfs_bytes" "$RESIZE_PART_ARG" <<< y ||
                die "ntfsresize failed on $RESIZE_PART_ARG"
            ;;
        ext4|ext3|ext2)
            rc=0
            e2fsck -f -p "$RESIZE_PART_ARG" || rc=$?
            [ "$rc" -le 1 ] || die "Check or reboot the system before resizing $RESIZE_PART_ARG (e2fsck exit $rc)."
            resize2fs "$RESIZE_PART_ARG" "${RESIZE_MB_ARG}M" || die "resize2fs failed on $RESIZE_PART_ARG"
            ;;
        btrfs)
            command -v btrfs >/dev/null || die "btrfs-progs is required to shrink btrfs"
            # A device-specific resize is only unambiguous on a single-device volume.
            BTRFS_INFO="$(LC_ALL=C btrfs filesystem show --raw "$RESIZE_PART_ARG")" ||
                die "Cannot inspect the Btrfs device set."
            grep -Eq 'Total devices 1[[:space:]]' <<< "$BTRFS_INFO" ||
                die "Only single-device Btrfs volumes can be shrunk by the installer."
            TMP_BTRFS="$(mktemp -d "${TMPDIR:-/tmp}/finn-btrfs.XXXXXX")"
            mount -t btrfs -o nosuid,nodev,noexec "$RESIZE_PART_ARG" "$TMP_BTRFS" ||
                { rmdir "$TMP_BTRFS"; die "Could not mount $RESIZE_PART_ARG for resize."; }
            CLEANUP_MOUNTS+=("$TMP_BTRFS")
            btrfs filesystem resize "${RESIZE_MB_ARG}M" "$TMP_BTRFS" || die "Btrfs filesystem resize failed."
            umount "$TMP_BTRFS" || die "could not unmount $TMP_BTRFS"
            unset "CLEANUP_MOUNTS[$((${#CLEANUP_MOUNTS[@]} - 1))]"
            rmdir "$TMP_BTRFS"
            ;;
        *)
            die "cannot safely shrink filesystem type '$FS_KIND' on $RESIZE_PART_ARG"
            ;;
    esac

    parted ---pretend-input-tty "$DISK" unit MiB resizepart "$PART_NUM" "${NEW_END_MB}MiB" <<< Yes ||
        die "parted resizepart failed on $DISK partition $PART_NUM"
    refresh_disk_nodes
    inspect_partition "$RESIZE_PART_ARG"
    [ "$P_FIRST_BYTE" = "$ORIG_START_BYTE" ] && [ "$P_END" -eq "$NEW_END_MB" ] ||
        die "The resized partition has unexpected boundaries. Inspect $DISK before continuing."
    find_free_gap_mb "$REQUIRED_MIB" "$NEW_END_MB" "$ORIG_END_MB"
    [ -n "$GAP_START_MB" ] || die "The expected free region is absent after resize. Inspect $DISK."
    CURSOR_MB="$NEW_END_MB"
    ESP="$ESP_PART_ARG"

    # Auto-create the EFI partition inside freed range [NEW_END_MB, ORIG_END_MB] if UEFI lacks an ESP.
    if [ "$FIRMWARE_ARG" = "uefi" ] && { [ "$ESP_ACTION" = "create-esp" ] || [ -z "$ESP" ]; }; then
        echo "auto-remediation: creating ${ESP_MIB} MiB FAT32 EFI System Partition in freed space (${CURSOR_MB}..$((CURSOR_MB + ESP_MIB)) MiB)"
        create_part_in_range "$PT_TYPE" "FINNOS_EFI" "fat32" "$CURSOR_MB" "$((CURSOR_MB + ESP_MIB))" "esp"
        ESP="$CREATED_PART"
        mkfs.vfat -F32 -n FINNOS_EFI "$ESP" || die "mkfs.vfat failed on auto-created ESP $ESP"
        CURSOR_MB=$((CURSOR_MB + ESP_MIB))
    elif [ "$ESP_ACTION" = "format-esp" ] && [ -n "$ESP" ]; then
        format_blank_esp
    fi

    # Auto-create 2 MiB BIOS Boot partition on GPT under Legacy BIOS if missing.
    if [ "$NEED_BIOS_BOOT" = 1 ] && [ "$PT_TYPE" = "gpt" ]; then
        echo "auto-remediation: creating 2 MiB BIOS Boot (ef02) partition at ${CURSOR_MB}..$((CURSOR_MB + 2)) MiB"
        create_part_in_range "$PT_TYPE" "BIOS_BOOT" "ext2" "$CURSOR_MB" "$((CURSOR_MB + 2))" "bios_boot"
        BIOSBOOT="$CREATED_PART"
        CURSOR_MB=$((CURSOR_MB + 2))
    fi

    # Strictly bound to ORIG_END_MB — never 100% — so trailing WinRE/Recovery partitions survive intact!
    create_part_in_range "$PT_TYPE" "FinnOS" "ext4" "$CURSOR_MB" "$ORIG_END_MB" "linux"
    ROOT="$CREATED_PART"

    step "[3/8] FORMAT FINNOS ROOT (PRESERVING EXISTING OS)"
    mkfs.ext4 -F -L finnos "$ROOT" || die "mkfs.ext4 failed on $ROOT"
    resolve_esp_mount_policy "$ESP" "$PT_TYPE"

    step "[4/8] MOUNT"
    mount_root "$ROOT"
    mkdir -p "$MNT/boot"
    if [ -n "$ESP" ]; then
        mount_esp
        findmnt -o TARGET,SOURCE,FSTYPE "${MNT}${ESP_MOUNT_REL}"
    fi
    findmnt -o TARGET,SOURCE,FSTYPE "$MNT"

elif [ "$INSTALL_MODE" = "partition" ] || [ "$INSTALL_MODE" = "reinstall" ]; then
    is_dev_node "$ROOT_PART_ARG" || die "--root-part is required for $INSTALL_MODE"
    ROOT="$ROOT_PART_ARG"
    ESP="$ESP_PART_ARG"

    if [ "$INSTALL_MODE" = "partition" ]; then
        # Auto-remediate missing EFI or BIOS Boot partition so TargetPartition NEVER fails!
        if [ "$FIRMWARE_ARG" = "uefi" ] && [ -z "$ESP" ]; then
            if [ "$ESP_ACTION" = "create-esp" ]; then
                find_free_gap_mb "$ESP_MIB"
                if [ -n "$GAP_START_MB" ]; then
                    echo "auto-remediation: creating ${ESP_MIB} MiB FAT32 EFI partition in unallocated space"
                    create_part_in_range "$PT_TYPE" "FINNOS_EFI" "fat32" "$GAP_START_MB" "$((GAP_START_MB + ESP_MIB))" "esp"
                    ESP="$CREATED_PART"
                    mkfs.vfat -F32 -n FINNOS_EFI "$ESP" || die "mkfs.vfat failed on $ESP"
                else
                    ESP_ACTION="split-esp"
                fi
            fi
            if [ "$ESP_ACTION" = "split-esp" ] || [ -z "$ESP" ]; then
                # Split the target partition into an EFI partition plus the FinnOS root.
                inspect_partition "$ROOT"
                required_gap_mb
                [ $((P_END - P_START)) -ge "$REQUIRED_MIB" ] || die "$ROOT is too small to split for EFI."
                if [ "$PT_TYPE" = dos ]; then
                    [ "$PART_NUM" -le 4 ] || die "Cannot split a logical MBR partition for EFI."
                    check_mbr_room "$P_START" "$P_END" 1
                fi
                echo "auto-remediation: splitting $ROOT (${P_START}..${P_END} MiB) into ${ESP_MIB} MiB FAT32 ESP + ext4 FinnOS root"
                parted -s "$DISK" rm "$PART_NUM" || die "failed to replace $ROOT while creating ESP"
                refresh_disk_nodes
                create_part_in_range "$PT_TYPE" "FINNOS_EFI" "fat32" "$P_START" "$((P_START + ESP_MIB))" "esp"
                ESP="$CREATED_PART"
                mkfs.vfat -F32 -n FINNOS_EFI "$ESP" || die "mkfs.vfat failed on auto-split ESP $ESP"
                create_part_in_range "$PT_TYPE" "FinnOS" "ext4" "$((P_START + ESP_MIB))" "$P_END" "linux"
                ROOT="$CREATED_PART"
            fi
        elif [ "$ESP_ACTION" = "format-esp" ] && [ -n "$ESP" ]; then
            format_blank_esp
        fi

        if [ "$NEED_BIOS_BOOT" = 1 ] && [ "$PT_TYPE" = "gpt" ]; then
            find_free_gap_mb 2
            if [ -n "$GAP_START_MB" ]; then
                echo "auto-remediation: creating 2 MiB BIOS Boot (ef02) partition in free space"
                create_part_in_range "$PT_TYPE" "BIOS_BOOT" "ext2" "$GAP_START_MB" "$((GAP_START_MB + 2))" "bios_boot"
                BIOSBOOT="$CREATED_PART"
            else
                # Carve 2 MiB from the start of the target partition being formatted.
                inspect_partition "$ROOT"
                required_gap_mb
                [ $((P_END - P_START)) -ge "$REQUIRED_MIB" ] || die "$ROOT is too small to split for BIOS Boot."
                echo "Creating a 2 MiB BIOS Boot partition from $ROOT"
                parted -s "$DISK" rm "$PART_NUM" || die "failed to carve BIOS Boot partition"
                refresh_disk_nodes
                create_part_in_range "$PT_TYPE" "BIOS_BOOT" "ext2" "$P_START" "$((P_START + 2))" "bios_boot"
                BIOSBOOT="$CREATED_PART"
                create_part_in_range "$PT_TYPE" "FinnOS" "ext4" "$((P_START + 2))" "$P_END" "linux"
                ROOT="$CREATED_PART"
            fi
        fi

        step "[3/8] FORMAT SELECTED PARTITION (PRESERVING OTHER OSES)"
        mkfs.ext4 -F -L finnos "$ROOT" || die "mkfs.ext4 failed on $ROOT"
    else
        prepare_installed_boot
        step "[3/8] REINSTALL (PRESERVING USER DATA ON $ROOT)"
    fi

    resolve_esp_mount_policy "$ESP" "$PT_TYPE"
    step "[4/8] MOUNT"
    mount_root "$ROOT"
    mkdir -p "$MNT/boot"
    if [ -n "$ESP" ]; then
        mount_esp
        findmnt -o TARGET,SOURCE,FSTYPE "${MNT}${ESP_MOUNT_REL}"
    fi
    findmnt -o TARGET,SOURCE,FSTYPE "$MNT"

elif [ "$INSTALL_MODE" = clean ]; then
    # ── Clean Whole-Disk Erase (GPT default or explicit MBR) ─────────────────
    old_parts="$(snapshot_parts)" || die "cannot list partitions on $DISK"
    while IFS= read -r part; do
        [ -n "$part" ] || continue
        is_dev_node "$part" || die "$part disappeared from $DISK"
        wipefs -a "$part" || die "wipefs failed on $part"
    done <<< "$old_parts"
    wipefs -a "$DISK" || die "wipefs failed on $DISK"

    if [ "$TABLE_KIND" = "mbr" ] && [ "$AB_SLOTS" = 0 ]; then
        # Clean MBR (DOS) partition table
        if [ "$FIRMWARE_ARG" = "uefi" ]; then
            ESP="${PART}1"
            ROOT="${PART}2"
            ESP_MOUNT_REL="/boot/efi"
            if [ "$REC_MIB" -gt 0 ]; then
                RECOVERY_PART="${PART}3"
                printf 'label: dos\nsize=%sM, type=ef\nsize=%sM, type=83, bootable\ntype=83\n' "$ESP_MIB" "$ROOT_MIB" |
                    sfdisk --wipe=always "$DISK" || die "sfdisk failed writing MBR+ESP table on $DISK"
            else
                printf 'label: dos\nsize=%sM, type=ef\ntype=83, bootable\n' "$ESP_MIB" |
                    sfdisk --wipe=always "$DISK" || die "sfdisk failed writing MBR+ESP table on $DISK"
            fi
        else
            ESP=""
            ESP_MOUNT_REL=""
            ROOT="${PART}1"
            if [ "$REC_MIB" -gt 0 ]; then
                RECOVERY_PART="${PART}2"
                printf 'label: dos\nsize=%sM, type=83, bootable\ntype=83\n' "$ROOT_MIB" |
                    sfdisk --wipe=always "$DISK" || die "sfdisk failed writing MBR table on $DISK"
            else
                printf 'label: dos\n,,83,*\n' |
                    sfdisk --wipe=always "$DISK" || die "sfdisk failed writing MBR table on $DISK"
            fi
        fi
    elif [ "$AB_SLOTS" = 1 ]; then
        ESP="${PART}1"
        BIOSBOOT="${PART}2"
        ROOT="${PART}3"
        SLOT_B="${PART}4"
        DATA_PART="${PART}5"
        ESP_MOUNT_REL="/boot"
        if [ "$REC_MIB" -gt 0 ]; then
            RECOVERY_PART="${PART}6"
            printf 'label: gpt\nsize=1024M, type=U, name="FINNOS_EFI"\nsize=1M, type=21686148-6449-6E6F-744E-656564454649, name="BIOS_BOOT"\nsize=%sM, type=L, name="FINNOS_A"\nsize=%sM, type=L, name="FINNOS_B"\nsize=%sM, type=L, name="FINNOS_DATA"\ntype=L, name="FINNOS_RECOVERY"\n' \
                "$SLOT_MIB" "$SLOT_MIB" "$DATA_MIB" |
                sfdisk --wipe=always "$DISK" || die "sfdisk did not write A/B+Recovery table on $DISK"
        else
            printf 'label: gpt\nsize=1024M, type=U, name="FINNOS_EFI"\nsize=1M, type=21686148-6449-6E6F-744E-656564454649, name="BIOS_BOOT"\nsize=%sM, type=L, name="FINNOS_A"\nsize=%sM, type=L, name="FINNOS_B"\ntype=L, name="FINNOS_DATA"\n' \
                "$SLOT_MIB" "$SLOT_MIB" |
                sfdisk --wipe=always "$DISK" || die "sfdisk did not write A/B partition table on $DISK"
        fi
    else
        # Standard GPT hybrid (UEFI ESP + 1 MiB BIOS Boot). Compact uses a 256 MiB ESP.
        ESP="${PART}1"
        BIOSBOOT="${PART}2"
        ROOT="${PART}3"
        ESP_MOUNT_REL="/boot"
        if [ "$REC_MIB" -gt 0 ]; then
            RECOVERY_PART="${PART}4"
            printf 'label: gpt\nsize=%sM, type=U, name="FINNOS_EFI"\nsize=1M, type=21686148-6449-6E6F-744E-656564454649, name="BIOS_BOOT"\nsize=%sM, type=L, name="FINNOS"\ntype=L, name="FINNOS_RECOVERY"\n' "$ESP_MIB" "$ROOT_MIB" |
                sfdisk --wipe=always "$DISK" || die "sfdisk did not write GPT+Recovery table on $DISK"
        else
            printf 'label: gpt\n,%sM,U\n,+1M,21686148-6449-6E6F-744E-656564454649\n,,L\n' "$ESP_MIB" |
                sfdisk --wipe=always "$DISK" || die "sfdisk did not write a partition table on $DISK"
        fi
    fi

    sfdisk -d "$DISK" >/dev/null || die "no partition table on $DISK"
    refresh_disk_nodes
    for _ in $(seq 1 30); do
        ok=1
        is_dev_node "$ROOT" || ok=0
        [ -z "$ESP" ] || is_dev_node "$ESP" || ok=0
        [ -z "$BIOSBOOT" ] || is_dev_node "$BIOSBOOT" || ok=0
        [ -z "$SLOT_B" ] || is_dev_node "$SLOT_B" || ok=0
        [ -z "$DATA_PART" ] || is_dev_node "$DATA_PART" || ok=0
        [ -z "$RECOVERY_PART" ] || is_dev_node "$RECOVERY_PART" || ok=0
        [ "$ok" = 1 ] && break
        sleep 1
    done
    [ "$ok" = 1 ] || die "the full partition layout did not appear on $DISK. Refusing to format."
    lsblk "$DISK" || true
    post

    step "[3/8] FORMAT"
    if [ -n "$ESP" ]; then
        mkfs.vfat -F32 -n FINNOS_EFI "$ESP" || die "mkfs.vfat failed on $ESP"
        [ "$(blkid -s TYPE -o value "$ESP")" = "vfat" ] || die "$ESP is not vfat"
    fi
    if [ "$AB_SLOTS" = 1 ]; then
        mkfs.ext4 -F -L FINNOS_A "$ROOT" || die "mkfs.ext4 failed on $ROOT"
        mkfs.ext4 -F -L FINNOS_B "$SLOT_B" || die "mkfs.ext4 failed on $SLOT_B"
        mkfs.ext4 -F -L FINNOS_DATA "$DATA_PART" || die "mkfs.ext4 failed on $DATA_PART"
        [ "$(blkid -s TYPE -o value "$SLOT_B")" = "ext4" ] || die "$SLOT_B is not ext4"
        [ "$(blkid -s TYPE -o value "$DATA_PART")" = "ext4" ] || die "$DATA_PART is not ext4"
    elif [ -n "$SECURE_ROOT_UUID" ]; then
        mkfs.ext4 -F -U "$SECURE_ROOT_UUID" -L finnos "$ROOT" || die "failed to format the signed system root"
    else
        mkfs.ext4 -F -L finnos "$ROOT" || die "mkfs.ext4 failed on $ROOT"
    fi
    [ "$(blkid -s TYPE -o value "$ROOT")" = "ext4" ] || die "$ROOT is not ext4"
    if [ -n "$RECOVERY_PART" ]; then
        mkfs.ext4 -F -L FINNOS_RECOVERY "$RECOVERY_PART" || die "mkfs.ext4 failed on $RECOVERY_PART"
    fi
    post

    step "[4/8] MOUNT"
    mount_root "$ROOT"
    mkdir -p "$MNT/boot"
    if [ -n "$ESP" ]; then
        mount_esp
    fi
    if [ "$AB_SLOTS" = 1 ]; then
        mkdir -p "$MNT/data"
        mount -t ext4 "$DATA_PART" "$MNT/data" || die "could not mount $DATA_PART at $MNT/data"
        remember_target_mount "$MNT/data"
        [ "$(findmnt -no SOURCE -T "$MNT/data")" = "$DATA_PART" ] || die "$DATA_PART is not mounted at $MNT/data"
        findmnt -o TARGET,SOURCE,FSTYPE "$MNT/data"
    fi
    findmnt -o TARGET,SOURCE,FSTYPE "$MNT"
    [ -z "$ESP" ] || findmnt -o TARGET,SOURCE,FSTYPE "${MNT}${ESP_MOUNT_REL}" || true
    post
else
    die "No storage plan for --mode $INSTALL_MODE"
fi

# ── Step 5: Deploy FinnOS OS Image Offline (Zero Internet!) ──────────────────
step "[5/8] DEPLOY BASE SYSTEM"
if [ -n "$OFFLINE_IMAGE_KIND" ]; then
    echo "deploying FinnOS directly from local offline image ($OFFLINE_IMAGE_KIND) — zero internet access"

    # Reinstall keeps local accounts and network credentials.
    PRESERVE_DIR=""
    if [ "$INSTALL_MODE" = "reinstall" ]; then
        PRESERVE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/finn-preserve.XXXXXX")"
        for pfile in etc/passwd etc/shadow etc/group etc/gshadow etc/hostname etc/localtime etc/locale.conf etc/vconsole.conf var/lib/finn/oobe_complete; do
            if [ -e "$MNT/$pfile" ] || [ -L "$MNT/$pfile" ]; then
                mkdir -p "$PRESERVE_DIR/$(dirname "$pfile")"
                cp -a "$MNT/$pfile" "$PRESERVE_DIR/$pfile"
            fi
        done
        if [ -d "$MNT/etc/NetworkManager/system-connections" ]; then
            mkdir -p "$PRESERVE_DIR/etc/NetworkManager"
            cp -a "$MNT/etc/NetworkManager/system-connections" "$PRESERVE_DIR/etc/NetworkManager/"
        fi
    fi

    # Extract / copy from local directory, SquashFS file, or .tar.zst archive.
    EXTRACT_SRC="$OFFLINE_ROOT"
    EXTRACT_TMP_DIR=""
    if [ "$OFFLINE_IMAGE_KIND" = "sfs" ]; then
        if [ "$INSTALL_MODE" != "reinstall" ] && command -v unsquashfs >/dev/null 2>&1; then
            unsquashfs -f -d "$MNT" "$OFFLINE_IMAGE_FILE" || die "unsquashfs failed on $OFFLINE_IMAGE_FILE"
            EXTRACT_SRC=""
        else
            TMP_SFS="$(mktemp -d "${TMPDIR:-/tmp}/finn-sfs.XXXXXX")"
            if mount -o ro,loop "$OFFLINE_IMAGE_FILE" "$TMP_SFS" 2>/dev/null; then
                CLEANUP_MOUNTS+=("$TMP_SFS")
                EXTRACT_SRC="$TMP_SFS"
            elif command -v unsquashfs >/dev/null 2>&1; then
                rmdir "$TMP_SFS" 2>/dev/null || true
                # Kernel lacks loop-mount compression support (e.g. CONFIG_SQUASHFS_ZSTD);
                # extract into a staging directory on target storage, refresh system trees, then remove.
                EXTRACT_TMP_DIR="$MNT/.finn-sfs-stage"
                rm -rf "$EXTRACT_TMP_DIR"
                unsquashfs -f -d "$EXTRACT_TMP_DIR" "$OFFLINE_IMAGE_FILE" ||
                    { rm -rf "$EXTRACT_TMP_DIR"; die "unsquashfs fallback failed on $OFFLINE_IMAGE_FILE"; }
                EXTRACT_SRC="$EXTRACT_TMP_DIR"
            else
                rmdir "$TMP_SFS" 2>/dev/null || true
                die "could not loop-mount or unsquashfs $OFFLINE_IMAGE_FILE"
            fi
        fi
    elif [ "$OFFLINE_IMAGE_KIND" = "tar" ]; then
        if [ "$INSTALL_MODE" = "reinstall" ]; then
            EXTRACT_TMP_DIR="$MNT/.finn-tar-stage"
            rm -rf "$EXTRACT_TMP_DIR"
            mkdir -p "$EXTRACT_TMP_DIR"
            tar --zstd -xpf "$OFFLINE_IMAGE_FILE" -C "$EXTRACT_TMP_DIR" 2>/dev/null ||
                tar -xpf "$OFFLINE_IMAGE_FILE" -C "$EXTRACT_TMP_DIR" ||
                { rm -rf "$EXTRACT_TMP_DIR"; die "could not extract $OFFLINE_IMAGE_FILE"; }
            EXTRACT_SRC="$EXTRACT_TMP_DIR"
        else
            tar --zstd -xpf "$OFFLINE_IMAGE_FILE" -C "$MNT" 2>/dev/null ||
                tar -xpf "$OFFLINE_IMAGE_FILE" -C "$MNT" ||
                die "could not extract $OFFLINE_IMAGE_FILE to $MNT"
            EXTRACT_SRC=""
        fi
    fi

    if [ -n "$EXTRACT_SRC" ]; then
        if [ "$INSTALL_MODE" = "reinstall" ]; then
            for d in usr bin lib lib64 sbin var/lib/pacman opt/finnos; do
                if [ -e "$EXTRACT_SRC/$d" ]; then
                    mkdir -p "$MNT/$(dirname "$d")"
                    cp -a "$EXTRACT_SRC/$d" "$MNT/$(dirname "$d")/" || die "offline copy failed on $d"
                fi
            done
            if [ ! -x "$MNT/home/linuxbrew/.linuxbrew/bin/brew" ] && [ -d "$EXTRACT_SRC/home/linuxbrew" ]; then
                mkdir -p "$MNT/home"
                cp -a "$EXTRACT_SRC/home/linuxbrew" "$MNT/home/" || die "offline copy failed on home/linuxbrew"
            fi
        else
            for item in "$EXTRACT_SRC"/* "$EXTRACT_SRC"/.[!.]* "$EXTRACT_SRC"/..?*; do
                [ -e "$item" ] || [ -L "$item" ] || continue
                base_name="$(basename "$item")"
                case "$base_name" in
                    dev|proc|sys|run|tmp) continue ;;
                    boot)
                        mkdir -p "$MNT/boot"
                        if [ -d "$item" ]; then
                            for bitem in "$item"/*; do
                                [ -e "$bitem" ] || continue
                                cp -R "$bitem" "$MNT/boot/" ||
                                    die "offline copy of boot file $(basename "$bitem") failed"
                            done
                        fi
                        ;;
                    *)
                        cp -a "$item" "$MNT/" || die "offline copy of $base_name from $EXTRACT_SRC to $MNT failed"
                        ;;
                esac
            done
        fi
        if [ -n "$EXTRACT_TMP_DIR" ] && [ -d "$EXTRACT_TMP_DIR" ]; then
            rm -rf "$EXTRACT_TMP_DIR"
        fi
    fi

    # Restore preserved user identity/config on reinstall.
    if [ -n "$PRESERVE_DIR" ] && [ -d "$PRESERVE_DIR" ]; then
        cp -a "$PRESERVE_DIR/." "$MNT/"
        rm -rf "$PRESERVE_DIR"
        PRESERVE_DIR=""
    fi

    mkdir -p "$MNT/boot" "$MNT/dev" "$MNT/proc" "$MNT/sys" "$MNT/run" "$MNT/tmp"
    chmod 1777 "$MNT/tmp"
    if [ -n "$OFFLINE_KERNEL" ] && [ -f "$OFFLINE_KERNEL" ]; then
        install -m 644 "$OFFLINE_KERNEL" "$MNT/boot/vmlinuz-linux"
    elif [ ! -f "$MNT/boot/vmlinuz-linux" ]; then
        for kcand in "$MNT/boot/Image" "$MNT"/usr/lib/modules/*/vmlinuz; do
            if [ -f "$kcand" ]; then
                install -m 644 "$kcand" "$MNT/boot/vmlinuz-linux"
                break
            fi
        done
    fi
    [ -f "$MNT/boot/vmlinuz-linux" ] || die "kernel vmlinuz-linux missing after offline image deployment"

    # Strip live-ISO-only hooks/units so normal boot starts the FinnOS desktop & OOBE.
    rm -f "$MNT/etc/systemd/system/getty@tty1.service.d/autologin.conf"
    rm -f "$MNT"/etc/systemd/system/serial-getty@{ttyS0,ttyAMA0}.service.d/autologin.conf
    rm -f "$MNT/etc/systemd/system/multi-user.target.wants/pacman-init.service" \
          "$MNT/etc/systemd/system/pacman-init.service" \
          "$MNT/etc/systemd/system/etc-pacman.d-gnupg.mount" \
          "$MNT/etc/mkinitcpio.conf.d/archiso.conf"
    if [ "$INSTALL_MODE" != "reinstall" ]; then
        # Reinstall refreshes system packages without copying /root or
        # /etc from the image. Their existing files belong to this machine.
        rm -f "$MNT/root/.zprofile" "$MNT/root/.bash_profile" "$MNT/root/.hushlogin" "$MNT/etc/machine-id"
        # Guarantee first-boot OOBE triggers on fresh/dual-boot installs.
        rm -f "$MNT/var/lib/finn/oobe_complete" "$MNT/home/finn/.config/finn/oobe_complete"
        # A missing machine ID makes systemd apply vendor presets at first boot.
        # networkd's online check would wait for links managed by NetworkManager.
        if [ -f "$MNT/usr/lib/systemd/system/NetworkManager.service" ]; then
            mkdir -p "$MNT/usr/lib/systemd/system-preset"
            printf '%s\n' 'enable NetworkManager.service' \
                'disable systemd-networkd.service' \
                'disable systemd-networkd-wait-online.service' \
                > "$MNT/usr/lib/systemd/system-preset/50-finnos-network.preset"
        fi
    fi

    # Populate dedicated FINNOS_RECOVERY partition with verified offline image if allocated.
    if [ -n "$RECOVERY_PART" ] && [ -n "$OFFLINE_SFS_PATH" ] && [ -f "$OFFLINE_SFS_PATH" ]; then
        TMP_REC_DST="$(mktemp -d "${TMPDIR:-/tmp}/finn-rec-dst.XXXXXX")"
        if mount "$RECOVERY_PART" "$TMP_REC_DST"; then
            echo "saving offline recovery image to $RECOVERY_PART (FINNOS_RECOVERY)"
            install -m 644 "$OFFLINE_SFS_PATH" "$TMP_REC_DST/finnos.sfs"
            if [ -n "$OFFLINE_SFS_SHA" ] && [ -f "$OFFLINE_SFS_SHA" ]; then
                sha_hex="$(awk 'NF>=1 {print tolower($1); exit}' "$OFFLINE_SFS_SHA")"
                [ -n "$sha_hex" ] && printf '%s  finnos.sfs\n' "$sha_hex" > "$TMP_REC_DST/finnos.sha512"
            elif command -v sha512sum >/dev/null 2>&1; then
                (cd "$TMP_REC_DST" && sha512sum finnos.sfs > finnos.sha512)
            fi
            install -m 644 "$MNT/boot/vmlinuz-linux" "$TMP_REC_DST/vmlinuz-linux"
            umount "$TMP_REC_DST" || true
        fi
        rmdir "$TMP_REC_DST" 2>/dev/null || true
    fi
    echo "offline base system deployment complete"
else
    # Legacy online fallback (only reachable when --offline-only is NOT passed and no local image exists).
    PKGS=""
    PKGLISTS=()
    [ -n "$SRC" ] && PKGLISTS+=("$SRC/base/packages.$ARCH_NOW" "$SRC/base/packages.x86_64")
    PKGLISTS+=("/opt/finnos/base/packages.$ARCH_NOW" "/opt/finnos/base/packages.x86_64")
    for f in "${PKGLISTS[@]}"; do
        [ -f "$f" ] || continue
        PKGS="$(sed -e 's/#.*//' -e 's/[[:space:]]//g' "$f" | grep -v '^$' | tr '\n' ' ' || true)"
        echo "package list: $f"
        break
    done
    if [ -z "$PKGS" ]; then
        KERNEL=linux
        [ "$ARCH_NOW" = 'x86_64' ] || KERNEL=linux-aarch64
        PKGS="base $KERNEL linux-firmware systemd sudo openssh networkmanager wpa_supplicant
              grub os-prober efibootmgr mesa libdrm libinput seatd fontconfig ttf-dejavu
              git curl procps-ng file python vim nano base-devel pkgconf libwebp freetype2 alsa-lib
              alsa-ucm-conf arch-install-scripts dosfstools e2fsprogs parted
              gptfdisk util-linux kbd libglvnd pipewire pipewire-pulse wireplumber
              bluez bluez-utils jq zstd"
        if [ "$ARCH_NOW" = 'x86_64' ]; then
            PKGS="$PKGS vulkan-intel lib32-mesa lib32-vulkan-icd-loader
                  lib32-vulkan-intel wine winetricks wine-mono wine-gecko
                  intel-ucode amd-ucode linux-firmware-broadcom b43-fwcutter
                  open-vm-tools virtualbox-guest-utils-nox qemu-guest-agent"
        fi
    fi
    case " $PKGS " in
        *" wine "*|*" lib32-"*)
            grep -Fqx '[multilib]' /etc/pacman.conf ||
                die "[multilib] is not enabled in /etc/pacman.conf; the x86_64 package list needs it for Wine"
            ;;
    esac
    staged=0
    for try in 1 2 3; do
        if pacstrap "$MNT" $PKGS; then staged=1; break; fi
        echo "pacstrap failed on try $try; retrying"
    done
    [ "$staged" = 1 ] || die "the base system did not install"
fi
post

# ── Step 6: Generate /etc/fstab ──────────────────────────────────────────────
step "[6/8] FSTAB"
mkdir -p "$MNT/etc"
ROOTUUID="$(blkid -p -s UUID -o value "$ROOT" 2>/dev/null || true)"
[ -n "$ROOTUUID" ] || die "the new root filesystem has no UUID; refusing to write a boot entry"
if [ "$INSTALL_MODE" = reinstall ]; then
    update_installed_fstab
else
    # Defer timestamp writes to data flushes on the freshly created filesystems.
    fstab_tmp="$(mktemp "$MNT/etc/.fstab.XXXXXX")"
    genfstab -U "$MNT" | sed 's/relatime/relatime,lazytime/g' > "$fstab_tmp"
    [ -s "$fstab_tmp" ] || die "genfstab wrote no fstab"
    if [ "$AB_SLOTS" = 1 ]; then
        # Generate a stable bind source after genfstab, before the chroot
        # creates accounts. A slot replacement must never replace user files.
        [ "$(findmnt -no SOURCE -T "$MNT/data")" = "$DATA_PART" ] &&
            awk '$1 !~ /^#/ && $2 == "/data" && $3 == "ext4" {n++}
                 $1 !~ /^#/ && $2 == "/home" {bad=1}
                 END {exit !(n == 1 && !bad)}' "$fstab_tmp" ||
            die "The /data partition is missing or the /home mount is ambiguous."
        [ ! -L "$MNT/home" ] && [ ! -e "$MNT/data/home" ] && [ ! -L "$MNT/data/home" ] ||
            die "Unexpected /home or /data/home on the new A/B installation."
        mkdir -p "$MNT/home"
        mv "$MNT/home" "$MNT/data/home" || die "Could not move the initial home directories to /data."
        mkdir -m 755 "$MNT/home"
        mount --bind "$MNT/data/home" "$MNT/home" || die "Could not mount /data/home at /home."
        remember_target_mount "$MNT/home"
        echo '/data/home /home none bind,x-systemd.requires-mounts-for=/data 0 0' >> "$fstab_tmp"
    fi
    chmod 644 "$fstab_tmp"
    mv -f "$fstab_tmp" "$MNT/etc/fstab"
fi
grep -q "UUID=$ROOTUUID" "$MNT/etc/fstab" || die "the fstab does not name the root UUID $ROOTUUID"
echo "root UUID: $ROOTUUID"
post

# ── Step 7: Configure Installed System & Bootloader inside chroot ────────────
step "[7/8] CHROOT & BOOTLOADER"
if [ -n "$PROFILE_PACKAGES" ]; then
    python3 -I "$PROVISION" install-packages "$PROFILE_DIR" "$MNT" ||
        die "managed package installation failed"
fi
# Seed first setup from an explicit live choice. Existing accounts keep
# their settings on reinstall and repair.
if [ -n "$KEYBOARD_ARG" ] && [ "$INSTALL_MODE" != reinstall ] && [ "$INSTALL_MODE" != repair-boot ]; then
    mkdir -p "$MNT/var/lib/finn"
    settings="$MNT/var/lib/finn/settings"
    {
        if [ -f "$settings" ]; then sed '/^kb_layout=/d; /^kb_variant=/d' "$settings"; fi
        printf 'kb_layout=%s\n' "${KEYBOARD_ARG%%:*}"
        if [[ "$KEYBOARD_ARG" == *:* ]]; then printf 'kb_variant=%s\n' "${KEYBOARD_ARG#*:}"; fi
    } > "$settings.tmp"
    chmod 644 "$settings.tmp"
    mv "$settings.tmp" "$settings"
    if [ "$KEYBOARD_ARG" = tr ]; then printf 'KEYMAP=trq\n' > "$MNT/etc/vconsole.conf"; fi
fi
if [ -f /etc/pacman.d/finnos-mirrorlist ]; then
    install -Dm644 /etc/pacman.d/finnos-mirrorlist "$MNT/etc/pacman.d/finnos-mirrorlist"
fi
mkdir -p "$MNT/root"
if [ -n "$SRC" ]; then
    cp "$SRC/vm/finn-chroot.sh" "$MNT/root/finn-chroot.sh"
    mkdir -p "$MNT/root/finnos-src"
    tar -C "$SRC" -cf - --exclude='.git' --exclude='./rust/target' --exclude='./rust/*/target' --exclude='*.o' --exclude='*.a' . |
        tar -C "$MNT/root/finnos-src" -xf -
    echo "payload taken from local tree ($SRC)"
elif [ -f "$MNT/opt/finnos/vm/finn-chroot.sh" ]; then
    cp "$MNT/opt/finnos/vm/finn-chroot.sh" "$MNT/root/finn-chroot.sh"
    echo "payload taken from offline image (/opt/finnos)"
elif [ "$OFFLINE_ONLY" = 0 ] && [ -n "$HOST" ]; then
    curl -sLo "$MNT/root/finn-chroot.sh" "$HOST/vm/finn-chroot.sh"
    [ -s "$MNT/root/finn-chroot.sh" ] || die "the chroot script could not be fetched from $HOST"
else
    die "finn-chroot.sh not found in local payload or offline image"
fi
chmod +x "$MNT/root/finn-chroot.sh"

export ROOTUUID
export FINN_DISK="$DISK"
export FINN_FIRMWARE="$FIRMWARE_ARG"
export FINN_INSTALL_MODE="$INSTALL_MODE"
export FINN_ESP_MOUNT="$ESP_MOUNT_REL"
export FINN_OFFLINE="$([ -n "$OFFLINE_IMAGE_KIND" ] || [ "$OFFLINE_ONLY" = 1 ] && echo 1 || echo 0)"
export FINN_REINSTALL="$([ "$INSTALL_MODE" = "reinstall" ] && echo 1 || echo 0)"
export FINN_PASSWORD="${FINN_PASSWORD:-}"
export FINN_MANAGED=0
if [ -n "$PROFILE" ]; then
    export FINN_MANAGED=1
fi
export FINN_HOSTNAME="$HOSTNAME_ARG"
export FINN_TIMEZONE="${TIMEZONE_ARG:-UTC}"
export FINN_AB_SLOTS="$AB_SLOTS"
export FINN_SERIAL="$SERIAL"
export FINN_SECURE_ROOT_UUID="$SECURE_ROOT_UUID"
if [ -n "$SECURE_ROOT_UUID" ]; then
    [ "$ROOTUUID" = "$SECURE_ROOT_UUID" ] && [ "$ESP" = "${PART}1" ] && [ "$ESP_MOUNT_REL" = /boot ] ||
        die "unexpected Secure Boot target layout"
    secure_stage "$LIVE_BOOTMNT" "$MNT/boot"
fi

arch-chroot "$MNT" /root/finn-chroot.sh ||
    die "the machine could not be configured; see the chroot log above"
if [ -n "$PROFILE" ]; then
    step "MANAGED SETUP"
    mkdir -p "$MNT/usr/local/libexec"
    install -m755 "$PROVISION" "$MNT/usr/local/libexec/finn-provision"
    arch-chroot "$MNT" /usr/bin/python3 -I /usr/local/libexec/finn-provision apply < "$PROFILE_DIR/input" ||
        die "managed setup failed"
    [ -s "$MNT/var/lib/finn/oobe_complete" ] && [ ! -e "$MNT/etc/sudoers.d/finn-oobe" ] ||
        die "managed setup did not finish"
    rm -f "$PROFILE_DIR/input"
fi
post

# ── Step 8: Verify Installed System Integrity on Disk ────────────────────────
step "[8/8] VERIFY"
[ -x "$MNT/usr/local/bin/finn-comp" ] ||
    die "the compositor was not installed: /usr/local/bin/finn-comp is missing or not executable"
[ -x "$MNT/usr/local/bin/finn-session" ] ||
    die "the session broker was not installed: /usr/local/bin/finn-session is missing or not executable"
[ -x "$MNT/usr/local/bin/finn-shell" ] ||
    die "the shell was not installed: /usr/local/bin/finn-shell is missing or not executable"
[ -e "$MNT/etc/systemd/system/graphical.target.wants/finn-comp.service" ] ||
    die "finn-comp is installed but not enabled"
[ -e "$MNT/etc/systemd/system/graphical.target.wants/finn-session.service" ] ||
    die "finn-session is installed but not enabled"
[ -e "$MNT/etc/systemd/system/graphical.target.wants/finn-shell.service" ] ||
    die "finn-shell is installed but not enabled"

installed_pkg() {
    compgen -G "$MNT/var/lib/pacman/local/$1-[0-9]*" >/dev/null
}
if [ "${FINN_SKIP_PKG_VERIFY:-0}" != 1 ]; then
    for pkg in linux-firmware mesa libglvnd pipewire pipewire-pulse wireplumber \
               bluez bluez-utils jq zstd; do
        installed_pkg "$pkg" || die "$pkg is not installed on $DISK"
    done
    if [ "$ARCH_NOW" = 'x86_64' ]; then
        if [ -f "$MNT/usr/share/finn/t2/linux-t2.preset" ]; then
            installed_pkg linux-t2 || die "the linux-t2 kernel is not installed on $DISK"
        else
            installed_pkg linux || die "the linux kernel is not installed on $DISK"
        fi
        for pkg in intel-ucode amd-ucode linux-firmware-broadcom b43-fwcutter \
                   vulkan-intel lib32-mesa lib32-vulkan-icd-loader lib32-vulkan-intel \
                   wine winetricks wine-mono wine-gecko open-vm-tools \
                   virtualbox-guest-utils-nox qemu-guest-agent; do
            installed_pkg "$pkg" || die "$pkg is not installed on $DISK"
        done
        HARDWARE="x86_64: firmware, microcode, mesa, vulkan, wine, audio, bluetooth"
    else
        installed_pkg linux-aarch64 || die "the linux-aarch64 kernel is not installed on $DISK"
        HARDWARE="aarch64: firmware, mesa, audio, bluetooth"
    fi
    echo "HARDWARE=$HARDWARE"
    post_line "HARDWARE=$HARDWARE"
fi

bootentry=""
if [ -n "$SECURE_ROOT_UUID" ]; then
    secure_verify /run/finn-secure/manifest "$MNT/boot"
    efibootmgr --create --disk "$DISK" --part 1 --label FinnOS --loader '\EFI\BOOT\BOOTX64.EFI' ||
        die "firmware refused to register FinnOS. The signed removable boot path is on the ESP."
    bootentry=shim-uki
elif [ -f "$MNT/boot/grub/grub.cfg" ] &&
   { grep -q "root=UUID=$ROOTUUID" "$MNT/boot/grub/grub.cfg" || grep -q "root=PARTLABEL=FINNOS_A" "$MNT/boot/grub/grub.cfg"; }; then
    bootentry=grub
elif compgen -G "$MNT/boot/loader/entries/*.conf" >/dev/null &&
     { grep -q "root=UUID=$ROOTUUID" "$MNT"/boot/loader/entries/*.conf || grep -q "root=PARTLABEL=FINNOS_A" "$MNT"/boot/loader/entries/*.conf; }; then
    bootentry=systemd-boot
fi
[ -n "$bootentry" ] || die "no boot entry on $DISK names root=UUID=$ROOTUUID or root=PARTLABEL=FINNOS_A"

if [ -z "$SECURE_ROOT_UUID" ]; then verify_efi_loader; fi

sync
release_target_mounts || die "could not release all installation mounts"
cleanup_temp_mounts

report_completion FINN_INSTALL_COMPLETE
echo "  disk       $DISK"
echo "  root UUID  $ROOTUUID"
echo "  boot       $bootentry"
echo "  firmware   $FIRMWARE_ARG"
echo "  console    Ctrl+Alt+F2 if the compositor does not come up"
post_line "FINN_INSTALL_COMPLETE disk=$DISK root=$ROOTUUID boot=$bootentry"
