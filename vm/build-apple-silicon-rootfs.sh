#!/bin/bash
# SPDX-License-Identifier: MIT
# build-apple-silicon-rootfs.sh — Build a bootable Apple Silicon (aarch64,
# 16 KiB page) FinnOS rootfs image and matching m1n1 boot bundle.
#
# Artifacts produced in --out-dir (default: ./out/apple-silicon):
#   finnos-apple-silicon-<board>-rootfs.img.zst
#   m1n1-bundle-<board>.tar.zst
#   SHA256SUMS
#
# Usage:
#   vm/build-apple-silicon-rootfs.sh [options]
#
# Options:
#   --board BOARD          Canonical Mac tag (default j713) or generic
#   --platform-dir DIR     Matched local platform packages from build-apple-silicon-platform.sh
#   --kernel-track TRACK   Kernel track: aurora-edge, aurora-stable, asahi-stable (default: auto)
#   --size-mb MB           Raw ext4 image size in MiB (default: 14336; expanded on first boot by finn-growfs)
#   --out-dir DIR          Output directory (default: ./out/apple-silicon)
#   --dry-run              Validate arguments and print ordered build plan without root/Linux tools
#   --check                Check host build prerequisites and exit
#   --json                 Emit machine-readable JSON (with --dry-run or --check)
#   -h, --help             Show this help
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

BOARD="j713"
KERNEL_TRACK=""
PLATFORM_DIR=""
SIZE_MB="14336"
OUT_DIR="./out/apple-silicon"
DRY_RUN=0
CHECK_ONLY=0
JSON_OUT=0

die()  { printf 'build-apple-silicon-rootfs: error: %s\n' "$*" >&2; exit 1; }
note() { printf '==> %s\n' "$*"; }

usage() {
    cat <<'EOF'
Usage: vm/build-apple-silicon-rootfs.sh [options]

Build a bootable Apple Silicon (aarch64, 16 KiB page) FinnOS rootfs image and
matching m1n1 boot bundle.

Options:
  --board BOARD          Target board (default: j713)
                         Supported: canonical Mac board tags (e.g. j704, j804) or generic
  --platform-dir DIR     Use trusted local Aura, U-Boot and Aurora packages (recommended on M5/M6)
  --kernel-track TRACK   Kernel track (default: auto from board)
                         Supported: aurora-edge, aurora-stable, asahi-stable
  --size-mb MB           Raw ext4 image size in MiB (default: 14336)
                         Auto-expanded to full partition on first boot by finn-growfs.service
  --out-dir DIR          Output directory (default: ./out/apple-silicon)
  --dry-run              Validate arguments and print ordered build stages/artifacts (no root needed)
  --check                Verify host prerequisites and exit
  --json                 Machine-readable JSON output (with --dry-run or --check)
  -h, --help             Show this help
EOF
}

while [ "$#" -gt 0 ]; do
    case "$1" in
        --board)
            [ "$#" -ge 2 ] || die "--board requires a value"
            BOARD="$2"
            shift 2
            ;;
        --board=*)
            BOARD="${1#*=}"
            shift
            ;;
        --platform-dir)
            [ "$#" -ge 2 ] && [ -n "$2" ] || die "--platform-dir requires a directory"
            PLATFORM_DIR="$2"
            shift 2
            ;;
        --kernel-track)
            [ "$#" -ge 2 ] || die "--kernel-track requires a value"
            KERNEL_TRACK="$2"
            shift 2
            ;;
        --kernel-track=*)
            KERNEL_TRACK="${1#*=}"
            shift
            ;;
        --size-mb)
            [ "$#" -ge 2 ] || die "--size-mb requires a value"
            SIZE_MB="$2"
            shift 2
            ;;
        --size-mb=*)
            SIZE_MB="${1#*=}"
            shift
            ;;
        --out-dir)
            [ "$#" -ge 2 ] || die "--out-dir requires a value"
            OUT_DIR="$2"
            shift 2
            ;;
        --out-dir=*)
            OUT_DIR="${1#*=}"
            shift
            ;;
        --dry-run)
            DRY_RUN=1
            shift
            ;;
        --check)
            CHECK_ONLY=1
            shift
            ;;
        --json)
            JSON_OUT=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            die "unknown option: $1 (use --help)"
            ;;
    esac
done

# Normalize board to lowercase.
BOARD="$(printf '%s' "$BOARD" | tr '[:upper:]' '[:lower:]')"

# Resolve board metadata and default kernel track.
SOC=""
MARKETING_NAME=""
BOARD_DTB=""
DEFAULT_TRACK=""
SUPPORT_TIER=""

case "$BOARD" in
    generic)
        SOC="multi"
        MARKETING_NAME="Apple Silicon (Generic Multi-Board)"
        BOARD_DTB="*.dtb"
        DEFAULT_TRACK="aurora-edge"
        SUPPORT_TIER="experimental"
        ;;
    *)
        # Keep the image target identical to runtime detection. Only accept
        # canonical tags here because they also form artifact filenames.
        [[ "$BOARD" =~ ^[jk][0-9]{3}[a-z]{0,2}$ ]] || die "unsupported board '$BOARD'"
        profile="$("$REPO_ROOT/tools/finn-apple-silicon-setup" detect --board "$BOARD" --json)"
        metadata="$(python3 -c '
import json, sys
p = json.load(sys.stdin)
if p["board_id"] != sys.argv[1] or not p["dtb_name"]:
    sys.exit("unsupported board " + sys.argv[1])
print("|".join(p[k] for k in ("soc", "marketing_name", "dtb_name", "kernel_track", "support_tier")))
' "$BOARD" <<< "$profile")" || die "unsupported board '$BOARD'"
        IFS='|' read -r SOC MARKETING_NAME BOARD_DTB DEFAULT_TRACK SUPPORT_TIER <<< "$metadata"
        ;;
esac

if [ -z "$KERNEL_TRACK" ]; then
    KERNEL_TRACK="$DEFAULT_TRACK"
fi

case "$KERNEL_TRACK" in
    aurora-edge|aurora-stable)
        KERNEL_PKG="linux-aurora"
        KERNEL_REPO="aurora"
        ;;
    asahi-stable)
        case "$SOC" in
            t8132|t6040|t6041|t8140|t8142|t6050|t8152|multi) die "this target requires the Aurora kernel and Aura stage 1" ;;
        esac
        KERNEL_PKG="linux-asahi"
        KERNEL_REPO="asahi"
        ;;
    *)
        die "unsupported kernel track '$KERNEL_TRACK' (supported: aurora-edge, aurora-stable, asahi-stable)"
        ;;
esac

if [ -n "$PLATFORM_DIR" ] && [ "$KERNEL_PKG" != linux-aurora ]; then
    die "the local platform requires --kernel-track aurora-edge or aurora-stable"
fi

case "$SIZE_MB" in
    ''|*[!0-9]*)
        die "--size-mb must be a positive integer (got '$SIZE_MB')"
        ;;
esac
if [ "$SIZE_MB" -lt 2048 ]; then
    die "--size-mb must be at least 2048 MiB (got '$SIZE_MB')"
fi

FINN_VERSION="unknown"
if [ -r "$REPO_ROOT/VERSION" ]; then
    FINN_VERSION="$(tr -d '[:space:]' < "$REPO_ROOT/VERSION")"
fi

ROOTFS_RAW_NAME="finnos-apple-silicon-${BOARD}-rootfs.img"
ROOTFS_ARTIFACT="finnos-apple-silicon-${BOARD}-rootfs.img.zst"
BUNDLE_DIR_NAME="m1n1-bundle-${BOARD}"
BUNDLE_ARTIFACT="m1n1-bundle-${BOARD}.tar.zst"
CHECKSUM_ARTIFACT="SHA256SUMS"

AUDIT_TOOL="$REPO_ROOT/tools/finn-16k-audit"
SETUP_TOOL="$REPO_ROOT/tools/finn-apple-silicon-setup"
PKG_LIST="$REPO_ROOT/base/packages.apple-silicon"
PACMAN_DROPIN="$REPO_ROOT/base/apple-silicon/finn-apple-silicon.pacman.conf"

# ---------------------------------------------------------------------------
# --check: inspect host prerequisites without modifying anything
# ---------------------------------------------------------------------------
run_check() {
    local host_os host_arch arch_ok=0
    host_os="$(uname -s)"
    host_arch="$(uname -m)"

    if [ "$host_arch" = "aarch64" ] || [ "$host_arch" = "arm64" ]; then
        arch_ok=1
    elif command -v qemu-aarch64-static >/dev/null 2>&1; then
        arch_ok=1
    fi

    local has_mkfs_ext4=0 has_zstd=0 has_pacman=0 has_pacstrap=0 has_python3=0
    local has_audit=0 has_setup=0 has_pkglist=0 has_pacman_dropin=0
    command -v mkfs.ext4 >/dev/null 2>&1 && has_mkfs_ext4=1
    command -v zstd >/dev/null 2>&1 && has_zstd=1
    command -v pacman >/dev/null 2>&1 && has_pacman=1
    command -v pacstrap >/dev/null 2>&1 && has_pacstrap=1
    command -v python3 >/dev/null 2>&1 && has_python3=1
    [ -x "$AUDIT_TOOL" ] && has_audit=1
    [ -x "$SETUP_TOOL" ] && has_setup=1
    [ -f "$PKG_LIST" ] && has_pkglist=1
    [ -f "$PACMAN_DROPIN" ] && has_pacman_dropin=1

    local pkg_mgr_ok=0
    if [ "$has_pacstrap" -eq 1 ] || [ "$has_pacman" -eq 1 ]; then
        pkg_mgr_ok=1
    fi

    local all_ok=1
    [ "$host_os" = "Linux" ] || all_ok=0
    [ "$arch_ok" -eq 1 ] || all_ok=0
    [ "$has_mkfs_ext4" -eq 1 ] || all_ok=0
    [ "$has_zstd" -eq 1 ] || all_ok=0
    [ "$pkg_mgr_ok" -eq 1 ] || all_ok=0
    [ "$has_python3" -eq 1 ] || all_ok=0
    [ "$has_audit" -eq 1 ] || all_ok=0
    [ "$has_setup" -eq 1 ] || all_ok=0
    [ "$has_pkglist" -eq 1 ] || all_ok=0
    [ "$has_pacman_dropin" -eq 1 ] || all_ok=0

    if [ "$JSON_OUT" -eq 1 ]; then
        python3 - "$host_os" "$host_arch" "$arch_ok" "$has_mkfs_ext4" "$has_zstd" \
                  "$has_pacstrap" "$has_pacman" "$has_python3" "$has_audit" \
                  "$has_setup" "$has_pkglist" "$has_pacman_dropin" "$all_ok" <<'PY'
import json, sys
(host_os, host_arch, arch_ok, mkfs_ext4, zstd, pacstrap, pacman, python3_ok,
 audit, setup, pkglist, dropin, all_ok) = sys.argv[1:]
print(json.dumps({
    "host_os": host_os,
    "host_arch": host_arch,
    "checks": {
        "linux_host": host_os == "Linux",
        "aarch64_or_qemu": arch_ok == "1",
        "mkfs.ext4": mkfs_ext4 == "1",
        "zstd": zstd == "1",
        "pacstrap": pacstrap == "1",
        "pacman": pacman == "1",
        "python3": python3_ok == "1",
        "tools/finn-16k-audit": audit == "1",
        "tools/finn-apple-silicon-setup": setup == "1",
        "base/packages.apple-silicon": pkglist == "1",
        "base/apple-silicon/finn-apple-silicon.pacman.conf": dropin == "1",
    },
    "ready": all_ok == "1",
}, indent=2))
PY
    else
        printf 'Apple Silicon rootfs builder prerequisites (%s / %s):\n' "$host_os" "$host_arch"
        printf '  [%-4s] Linux host\n' "$([ "$host_os" = "Linux" ] && echo ok || echo miss)"
        printf '  [%-4s] aarch64 host or qemu-aarch64-static\n' "$([ "$arch_ok" -eq 1 ] && echo ok || echo miss)"
        printf '  [%-4s] mkfs.ext4\n' "$([ "$has_mkfs_ext4" -eq 1 ] && echo ok || echo miss)"
        printf '  [%-4s] zstd\n' "$([ "$has_zstd" -eq 1 ] && echo ok || echo miss)"
        printf '  [%-4s] pacstrap / pacman (pacstrap=%d, pacman=%d)\n' \
            "$([ "$pkg_mgr_ok" -eq 1 ] && echo ok || echo miss)" "$has_pacstrap" "$has_pacman"
        printf '  [%-4s] python3\n' "$([ "$has_python3" -eq 1 ] && echo ok || echo miss)"
        printf '  [%-4s] tools/finn-16k-audit\n' "$([ "$has_audit" -eq 1 ] && echo ok || echo miss)"
        printf '  [%-4s] tools/finn-apple-silicon-setup\n' "$([ "$has_setup" -eq 1 ] && echo ok || echo miss)"
        printf '  [%-4s] base/packages.apple-silicon\n' "$([ "$has_pkglist" -eq 1 ] && echo ok || echo miss)"
        printf '  [%-4s] base/apple-silicon/finn-apple-silicon.pacman.conf\n' "$([ "$has_pacman_dropin" -eq 1 ] && echo ok || echo miss)"
    fi

    [ "$all_ok" -eq 1 ]
}

if [ "$CHECK_ONLY" -eq 1 ]; then
    run_check
    exit $?
fi

# ---------------------------------------------------------------------------
# --dry-run: validate inputs and print exact ordered build plan (no root/Linux)
# ---------------------------------------------------------------------------
if [ "$DRY_RUN" -eq 1 ]; then
    if [ "$JSON_OUT" -eq 1 ]; then
        python3 - "$BOARD" "$SOC" "$MARKETING_NAME" "$BOARD_DTB" "$SUPPORT_TIER" \
                  "$KERNEL_TRACK" "$KERNEL_PKG" "$KERNEL_REPO" "$SIZE_MB" \
                  "$OUT_DIR" "$FINN_VERSION" "$ROOTFS_ARTIFACT" "$BUNDLE_ARTIFACT" \
                  "$CHECKSUM_ARTIFACT" "$PLATFORM_DIR" <<'PY'
import json, os, sys
(board, soc, name, dtb, tier, track, kpkg, krepo, size_mb,
 out_dir, version, rootfs_art, bundle_art, checksum_art, platform) = sys.argv[1:]
plan = {
    "dry_run": True,
    "platform_dir": platform or None,
    "finnos_version": version,
    "arch": "aarch64",
    "page_size_kb": 16,
    "board": board,
    "soc": soc,
    "marketing_name": name,
    "dtb": dtb,
    "support_tier": tier,
    "kernel_track": track,
    "kernel_package": kpkg,
    "kernel_repo": krepo,
    "size_mb": int(size_mb),
    "fs_label": "FINNOS_ROOT",
    "out_dir": out_dir,
    "artifacts": {
        "rootfs": os.path.join(out_dir, rootfs_art),
        "m1n1_bundle": os.path.join(out_dir, bundle_art),
        "checksums": os.path.join(out_dir, checksum_art),
    },
    "bundle_contents": [
        "m1n1.bin",
        "u-boot-nodtb.bin.gz",
        dtb,
        "finn-bootaa64.efi",
        f"vmlinuz-{kpkg}",
        f"initramfs-{kpkg}.img",
        *(["m1n1-stage1.bin"] if kpkg == "linux-asahi" else []),
        *(["aura-standard.macho"] if kpkg == "linux-aurora" and
          (soc == "multi" or soc not in ("t8132", "t6040", "t6041", "t8140", "t8142", "t6050", "t8152")) else []),
        *(["aura-boot.macho"] if soc in ("t8132", "t6040", "t6041", "t8140", "t8142", "t6050", "t8152", "multi") else []),
        "manifest.json",
    ],
    "stages": [
        {
            "step": 1,
            "id": "create-ext4-image",
            "description": f"Create sparse {size_mb} MiB ext4 image (label FINNOS_ROOT) and mount it",
        },
        {
            "step": 2,
            "id": "provision-base",
            "description": f"Provision Apple Silicon base system from base/packages.apple-silicon ({kpkg} via [{krepo}]) and run base/setup.sh apple-silicon",
        },
        {
            "step": 3,
            "id": "build-install-finnos",
            "description": "Build and install FinnOS and finn-bootaa64.efi (make && make -B -C src/boot finn-bootaa64.efi && make install DESTDIR=$MNT)",
        },
        {
            "step": 4,
            "id": "apply-board-config",
            "description": (
                f"Apply board-specific Apple Silicon profile (tools/finn-apple-silicon-setup apply --board {board} --root $MNT)"
                if board != "generic"
                else "Configure generic multi-board Apple Silicon profile (runtime quirks applied on first boot)"
            ),
        },
        {
            "step": 5,
            "id": "audit-16k-pages",
            "description": "Verify 16 KiB ELF PT_LOAD alignment on compiled FinnOS binaries (tools/finn-16k-audit --strict --no-source-scan)",
        },
        {
            "step": 6,
            "id": "package-m1n1-bundle",
            "description": f"Package the boot stages, {dtb}, EFI loader, kernel, initramfs and manifest into {bundle_art}",
        },
        {
            "step": 7,
            "id": "compress-and-checksum",
            "description": f"Unmount ext4 rootfs cleanly, compress with zstd -T0 -15 --long=27 to {rootfs_art}, and write {checksum_art}",
        },
    ],
}
print(json.dumps(plan, indent=2))
PY
    else
        cat <<EOF
FinnOS Apple Silicon Rootfs & m1n1 Bundle Build Plan (dry-run)
  Version:       $FINN_VERSION
  Architecture:  aarch64 (16 KiB pages)
  Board:         $BOARD ($MARKETING_NAME, SoC: $SOC, tier: $SUPPORT_TIER)
  DTB:           $BOARD_DTB
  Kernel track:  $KERNEL_TRACK ($KERNEL_PKG via [$KERNEL_REPO])
  Platform:      ${PLATFORM_DIR:-repository packages}
  Image size:    ${SIZE_MB} MiB sparse ext4 (label: FINNOS_ROOT; auto-expanded by finn-growfs.service)
  Output dir:    $OUT_DIR

Artifacts:
  - $OUT_DIR/$ROOTFS_ARTIFACT
  - $OUT_DIR/$BUNDLE_ARTIFACT
      (boot stages, $BOARD_DTB, finn-bootaa64.efi, kernel, initramfs, manifest.json)
  - $OUT_DIR/$CHECKSUM_ARTIFACT

Ordered build stages:
  1. Create sparse ${SIZE_MB} MiB ext4 image (FINNOS_ROOT) and mount it.
  2. Provision Apple Silicon base system from base/packages.apple-silicon ($KERNEL_PKG via [$KERNEL_REPO]) and run base/setup.sh apple-silicon.
  3. Build and install FinnOS (make && make -B -C src/boot finn-bootaa64.efi && make install DESTDIR="\$MNT").
  4. Apply board-specific Apple Silicon config (tools/finn-apple-silicon-setup apply --board $BOARD --root "\$MNT").
  5. Audit 16 KiB ELF PT_LOAD alignment (tools/finn-16k-audit --strict --no-source-scan "\$MNT/usr/local/bin" "\$MNT/usr/local/lib").
  6. Package m1n1 boot bundle ($BUNDLE_ARTIFACT) with boot stages, $BOARD_DTB, finn-bootaa64.efi, kernel, initramfs, and manifest.json.
  7. Unmount cleanly, compress rootfs with zstd -T0 -15 --long=27, and write $CHECKSUM_ARTIFACT.
EOF
    fi
    exit 0
fi

# ---------------------------------------------------------------------------
# Real build: enforce Linux + root + prerequisites
# ---------------------------------------------------------------------------
[ "$(uname -s)" = "Linux" ] || die "real rootfs builds require Linux (detected $(uname -s)); use --dry-run on macOS"
[ "$(id -u)" -eq 0 ] || die "real rootfs builds must run as root (for mount, pacstrap, and chroot)"

HOST_ARCH="$(uname -m)"
if [ "$HOST_ARCH" != "aarch64" ] && [ "$HOST_ARCH" != "arm64" ]; then
    command -v qemu-aarch64-static >/dev/null 2>&1 || \
        die "non-aarch64 host ($HOST_ARCH) requires qemu-aarch64-static"
fi

for cmd in truncate mkfs.ext4 mount umount zstd tar sha256sum python3 pacstrap make curl; do
    command -v "$cmd" >/dev/null 2>&1 || die "missing required tool: $cmd"
done
[ -x "$AUDIT_TOOL" ] || die "missing executable: $AUDIT_TOOL"
[ -x "$SETUP_TOOL" ] || die "missing executable: $SETUP_TOOL"
[ -f "$PKG_LIST" ] || die "missing package list: $PKG_LIST"
[ -f "$PACMAN_DROPIN" ] || die "missing pacman repo drop-in: $PACMAN_DROPIN"

mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"

# /tmp is commonly a small tmpfs on the ARM64 build host.
WORK_DIR="$(mktemp -d "$OUT_DIR/.finnos-build.XXXXXXXX")"
MNT="$WORK_DIR/mnt"
RAW_IMG="$WORK_DIR/$ROOTFS_RAW_NAME"
PACMAN_CONF="$WORK_DIR/pacman-apple-silicon.conf"
BUNDLE_STAGE="$WORK_DIR/$BUNDLE_DIR_NAME"
MOUNTED=0

cleanup() {
    set +e
    if [ "$MOUNTED" -eq 1 ]; then
        for sub in dev/pts dev proc sys run; do
            if mountpoint -q "$MNT/$sub" 2>/dev/null; then
                umount -lf "$MNT/$sub" 2>/dev/null || true
            fi
        done
        if mountpoint -q "$MNT" 2>/dev/null; then
            sync
            umount "$MNT" 2>/dev/null || umount -lf "$MNT" 2>/dev/null || true
        fi
        MOUNTED=0
    fi
    rm -rf "$WORK_DIR"
}
trap cleanup EXIT

# ---------------------------------------------------------------------------
# Validate the exact three pinned packages before creating the image. This
# detects stale or mixed builds. The builder must trust the local package source.
if [ -n "$PLATFORM_DIR" ]; then
    PLATFORM_DIR="$(cd "$PLATFORM_DIR" && pwd)"
    mkdir "$WORK_DIR/platform"
    for pkg in aura linux-aurora uboot-aurora; do
        recipe="$REPO_ROOT/base/apple-silicon/platform/$pkg/PKGBUILD"
        version="$(sed -n 's/^pkgver=//p' "$recipe")-$(sed -n 's/^pkgrel=//p' "$recipe")"
        filename="$pkg-$version-aarch64.pkg.tar.zst"
        install -m644 "$PLATFORM_DIR/$filename" "$WORK_DIR/platform/$filename"
        [ "$(pacman -Qp "$WORK_DIR/platform/$filename")" = "$pkg $version" ] ||
            die "package identity mismatch for $pkg"
    done
    (export LC_ALL=C; cd "$WORK_DIR/platform" && sha256sum *.pkg.tar.zst | cmp - "$PLATFORM_DIR/SHA256SUMS") ||
        die "local platform checksums differ"
fi

# Stage 1: Create sparse ext4 image and mount
# ---------------------------------------------------------------------------
note "[1/7] Creating ${SIZE_MB} MiB sparse ext4 image (FINNOS_ROOT)"
mkdir -p "$MNT"
truncate -s "${SIZE_MB}M" "$RAW_IMG"
mkfs.ext4 -F -L FINNOS_ROOT "$RAW_IMG"
mount -o loop "$RAW_IMG" "$MNT"
MOUNTED=1

# ---------------------------------------------------------------------------
# Stage 2: Provision base Apple Silicon system
# ---------------------------------------------------------------------------
note "[2/7] Provisioning Apple Silicon base system ($KERNEL_PKG via [$KERNEL_REPO])"

# Build merged pacman.conf placing the selected Apple Silicon repo ahead of [core]/[extra].
{
    printf '[options]\n'
    printf 'Architecture = aarch64\n'
    printf 'ParallelDownloads = 5\n'
    printf 'SigLevel = Required DatabaseOptional\nLocalFileSigLevel = Optional\n\n'
    if [ "$KERNEL_REPO" = "asahi" ]; then
        cat <<'EOF'
[asahi-alarm]
SigLevel = Required DatabaseOptional
Server = https://github.com/asahi-alarm/asahi-alarm/releases/download/$arch

EOF
    else
        cat <<'EOF'
[omarchy]
SigLevel = Required DatabaseOptional
Server = https://pkgs.omarchy.org/edge/$arch

EOF
    fi
    # Append base repos ([core], [extra], etc.) from host /etc/pacman.conf without [options].
    awk '
        /^\[options\]/ { skip=1; next }
        /^\[/ { skip=0 }
        !skip { print }
    ' /etc/pacman.conf
} > "$PACMAN_CONF"

# Parse base/packages.apple-silicon and map kernel/boot/GPU packages to selected track.
if [ "$KERNEL_REPO" = "asahi" ]; then
    mapfile -t PKGS < <(
        sed -e 's/#.*//' -e 's/[[:space:]]//g' "$PKG_LIST" \
        | grep -v '^$' \
        | sed -e "s/^linux-aurora\$/$KERNEL_PKG/" \
              -e 's/^omarchy-keyring$/asahi-alarm-keyring/' \
              -e 's/^aura$/m1n1/' \
              -e 's/^libfprint-git$/libfprint/' \
              -e 's/^uboot-aurora$/uboot-asahi/' \
              -e 's/^aurora-scripts$/asahi-scripts/' \
              -e 's/^aurora-fwextract$/asahi-fwextract/' \
              -e 's/^aurora-audio$/asahi-audio/' \
              -e 's/^alsa-ucm-conf-aurora$/alsa-ucm-conf-asahi/' \
              -e 's/^mesa-aurora$/mesa/' \
              -e '/^vulkan-aurora$/d'
    )
else
    mapfile -t PKGS < <(
        sed -e 's/#.*//' -e 's/[[:space:]]//g' "$PKG_LIST" \
        | grep -v '^$' \
        | sed -e "s/^linux-aurora\$/$KERNEL_PKG/"
    )
fi
[ "${#PKGS[@]}" -gt 0 ] || die "package list $PKG_LIST produced zero packages"

if [[ "$BOARD" == j713 && "$KERNEL_REPO" == aurora ]]; then
    PKGS+=(alsa-utils lilv rust)
fi

# This is an offline filesystem. Only an installed system has an ESP.
# Stage 6 constructs the matched boot payload in a separate directory.
mkdir -p "$MNT/etc/default"
printf 'M1N1_UPDATE_DISABLED=1\n' > "$MNT/etc/default/update-m1n1"
printf 'ASAHIFW=/run/finn-offline/firmware\nVENDORFW=/run/finn-offline/vendorfw\n' > "$MNT/etc/default/asahi-fwupdate"
# Verify base packages with the ARM distribution's public trust roots.
# A clean pacstrap keyring has no ARM keys when the target has only base.
build_keyring="$MNT/etc/pacman.d/gnupg"
pacman-key --gpgdir "$build_keyring" --init
pacman-key --gpgdir "$build_keyring" --populate archlinuxarm
"$REPO_ROOT/base/apple-silicon/bootstrap-keyring.sh" "$KERNEL_REPO" "$build_keyring"
gpgconf --homedir "$build_keyring" --kill all
pacstrap -K -c -C "$PACMAN_CONF" "$MNT" --gpgdir "$build_keyring" "${PKGS[@]}"
rm -rf "$MNT/var/cache/pacman/pkg/"*

# Install Apple Silicon pacman drop-in and active pacman.conf inside target rootfs.
if [ "$KERNEL_REPO" = asahi ]; then
    sed -n '/^\[asahi-alarm\]/,/^$/p' "$PACMAN_CONF" > "$MNT/etc/pacman.d/finn-apple-silicon.conf"
else
    install -Dm644 "$PACMAN_DROPIN" "$MNT/etc/pacman.d/finn-apple-silicon.conf"
fi
install -Dm644 "$PACMAN_CONF" "$MNT/etc/pacman.conf"

# Copy FinnOS repository into /opt/finnos inside the target rootfs and run base/setup.sh apple-silicon.
mkdir -p "$MNT/opt/finnos"
for d in src assets ui apps sdk docs base vm tools repo ota scripts; do
    if [ -e "$REPO_ROOT/$d" ]; then
        cp -a "$REPO_ROOT/$d" "$MNT/opt/finnos/"
    fi
done
for f in Makefile CMakeLists.txt VERSION README.md NAMING.md; do
    if [ -f "$REPO_ROOT/$f" ]; then
        cp -a "$REPO_ROOT/$f" "$MNT/opt/finnos/$f"
    fi
done

mount --bind /dev "$MNT/dev"
mount --bind /dev/pts "$MNT/dev/pts"
mount -t proc proc "$MNT/proc"
mount -t sysfs sysfs "$MNT/sys"
if [ -r /etc/resolv.conf ]; then
    rm -f "$MNT/etc/resolv.conf"
    cp -L /etc/resolv.conf "$MNT/etc/resolv.conf"
fi

# Preserve the selected track when setup reads the package list again.
printf '%s\n' "${PKGS[@]}" > "$MNT/opt/finnos/base/packages.apple-silicon"
chroot "$MNT" /opt/finnos/base/setup.sh apple-silicon
if [[ "$BOARD" == j713 && "$KERNEL_REPO" == aurora ]]; then
    chroot "$MNT" /opt/finnos/base/apple-silicon/install-j713-audio.sh
fi
if [ -n "$PLATFORM_DIR" ]; then
    mkdir "$MNT/opt/finn-platform"
    cp "$WORK_DIR"/platform/*.pkg.tar.zst "$MNT/opt/finn-platform/"
    chroot "$MNT" bash -c 'pacman -U --noconfirm /opt/finn-platform/*.pkg.tar.zst'
    rm -rf "$MNT/opt/finn-platform"
    [ -s "$MNT/usr/lib/modules/7.3.0-finn-aurora-a4aa1bba/vmlinuz" ] ||
        die "failed to install the development kernel"
fi
# The running kernel lives on a separate ESP. Until FinnOS has an atomic
# ESP updater, an ordinary upgrade of /usr/lib/modules would leave that
# kernel without matching drivers. Upgrade the three boot packages together
# with the paired bundle on both the Asahi and Aurora tracks.
if [ "$KERNEL_REPO" = asahi ]; then
    boot_packages='linux-asahi m1n1 uboot-asahi'
else
    boot_packages='linux-aurora aura uboot-aurora'
fi
sed -i "/^\\[options\\]$/a IgnorePkg = $boot_packages" "$MNT/etc/pacman.conf"
# Pacman can leave a dirmngr with /dev/null open in this chroot when a
# package key is imported. Close the target's agents before unmounting /dev.
chroot "$MNT" gpgconf --homedir /etc/pacman.d/gnupg --kill all
rm -f "$MNT/etc/default/asahi-fwupdate" "$MNT/etc/default/update-m1n1"
if [ -n "$PLATFORM_DIR" ]; then
    # The package hook normally searches for a *-ARCH kernel. Match the
    # local release and the booted board instead of appending every DTB.
    cat > "$MNT/etc/default/update-m1n1" <<'M1N1'
# Use only the device tree for the running Apple Silicon machine.
board=$(tr '\000' '\n' < /proc/device-tree/compatible | head -n1)
board=${board#apple,}
case "$board" in
    [jk][0-9][0-9][0-9]*) ;;
    *) echo 'No matching Apple board. Refusing to replace the boot payload.' >&2; exit 1 ;;
esac
DTBS=$(find /usr/lib/modules/7.3.0-finn-aurora-a4aa1bba/dtbs/apple -name "t*-$board.dtb" -type f)
[ -f "$DTBS" ] || { echo 'No unique device tree for this boot payload.' >&2; exit 1; }
M1N1
fi
rm -rf "$MNT/var/cache/pacman/pkg/"* "$MNT/opt/finnos"

for sub in dev/pts dev proc sys; do
    if mountpoint -q "$MNT/$sub"; then
        umount "$MNT/$sub"
    fi
done

# ---------------------------------------------------------------------------
# Stage 3: Build & install FinnOS + UEFI bootloader
# ---------------------------------------------------------------------------
note "[3/7] Building and installing FinnOS + finn-bootaa64.efi"
(
    cd "$REPO_ROOT"
    make
    # A source tree synced from macOS can contain newer cross-build products.
    # Relink with the current builder's toolchain before copying to the image.
    make -B -C src/boot finn-bootaa64.efi
    make install DESTDIR="$MNT"
)

# ---------------------------------------------------------------------------
# Stage 4: Apply board-specific Apple Silicon configuration
# ---------------------------------------------------------------------------
note "[4/7] Applying Apple Silicon configuration (board: $BOARD)"
"$SETUP_TOOL" apply --board "$BOARD" --root "$MNT"

# Use the loader from the exact source release of the installed SEP module.
# It stays disabled. In particular, probing fprintd must never provision xART.
if [ "$KERNEL_PKG" = linux-aurora ] && [ -d "$MNT/usr/lib/modules/7.3.0-14-1-ARCH" ]; then
    sep_loader="$WORK_DIR/aurora-sep-load"
    curl -fsSL --retry 3 --max-time 60 \
        https://raw.githubusercontent.com/omacom/linux-aurora/508e6329d3ba2081c37199f9e4a782e54696ca96/tools/aurora-sep/load-driver \
        -o "$sep_loader"
    printf '%s  %s\n' 6a9d5b83863378036f4ad40cf4031f70ca4fdeb00e3f3c04256160b3e95231fe "$sep_loader" | sha256sum -c -
    install -Dm755 "$sep_loader" "$MNT/usr/local/libexec/finn-aurora-sep-load"
fi
if [ "$KERNEL_PKG" = linux-aurora ]; then
    printf 'blacklist apple_sep\n' > "$MNT/etc/modprobe.d/finn-apple-sep.conf"
    install -d "$MNT/usr/lib/systemd/system-preset"
    printf 'disable finn-apple-touch-id.service\n' > "$MNT/usr/lib/systemd/system-preset/50-finn-touch-id.preset"
fi
if [ ! -x "$MNT/usr/local/libexec/finn-aurora-sep-load" ]; then
    note "No matching opt-in SEP loader for this kernel. Touch ID requires a compatible runtime."
fi
# Include the Apple storage and input drivers even when building on a VM.
mount --bind /dev "$MNT/dev"
mount -t proc proc "$MNT/proc"
mount -t sysfs sysfs "$MNT/sys"
chroot "$MNT" mkinitcpio -P
umount "$MNT/sys" "$MNT/proc" "$MNT/dev"

# pacstrap -K creates a local signing key. Carry only the public keyring
# inputs into the image and initialize trust locally on the first boot.
install -Dm644 "$REPO_ROOT/base/finn-apple-keyring.service" "$MNT/etc/systemd/system/finn-apple-keyring.service"
install -Dm644 /dev/null "$MNT/var/lib/finn/initialize-keyring"
# Use the target's network configuration and keep the builder's resolver
# addresses and search domains out of the image.
ln -sfn ../run/NetworkManager/resolv.conf "$MNT/etc/resolv.conf"
# This image shares an internal drive with macOS. Only extend the mounted
# root filesystem up to its existing partition boundary. Never edit the GPT.
[ -x "$MNT/usr/lib/systemd/systemd-growfs" ] || die "missing filesystem growth helper"
install -d -m755 "$MNT/etc/systemd/system/finn-growfs.service.d"
cat > "$MNT/etc/systemd/system/finn-growfs.service.d/apple-silicon.conf" <<'GROWFS'
[Service]
ExecStart=
ExecStart=/usr/lib/systemd/systemd-growfs /
GROWFS

# Ensure first-boot rootfs auto-expansion, FinnOS UI stack, and Apple Silicon services are enabled
# (base/setup.sh ran before make install, so enable display/compositor units now that binaries exist).
mount --bind /dev "$MNT/dev"
mount -t proc proc "$MNT/proc"
mount -t sysfs sysfs "$MNT/sys"
chroot "$MNT" bash -c '
    systemctl enable finn-apple-keyring.service finn-growfs.service NetworkManager.service \
        seatd.service finn-login-auth.service finn-comp.service finn-greeter.service \
        finn-session.service finn-shell.service finn-wallpaper.service \
        finn-apple-silicon-quirks.service || exit 1
    if [ ! -x /usr/libexec/speakerguardd/speakerguardd-gate ]; then
        systemctl enable speakersafetyd.service 2>/dev/null || true
    fi
    for unit in bluetooth.service power-profiles-daemon.service; do
        systemctl enable "$unit" 2>/dev/null || true
    done
    systemctl disable getty@tty1.service 2>/dev/null || true
    systemctl mask getty@tty1.service 2>/dev/null || true
    systemctl set-default graphical.target 2>/dev/null || true
    ldconfig 2>/dev/null || true
'
umount "$MNT/sys" "$MNT/proc" "$MNT/dev"

# ---------------------------------------------------------------------------
# Stage 5: Audit 16 KiB ELF PT_LOAD alignment on compiled FinnOS binaries
# ---------------------------------------------------------------------------
note "[5/7] Auditing 16 KiB ELF PT_LOAD alignment"
AUDIT_PATHS=()
if [[ "$BOARD" == j713 && "$KERNEL_REPO" == aurora ]]; then
    AUDIT_PATHS+=("$MNT/usr/bin/speakerguardd" "$MNT/usr/bin/aurora-speaker-tuning"
                  "$MNT/usr/lib/lv2/sgv2.lv2/libsgv2_lv2.so")
fi
[ -d "$MNT/usr/local/bin" ] && AUDIT_PATHS+=("$MNT/usr/local/bin")
[ -d "$MNT/usr/local/lib" ] && AUDIT_PATHS+=("$MNT/usr/local/lib")
[ "${#AUDIT_PATHS[@]}" -gt 0 ] || die "no installed FinnOS binaries found under $MNT/usr/local/{bin,lib}"

"$AUDIT_TOOL" --strict --no-source-scan "${AUDIT_PATHS[@]}"

# ---------------------------------------------------------------------------
# Stage 6: Extract m1n1 boot bundle + manifest.json
# ---------------------------------------------------------------------------
note "[6/7] Packaging m1n1 boot bundle ($BUNDLE_ARTIFACT)"
mkdir -p "$BUNDLE_STAGE"
if [ "$KERNEL_PKG" = linux-aurora ]; then
    pacman --dbpath "$MNT/var/lib/pacman" -Q aura uboot-aurora linux-aurora aurora-scripts libfprint-git > "$WORK_DIR/versions"
else
    pacman --dbpath "$MNT/var/lib/pacman" -Q m1n1 uboot-asahi linux-asahi asahi-scripts > "$WORK_DIR/versions"
fi

find_boot_file() {
    local name="$1"
    shift
    local candidate
    for candidate in "$@"; do
        if [ -f "$candidate" ]; then
            printf '%s\n' "$candidate"
            return 0
        fi
    done
    return 1
}

M1N1_BIN="$(find_boot_file m1n1.bin \
    "$MNT/usr/lib/aurora-boot/m1n1.bin" \
    "$MNT/usr/lib/asahi-boot/m1n1.bin" \
    "$MNT/boot/m1n1.bin")" || die "m1n1.bin not found in rootfs ($MNT/usr/lib/{aurora,asahi}-boot)"

if [ "$BOARD" = "j700" ]; then
    UBOOT_BIN="$(find_boot_file u-boot-nodtb \
        "$MNT/usr/lib/asahi-boot-j700/u-boot-nodtb.bin.gz" \
        "$MNT/usr/lib/asahi-boot-j700/u-boot-nodtb.bin" \
        "$MNT/usr/lib/asahi-boot/u-boot-nodtb.bin.gz" \
        "$MNT/usr/lib/asahi-boot/u-boot-nodtb.bin" \
        "$MNT/boot/u-boot-nodtb.bin.gz")" || die "u-boot-nodtb.bin[.gz] not found in rootfs"
else
    UBOOT_BIN="$(find_boot_file u-boot-nodtb \
        "$MNT/usr/lib/aurora-boot/u-boot-nodtb.bin.gz" \
        "$MNT/usr/lib/aurora-boot/u-boot-nodtb.bin" \
        "$MNT/usr/lib/asahi-boot/u-boot-nodtb.bin.gz" \
        "$MNT/usr/lib/asahi-boot/u-boot-nodtb.bin" \
        "$MNT/boot/u-boot-nodtb.bin.gz" \
        "$MNT/boot/u-boot-nodtb.bin")" || die "u-boot-nodtb.bin[.gz] not found in rootfs"
fi

EFI_BIN="$(find_boot_file finn-bootaa64.efi \
    "$MNT/usr/share/finn/boot/finn-bootaa64.efi" \
    "$REPO_ROOT/src/boot/finn-bootaa64.efi")" || die "finn-bootaa64.efi not found (did 'make boot' succeed?)"

install -m644 "$M1N1_BIN" "$BUNDLE_STAGE/m1n1.bin"
if [ "$KERNEL_REPO" = asahi ]; then
    # The distribution m1n1 package contains the second stage only. The
    # official installer builds a smaller first stage with CHAINLOADING=1.
    asahi_archive="$WORK_DIR/asahi-installer.tar.gz"
    curl -fsSL --retry 3 --max-time 120 \
        https://cdn.asahilinux.org/installer/installer-v0.9.2.tar.gz -o "$asahi_archive"
    printf '%s  %s\n' 484d999e53b4aef27d17c4478e49567e96842f8a6cb35c073a0df5bf0bbe8276 "$asahi_archive" | sha256sum -c -
    tar -xzOf "$asahi_archive" ./boot/m1n1.bin > "$BUNDLE_STAGE/m1n1-stage1.bin"
fi
case "$SOC" in
    t8132|t6040|t6041|t8140|t8142|t6050|t8152) ;;
    *) if [ "$KERNEL_REPO" = aurora ]; then
           install -m644 "$MNT/usr/share/aura/stage1/aura-boot.macho" "$BUNDLE_STAGE/aura-standard.macho"
       fi ;;
esac
case "$SOC" in
    t8132|t6040|t6041|t8140|t8142|t6050|t8152|multi)
        # Pin the upstream Mach-O layout tool. Generate the executable window
        # once on the builder. Only the per-machine ESP UUID is filled later.
        aura_tool="$WORK_DIR/macho_boot_object.py"
        curl -fsSL --retry 3 https://raw.githubusercontent.com/aurora-silicon/aura/1844d21440192aa9d0e2b8a5f1908867cef8b685/tools/macho_boot_object.py -o "$aura_tool"
        printf '%s  %s\n' 11b598fd1608a81300379767f7cf7a3c16650b57e9a365e46c619da391f63b9a "$aura_tool" | sha256sum -c -
        python3 "$aura_tool" --execute-window "$MNT/usr/share/aura/stage1/aura-boot.macho" \
            "$BUNDLE_STAGE/aura-boot.macho"
        ;;
esac
for boot_art in "vmlinuz-$KERNEL_PKG" "initramfs-$KERNEL_PKG.img"; do
    [ -s "$MNT/boot/$boot_art" ] || die "missing /boot/$boot_art"
    install -m644 "$MNT/boot/$boot_art" "$BUNDLE_STAGE/$boot_art"
done
case "$UBOOT_BIN" in
    *.gz) install -m644 "$UBOOT_BIN" "$BUNDLE_STAGE/u-boot-nodtb.bin.gz" ;;
    *)    gzip -9 -c "$UBOOT_BIN" > "$BUNDLE_STAGE/u-boot-nodtb.bin.gz" ;;
esac
install -m644 "$EFI_BIN" "$BUNDLE_STAGE/finn-bootaa64.efi"

if [ -n "$PLATFORM_DIR" ]; then
    # Use the exact release paired with the signed modules and image,
    # even if the distribution installation left other DTBs under /boot.
    DTB_SEARCH_DIRS=("$MNT/usr/lib/modules/7.3.0-finn-aurora-a4aa1bba/dtbs/apple")
else
    DTB_SEARCH_DIRS=(
        "$MNT/boot/dtbs/apple"
        "$MNT/boot/dtbs"
        "$MNT/usr/lib/aurora-boot"
        "$MNT/usr/lib/asahi-boot"
    )
    for mod_dtb in "$MNT"/usr/lib/modules/*/dtbs/apple "$MNT"/usr/lib/modules/*/dtbs "$MNT"/usr/lib/modules/*/dtb/apple "$MNT"/usr/lib/modules/*/dtb; do
        if [ -d "$mod_dtb" ]; then DTB_SEARCH_DIRS+=("$mod_dtb"); fi
    done
fi

# Select exactly the profiles admitted by the host installer. Never ship
# arbitrary DTBs (e.g. development boards) found in the kernel's directory.
python3 - "$REPO_ROOT/tools/finn-mac-install" "$BOARD" "$BUNDLE_STAGE" "${DTB_SEARCH_DIRS[@]}" <<'PYTHON'
from pathlib import Path
import runpy, shutil, sys
installer, board, output, *search = sys.argv[1:]
api = runpy.run_path(installer)
profiles = api["BOARD_BY_TARGET"]
targets = profiles.values() if board == "generic" else [profiles[board.upper()]]
for profile in targets:
    name = profile.device_tree + ".dtb"
    match = next((Path(d) / name for d in search if (Path(d) / name).is_file()), None)
    if match is None:
        sys.exit(f"Missing {name} in the installed kernel")
    tree = match.read_bytes()
    api["validate_tree"](tree, profile.device_tree)
    if profile.device_tree != "t8152-j833ct":
        api["check_storage"](tree, profile.device_tree, Path(output) / "u-boot-nodtb.bin.gz")
    shutil.copyfile(match, Path(output) / name)
    (Path(output) / name).chmod(0o644)
PYTHON

# ---------------------------------------------------------------------------
# Stage 7: Unmount cleanly, compress rootfs, write SHA256SUMS
# ---------------------------------------------------------------------------
note "[7/7] Unmounting ext4 image, compressing with zstd, and writing $CHECKSUM_ARTIFACT"
# Stop gpg-agent / dirmngr daemons spawned by pacstrap -K holding $MNT/etc/pacman.d/gnupg open.
if command -v gpgconf >/dev/null 2>&1 && [ -d "$MNT/etc/pacman.d/gnupg" ]; then
    gpgconf --homedir "$MNT/etc/pacman.d/gnupg" --kill all 2>/dev/null || true
fi
# Terminate any remaining processes with root, cwd, or open FDs under $MNT.
kill_mnt_holders() {
    local sig="$1" p pid target fd
    for p in /proc/[0-9]*; do
        pid="${p#/proc/}"
        [ "$pid" = "$$" ] && continue
        for target in "$p/root" "$p/cwd" "$p"/fd/*; do
            [ -e "$target" ] || [ -L "$target" ] || continue
            fd="$(readlink -f "$target" 2>/dev/null || true)"
            case "$fd" in
                "$MNT"|"$MNT"/*)
                    kill "-$sig" "$pid" 2>/dev/null || true
                    break
                    ;;
            esac
        done
    done
}
kill_mnt_holders TERM
sleep 1
kill_mnt_holders KILL
# Let the installed system generate its own identity on first boot.
# D-Bus may have a symlink to /etc/machine-id. Keep that link intact.
if [ ! -L "$MNT/var/lib/dbus/machine-id" ]; then
    rm -f "$MNT/var/lib/dbus/machine-id"
fi
rm -rf "$MNT/etc/pacman.d/gnupg"
# pacman-conf resolves GPGDir before pacman-key can initialize a new keyring.
install -d -m755 "$MNT/etc/pacman.d/gnupg"
rm -f "$MNT/var/lib/systemd/random-seed"
install -m444 /dev/null "$MNT/etc/machine-id"
# Zero free space in ext4 so zstd achieves maximum compression (< 2 GiB for GitHub Releases).
dd if=/dev/zero of="$MNT/.finnos-zero-fill" bs=16M 2>/dev/null || true
rm -f "$MNT/.finnos-zero-fill"
sync
for sub in dev/pts dev proc sys run; do
    if mountpoint -q "$MNT/$sub" 2>/dev/null; then
        umount -lf "$MNT/$sub" 2>/dev/null || true
    fi
done
umount -R "$MNT" || { sleep 2; sync; umount -R "$MNT" || umount -lf "$MNT"; }
MOUNTED=0

if command -v e2fsck >/dev/null 2>&1; then
    e2fsck -fy "$RAW_IMG" || [ "$?" -eq 1 ]
fi

zstd -T0 -15 --long=27 -f "$RAW_IMG" -o "$OUT_DIR/$ROOTFS_ARTIFACT"
# Bind the final filesystem (including fsck repairs) to this kernel and initramfs.
python3 - "$BUNDLE_STAGE" "$BOARD" "$SOC" "$MARKETING_NAME" "$KERNEL_TRACK" \
          "$KERNEL_PKG" "$FINN_VERSION" "$ROOTFS_ARTIFACT" "$RAW_IMG" "$OUT_DIR" <<'PY'
import hashlib, json, os, sys
from pathlib import Path

stage = Path(sys.argv[1])
board, soc, name, track, kpkg, version, rootfs_art, raw, out = sys.argv[2:]


def digest(path):
    sha = hashlib.sha256()
    with path.open("rb") as image:
        for block in iter(lambda: image.read(4 << 20), b""):
            sha.update(block)
    return {"size": path.stat().st_size, "sha256": sha.hexdigest()}


files = []
dtbs = []
for p in sorted(stage.iterdir()):
    if not p.is_file() or p.name == "manifest.json":
        continue
    files.append({"name": p.name, **digest(p)})
    if p.suffix == ".dtb":
        dtbs.append(p.name)

manifest = {
    "schema": "finnos-m1n1-bundle-v1",
    "finnos_version": version,
    "arch": "aarch64",
    "page_size_kb": 16,
    "board": board,
    "soc": soc,
    "marketing_name": name,
    "kernel_track": track,
    "kernel_package": kpkg,
    "packages": dict(line.split() for line in (stage.parent / "versions").read_text().splitlines()),
    "rootfs_artifact": rootfs_art,
    "rootfs": {"raw": digest(Path(raw)), "zstd": digest(Path(out) / rootfs_art)},
    "dtbs": dtbs,
    "files": files,
}
(stage / "manifest.json").write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
PY

tar -C "$WORK_DIR" -cf - "$BUNDLE_DIR_NAME" | zstd -T0 -19 -f -o "$OUT_DIR/$BUNDLE_ARTIFACT"

rm -f "$RAW_IMG"

(
    cd "$OUT_DIR"
    sha256sum "$ROOTFS_ARTIFACT" "$BUNDLE_ARTIFACT" > "$CHECKSUM_ARTIFACT"
    sha256sum -c "$CHECKSUM_ARTIFACT"
)

note "Done! Artifacts written to $OUT_DIR:"
ls -lh "$OUT_DIR/$ROOTFS_ARTIFACT" "$OUT_DIR/$BUNDLE_ARTIFACT" "$OUT_DIR/$CHECKSUM_ARTIFACT"
