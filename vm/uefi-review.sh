#!/bin/bash
# Build deterministic, unprivileged FAT images for the loader handoff test.
set -euo pipefail
cd "$(dirname "$0")/.."
dest=${1:-build/rust-review}
mkdir -p "$dest"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
export TZ=UTC SOURCE_DATE_EPOCH=1647993600
printf 'default review.conf\ntimeout 3\n' >"$work/loader.conf"
printf 'title FinnOS loader check\nefi /EFI/review.efi\noptions review\n' >"$work/review.conf"
for arch in x64 aa64; do
    # Use the same linker on every host, regardless of optional LLD availability.
    make -C src/boot -B LLD_LINK= "finn-boot$arch.efi" "test-stub$arch.efi"
    img="$work/uefi-$arch.img"
    mformat -i "$img" -C -T 32768 -N 0x46494e4e -v FINNREVIEW ::
    mmd -i "$img" ::EFI ::EFI/BOOT ::loader ::loader/entries
    mcopy -i "$img" "src/boot/finn-boot$arch.efi" "::EFI/BOOT/BOOT$(echo "$arch" | tr a-z A-Z).EFI"
    mcopy -i "$img" "src/boot/test-stub$arch.efi" ::EFI/review.efi
    mcopy -i "$img" "$work/review.conf" ::loader/entries/
    mcopy -i "$img" "$work/loader.conf" ::loader/
    mv "$img" "$dest/"
done
