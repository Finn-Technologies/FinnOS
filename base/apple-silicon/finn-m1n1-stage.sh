#!/bin/bash
# FinnOS Apple Silicon boot chain stager.
#
# Stages the m1n1 -> U-Boot -> UEFI (finn-bootaa64.efi / GRUB) chain onto a
# target EFI System Partition (ESP) directory.
#
# Standard m1n1 stage-2 payload format:
#   cat m1n1.bin [dtb1.dtb dtb2.dtb ...] u-boot-nodtb.bin.gz > $ESP/m1n1/boot.bin
#
# Never fabricates dummy binaries: every required input file must exist and be
# non-empty or the script exits non-zero with a clear diagnostic.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: finn-m1n1-stage.sh --esp DIR --m1n1 FILE --uboot FILE [OPTIONS]

Stage the Apple Silicon boot chain onto a target ESP directory.

Required arguments:
  --esp DIR         Target EFI System Partition directory
  --m1n1 FILE       Path to m1n1.bin stage-2 binary
  --uboot FILE      Path to U-Boot payload (e.g. u-boot-nodtb.bin.gz)

Optional arguments:
  --dtb FILE        Device tree blob (.dtb) to append (repeatable)
  --boot-efi FILE   UEFI loader binary (e.g. finn-bootaa64.efi or grubaa64.efi)
                    to stage at $ESP/EFI/BOOT/BOOTAA64.EFI
  --dry-run         Validate inputs and print planned actions without writing
  -h, --help        Show this help message
EOF
}

ESP=""
M1N1=""
UBOOT=""
BOOT_EFI=""
DRY_RUN=0
DTBS=()

while [ $# -gt 0 ]; do
    case "$1" in
        --esp)
            [ $# -ge 2 ] || { echo "error: --esp requires a directory argument" >&2; exit 2; }
            ESP="$2"
            shift 2
            ;;
        --m1n1)
            [ $# -ge 2 ] || { echo "error: --m1n1 requires a file argument" >&2; exit 2; }
            M1N1="$2"
            shift 2
            ;;
        --uboot)
            [ $# -ge 2 ] || { echo "error: --uboot requires a file argument" >&2; exit 2; }
            UBOOT="$2"
            shift 2
            ;;
        --dtb)
            [ $# -ge 2 ] || { echo "error: --dtb requires a file argument" >&2; exit 2; }
            DTBS+=("$2")
            shift 2
            ;;
        --boot-efi)
            [ $# -ge 2 ] || { echo "error: --boot-efi requires a file argument" >&2; exit 2; }
            BOOT_EFI="$2"
            shift 2
            ;;
        --dry-run)
            DRY_RUN=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "error: unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

require_file() {
    local label="$1"
    local path="$2"
    if [ -z "$path" ]; then
        echo "error: missing required argument: $label" >&2
        exit 2
    fi
    if [ ! -f "$path" ]; then
        echo "error: $label not found: $path" >&2
        exit 1
    fi
    if [ ! -s "$path" ]; then
        echo "error: $label is empty: $path" >&2
        exit 1
    fi
}

hash_file() {
    local path="$1"
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$path" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$path" | awk '{print $1}'
    else
        echo "unavailable"
    fi
}

file_size() {
    wc -c < "$1" | tr -d '[:space:]'
}

if [ -z "$ESP" ]; then
    echo "error: missing required argument: --esp" >&2
    usage >&2
    exit 2
fi

require_file "--m1n1" "$M1N1"
require_file "--uboot" "$UBOOT"

for dtb in "${DTBS[@]+"${DTBS[@]}"}"; do
    require_file "--dtb" "$dtb"
done

if [ -n "$BOOT_EFI" ]; then
    require_file "--boot-efi" "$BOOT_EFI"
fi

if [ "$DRY_RUN" -eq 0 ] && [ ! -d "$ESP" ]; then
    echo "error: target ESP directory does not exist: $ESP" >&2
    exit 1
fi

M1N1_DIR="$ESP/m1n1"
BOOT_BIN="$M1N1_DIR/boot.bin"
EFI_BOOT_DIR="$ESP/EFI/BOOT"
EFI_BOOT_DST="$EFI_BOOT_DIR/BOOTAA64.EFI"

echo "FinnOS Apple Silicon boot chain staging"
echo "  esp      : $ESP"
echo "  m1n1     : $M1N1 ($(file_size "$M1N1") bytes)"
if [ "${#DTBS[@]}" -gt 0 ]; then
    for dtb in "${DTBS[@]}"; do
        echo "  dtb      : $dtb ($(file_size "$dtb") bytes)"
    done
else
    echo "  dtb      : (none specified)"
fi
echo "  uboot    : $UBOOT ($(file_size "$UBOOT") bytes)"
if [ -n "$BOOT_EFI" ]; then
    echo "  boot-efi : $BOOT_EFI ($(file_size "$BOOT_EFI") bytes) -> $EFI_BOOT_DST"
fi

if [ "$DRY_RUN" -eq 1 ]; then
    echo "[dry-run] would create $M1N1_DIR and concatenate m1n1 + ${#DTBS[@]} dtb(s) + uboot -> $BOOT_BIN"
    if [ -n "$BOOT_EFI" ]; then
        echo "[dry-run] would create $EFI_BOOT_DIR and install $BOOT_EFI -> $EFI_BOOT_DST"
    fi
    exit 0
fi

mkdir -p "$M1N1_DIR"
TMP_BOOT="$M1N1_DIR/.boot.bin.tmp.$$"
trap 'rm -f "$TMP_BOOT"' EXIT

{
    cat "$M1N1"
    for dtb in "${DTBS[@]+"${DTBS[@]}"}"; do
        cat "$dtb"
    done
    cat "$UBOOT"
} > "$TMP_BOOT"

if [ -f "$BOOT_BIN" ]; then
    cp -f "$BOOT_BIN" "$BOOT_BIN.old"
fi
mv -f "$TMP_BOOT" "$BOOT_BIN"
chmod 0644 "$BOOT_BIN"
trap - EXIT

echo "staged: $BOOT_BIN ($(file_size "$BOOT_BIN") bytes, sha256=$(hash_file "$BOOT_BIN"))"

if [ -n "$BOOT_EFI" ]; then
    mkdir -p "$EFI_BOOT_DIR"
    TMP_EFI="$EFI_BOOT_DIR/.BOOTAA64.EFI.tmp.$$"
    trap 'rm -f "$TMP_EFI"' EXIT
    cp -f "$BOOT_EFI" "$TMP_EFI"
    mv -f "$TMP_EFI" "$EFI_BOOT_DST"
    chmod 0644 "$EFI_BOOT_DST"
    trap - EXIT
    echo "staged: $EFI_BOOT_DST ($(file_size "$EFI_BOOT_DST") bytes, sha256=$(hash_file "$EFI_BOOT_DST"))"
fi
