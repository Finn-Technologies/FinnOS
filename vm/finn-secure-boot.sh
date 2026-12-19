#!/bin/bash
# Sourced by finn-install only on the signed x86_64 installer.
secure_preflight() {
    local metadata="$1" sb
    [ "$FIRMWARE_ARG" = uefi ] && [ "$TABLE_KIND" = gpt ] && [ "$INSTALL_MODE" = clean ] &&
        [ "$AB_SLOTS" = 0 ] && [ "$(uname -m)" = x86_64 ] ||
        die "This Secure Boot image supports a single-system, clean GPT installation in UEFI mode only."
    [ "$CREATE_RECOVERY_PART" = 0 ] ||
        die "This signed image has no signed offline Recovery entry. Keep the USB for Recovery."
    sb="$SYS_EFI/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c"
    [ "$(od -An -tu1 -j4 -N1 "$sb" | tr -d ' ')" = 1 ] ||
        die "Secure Boot must be active to test this image before installing."
    [ -s "$metadata/root.uuid" ] && [ -s "$metadata/manifest" ] ||
        die "Missing signed installation metadata."
    read -r SECURE_ROOT_UUID < "$metadata/root.uuid"
    [[ "$SECURE_ROOT_UUID" =~ ^[a-f0-9]{8}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{4}-[a-f0-9]{12}$ ]] ||
        die "Invalid signed root UUID."
    [ ! -e "/dev/disk/by-uuid/$SECURE_ROOT_UUID" ] ||
        die "This image has already been installed on an attached disk. Build a fresh image for another installation."
    [ -d "$LIVE_AIROOTFS/usr/bin" ] && [ -d "$LIVE_AIROOTFS/var/lib/pacman/local" ] &&
        [ ! -e "$LIVE_AIROOTFS/usr/share/finn/t2/linux-t2.preset" ] ||
        die "This Secure Boot image requires the matching generic live system."
    case "$IMAGE_ARG" in
        ""|"$LIVE_AIROOTFS"|"$LIVE_BOOTMNT/finn/x86_64/airootfs.sfs") IMAGE_ARG="" ;;
        *) die "Secure Boot requires the verified system on this USB." ;;
    esac
    command -v efibootmgr >/dev/null || die "The Secure Boot installer requires efibootmgr."
    (cd "$LIVE_BOOTMNT" && sha256sum --strict -c "$metadata/manifest") ||
        die "USB verification failed. Refusing to partition any disk."
    OFFLINE_ONLY=1
}

secure_stage() {
    local source="$1" esp="$2"
    install -Dm644 "$source/EFI/BOOT/BOOTX64.EFI" "$esp/EFI/BOOT/BOOTX64.EFI"
    install -Dm644 "$source/EFI/BOOT/mmx64.efi" "$esp/EFI/BOOT/mmx64.efi"
    install -Dm644 "$source/finn/installed.efi" "$esp/EFI/BOOT/grubx64.efi"
}

secure_verify() {
    local manifest="$1" esp="$2" name hash dest
    for name in EFI/BOOT/BOOTX64.EFI EFI/BOOT/mmx64.efi finn/installed.efi; do
        dest="$name"
        [ "$name" != finn/installed.efi ] || dest=EFI/BOOT/grubx64.efi
        hash="$(awk -v path="$name" '$2 == path {print $1}' "$manifest")"
        [[ "$hash" =~ ^[a-f0-9]{64}$ ]] &&
            printf '%s  %s\n' "$hash" "$esp/$dest" | sha256sum --strict -c - ||
            die "Installed Secure Boot file failed verification: $dest"
    done
}
