#!/bin/bash
# SPDX-License-Identifier: MIT
# Run as a regular user in a disposable AArch64 Linux builder.
# No package is installed on the machine doing the build.
set -euo pipefail

recipes="$(cd "$(dirname "$0")/../base/apple-silicon/platform" && pwd)"
out=out/apple-silicon-platform
dry_run=0
while [ "$#" -gt 0 ]; do
    case "$1" in
        --out-dir) out="${2:?--out-dir requires a path}"; shift 2 ;;
        --dry-run) dry_run=1; shift ;;
        --help|-h)
            echo "Usage: $0 [--out-dir DIR] [--dry-run]"
            echo "Build pinned Aura, U-Boot and Aurora kernel packages as a non-root user."
            exit 0 ;;
        *) echo "Unknown option $1" >&2; exit 2 ;;
    esac
done

packages=(aura uboot-aurora linux-aurora)
for name in "${packages[@]}"; do
    recipe="$recipes/$name/PKGBUILD"
    bash -n "$recipe"
    printf '%s %s (%s)\n' "$name" "$(sed -n 's/^pkgver=//p' "$recipe")" "$(sed -n 's/^_commit=//p' "$recipe")"
done
if [ "$dry_run" -eq 1 ]; then
    echo "Output directory $out"
    exit 0
fi

if [ "$(uname -s)" != Linux ] || [ "$(uname -m)" != aarch64 ] || [ "$(id -u)" -eq 0 ]; then
    echo "Use a non-root account in an AArch64 Linux build VM." >&2
    exit 1
fi
for cmd in makepkg clang ld.lld cargo rustc dtc swig bc sha256sum; do
    command -v "$cmd" >/dev/null || { echo "Missing tool $cmd" >&2; exit 1; }
done
mkdir -p "$out"
out=$(cd "$out" && pwd)
if [ -e "$out/SHA256SUMS" ] || compgen -G "$out/*.pkg.tar.*" >/dev/null; then
    echo "Choose a fresh output directory for the three matching packages." >&2
    exit 1
fi
work=$(mktemp -d "$out/.build.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
export LC_ALL=C
export PKGDEST="$work" PKGEXT=.pkg.tar.zst
export MAKEFLAGS="${MAKEFLAGS:--j4}"
export PACKAGER="FinnOS local development builder <builder@finnos.invalid>"
for name in "${packages[@]}"; do
    mkdir "$work/$name"
    cp "$recipes/$name/PKGBUILD" "$work/$name/"
    # Image runtime dependencies are installed only in the target root.
    (cd "$work/$name" && makepkg --nodeps --noconfirm)
done
(
    cd "$work"
    files=(*-aarch64.pkg.tar.zst)
    [ "${#files[@]}" = 3 ]
    sha256sum "${files[@]}" > SHA256SUMS
    sha256sum -c SHA256SUMS
    mv "${files[@]}" SHA256SUMS "$out/"
)
echo "Use vm/build-apple-silicon-rootfs.sh --platform-dir \"$out\" with the selected board."
