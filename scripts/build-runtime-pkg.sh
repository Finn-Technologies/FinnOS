#!/bin/bash
# Build the FinnOS runtime package that the OTA frontend installs.
#
#   scripts/build-runtime-pkg.sh [outdir]
#
# The package is a normal pacman package named `finnos-runtime`. It carries
# the compositor, the control plane, the package manager, the shell assets and
# the units — the part of the system that can be replaced while the machine is
# running. The kernel, firmware and the rest of the Arch base are deliberately
# not in it: those still move with pacman, and the Settings page says so.
#
# The build machine must be Arch (or an Arch container): makepkg, fakeroot and
# the development headers are the toolchain, not something this script should
# install behind the caller's back. The GitHub workflow uses the official
# archlinux image for exactly that reason.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT="${1:-$ROOT/dist}"
VERSION="$(tr -d '[:space:]' < "$ROOT/VERSION")"
ARCH="$(uname -m)"

die() { echo "error: $*" >&2; exit 1; }

[ -n "$VERSION" ] || die "VERSION is empty"
case "$VERSION" in
    *[!0-9A-Za-z._+~-]*) die "VERSION contains a character pacman will not accept: $VERSION" ;;
esac
[ "$ARCH" = "x86_64" ] || [ "$ARCH" = "aarch64" ] || \
    die "this script builds x86_64 or aarch64 packages, not $ARCH"

for tool in makepkg fakeroot sha256sum; do
    command -v "$tool" >/dev/null 2>&1 || \
        die "need $tool; run this on Arch or in the archlinux container"
done

if [ "$(id -u)" = "0" ]; then
    die "makepkg refuses to run as root; run it as the build user"
fi

mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

# Keep tracked working-tree edits, but never let a local build or draft turn
# into a release input. Archives from the build service have no Git metadata.
BUILD="$WORK/finnos-runtime"
mkdir -p "$BUILD"
if [ -e "$ROOT/.git" ]; then
    git -C "$ROOT" ls-files --cached -z |
        tar -C "$ROOT" -cf - --no-recursion --null -T -
else
    tar -C "$ROOT" -cf - \
        --exclude='.cache' --exclude='__pycache__' --exclude='*.dSYM' \
        --exclude='dist' --exclude='build' --exclude='./rust/target' \
        --exclude='*.o' --exclude='*.a' --exclude='./src/boot/*.obj' \
        --exclude='./src/boot/*.efi' --exclude='./src/comp/finn-comp' \
        --exclude='./src/session/finn-session' --exclude='./src/shell/finn-shell' \
        .
fi | tar -C "$BUILD" -xf -

# makepkg builds from its srcdir, not from the directory the PKGBUILD sits
# in, so the tree goes in as a tarball and is extracted there. A PKGBUILD
# with no source array leaves an empty srcdir and the build cds into
# nothing, which is exactly how the first release job failed.
tar -C "$WORK" -czf "$WORK/finnos-runtime.tar.gz" finnos-runtime
mv "$WORK/finnos-runtime.tar.gz" "$BUILD/finnos-runtime.tar.gz"

cat > "$BUILD/PKGBUILD" <<EOF
pkgname=finnos-runtime
pkgver=$VERSION
pkgrel=2
pkgdesc="The FinnOS compositor, app runtime, session and shell"
arch=('$ARCH')
url="https://github.com/Finn-Technologies/FinnOS"
license=('MIT')
conflicts=('finnos-compose')
source=('finnos-runtime.tar.gz')
sha256sums=('SKIP')
depends=('glibc' 'systemd-libs' 'pam' 'pambase' 'freetype2' 'fontconfig' 'libwebp'
         'libdrm' 'libinput' 'libxkbcommon' 'wayland' 'mesa' 'libglvnd' 'seatd'
         'pipewire' 'pipewire-pulse' 'wireplumber' 'udiskie'
         'libcups' 'cups' 'cups-filters' 'ghostscript' 'avahi' 'ipp-usb' 'qpdf'
         'ca-certificates' 'vulkan-icd-loader' 'vulkan-swrast' 'libx11' 'libxcursor' 'libxi' 'libxrandr' 'libxkbcommon-x11'
         'qt6-base' 'qt6-wayland' 'qt6-svg' 'qt6-declarative' 'qt6-webengine'
         'qt6-imageformats' 'layer-shell-qt' 'xorg-xwayland')
makedepends=('base-devel' 'cmake' 'ninja' 'rust' 'pkgconf' 'wayland' 'wayland-protocols'
             'qt6-tools' 'qt6-shadertools')
options=(!strip)

build() {
    cd "\$srcdir/finnos-runtime"
    make -j"\$(nproc)"
}

package() {
    cd "\$srcdir/finnos-runtime"
    make install DESTDIR="\$pkgdir" PREFIX=/usr/local

    # Staged installs skip the host's ldconfig step in make install.
    install -d "\$pkgdir/etc/ld.so.conf.d"
    printf '%s\n' /usr/local/lib > "\$pkgdir/etc/ld.so.conf.d/finn-runtime.conf"

    # Arch's default-cursors owns the global alias. FinnOS sessions select
    # finn-light or finn-dark explicitly. Only drop the staged alias.
    rm -f "\$pkgdir/usr/share/icons/default/index.theme"
    rmdir --ignore-fail-on-non-empty "\$pkgdir/usr/share/icons/default"
    test -s "\$pkgdir/usr/share/icons/finn-light/cursors/left_ptr"
    test -s "\$pkgdir/usr/share/icons/finn-dark/cursors/left_ptr"

    install -Dm644 VERSION "\$pkgdir/usr/share/finn/version"

    install -Dm644 base/airootfs/etc/systemd/system/finn-comp.service \\
        "\$pkgdir/usr/lib/systemd/system/finn-comp.service"
    install -Dm644 base/airootfs/etc/systemd/system/finn-session.service \\
        "\$pkgdir/usr/lib/systemd/system/finn-session.service"
    for unit in finn-user-runtime.service finn-login-auth.service finn-greeter.service finn-recovery.service; do
        install -Dm644 "base/airootfs/etc/systemd/system/\$unit" "\$pkgdir/usr/lib/systemd/system/\$unit"
    done
    # The installer and local administrators can override the vendor PAM stack in /etc.
    install -Dm644 base/airootfs/etc/pam.d/finn-login-auth "\$pkgdir/usr/lib/pam.d/finn-login-auth"
    for program in bin/finn-greeter bin/recovery-mode libexec/finn-login-auth; do
        test -x "\$pkgdir/usr/local/\$program"
    done
    # On upgrades the base installer does not run. Start the socket and
    # discovery with the desktop without making login depend on a printer.
    local wants="\$pkgdir/usr/lib/systemd/system/finn-session.service.wants"
    install -d "\$wants"
    for unit in cups.socket cups.path avahi-daemon.service; do
        ln -s "../\$unit" "\$wants/\$unit"
    done
    install -Dm644 base/airootfs/etc/systemd/system/finn-shell.service \\
        "\$pkgdir/usr/lib/systemd/system/finn-shell.service"
    install -Dm644 base/airootfs/etc/systemd/system/finn-wallpaper.service \\
        "\$pkgdir/usr/lib/systemd/system/finn-wallpaper.service"
    install -Dm644 base/airootfs/etc/systemd/system/finn-failure.service \\
        "\$pkgdir/usr/lib/systemd/system/finn-failure.service"
    install -Dm644 base/airootfs/usr/lib/sysusers.d/finn.conf \\
        "\$pkgdir/usr/lib/sysusers.d/finn.conf"
    install -Dm644 base/airootfs/usr/lib/tmpfiles.d/finn.conf \\
        "\$pkgdir/usr/lib/tmpfiles.d/finn.conf"
    install -Dm644 base/airootfs/usr/lib/systemd/system/seatd.service.d/finn-runtime.conf \\
        "\$pkgdir/usr/lib/systemd/system/seatd.service.d/finn-runtime.conf"
    install -Dm644 base/airootfs/usr/lib/tmpfiles.d/finn-seatd.conf \\
        "\$pkgdir/usr/lib/tmpfiles.d/finn-seatd.conf"
    install -Dm644 base/airootfs/etc/polkit-1/rules.d/50-finn-network.rules \\
        "\$pkgdir/etc/polkit-1/rules.d/50-finn-network.rules"
    install -Dm644 base/airootfs/etc/polkit-1/rules.d/50-finn-power.rules \\
        "\$pkgdir/etc/polkit-1/rules.d/50-finn-power.rules"
    install -Dm644 base/airootfs/etc/profile.d/homebrew.sh \\
        "\$pkgdir/etc/profile.d/homebrew.sh"
}
EOF

echo "==> building finnos-runtime $VERSION-$ARCH"
( cd "$BUILD" && PKGEXT='.pkg.tar.zst' makepkg --nodeps --nocheck --force --cleanbuild )

PKG="$(find "$BUILD" -maxdepth 1 -name "finnos-runtime-$VERSION-*-$ARCH.pkg.tar.zst" -print -quit)"
[ -n "$PKG" ] || die "makepkg produced no package"

# The release asset name is the one the OTA frontend looks for. The package's
# internal version keeps pkgrel, because that is what pacman records.
ASSET="finnos-runtime-$VERSION-$ARCH.pkg.tar.zst"
cp "$PKG" "$OUT/$ASSET"
( cd "$OUT" && sha256sum "$ASSET" > "$ASSET.sha256" )
echo "==> $OUT/$ASSET"
echo "==> $OUT/$ASSET.sha256"
