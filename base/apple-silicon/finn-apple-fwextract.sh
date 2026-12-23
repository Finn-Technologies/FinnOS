#!/bin/bash
# FinnOS Apple Silicon vendor firmware extractor wrapper.
#
# Proprietary Apple firmware (Wi-Fi, Bluetooth, ISP, display coprocessor) is
# never shipped with FinnOS. This script inspects or extracts the local
# vendorfw/firmware.cpio archive from the machine's EFI System Partition (ESP)
# into /usr/lib/firmware using asahi-fwextract or cpio.
#
# Never fakes missing firmware: if the archive or tools are absent, it reports
# the exact missing pieces and exits non-zero.
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: finn-apple-fwextract.sh [OPTIONS]

Inspect or extract Apple vendor firmware from a local ESP partition.

Options:
  --esp DIR     Path to the mounted ESP containing vendorfw/firmware.cpio
                (auto-detects /boot/efi, /efi, /mnt/esp if omitted)
  --dest DIR    Destination firmware root (default: /usr/lib/firmware)
  --dry-run     Validate archive and list entries without writing files
  --status      Report firmware archive, extractor tools, and installed status
  -h, --help    Show this help message
EOF
}

ESP=""
DEST="/usr/lib/firmware"
DRY_RUN=0
STATUS_ONLY=0

while [ $# -gt 0 ]; do
    case "$1" in
        --esp)
            [ $# -ge 2 ] || { echo "error: --esp requires a directory argument" >&2; exit 2; }
            ESP="$2"
            shift 2
            ;;
        --dest)
            [ $# -ge 2 ] || { echo "error: --dest requires a directory argument" >&2; exit 2; }
            DEST="$2"
            shift 2
            ;;
        --dry-run)
            DRY_RUN=1
            shift
            ;;
        --status)
            STATUS_ONLY=1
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

detect_esp() {
    local candidate
    for candidate in /boot/efi /efi /mnt/esp; do
        if [ -f "$candidate/vendorfw/firmware.cpio" ]; then
            echo "$candidate"
            return 0
        fi
    done
    return 1
}

if [ -z "$ESP" ]; then
    ESP="$(detect_esp 2>/dev/null || true)"
fi

ARCHIVE=""
if [ -n "$ESP" ]; then
    ARCHIVE="$ESP/vendorfw/firmware.cpio"
fi

HAS_ASAHI_FWEXTRACT=0
HAS_CPIO=0
command -v asahi-fwextract >/dev/null 2>&1 && HAS_ASAHI_FWEXTRACT=1
command -v cpio >/dev/null 2>&1 && HAS_CPIO=1

has_installed_firmware() {
    local root="$1" dir found kind name rest
    local manifest="$root/vendor/.vendorfw.manifest"
    # Converted bundles can contain only a controller outside apple/ and brcm/.
    if [ -f "$manifest" ] && [ -r "$manifest" ]; then
        while read -r kind name rest || [ -n "$kind" ]; do
            [ "$kind" = FILE ] || continue
            case "/$name/" in *//*|*/../*|*/./*) continue ;; esac
            if [ -f "$root/vendor/$name" ] && [ -s "$root/vendor/$name" ]; then
                return 0
            fi
        done < "$manifest"
    fi
    # End the search in find. A short-lived reader can cause SIGPIPE on large trees.
    for dir in "$root/vendor/brcm" "$root/vendor/apple" "$root/brcm" "$root/apple"; do
        [ -d "$dir" ] || continue
        if found="$(find "$dir" -type f -size +0c ! -name '.*' -print -quit 2>/dev/null)" && [ -n "$found" ]; then
            return 0
        fi
    done
    return 1
}

if [ "$STATUS_ONLY" -eq 1 ]; then
    echo "esp=${ESP:-not_detected}"
    if [ -n "$ARCHIVE" ] && [ -f "$ARCHIVE" ] && [ -s "$ARCHIVE" ]; then
        echo "archive=present ($ARCHIVE)"
    elif [ -n "$ARCHIVE" ] && [ -f "$ARCHIVE" ]; then
        echo "archive=empty ($ARCHIVE)"
    else
        echo "archive=missing (${ARCHIVE:-vendorfw/firmware.cpio})"
    fi
    echo "dest=$DEST"
    echo "tool_asahi_fwextract=$([ "$HAS_ASAHI_FWEXTRACT" -eq 1 ] && echo available || echo missing)"
    echo "tool_cpio=$([ "$HAS_CPIO" -eq 1 ] && echo available || echo missing)"
    if has_installed_firmware "$DEST"; then
        echo "firmware_installed=yes"
        exit 0
    else
        echo "firmware_installed=no"
        exit 1
    fi
fi

if [ -z "$ESP" ] || [ ! -d "$ESP" ]; then
    echo "error: no ESP directory found; pass --esp DIR pointing to the mounted Apple/Asahi ESP" >&2
    exit 1
fi

if [ ! -f "$ARCHIVE" ] || [ ! -s "$ARCHIVE" ]; then
    echo "error: Apple vendor firmware archive not found or empty: $ARCHIVE" >&2
    echo "note: FinnOS never ships proprietary Apple firmware. Boot macOS or run the" >&2
    echo "      Asahi installer/asahi-fwextract against your local macOS partition to" >&2
    echo "      populate vendorfw/firmware.cpio on the ESP." >&2
    exit 1
fi

# A converted package may contain per-device sensor material. Only the
# early boot hook should unpack it, in RAM at /vendorfw.
if [ -f "$ESP/vendorfw/manifest.txt" ] && [ "$DRY_RUN" -eq 0 ]; then
    echo "Converted firmware is loaded from the ESP into RAM by the asahi initramfs hook." >&2
    exit 1
fi

validate_cpio_paths() {
    local entry count=0
    while IFS= read -r entry; do
        [ -n "$entry" ] || continue
        case "$entry" in
            /*|../*|*/../*|*/..|..)
                echo "error: unsafe path in firmware archive: $entry" >&2
                return 1
                ;;
        esac
        count=$((count + 1))
    done
    [ "$count" -gt 0 ] || return 1
    printf '%d\n' "$count"
}

# Process substitution hides a failed listing after the first readable file.
# Keep both commands in the pipefail check before making the destination.
if [ "$HAS_CPIO" -eq 1 ]; then
    count="$(cpio -t --quiet < "$ARCHIVE" | validate_cpio_paths)" || {
        echo "error: could not verify the firmware archive entries" >&2
        exit 1
    }
fi

if [ "$DRY_RUN" -eq 1 ]; then
    echo "[dry-run] source archive : $ARCHIVE"
    echo "[dry-run] destination    : $DEST"
    if [ "$HAS_CPIO" -eq 1 ]; then
        echo "[dry-run] archive entries: $count"
    elif [ "$HAS_ASAHI_FWEXTRACT" -eq 1 ]; then
        echo "[dry-run] would invoke asahi-fwextract from $ESP into $DEST"
    else
        echo "error: neither cpio nor asahi-fwextract is installed" >&2
        exit 1
    fi
    exit 0
fi

if [ "$HAS_CPIO" -eq 1 ]; then
    mkdir -p "$DEST"
    (
        cd -- "$DEST"
        case "$(cpio --version 2>/dev/null)" in
            bsdcpio*) cpio -id --quiet ;;
            *) cpio -id --no-absolute-filenames --quiet ;;
        esac
    ) < "$ARCHIVE"
    echo "extracted Apple vendor firmware from $ARCHIVE into $DEST (via cpio)"
elif [ "$HAS_ASAHI_FWEXTRACT" -eq 1 ]; then
    mkdir -p "$DEST"
    asahi-fwextract "$ESP" "$DEST"
    echo "extracted Apple vendor firmware from $ESP into $DEST (via asahi-fwextract)"
else
    echo "error: neither cpio nor asahi-fwextract is installed; cannot extract $ARCHIVE" >&2
    exit 1
fi
